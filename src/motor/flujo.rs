//! La respuesta del motor en streaming, reconstruida con la forma de una respuesta sin streaming.
//!
//! Así el resto del cliente (`interpretar_respuesta`, `interpretar_consumo`) no cambia: lee el mismo
//! JSON que leía cuando la respuesta llegaba entera. Pieza pura: se prueba sin red.
//!
//! Formato, comprobado el 28/11/2026 en el código de `llama-server` b10993, el 07/12/2026 en el de
//! b12977 y el 16/12/2026 en el de b13368
//! (https://github.com/ggml-org/llama.cpp/tree/b13368/tools/server):
//! - cada trozo es una línea `data: <json>` seguida de una línea vacía (`format_oai_sse`, en
//!   `server-common.cpp`), y el final, `data: [DONE]` (`handle_completions_impl`, en
//!   `server-context.cpp`); las líneas que empiezan por `:` son latidos del servidor;
//! - cada trozo lleva `choices[0].delta`, con `content` y `tool_calls` por pedazos
//!   (`server_chat_msg_diff_to_json_oaicompat`, en `server-chat.cpp`): de cada llamada llegan
//!   primero `index`, `id`, `type` y `function.name`, y después solo `index` y pedazos de
//!   `function.arguments` que se concatenan;
//! - el último trozo con `choices` lleva `finish_reason` y un `delta` vacío; `usage` llega en un
//!   trozo aparte con `choices` vacío, si la petición lo pide con `stream_options.include_usage`, y
//!   `timings`, en el último trozo (`to_json_oaicompat_chat_stream`, en `server-task.cpp`);
//! - un error a mitad se manda como `data: {"error": {"code", "message", "type"}}` y el flujo
//!   termina sin `[DONE]`.
//!
//! Si el servidor no manda streaming (otro servidor, o uno que no lo admite), el cuerpo se junta
//! entero y se lee como antes.

use serde_json::{Map, Value};

use crate::error::{Error, Resultado};

/// El prefijo de cada trozo con datos.
const PREFIJO_DE_DATOS: &str = "data:";
/// Lo que manda `llama-server` como último trozo de una respuesta terminada.
const MARCA_DE_FIN: &str = "[DONE]";
/// El tipo de contenido de una respuesta en streaming (`res->content_type`, `server-context.cpp`).
pub(crate) const TIPO_DEL_FLUJO: &str = "text/event-stream";

/// Cómo llega el cuerpo de la respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forma {
    /// En trozos `data:`.
    Flujo,
    /// Entero, como JSON, sin streaming.
    Entera,
}

impl Forma {
    /// La forma que anuncia la cabecera `Content-Type` de la respuesta.
    pub fn segun_el_tipo(tipo: Option<&str>) -> Self {
        match tipo {
            Some(t) if t.to_ascii_lowercase().contains(TIPO_DEL_FLUJO) => Forma::Flujo,
            _ => Forma::Entera,
        }
    }
}

/// Qué supuso una línea para la respuesta.
#[derive(Debug, Clone, PartialEq)]
pub enum Paso {
    /// Hay que seguir leyendo.
    Sigue,
    /// La respuesta está completa.
    Terminada,
    /// El motor mandó un error o algo que no se puede leer.
    Fallida(String),
}

/// Una llamada a herramienta que va llegando por pedazos.
#[derive(Debug, Default, Clone)]
struct LlamadaEnCurso {
    indice: u64,
    id: String,
    nombre: String,
    argumentos: String,
}

/// Lo que ha llegado hasta ahora de la respuesta.
#[derive(Debug, Clone)]
pub struct Reconstruccion {
    forma: Forma,
    contenido: String,
    llamadas: Vec<LlamadaEnCurso>,
    fin: Option<String>,
    uso: Option<Value>,
    tiempos: Option<Value>,
    entera: String,
}

impl Reconstruccion {
    pub fn nueva(forma: Forma) -> Self {
        Self {
            forma,
            contenido: String::new(),
            llamadas: Vec::new(),
            fin: None,
            uso: None,
            tiempos: None,
            entera: String::new(),
        }
    }

    /// Añade una línea del cuerpo, con su salto de línea o sin él.
    pub fn anadir_linea(&mut self, linea: &str) -> Paso {
        if self.forma == Forma::Entera {
            self.entera.push_str(linea);
            return Paso::Sigue;
        }
        let Some(datos) = linea.trim_end().strip_prefix(PREFIJO_DE_DATOS) else {
            // Las líneas vacías separan trozos y las que empiezan por «:» son latidos.
            return Paso::Sigue;
        };
        let datos = datos.trim_start();
        if datos == MARCA_DE_FIN {
            return Paso::Terminada;
        }
        let trozo: Value = match serde_json::from_str(datos) {
            Ok(trozo) => trozo,
            Err(causa) => return Paso::Fallida(super::mensajes::respuesta_ilegible(&causa)),
        };
        if let Some(error) = trozo.get("error") {
            return Paso::Fallida(super::llama::motivo_del_error_en_el_flujo(error));
        }
        self.anadir_trozo(&trozo);
        Paso::Sigue
    }

    fn anadir_trozo(&mut self, trozo: &Value) {
        if let Some(uso) = trozo.get("usage").filter(|u| !u.is_null()) {
            self.uso = Some(uso.clone());
        }
        if let Some(tiempos) = trozo.get("timings").filter(|t| !t.is_null()) {
            self.tiempos = Some(tiempos.clone());
        }
        let Some(eleccion) = trozo.get("choices").and_then(|c| c.get(0)) else {
            return;
        };
        if let Some(fin) = eleccion.get("finish_reason").and_then(Value::as_str) {
            self.fin = Some(fin.to_string());
        }
        let Some(delta) = eleccion.get("delta") else {
            return;
        };
        if let Some(texto) = delta.get("content").and_then(Value::as_str) {
            self.contenido.push_str(texto);
        }
        for pieza in delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            self.anadir_pieza_de_llamada(pieza);
        }
    }

    fn anadir_pieza_de_llamada(&mut self, pieza: &Value) {
        let indice = pieza.get("index").and_then(Value::as_u64).unwrap_or(0);
        let posicion = match self.llamadas.iter().position(|l| l.indice == indice) {
            Some(posicion) => posicion,
            None => {
                self.llamadas.push(LlamadaEnCurso {
                    indice,
                    ..LlamadaEnCurso::default()
                });
                self.llamadas.len() - 1
            }
        };
        let llamada = &mut self.llamadas[posicion];
        if let Some(id) = pieza.get("id").and_then(Value::as_str) {
            llamada.id = id.to_string();
        }
        let funcion = pieza.get("function");
        if let Some(nombre) = funcion.and_then(|f| f.get("name")).and_then(Value::as_str) {
            llamada.nombre.push_str(nombre);
        }
        if let Some(pedazo) = funcion
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
        {
            llamada.argumentos.push_str(pedazo);
        }
    }

    /// La respuesta entera, con la forma de `/v1/chat/completions` sin streaming. Un flujo que
    /// termina sin decir por qué terminó es una respuesta cortada por el camino, no una respuesta.
    pub fn respuesta(self) -> Resultado<Value> {
        if self.forma == Forma::Entera {
            return serde_json::from_str(&self.entera)
                .map_err(|e| Error::MotorSinRespuesta(super::mensajes::respuesta_ilegible(&e)));
        }
        let Some(fin) = self.fin else {
            return Err(Error::MotorSinRespuesta(
                super::mensajes::flujo_sin_terminar(),
            ));
        };
        let mut mensaje = Map::new();
        mensaje.insert("role".into(), Value::from("assistant"));
        mensaje.insert("content".into(), Value::from(self.contenido));
        if !self.llamadas.is_empty() {
            let llamadas: Vec<Value> = self
                .llamadas
                .into_iter()
                .map(|l| {
                    serde_json::json!({
                        "id": l.id,
                        "type": "function",
                        "function": { "name": l.nombre, "arguments": l.argumentos },
                    })
                })
                .collect();
            mensaje.insert("tool_calls".into(), Value::from(llamadas));
        }
        let mut respuesta = Map::new();
        respuesta.insert(
            "choices".into(),
            serde_json::json!([{ "finish_reason": fin, "message": mensaje }]),
        );
        if let Some(uso) = self.uso {
            respuesta.insert("usage".into(), uso);
        }
        if let Some(tiempos) = self.tiempos {
            respuesta.insert("timings".into(), tiempos);
        }
        Ok(Value::Object(respuesta))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::consumo::interpretar_consumo;
    use crate::motor::llama::interpretar_respuesta;
    use crate::motor::Respuesta;

    fn reconstruir(lineas: &[&str]) -> Resultado<Value> {
        let mut r = Reconstruccion::nueva(Forma::Flujo);
        for linea in lineas {
            match r.anadir_linea(linea) {
                Paso::Sigue => {}
                Paso::Terminada => break,
                Paso::Fallida(motivo) => return Err(Error::MotorSinRespuesta(motivo)),
            }
        }
        r.respuesta()
    }

    #[test]
    fn la_forma_sale_del_tipo_de_contenido() {
        assert_eq!(
            Forma::segun_el_tipo(Some("text/event-stream; charset=utf-8")),
            Forma::Flujo
        );
        assert_eq!(
            Forma::segun_el_tipo(Some("application/json")),
            Forma::Entera
        );
        assert_eq!(Forma::segun_el_tipo(None), Forma::Entera);
    }

    #[test]
    fn un_texto_por_trozos_da_la_misma_respuesta_que_sin_streaming() {
        let flujo = reconstruir(&[
            r#"data: {"choices":[{"index":0,"finish_reason":null,"delta":{"role":"assistant","content":null}}]}"#,
            "",
            r#"data: {"choices":[{"index":0,"finish_reason":null,"delta":{"content":"ho"}}]}"#,
            "",
            ": latido",
            r#"data: {"choices":[{"index":0,"finish_reason":null,"delta":{"content":"la"}}]}"#,
            r#"data: {"choices":[{"index":0,"finish_reason":"stop","delta":{}}],"timings":{"prompt_n":3,"prompt_ms":1.5,"predicted_n":2,"predicted_ms":4.0,"cache_n":1}}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":1}}}"#,
            "data: [DONE]",
        ])
        .unwrap();
        let entera = serde_json::json!({
            "choices": [{ "finish_reason": "stop", "message": { "content": "hola" } }],
            "usage": { "prompt_tokens": 4, "completion_tokens": 2,
                       "prompt_tokens_details": { "cached_tokens": 1 } },
            "timings": { "prompt_n": 3, "prompt_ms": 1.5, "predicted_n": 2,
                         "predicted_ms": 4.0, "cache_n": 1 },
        });

        let (Respuesta::Texto(a), Respuesta::Texto(b)) = (
            interpretar_respuesta(&flujo).unwrap(),
            interpretar_respuesta(&entera).unwrap(),
        ) else {
            panic!("se esperaban dos textos: {flujo}");
        };
        assert_eq!(a, b);
        assert_eq!(interpretar_consumo(&flujo), interpretar_consumo(&entera));
    }

    #[test]
    fn una_llamada_por_pedazos_da_la_misma_herramienta_que_sin_streaming() {
        let flujo = reconstruir(&[
            r#"data: {"choices":[{"finish_reason":null,"delta":{"role":"assistant","content":null}}]}"#,
            r#"data: {"choices":[{"finish_reason":null,"delta":{"tool_calls":[{"index":0,"id":"ll0000001","type":"function","function":{"name":"leer_fichero"}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":null,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"ruta\":"}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":null,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"src/a.rs\"}"}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
            "data: [DONE]",
        ])
        .unwrap();
        let entera = serde_json::json!({
            "choices": [{ "finish_reason": "tool_calls", "message": { "content": null,
                "tool_calls": [{ "id": "ll0000001", "type": "function", "function": {
                    "name": "leer_fichero", "arguments": "{\"ruta\":\"src/a.rs\"}" } }] } }],
        });

        let (Respuesta::Herramienta(a), Respuesta::Herramienta(b)) = (
            interpretar_respuesta(&flujo).unwrap(),
            interpretar_respuesta(&entera).unwrap(),
        ) else {
            panic!("se esperaban dos herramientas: {flujo}");
        };
        assert_eq!((a.nombre, a.argumentos), (b.nombre, b.argumentos));
    }

    #[test]
    fn una_respuesta_cortada_por_el_limite_sigue_siendo_cortada() {
        let flujo = reconstruir(&[
            r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"pens"}}]}"#,
            r#"data: {"choices":[{"finish_reason":"length","delta":{}}]}"#,
            "data: [DONE]",
        ])
        .unwrap();
        assert!(
            matches!(interpretar_respuesta(&flujo).unwrap(), Respuesta::Cortada(t) if t == "pens")
        );
    }

    #[test]
    fn un_error_a_mitad_del_flujo_se_explica_como_un_rechazo() {
        let fallo = reconstruir(&[
            r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"a"}}]}"#,
            r#"data: {"error":{"code":400,"message":"the request exceeds the available context size","type":"invalid_request_error"}}"#,
        ])
        .unwrap_err();
        let Error::MotorSinRespuesta(motivo) = fallo else {
            panic!("se esperaba MotorSinRespuesta");
        };
        assert!(motivo.contains("VENTANA DE CONTEXTO"), "{motivo}");
    }

    #[test]
    fn un_flujo_que_se_acaba_sin_terminar_es_un_error() {
        let fallo =
            reconstruir(&[r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"a"}}]}"#])
                .unwrap_err();
        assert!(matches!(fallo, Error::MotorSinRespuesta(_)));
    }

    #[test]
    fn un_trozo_ilegible_es_un_error_y_no_un_panico() {
        assert!(reconstruir(&["data: {no es json"]).is_err());
    }

    #[test]
    fn una_respuesta_sin_streaming_se_junta_entera() {
        let mut r = Reconstruccion::nueva(Forma::Entera);
        assert_eq!(r.anadir_linea("{\"choices\":[{\"message\":\n"), Paso::Sigue);
        assert_eq!(r.anadir_linea("{\"content\":\"hola\"}}]}"), Paso::Sigue);
        let json = r.respuesta().unwrap();
        assert!(
            matches!(interpretar_respuesta(&json).unwrap(), Respuesta::Texto(t) if t == "hola")
        );
    }
}
