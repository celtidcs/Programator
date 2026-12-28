//! Cliente contra la API compatible-OpenAI de `llama-server`.
//!
//! Sin runtime asíncrono a propósito: el arnés espera al modelo de todas formas, y `ureq` bloqueante
//! deja un ejecutable mucho más pequeño y una pila de llamadas que se lee de un vistazo.
//!
//! Desde la 1.3.0 la respuesta se pide en streaming y la lee un hilo aparte (`motor::escucha`), para
//! poder cortarla a mitad si cancelan el encargo. Cortar es cerrar la conexión, y `llama-server`
//! b13368, como la b10993 y la b12977, cancela entonces la generación:
//! `server_response_reader::next` (`server-queue.cpp:567`) mira cada `HTTP_POLLING_SECONDS` (1 s,
//! `server-context.cpp:48`) si se cerró la conexión, y al destruirse el lector manda
//! `SERVER_TASK_TYPE_CANCEL` para la tarea
//! (`server-queue.cpp:628`, https://github.com/ggml-org/llama.cpp/tree/b13368/tools/server). La
//! conexión se cierra con
//! `Agent::shutdown` de `ureq` 3, que corta tanto una petición que espera las cabeceras como un
//! cuerpo de respuesta que se está leyendo
//! (https://docs.rs/ureq/3.5.2/ureq/struct.Agent.html#method.shutdown).

use std::time::Duration;

use super::continuidad::{Cache, Continuidad, Inicio};
use super::declaracion::{Declaracion, Parametro};
use super::escucha::{self, Corte, Plazos};
use super::flujo::{Forma, Reconstruccion};
use super::{Mensaje, Motor, Papel, Respuesta, SolicitudHerramienta, Vigilancia};
use crate::error::{Error, Resultado};
use crate::registro_tecnico::eventos::TipoDeRechazo;

/// Tiempo máximo por defecto esperando los primeros bytes de la respuesta. Sin streaming, `llama-server` no
/// manda ni un byte hasta terminar de generar, así que este plazo es en la práctica el de la
/// generación entera: ha de ser holgado para no cortar respuestas legítimas. Lo único que
/// importa de verdad es que sea finito, para que el arnés nunca se quede colgado esperando al
/// modelo si el servidor acepta la conexión y luego no contesta.
///
/// Se deriva de `config::tiempo_lectura_motor_segundos_por_defecto()`.
const TIEMPO_LECTURA_POR_DEFECTO: Duration =
    Duration::from_secs(crate::config::tiempo_lectura_motor_segundos_por_defecto());

/// Tiempo máximo por defecto para escribir la petición en el socket. Mandar el cuerpo JSON es casi
/// instantáneo; un plazo corto basta para detectar una conexión que no admite escritura, sin
/// alargar la espera ante un fallo real de conexión.
///
/// Se deriva de `config::tiempo_escritura_motor_segundos_por_defecto()`.
const TIEMPO_ESCRITURA_POR_DEFECTO: Duration =
    Duration::from_secs(crate::config::tiempo_escritura_motor_segundos_por_defecto());

/// Tiempo máximo por defecto de una respuesta entera. Se deriva de
/// `config::tiempo_total_respuesta_segundos_por_defecto()`.
const TIEMPO_TOTAL_POR_DEFECTO: Duration =
    Duration::from_secs(crate::config::tiempo_total_respuesta_segundos_por_defecto());

/// Los plazos de la conversación con el motor.
#[derive(Debug, Clone, Copy)]
struct Tiempos {
    lectura: Duration,
    escritura: Duration,
    total: Duration,
}

pub struct MotorLlama {
    url_base: String,
    modelo: String,
    herramientas: Vec<Declaracion>,
    muestreo: crate::config::Muestreo,
    tiempos: Tiempos,
    agente: ureq::Agent,
    ultimo_consumo: Option<super::Consumo>,
    /// El rechazo HTTP de la última petición, para el registro técnico (`Motor::ultimo_rechazo`).
    ultimo_rechazo: Option<super::Rechazo>,
    continuidad: Continuidad,
    clave: Option<super::clave::ClaveDelMotor>,
}

impl MotorLlama {
    pub fn nuevo(url_base: &str, modelo: &str) -> Self {
        Self::con_tiempos(
            url_base,
            modelo,
            Tiempos {
                lectura: TIEMPO_LECTURA_POR_DEFECTO,
                escritura: TIEMPO_ESCRITURA_POR_DEFECTO,
                total: TIEMPO_TOTAL_POR_DEFECTO,
            },
        )
    }

    /// Fija los plazos máximos de lectura y escritura HTTP con el motor. Permite adaptar la espera
    /// a máquinas más lentas o modelos grandes desde la configuración de `[motor]`.
    pub fn con_tiempos_espera(
        mut self,
        tiempo_lectura: Duration,
        tiempo_escritura: Duration,
    ) -> Self {
        self.tiempos.lectura = tiempo_lectura;
        self.tiempos.escritura = tiempo_escritura;
        self.agente = agente_con_tiempos(tiempo_lectura, tiempo_escritura);
        self
    }

    /// Fija cuánto puede durar una respuesta entera (`[motor] tiempo_total_respuesta_segundos`).
    pub fn con_tiempo_total(mut self, total: Duration) -> Self {
        self.tiempos.total = total;
        self
    }

    /// Declara el repertorio que el modelo puede solicitar, ya compuesto por quien lo conoce.
    pub fn con_herramientas(mut self, declaraciones: Vec<Declaracion>) -> Self {
        self.herramientas = declaraciones;
        self
    }

    /// Fija los parámetros de muestreo que se mandan en cada petición. `config.toml` es la única
    /// fuente de verdad para ellos: sin esta llamada, se usan los valores por defecto de
    /// `Muestreo`.
    pub fn con_muestreo(mut self, muestreo: crate::config::Muestreo) -> Self {
        self.muestreo = muestreo;
        self
    }

    /// `[motor] empezar_en_frio`: si cada conversación nueva se calcula sin la caché de prefijos
    /// del servidor (`motor::continuidad`).
    pub fn con_inicio(mut self, inicio: Inicio) -> Self {
        self.continuidad = Continuidad::nueva(inicio);
        self
    }

    /// La clave que exige el motor (`motor::clave`). Sin ella, las peticiones van sin cabecera,
    /// que es lo que espera un `llama-server` arrancado sin clave.
    pub fn con_clave(mut self, clave: Option<super::clave::ClaveDelMotor>) -> Self {
        self.clave = clave;
        self
    }

    fn con_tiempos(url_base: &str, modelo: &str, tiempos: Tiempos) -> Self {
        Self {
            url_base: url_base.trim_end_matches('/').to_string(),
            modelo: modelo.to_string(),
            herramientas: Vec::new(),
            muestreo: crate::config::Muestreo::default(),
            tiempos,
            agente: agente_con_tiempos(tiempos.lectura, tiempos.escritura),
            ultimo_consumo: None,
            ultimo_rechazo: None,
            continuidad: Continuidad::nueva(Inicio::segun(
                crate::config::empezar_en_frio_por_defecto(),
            )),
            clave: None,
        }
    }

    /// Constructor mínimo para pruebas: permite fijar un tiempo de lectura corto para comprobar
    /// que un servidor que no responde produce un error y no un cuelgue, sin esperar los 600 s
    /// reales. No es parte de la interfaz pública: ese tiempo no se hace configurable aquí, sino
    /// en `config.rs`, que es de otra tarea.
    #[cfg(test)]
    fn con_tiempo_lectura(url_base: &str, modelo: &str, tiempo_lectura: Duration) -> Self {
        Self::nuevo(url_base, modelo)
            .con_tiempos_espera(tiempo_lectura, TIEMPO_ESCRITURA_POR_DEFECTO)
    }

    /// Hace una petición en otro hilo y espera lo que dé, vigilando ya desde aquí: un motor colgado,
    /// o que sigue con otra tarea, puede no contestar en mucho tiempo. `hablar` manda el cuerpo y
    /// lee lo que haga falta antes de volver.
    fn pedir_vigilando<T: Send + 'static>(
        &mut self,
        ruta: &str,
        cuerpo: serde_json::Value,
        vigilancia: &Vigilancia,
        hablar: fn(PeticionConCuerpo, &serde_json::Value) -> Result<T, String>,
    ) -> Resultado<T> {
        let mut peticion = self.agente.post(&format!("{}{ruta}", self.url_base));
        if let Some(clave) = &self.clave {
            peticion = peticion.header(super::proceso::CABECERA_DE_LA_CLAVE, &clave.cabecera());
        }
        let llegada = escucha::en_otro_hilo(move || hablar(peticion, &cuerpo));
        match escucha::esperar(&llegada, vigilancia) {
            Ok(contestacion) => contestacion.map_err(Error::MotorSinRespuesta),
            Err(corte) => Err(self.cortar(corte)),
        }
    }

    /// Una petición JSON corta al servidor, con la clave si la hay, que devuelve el cuerpo JSON
    /// de la respuesta. Un código de error es un fallo con el motivo del rechazo, y queda como
    /// último rechazo.
    fn pedir_json(
        &mut self,
        ruta: &str,
        cuerpo: serde_json::Value,
        vigilancia: &Vigilancia,
    ) -> Resultado<serde_json::Value> {
        let (estado, texto) = self.pedir_vigilando(ruta, cuerpo, vigilancia, mandar_y_leer)?;
        if estado.is_client_error() || estado.is_server_error() {
            self.ultimo_rechazo = Some(rechazo_de(estado.as_u16(), &texto));
            return Err(Error::MotorSinRespuesta(motivo_del_rechazo(
                estado.as_u16(),
                &texto,
            )));
        }
        serde_json::from_str(&texto)
            .map_err(|causa| Error::MotorSinRespuesta(super::mensajes::respuesta_ilegible(&causa)))
    }

    /// Cierra la conexión en curso y deja un agente nuevo para la petición siguiente: el viejo,
    /// tras `shutdown`, ya no sirve.
    fn cortar_la_conexion(&mut self) {
        let nuevo = agente_con_tiempos(self.tiempos.lectura, self.tiempos.escritura);
        std::mem::replace(&mut self.agente, nuevo).shutdown();
    }
}

/// El agente HTTP del motor. Los dos plazos valen para cada lectura y cada escritura del socket,
/// como `timeout_read` y `timeout_write` de `ureq` 2. Los códigos de error no se convierten en
/// `Err`: el cuerpo de un 400 dice por qué rechazó el motor la petición, y hay que leerlo.
fn agente_con_tiempos(tiempo_lectura: Duration, tiempo_escritura: Duration) -> ureq::Agent {
    crate::red::configuracion()
        .timeout_per_read(Some(tiempo_lectura))
        .timeout_per_write(Some(tiempo_escritura))
        .http_status_as_error(false)
        .build()
        .into()
}

/// Una herramienta en el formato `tools` de la API: propiedades con tipo y explicación, y la lista
/// de las obligatorias.
pub(super) fn herramienta_de_la_api(declaracion: &Declaracion) -> serde_json::Value {
    let propiedad =
        |p: &Parametro| serde_json::json!({ "type": p.tipo, "description": p.para_que });
    let mut propiedades = serde_json::Map::new();
    for parametro in declaracion
        .obligatorios
        .iter()
        .chain(&declaracion.opcionales)
    {
        propiedades.insert(parametro.nombre.to_string(), propiedad(parametro));
    }
    let obligatorios: Vec<&str> = declaracion.obligatorios.iter().map(|p| p.nombre).collect();

    serde_json::json!({
        "type": "function",
        "function": {
            "name": declaracion.nombre,
            "description": declaracion.para_que,
            "parameters": {
                "type": "object",
                "properties": propiedades,
                "required": obligatorios,
            }
        }
    })
}

/// Construye el cuerpo JSON de la petición. Función pura: se prueba sin red.
///
/// Todos los parámetros de muestreo se mandan siempre y explícitos, aunque coincidan con su
/// valor por defecto: `config.toml` es la única fuente de verdad, y así no queda ninguno a
/// merced de lo que decida el servidor. Tampoco la semilla: omitirla sería dejar que el servidor
/// eligiera una al azar, que es justo lo que hace que la misma petición dé dos respuestas.
pub fn cuerpo_peticion(
    conversacion: &[Mensaje],
    modelo: &str,
    herramientas: &[Declaracion],
    muestreo: &crate::config::Muestreo,
    cache: Cache,
) -> serde_json::Value {
    let mensajes: Vec<serde_json::Value> = conversacion.iter().map(mensaje_de_la_api).collect();

    // **El modelo tiene que recibir los nombres de sus argumentos.** Hasta la 0.10.0 esto mandaba
    // `{"type": "object"}` pelado: los verbos iban con nombre y sin forma, así que el modelo solo
    // podía adivinar cómo se llamaba cada argumento. El 23/09/2026 adivinó cinco veces seguidas y
    // costó un encargo entero. La forma la compone el arnés desde `arnes::ficha`, que es la única
    // declaración, y llega hecha.
    let declaradas: Vec<serde_json::Value> =
        herramientas.iter().map(herramienta_de_la_api).collect();

    serde_json::json!({
        "model": modelo,
        "messages": mensajes,
        "tools": declaradas,
        "temperature": muestreo.temperatura,
        "top_k": muestreo.top_k,
        "top_p": muestreo.top_p,
        "min_p": muestreo.min_p,
        "repeat_penalty": muestreo.penalizacion_repeticion,
        "seed": muestreo.semilla,
        // Explícita, como el muestreo: el valor por defecto del servidor reutiliza siempre.
        "cache_prompt": cache.reutiliza(),
        // En streaming, para poder cortar la respuesta a mitad (`motor::flujo`). Sin
        // `include_usage`, llama-server b13368 no manda `usage` en el flujo
        // (`to_json_oaicompat_chat_stream`, `server-task.cpp:503`; la clave la lee
        // `make_llama_cmpl_schema`, `server-schema.cpp:29`).
        "stream": true,
        "stream_options": { "include_usage": true },
    })
}

/// Un mensaje de la conversación en el formato de la API de chat.
///
/// Las llamadas a herramienta van **como llamadas**, no como texto: el turno del modelo lleva
/// `tool_calls` con sus argumentos y el resultado va en un mensaje `tool` enlazado por
/// `tool_call_id`. La plantilla de chat del modelo es la que sabe representarlas; un texto
/// inventado por el arnés el modelo acaba imitándolo y, sin los argumentos, no sabe lo que acaba
/// de hacer y lo repite.
pub(super) fn mensaje_de_la_api(m: &Mensaje) -> serde_json::Value {
    match (m.papel, &m.llamada) {
        (Papel::Modelo, Some(llamada)) => serde_json::json!({
            "role": "assistant",
            "content": m.contenido,
            "tool_calls": [{
                "id": llamada.id,
                "type": "function",
                "function": {
                    "name": llamada.nombre,
                    // La API los espera como texto con JSON dentro, no como objeto.
                    "arguments": llamada.argumentos.to_string(),
                }
            }],
        }),
        (Papel::Herramienta, llamada) => serde_json::json!({
            "role": "tool",
            "tool_call_id": llamada.as_ref().map(|l| l.id.as_str()).unwrap_or_default(),
            "content": m.contenido,
        }),
        (papel, _) => serde_json::json!({
            "role": match papel {
                Papel::Sistema => "system",
                Papel::Usuario => "user",
                Papel::Modelo | Papel::Herramienta => "assistant",
            },
            "content": m.contenido,
        }),
    }
}

/// Interpreta la respuesta de la API. Función pura: se prueba sin red.
pub fn interpretar_respuesta(json: &serde_json::Value) -> Resultado<Respuesta> {
    let eleccion = json.get("choices").and_then(|c| c.get(0));
    let cortada = eleccion
        .and_then(|c| c.get("finish_reason"))
        .and_then(|f| f.as_str())
        == Some(FIN_POR_LIMITE);
    let mensaje = eleccion
        .and_then(|c| c.get("message"))
        .ok_or_else(|| Error::MotorSinRespuesta(super::mensajes::respuesta_sin_choices(json)))?;

    if let Some(llamada) = mensaje
        .get("tool_calls")
        .and_then(|t| t.get(0))
        .and_then(|t| t.get("function"))
    {
        let nombre = llamada
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or_else(|| Error::MotorSinRespuesta(super::mensajes::llamada_sin_nombre()))?;

        // Distingue los tres casos que puede mandar el servidor en vez de colapsarlos todos en
        // «argumentos vacíos»: un objeto JSON ya listo, una cadena que hay que interpretar (y que
        // puede venir rota), o la ausencia total de argumentos, que sí es legítima.
        let argumentos = match llamada.get("arguments") {
            Some(valor @ serde_json::Value::Object(_)) => valor.clone(),
            Some(serde_json::Value::String(crudos)) => {
                serde_json::from_str(crudos).map_err(|_| {
                    let truncado: String =
                        crudos.chars().take(TOPE_ARGUMENTOS_EN_EL_ERROR).collect();
                    Error::MotorSinRespuesta(super::mensajes::argumentos_ininterpretables(
                        nombre, &truncado,
                    ))
                })?
            }
            _ => serde_json::json!({}),
        };

        return Ok(Respuesta::Herramienta(SolicitudHerramienta {
            nombre: nombre.to_string(),
            argumentos,
        }));
    }

    let texto = mensaje.get("content").and_then(|c| c.as_str());

    // Una respuesta cortada puede no traer contenido: el modelo gastó el contexto razonando.
    if cortada {
        return Ok(Respuesta::Cortada(texto.unwrap_or_default().to_string()));
    }
    let texto = texto
        .ok_or_else(|| Error::MotorSinRespuesta(super::mensajes::respuesta_sin_contenido()))?;
    Ok(Respuesta::Texto(texto.to_string()))
}

/// El `finish_reason` con que la API compatible con OpenAI de llama-server dice que cortó la
/// respuesta por el contexto o por el tope de tokens, no porque el modelo terminara («stop»).
const FIN_POR_LIMITE: &str = "length";

/// Lo que el motor devuelve cuando la conversación no le cabe. No hay código propio para esto: es
/// un 400 como cualquier otro, y el cuerpo es lo único que lo distingue.
const SENALES_DE_CONTEXTO: &[&str] = &["context", "n_ctx", "exceed", "too long"];

/// El código HTTP con que `llama-server` rechaza una petición, entre otras la que no cabe.
const HTTP_PETICION_INCORRECTA: u16 = 400;

/// Cuántos caracteres de unos argumentos rotos se citan en el error: bastan para reconocerlos
/// sin llenar la terminal con una llamada entera.
const TOPE_ARGUMENTOS_EN_EL_ERROR: usize = 200;

/// Traduce el rechazo del motor a algo que se pueda leer sin abrir el registro.
///
/// Un desbordamiento de ventana llega como un `400` más: el código de estado no distingue un
/// rechazo por contexto de cualquier otra petición mal formada, y lo que lo distingue va en el
/// cuerpo. Por eso se lee el cuerpo y no solo el código.
fn motivo_del_rechazo(estado: u16, cuerpo: &str) -> String {
    if es_rechazo_por_contexto(estado, cuerpo) {
        return super::mensajes::rechazo_por_contexto(estado, cuerpo);
    }
    super::mensajes::rechazo_del_motor(estado, cuerpo)
}

/// Si un rechazo del motor es por la ventana, reconocido por sus palabras: el respaldo para un
/// cuerpo que no trae el `type` de [`TIPO_DEL_DESBORDAMIENTO`].
fn es_rechazo_por_contexto(estado: u16, cuerpo: &str) -> bool {
    let minusculas = cuerpo.to_lowercase();
    estado == HTTP_PETICION_INCORRECTA && SENALES_DE_CONTEXTO.iter().any(|s| minusculas.contains(s))
}

/// El `type` con que `llama-server` b13368 marca el rechazo por ventana, junto con
/// `n_prompt_tokens` y `n_ctx` (`format_error_response` en `tools/server/server-common.cpp:132`,
/// `server_task_result_error::to_json` en `tools/server/server-task.cpp:1643-1644` y `send_error`
/// en `tools/server/server-context.cpp`, etiqueta `b13368` de ggml-org/llama.cpp; igual en
/// b10993 y b12977).
const TIPO_DEL_DESBORDAMIENTO: &str = "exceed_context_size_error";

/// Los tokens pedidos y la ventana de un rechazo por ventana, si el motor los dio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CifrasDelDesbordamiento {
    pedidos: Option<u32>,
    ventana: Option<u32>,
}

/// Lo que se lee del objeto `error` del JSON de un rechazo: su `type` y, si trae, las cifras de
/// un desbordamiento. Un cuerpo que no es JSON lo deja todo en `None`. Es la única lectura del
/// cuerpo: la usan el error que se devuelve y lo que se anota en el registro técnico.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct CuerpoDelRechazo {
    tipo: Option<String>,
    n_prompt_tokens: Option<u32>,
    n_ctx: Option<u32>,
}

impl CuerpoDelRechazo {
    fn leer(cuerpo: &str) -> Self {
        let json: Option<serde_json::Value> = serde_json::from_str(cuerpo).ok();
        let error = json.as_ref().and_then(|j| j.get("error"));
        let cifra = |campo: &str| {
            error
                .and_then(|e| e.get(campo))
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        Self {
            tipo: error
                .and_then(|e| e.get("type"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            n_prompt_tokens: cifra("n_prompt_tokens"),
            n_ctx: cifra("n_ctx"),
        }
    }
}

/// Las cifras de un rechazo por ventana; `None` si el rechazo es por otra cosa. Mira primero el
/// `type` del JSON ya leído y, si no lo hay, las palabras del cuerpo, que no traen cifras.
fn desbordamiento(
    estado: u16,
    cuerpo: &str,
    leido: &CuerpoDelRechazo,
) -> Option<CifrasDelDesbordamiento> {
    if leido.tipo.as_deref() == Some(TIPO_DEL_DESBORDAMIENTO) {
        return Some(CifrasDelDesbordamiento {
            pedidos: leido.n_prompt_tokens,
            ventana: leido.n_ctx,
        });
    }
    es_rechazo_por_contexto(estado, cuerpo).then_some(CifrasDelDesbordamiento {
        pedidos: None,
        ventana: None,
    })
}

/// El error de un rechazo del motor: [`Error::VentanaDesbordada`] si no cabía, con sus cifras, y
/// [`Error::MotorSinRespuesta`] si es otra cosa. El texto es el mismo en los dos casos.
fn error_del_rechazo(estado: u16, cuerpo: &str) -> Error {
    let motivo = motivo_del_rechazo(estado, cuerpo);
    match desbordamiento(estado, cuerpo, &CuerpoDelRechazo::leer(cuerpo)) {
        Some(cifras) => Error::VentanaDesbordada {
            pedidos: cifras.pedidos,
            ventana: cifras.ventana,
            motivo,
        },
        None => Error::MotorSinRespuesta(motivo),
    }
}

/// Lo técnico de un rechazo del motor: el código, el `type` del JSON contrastado con la lista fija
/// y, si no cabía, sus cifras. Un cuerpo que no es JSON o no trae `type` da el tipo «otro», salvo
/// que sus palabras digan que no cabía.
fn rechazo_de(estado: u16, cuerpo: &str) -> super::Rechazo {
    let leido = CuerpoDelRechazo::leer(cuerpo);
    let cifras = desbordamiento(estado, cuerpo, &leido);
    let tipo = match (TipoDeRechazo::del_tipo(leido.tipo.as_deref()), cifras) {
        (TipoDeRechazo::Otro, Some(_)) => TipoDeRechazo::VentanaDesbordada,
        (tipo, _) => tipo,
    };
    super::Rechazo {
        estado_http: estado,
        tipo,
        pedidos: cifras.and_then(|c| c.pedidos),
        ventana: cifras.and_then(|c| c.ventana),
    }
}

/// El código con que se explica un error del flujo que no trae el suyo.
const HTTP_ERROR_DEL_SERVIDOR: u16 = 500;

/// Traduce el error que el motor manda a mitad de un flujo (`{"code", "message", "type"}`), igual
/// que un rechazo antes de empezar.
pub(crate) fn motivo_del_error_en_el_flujo(error: &serde_json::Value) -> String {
    let estado = error
        .get("code")
        .and_then(serde_json::Value::as_u64)
        .and_then(|c| u16::try_from(c).ok())
        .unwrap_or(HTTP_ERROR_DEL_SERVIDOR);
    let mensaje = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .map_or_else(|| error.to_string(), str::to_string);
    motivo_del_rechazo(estado, &mensaje)
}

/// El error con que termina una respuesta que se dejó de esperar.
fn error_del_corte(corte: Corte, tiempos: &Tiempos) -> Error {
    match corte {
        Corte::Pedido(motivo) => motivo.into(),
        Corte::Silencio => Error::MotorSinRespuesta(super::mensajes::silencio_del_motor(
            tiempos.lectura.as_secs(),
        )),
        Corte::Total => Error::MotorSinRespuesta(super::mensajes::respuesta_sin_terminar_a_tiempo(
            tiempos.total.as_secs(),
        )),
        Corte::Fallo(motivo) => Error::MotorSinRespuesta(motivo),
    }
}

/// Lo que contesta el motor a una petición, antes de leer la respuesta.
enum Contestacion {
    /// Un código de error, con el cuerpo que dice por qué.
    Rechazada { estado: u16, cuerpo: String },
    /// La respuesta empieza: qué forma tiene y de dónde se lee.
    Empieza {
        forma: Forma,
        lector: ureq::BodyReader<'static>,
    },
}

/// Una petición lista para mandarle el cuerpo.
type PeticionConCuerpo = ureq::RequestBuilder<ureq::typestate::WithBody>;

/// Manda la petición y lee la respuesta entera: el código y el cuerpo.
fn mandar_y_leer(
    peticion: PeticionConCuerpo,
    cuerpo: &serde_json::Value,
) -> Result<(ureq::http::StatusCode, String), String> {
    let mut respuesta = peticion
        .send_json(cuerpo)
        .map_err(|fallo| fallo.to_string())?;
    let texto = respuesta
        .body_mut()
        .read_to_string()
        .map_err(|fallo| fallo.to_string())?;
    Ok((respuesta.status(), texto))
}

/// Manda la petición y espera las cabeceras; de un rechazo, también el cuerpo. No vuelve hasta que
/// el motor contesta o se corta la conexión, así que va en su propio hilo.
fn mandar(peticion: PeticionConCuerpo, cuerpo: &serde_json::Value) -> Result<Contestacion, String> {
    let mut respuesta = peticion
        .send_json(cuerpo)
        .map_err(|fallo| fallo.to_string())?;
    let estado = respuesta.status();
    if estado.is_client_error() || estado.is_server_error() {
        return Ok(Contestacion::Rechazada {
            estado: estado.as_u16(),
            cuerpo: respuesta.body_mut().read_to_string().unwrap_or_default(),
        });
    }
    let forma = Forma::segun_el_tipo(
        respuesta
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
    );
    Ok(Contestacion::Empieza {
        forma,
        lector: respuesta.into_body().into_reader(),
    })
}

impl MotorLlama {
    /// Una petición al servidor, sin decidir nada sobre la caché: eso lo hace `responder`.
    fn pedir(
        &mut self,
        conversacion: &[Mensaje],
        cache: Cache,
        vigilancia: &Vigilancia,
    ) -> Resultado<Respuesta> {
        let cuerpo = cuerpo_peticion(
            conversacion,
            &self.modelo,
            &self.herramientas,
            &self.muestreo,
            cache,
        );

        // Las cabeceras pueden tardar tanto como la respuesta: un motor que sigue con otra tarea
        // no las manda hasta soltarla.
        let contestacion =
            self.pedir_vigilando(super::RUTA_CONVERSACION, cuerpo, vigilancia, mandar)?;

        // El rechazo por ventana llega como un 400 más, y su código no dice nada: lo que lo
        // distingue está en el cuerpo. Traducirlo aquí es lo que evita que un desbordamiento se
        // vea desde fuera como «el arnés ha dejado de atender»: sin el cuerpo, solo quedaría un
        // código que se repite en cada reintento sin decir por qué.
        let (forma, lector) = match contestacion {
            Contestacion::Empieza { forma, lector } => (forma, lector),
            Contestacion::Rechazada { estado, cuerpo } => {
                self.ultimo_rechazo = Some(rechazo_de(estado, &cuerpo));
                return Err(error_del_rechazo(estado, &cuerpo));
            }
        };
        let lineas = escucha::leer_en_otro_hilo(lector);
        let plazos = Plazos {
            silencio: self.tiempos.lectura,
            total: self.tiempos.total,
            mirar_cada: vigilancia.mirar_cada,
        };
        let escuchada = escucha::escuchar(
            &lineas,
            Reconstruccion::nueva(forma),
            &plazos,
            vigilancia.cortar,
        );
        let json = match escuchada {
            Ok(reconstruccion) => reconstruccion.respuesta()?,
            Err(corte) => return Err(self.cortar(corte)),
        };

        self.ultimo_consumo = super::consumo::interpretar_consumo(&json);
        interpretar_respuesta(&json)
    }

    /// Deja de esperar la respuesta: cierra la conexión, con lo que acaba el hilo que la lee, y da
    /// el error que lo cuenta.
    fn cortar(&mut self, corte: Corte) -> Error {
        self.cortar_la_conexion();
        error_del_corte(corte, &self.tiempos)
    }
}

impl Motor for MotorLlama {
    fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
        self.responder_vigilando(conversacion, &Vigilancia::ninguna())
    }

    fn responder_vigilando(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Respuesta> {
        // Si esta petición falla, no debe quedar el consumo de la anterior como si fuera suyo; ni
        // el rechazo de la anterior si esta no se rechaza.
        self.ultimo_consumo = None;
        self.ultimo_rechazo = None;
        let cache = self.continuidad.cache_para(conversacion);
        let resultado = self.pedir(conversacion, cache, vigilancia);
        match &resultado {
            Ok(_) => self.continuidad.recordar(conversacion),
            Err(_) => self.continuidad.olvidar(),
        }
        resultado
    }

    fn ultimo_consumo(&self) -> Option<super::Consumo> {
        self.ultimo_consumo
    }

    fn ultimo_rechazo(&self) -> Option<super::Rechazo> {
        self.ultimo_rechazo
    }

    fn comprobar_salud(&mut self) -> super::proceso::EstadoServidor {
        super::proceso::hay_servidor_url(&self.url_base, self.clave.as_ref())
    }

    fn sigue_escuchando(&mut self) -> bool {
        super::proceso::alguien_escucha(&self.url_base)
    }

    fn ocupado(&mut self) -> bool {
        super::proceso::sin_sitio_libre(&self.url_base, self.clave.as_ref())
    }

    /// La cuenta exacta, en dos peticiones: la plantilla del modelo aplicada a la conversación y
    /// sus herramientas, y los tokens de ese texto (`motor::cuenta`).
    fn contar_tokens(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Option<u32>> {
        self.ultimo_rechazo = None;
        let plantilla = self.pedir_json(
            super::cuenta::RUTA_DE_LA_PLANTILLA,
            super::cuenta::cuerpo_de_la_plantilla(conversacion, &self.herramientas),
            vigilancia,
        )?;
        let prompt = super::cuenta::prompt_de(&plantilla).ok_or_else(|| {
            Error::MotorSinRespuesta(super::mensajes::respuesta_sin_campo(
                super::cuenta::RUTA_DE_LA_PLANTILLA,
                "prompt",
            ))
        })?;
        let tokens = self.pedir_json(
            super::cuenta::RUTA_DE_LA_TOKENIZACION,
            super::cuenta::cuerpo_de_la_tokenizacion(prompt),
            vigilancia,
        )?;
        super::cuenta::cuenta_de(&tokens).map(Some).ok_or_else(|| {
            Error::MotorSinRespuesta(super::mensajes::respuesta_sin_campo(
                super::cuenta::RUTA_DE_LA_TOKENIZACION,
                "tokens",
            ))
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::{Mensaje, MotivoParaCortar, Papel};

    /// Las declaraciones tal y como las compone el arnés, para probar el formato con las de verdad.
    fn declaradas(nombres: &[&str]) -> Vec<Declaracion> {
        nombres
            .iter()
            .map(|n| crate::arnes::ficha::buscar(n).unwrap().declaracion())
            .collect()
    }

    #[test]
    fn el_agente_del_motor_lleva_sus_plazos_por_lectura_y_deja_leer_los_errores() {
        let lectura = Duration::from_secs(41);
        let escritura = Duration::from_secs(7);
        let agente = agente_con_tiempos(lectura, escritura);
        let configuracion = agente.config();
        assert_eq!(configuracion.timeout_per_read(), Some(lectura));
        assert_eq!(configuracion.timeout_per_write(), Some(escritura));
        assert!(!configuracion.http_status_as_error());
        assert!(configuracion.proxy().is_none());
    }

    #[test]
    fn el_cuerpo_traduce_los_papeles_al_formato_de_la_api() {
        let conversacion = vec![
            Mensaje {
                papel: Papel::Sistema,
                contenido: "normas".into(),
                llamada: None,
            },
            Mensaje {
                papel: Papel::Usuario,
                contenido: "encargo".into(),
                llamada: None,
            },
            Mensaje {
                papel: Papel::Modelo,
                contenido: "respuesta".into(),
                llamada: None,
            },
        ];

        let cuerpo = cuerpo_peticion(
            &conversacion,
            "devstral",
            &declaradas(&["leer_fichero"]),
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        let mensajes = cuerpo["messages"].as_array().unwrap();
        assert_eq!(mensajes[0]["role"], "system");
        assert_eq!(mensajes[1]["role"], "user");
        assert_eq!(mensajes[2]["role"], "assistant");
        assert_eq!(cuerpo["model"], "devstral");
    }

    #[test]
    fn una_llamada_del_historial_va_como_tool_calls_y_su_resultado_como_tool() {
        let llamada = crate::motor::Llamada {
            id: "ll0000001".into(),
            nombre: "escribir_propuesta".into(),
            argumentos: serde_json::json!({"nombre": "cola.lua", "contenido": "return Cola\n"}),
        };
        let conversacion = [
            Mensaje::nuevo(Papel::Usuario, "encargo"),
            Mensaje::llamada_del_modelo(llamada.clone()),
            Mensaje::resultado_de(&llamada, "escrita la propuesta «cola.lua»"),
        ];
        let cuerpo = cuerpo_peticion(
            &conversacion,
            "devstral",
            &[],
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );
        let mensajes = cuerpo["messages"].as_array().unwrap();

        let turno = &mensajes[1];
        assert_eq!(turno["role"], "assistant");
        let hecha = &turno["tool_calls"][0];
        assert_eq!(hecha["id"], "ll0000001");
        assert_eq!(hecha["type"], "function");
        assert_eq!(hecha["function"]["name"], "escribir_propuesta");
        // Los argumentos viajan enteros, como texto con JSON dentro: el modelo ve lo que escribió.
        let argumentos: serde_json::Value =
            serde_json::from_str(hecha["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(argumentos["contenido"], "return Cola\n");

        let resultado = &mensajes[2];
        assert_eq!(resultado["role"], "tool");
        assert_eq!(resultado["tool_call_id"], "ll0000001");
        assert_eq!(resultado["content"], "escrita la propuesta «cola.lua»");
    }

    #[test]
    fn el_cuerpo_declara_el_repertorio_de_herramientas() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &declaradas(&["leer_fichero", "publicar"]),
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        let nombres: Vec<&str> = cuerpo["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(nombres, vec!["leer_fichero", "publicar"]);
    }

    #[test]
    fn el_cuerpo_declara_los_argumentos_de_cada_herramienta_y_cuales_son_obligatorios() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &declaradas(&["escribir_propuesta"]),
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        let funcion = &cuerpo["tools"][0]["function"];
        assert_eq!(funcion["name"], "escribir_propuesta");

        let propiedades = &funcion["parameters"]["properties"];
        assert!(
            propiedades["nombre"]["type"] == "string"
                && propiedades["contenido"]["type"] == "string",
            "el modelo no recibe los nombres de sus argumentos: {propiedades}"
        );
        assert!(
            !propiedades["contenido"]["description"]
                .as_str()
                .unwrap_or_default()
                .is_empty(),
            "cada argumento lleva su explicación"
        );

        let obligatorios = funcion["parameters"]["required"]
            .as_array()
            .expect("required es una lista");
        assert_eq!(obligatorios.len(), 2);
        assert!(obligatorios.contains(&serde_json::json!("nombre")));
        assert!(obligatorios.contains(&serde_json::json!("contenido")));
    }

    #[test]
    fn leer_fichero_declara_argumentos_obligatorios_y_opcionales_con_sus_tipos() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &declaradas(&["leer_fichero"]),
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        let funcion = &cuerpo["tools"][0]["function"];
        assert_eq!(funcion["name"], "leer_fichero");

        let propiedades = &funcion["parameters"]["properties"];
        assert_eq!(propiedades["ruta"]["type"], "string");
        assert_eq!(propiedades["desde_linea"]["type"], "integer");
        assert_eq!(propiedades["hasta_linea"]["type"], "integer");

        let obligatorios = funcion["parameters"]["required"]
            .as_array()
            .expect("required es una lista");
        assert_eq!(obligatorios, &vec![serde_json::json!("ruta")]);
    }

    #[test]
    fn una_herramienta_sin_argumentos_declara_properties_vacio_y_no_ausente() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &declaradas(&["proponer_poda"]),
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        let parametros = &cuerpo["tools"][0]["function"]["parameters"];
        assert!(
            parametros["properties"].is_object(),
            "properties tiene que estar, aunque vacío: {parametros}"
        );
        assert_eq!(parametros["required"].as_array().map(|r| r.len()), Some(0));
    }

    #[test]
    fn interpreta_una_respuesta_de_texto() {
        let json = serde_json::json!({
            "choices": [{ "message": { "content": "He terminado." } }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        assert!(matches!(respuesta, Respuesta::Texto(ref t) if t == "He terminado."));
    }

    #[test]
    fn una_respuesta_cortada_por_el_motor_no_se_confunde_con_texto() {
        // Así contesta llama-server cuando el modelo llena el contexto razonando: sin texto y con
        // «length».
        let json = serde_json::json!({
            "choices": [{ "finish_reason": "length", "message": { "content": "" } }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        assert!(matches!(respuesta, Respuesta::Cortada(ref t) if t.is_empty()));
    }

    #[test]
    fn una_respuesta_cortada_sin_contenido_no_es_un_error() {
        let json = serde_json::json!({
            "choices": [{ "finish_reason": "length", "message": { "content": null } }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        assert!(matches!(respuesta, Respuesta::Cortada(ref t) if t.is_empty()));
    }

    #[test]
    fn una_respuesta_que_termina_por_si_sola_es_texto() {
        let json = serde_json::json!({
            "choices": [{ "finish_reason": "stop", "message": { "content": "Listo." } }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        assert!(matches!(respuesta, Respuesta::Texto(ref t) if t == "Listo."));
    }

    #[test]
    fn interpreta_una_llamada_a_herramienta() {
        let json = serde_json::json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "function": {
                            "name": "leer_fichero",
                            "arguments": "{\"ruta\":\"src/main.rs\"}"
                        }
                    }]
                }
            }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        match respuesta {
            Respuesta::Herramienta(s) => {
                assert_eq!(s.nombre, "leer_fichero");
                assert_eq!(s.argumentos["ruta"], "src/main.rs");
            }
            otro => panic!("se esperaba una herramienta y llegó {otro:?}"),
        }
    }

    #[test]
    fn una_respuesta_sin_choices_es_un_error_y_no_un_panico() {
        let json = serde_json::json!({ "error": "modelo no cargado" });

        let fallo = interpretar_respuesta(&json).unwrap_err();

        assert!(matches!(fallo, crate::error::Error::MotorSinRespuesta(_)));
    }

    /// Un servidor de prueba que contesta «hola» a una sola petición y devuelve la petición entera,
    /// con sus cabeceras.
    fn servidor_que_contesta_hola() -> (u16, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();

        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let leidos = conexion.read(&mut buffer).unwrap();
            let peticion = String::from_utf8_lossy(&buffer[..leidos]).to_string();
            let cuerpo = r#"{"choices":[{"message":{"content":"hola"}}]}"#;
            let respuesta = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                cuerpo.len(),
                cuerpo
            );
            conexion.write_all(respuesta.as_bytes()).unwrap();

            // Drena la conexión hasta que el cliente termine de leer la respuesta y cierre su
            // lado. Soltar el socket justo después de escribir es una carrera: el sistema puede
            // mandar un RST en vez de un cierre ordenado si todavía queda algo pendiente, y
            // ureq lo interpretaría como un fallo de red en vez de una respuesta completa.
            loop {
                match conexion.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
            peticion
        });
        (puerto, hilo)
    }

    #[test]
    fn habla_con_un_servidor_de_prueba_de_extremo_a_extremo() {
        let (puerto, hilo) = servidor_que_contesta_hola();

        // El motor se suelta al terminar este bloque, antes de esperar al hilo servidor: su
        // agente mantiene la conexión abierta en su fondo de reutilización (keep-alive de
        // HTTP/1.1), y esa conexión no se cierra hasta que el agente se destruye. Sin soltarlo
        // aquí, el drenado del servidor esperaría un EOF que nunca llegaría y ambos lados se
        // quedarían colgados el uno esperando al otro.
        let respuesta = {
            let mut motor = MotorLlama::nuevo(&format!("http://127.0.0.1:{puerto}"), "devstral");
            motor
                .responder(&[Mensaje {
                    papel: Papel::Usuario,
                    contenido: "hola".into(),
                    llamada: None,
                }])
                .unwrap()
        };

        let peticion = hilo.join().unwrap();
        assert!(
            peticion.starts_with("POST /v1/chat/completions HTTP/1.1"),
            "{peticion}"
        );
        assert!(matches!(respuesta, Respuesta::Texto(ref t) if t == "hola"));
    }

    #[test]
    fn la_conversacion_manda_la_clave() {
        let (puerto, hilo) = servidor_que_contesta_hola();

        {
            let mut motor = MotorLlama::nuevo(&format!("http://127.0.0.1:{puerto}"), "devstral")
                .con_clave(Some(crate::motor::clave::ClaveDelMotor::de_texto(
                    "clave-de-prueba",
                )));
            motor
                .responder(&[Mensaje {
                    papel: Papel::Usuario,
                    contenido: "hola".into(),
                    llamada: None,
                }])
                .unwrap();
        }

        let peticion = hilo.join().unwrap().to_lowercase();
        assert!(
            peticion.contains("authorization: bearer clave-de-prueba"),
            "{peticion}"
        );
    }

    #[test]
    fn un_servidor_que_acepta_y_no_responde_da_error_en_vez_de_colgarse() {
        use std::io::Read;

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();

        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            // No escribe nunca una respuesta. Se limita a leer hasta que el cliente cierra por
            // su cuenta, al agotarse su tiempo de espera de lectura.
            let mut buffer = [0u8; 4096];
            loop {
                match conexion.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        });

        let mut motor = MotorLlama::con_tiempo_lectura(
            &format!("http://127.0.0.1:{puerto}"),
            "devstral",
            Duration::from_millis(200),
        );
        let resultado = motor.responder(&[Mensaje {
            papel: Papel::Usuario,
            contenido: "hola".into(),
            llamada: None,
        }]);

        hilo.join().unwrap();
        assert!(matches!(resultado, Err(Error::MotorSinRespuesta(_))));
    }

    #[test]
    fn argumentos_como_objeto_json_se_usan_tal_cual_sin_pasar_por_texto() {
        let json = serde_json::json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "function": {
                            "name": "leer_fichero",
                            "arguments": { "ruta": "src/main.rs" }
                        }
                    }]
                }
            }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        match respuesta {
            Respuesta::Herramienta(s) => {
                assert_eq!(s.nombre, "leer_fichero");
                assert_eq!(s.argumentos["ruta"], "src/main.rs");
            }
            otro => panic!("se esperaba una herramienta y llegó {otro:?}"),
        }
    }

    #[test]
    fn argumentos_como_cadena_con_json_roto_es_un_error_distinto_del_de_argumentos_ausentes() {
        let json = serde_json::json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "function": {
                            "name": "leer_fichero",
                            "arguments": "{ruta: sin comillas}"
                        }
                    }]
                }
            }]
        });

        let fallo = interpretar_respuesta(&json).unwrap_err();

        let mensaje = match fallo {
            Error::MotorSinRespuesta(mensaje) => mensaje,
            otro => panic!("se esperaba MotorSinRespuesta y llegó {otro:?}"),
        };
        assert!(mensaje.contains("leer_fichero"));
        assert_ne!(mensaje, "llamada sin nombre");
    }

    #[test]
    fn argumentos_ausentes_siguen_produciendo_un_objeto_vacio_y_no_un_error() {
        let json = serde_json::json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "function": { "name": "sin_argumentos" }
                    }]
                }
            }]
        });

        let respuesta = interpretar_respuesta(&json).unwrap();

        match respuesta {
            Respuesta::Herramienta(s) => {
                assert_eq!(s.nombre, "sin_argumentos");
                assert_eq!(s.argumentos, serde_json::json!({}));
            }
            otro => panic!("se esperaba una herramienta y llegó {otro:?}"),
        }
    }

    #[test]
    fn el_cuerpo_lleva_todos_los_parametros_de_muestreo() {
        let muestreo = crate::config::Muestreo {
            temperatura: 0.7,
            top_k: 64,
            top_p: 0.9,
            min_p: 0.1,
            penalizacion_repeticion: 1.2,
            semilla: 7,
        };

        let cuerpo = cuerpo_peticion(&[], "devstral", &[], &muestreo, Cache::EnFrio);

        assert!((cuerpo["temperature"].as_f64().unwrap() - 0.7).abs() < 1e-6);
        assert_eq!(cuerpo["top_k"], 64);
        assert!((cuerpo["top_p"].as_f64().unwrap() - 0.9).abs() < 1e-6);
        assert!((cuerpo["min_p"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        assert!((cuerpo["repeat_penalty"].as_f64().unwrap() - 1.2).abs() < 1e-6);
    }

    // Sustituye a `sin_semilla_no_se_manda_la_clave_seed`, que describía el contrato
    // retirado el 12/11/2026: ya no hay muestreo sin semilla, y el servidor no elige nunca.
    #[test]
    fn la_semilla_se_manda_siempre() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &[],
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );

        assert_eq!(cuerpo["seed"], crate::config::SEMILLA_POR_DEFECTO);
    }

    #[test]
    fn con_semilla_se_manda_la_clave_seed() {
        let muestreo = crate::config::Muestreo {
            semilla: 7,
            ..crate::config::Muestreo::default()
        };

        let cuerpo = cuerpo_peticion(&[], "devstral", &[], &muestreo, Cache::EnFrio);

        assert_eq!(cuerpo["seed"], 7);
    }

    #[test]
    fn un_400_por_contexto_se_explica_con_palabras_y_no_con_el_codigo() {
        let motivo = motivo_del_rechazo(400, "the request exceeds the available context size");
        assert!(motivo.contains("VENTANA DE CONTEXTO"), "{motivo}");
        assert!(motivo.contains("leer_fichero"), "dice qué hacer: {motivo}");
    }

    /// El cuerpo real del 04/12/2026 da la variante con sus cifras.
    #[test]
    fn el_rechazo_real_por_ventana_lleva_los_tokens_pedidos_y_la_ventana() {
        let cuerpo = r#"{"error":{"code":400,"message":"request (91725 tokens) exceeds the available context size (32768 tokens), try increasing it","type":"exceed_context_size_error","n_prompt_tokens":91725,"n_ctx":32768}}"#;
        match error_del_rechazo(400, cuerpo) {
            Error::VentanaDesbordada {
                pedidos,
                ventana,
                motivo,
            } => {
                assert_eq!((pedidos, ventana), (Some(91_725), Some(32_768)));
                assert!(motivo.contains("VENTANA DE CONTEXTO"), "{motivo}");
            }
            otro => panic!("se esperaba VentanaDesbordada y llegó {otro:?}"),
        }
    }

    /// Un cuerpo sin `type` se sigue reconociendo por sus palabras, como antes, sin cifras.
    #[test]
    fn un_rechazo_por_ventana_sin_tipo_se_reconoce_por_las_palabras() {
        let fallo = error_del_rechazo(400, "the request exceeds the available context size");
        assert!(
            matches!(
                fallo,
                Error::VentanaDesbordada {
                    pedidos: None,
                    ventana: None,
                    ..
                }
            ),
            "{fallo:?}"
        );
    }

    #[test]
    fn otro_rechazo_sigue_siendo_motor_sin_respuesta() {
        for (estado, cuerpo) in [
            (400, "invalid json"),
            (500, r#"{"error":{"code":500,"type":"server_error"}}"#),
        ] {
            let fallo = error_del_rechazo(estado, cuerpo);
            assert!(matches!(fallo, Error::MotorSinRespuesta(_)), "{fallo:?}");
        }
    }

    #[test]
    fn un_400_que_no_es_de_contexto_no_se_disfraza_de_uno() {
        let motivo = motivo_del_rechazo(400, "invalid json");
        assert!(!motivo.contains("VENTANA DE CONTEXTO"), "{motivo}");
        assert!(motivo.contains("invalid json"), "{motivo}");
    }

    #[test]
    fn un_400_por_contexto_desde_el_servidor_llega_como_error_legible() {
        use std::io::{Read, Write};

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();

        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = conexion.read(&mut buffer);
            let cuerpo_error = "the request exceeds the available context size";
            let respuesta = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
                cuerpo_error.len(),
                cuerpo_error
            );
            conexion.write_all(respuesta.as_bytes()).unwrap();

            loop {
                match conexion.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        });

        let fallo = {
            let mut motor = MotorLlama::nuevo(&format!("http://127.0.0.1:{puerto}"), "devstral");
            motor
                .responder(&[Mensaje {
                    papel: Papel::Usuario,
                    contenido: "hola".into(),
                    llamada: None,
                }])
                .unwrap_err()
        };

        hilo.join().unwrap();
        // Desde la 1.5.0 el rechazo por ventana tiene su variante, con el mismo texto de antes.
        let mensaje = match fallo {
            crate::error::Error::VentanaDesbordada { motivo, .. } => motivo,
            otro => panic!("se esperaba VentanaDesbordada y llegó {otro:?}"),
        };

        assert!(
            mensaje.contains("VENTANA DE CONTEXTO"),
            "el error debe explicarse como falta de contexto: {mensaje}"
        );
        assert!(
            mensaje.contains("leer_fichero"),
            "el error debe sugerir qué hacer: {mensaje}"
        );
    }

    /// La cuenta aplica la plantilla con los mensajes y las herramientas, tokeniza ese texto y
    /// devuelve cuántos tokens salieron.
    #[test]
    fn la_cuenta_aplica_la_plantilla_y_tokeniza_su_texto() {
        let (url, hilo) = servidor_que_anota(vec![
            (200, r#"{"prompt":"<s>[INST]hola[/INST]"}"#),
            (200, r#"{"tokens":[1,2,3,4,5]}"#),
        ]);
        let cuenta = {
            let mut motor =
                MotorLlama::nuevo(&url, "devstral").con_herramientas(declaradas(&["leer_fichero"]));
            motor
                .contar_tokens(&turnos(&["hola"]), &Vigilancia::ninguna())
                .unwrap()
        };
        let recibidos = hilo.join().unwrap();

        assert_eq!(cuenta, Some(5));
        assert_eq!(recibidos[0]["messages"][0]["content"], "hola");
        assert_eq!(recibidos[0]["tools"][0]["function"]["name"], "leer_fichero");
        assert_eq!(recibidos[1]["content"], "<s>[INST]hola[/INST]");
        assert_eq!(recibidos[1]["add_special"], true);
    }

    /// Un servidor sin las rutas de la cuenta (un 404) es un fallo, y el arnés estima.
    #[test]
    fn una_cuenta_rechazada_es_un_fallo() {
        let (url, hilo) = servidor_que_anota(vec![(404, r#"{"error":"not found"}"#)]);
        let fallo = MotorLlama::nuevo(&url, "devstral")
            .contar_tokens(&[], &Vigilancia::ninguna())
            .unwrap_err();
        hilo.join().unwrap();
        assert!(matches!(fallo, Error::MotorSinRespuesta(_)), "{fallo:?}");
    }

    /// Un 500 y un 503 de llama-server dejan su código real y su tipo de la lista fija; un tipo
    /// que no está en ella, «otro».
    #[test]
    fn un_rechazo_deja_su_codigo_real_y_su_tipo() {
        let rechazo = rechazo_de(500, r#"{"error":{"code":500,"type":"server_error"}}"#);
        assert_eq!(
            (rechazo.estado_http, rechazo.tipo),
            (500, TipoDeRechazo::Servidor)
        );
        let rechazo = rechazo_de(
            503,
            r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#,
        );
        assert_eq!(
            (rechazo.estado_http, rechazo.tipo),
            (503, TipoDeRechazo::NoDisponible)
        );
        let rechazo = rechazo_de(502, "CENTINELA-MODELO");
        assert_eq!(
            (rechazo.estado_http, rechazo.tipo),
            (502, TipoDeRechazo::Otro)
        );
        let cuerpo = r#"{"error":{"code":400,"type":"exceed_context_size_error","n_prompt_tokens":91725,"n_ctx":32768}}"#;
        let rechazo = rechazo_de(400, cuerpo);
        assert_eq!(rechazo.tipo, TipoDeRechazo::VentanaDesbordada);
        assert_eq!(
            (rechazo.pedidos, rechazo.ventana),
            (Some(91_725), Some(32_768))
        );
    }

    /// Un 400 sin `type` cuyas palabras dicen que no cabía se anota como desbordamiento, sin
    /// cifras, y no como «otro».
    #[test]
    fn un_desbordamiento_reconocido_por_sus_palabras_no_es_otro() {
        let rechazo = rechazo_de(400, "the request exceeds the available context size");
        assert_eq!(
            (rechazo.estado_http, rechazo.tipo),
            (400, TipoDeRechazo::VentanaDesbordada)
        );
        assert_eq!((rechazo.pedidos, rechazo.ventana), (None, None));
    }

    /// Una conversación rechazada con un 503 deja el rechazo para el registro; la siguiente
    /// petición, si no se rechaza, lo borra.
    #[test]
    fn la_conversacion_rechazada_deja_su_rechazo() {
        let (url, hilo) = servidor_que_anota(vec![(
            503,
            r#"{"error":{"code":503,"type":"unavailable_error"}}"#,
        )]);
        let mut motor = MotorLlama::nuevo(&url, "devstral");
        let fallo = motor.responder(&[Mensaje::nuevo(Papel::Usuario, "hola")]);
        hilo.join().unwrap();

        assert!(fallo.is_err());
        assert_eq!(
            motor.ultimo_rechazo().map(|r| (r.estado_http, r.tipo)),
            Some((503, TipoDeRechazo::NoDisponible))
        );
    }

    /// Una cuenta rechazada también deja su rechazo, con el código real.
    #[test]
    fn una_cuenta_rechazada_deja_su_codigo() {
        let (url, hilo) = servidor_que_anota(vec![(500, r#"{"error":{"type":"server_error"}}"#)]);
        let mut motor = MotorLlama::nuevo(&url, "devstral");
        assert!(motor.contar_tokens(&[], &Vigilancia::ninguna()).is_err());
        hilo.join().unwrap();
        assert_eq!(
            motor.ultimo_rechazo().map(|r| (r.estado_http, r.tipo)),
            Some((500, TipoDeRechazo::Servidor))
        );
    }

    /// Una respuesta sin `tokens` tampoco es una cuenta.
    #[test]
    fn una_tokenizacion_sin_tokens_es_un_fallo() {
        let (url, hilo) =
            servidor_que_anota(vec![(200, r#"{"prompt":"x"}"#), (200, r#"{"otra":1}"#)]);
        let fallo = MotorLlama::nuevo(&url, "devstral")
            .contar_tokens(&[], &Vigilancia::ninguna())
            .unwrap_err();
        hilo.join().unwrap();
        assert!(fallo.to_string().contains("tokens"), "{fallo}");
    }

    /// Un servidor local que contesta a cada petición, por orden, con el estado y el cuerpo dados,
    /// y devuelve al terminar los cuerpos JSON que recibió. Cierra cada conexión para que el
    /// cliente abra una nueva por petición.
    fn servidor_que_anota(
        respuestas: Vec<(u16, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<serde_json::Value>>) {
        use std::io::{BufRead, BufReader, Read, Write};

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", escucha.local_addr().unwrap().port());
        let hilo = std::thread::spawn(move || {
            let mut recibidos = Vec::new();
            for (estado, cuerpo) in respuestas {
                let (conexion, _) = escucha.accept().unwrap();
                let mut lector = BufReader::new(conexion);
                let mut largo = 0usize;
                loop {
                    let mut linea = String::new();
                    lector.read_line(&mut linea).unwrap();
                    if linea.trim_end().is_empty() {
                        break;
                    }
                    if let Some(valor) = linea.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        largo = valor.trim().parse().unwrap();
                    }
                }
                let mut peticion = vec![0u8; largo];
                lector.read_exact(&mut peticion).unwrap();
                recibidos.push(serde_json::from_slice(&peticion).unwrap());
                let respuesta = format!(
                    "HTTP/1.1 {estado} X\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                    cuerpo.len()
                );
                lector.get_mut().write_all(respuesta.as_bytes()).unwrap();
            }
            recibidos
        });
        (url, hilo)
    }

    /// Un servidor que contesta en streaming con `trozos` (cada uno ya con su `data: `) y
    /// cierra.
    /// Lee de `conexion` una petición entera, cabeceras y cuerpo, para que el cliente no vea
    /// cerrarse la conexión mientras todavía la manda.
    fn leer_la_peticion(conexion: &std::net::TcpStream) {
        use std::io::{BufRead, BufReader, Read};

        let mut lector = BufReader::new(conexion);
        let mut largo = 0usize;
        loop {
            let mut linea = String::new();
            lector.read_line(&mut linea).unwrap();
            if linea.trim_end().is_empty() {
                break;
            }
            if let Some(valor) = linea.to_ascii_lowercase().strip_prefix("content-length:") {
                largo = valor.trim().parse().unwrap();
            }
        }
        let mut cuerpo = vec![0u8; largo];
        lector.read_exact(&mut cuerpo).unwrap();
    }

    fn servidor_en_streaming(trozos: Vec<String>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write;

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", escucha.local_addr().unwrap().port());
        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            leer_la_peticion(&conexion);
            conexion
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                      Connection: close\r\n\r\n",
                )
                .unwrap();
            for trozo in trozos {
                conexion
                    .write_all(format!("{trozo}\n\n").as_bytes())
                    .unwrap();
            }
        });
        (url, hilo)
    }

    #[test]
    fn c2_una_respuesta_en_streaming_llega_entera_y_con_su_consumo() {
        let (url, hilo) = servidor_en_streaming(vec![
            r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"he"}}]}"#.into(),
            r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"cho"}}]}"#.into(),
            r#"data: {"choices":[{"finish_reason":"stop","delta":{}}],"timings":{"predicted_n":2}}"#
                .into(),
            r#"data: {"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2}}"#.into(),
            "data: [DONE]".into(),
        ]);
        let mut motor = MotorLlama::nuevo(&url, "devstral");
        let respuesta = motor.responder(&turnos(&["hola"])).unwrap();
        hilo.join().unwrap();

        assert!(matches!(respuesta, Respuesta::Texto(ref t) if t == "hecho"));
        let consumo = motor.ultimo_consumo().unwrap();
        assert_eq!(
            (consumo.tokens_entrada, consumo.tokens_generados),
            (Some(5), Some(2))
        );
    }

    #[test]
    fn la_peticion_pide_la_respuesta_en_streaming_con_su_consumo() {
        let cuerpo = cuerpo_peticion(
            &[],
            "devstral",
            &[],
            &crate::config::Muestreo::default(),
            Cache::EnFrio,
        );
        assert_eq!(cuerpo["stream"], true);
        assert_eq!(cuerpo["stream_options"]["include_usage"], true);
    }

    #[test]
    fn cancelar_mientras_el_motor_calla_corta_y_cierra_la_conexion() {
        for calla in CALLADOS {
            for pedir in PETICIONES {
                let motivo = MotivoParaCortar::Cancelado("Claude 1".into());
                let fallo = fallo_al_cortar_un_motor_callado(calla, motivo, pedir);
                assert!(
                    matches!(fallo, Error::MotorCancelado(ref q) if q == "Claude 1"),
                    "{calla:?}: {fallo:?}"
                );
            }
        }
    }

    /// El tiempo máximo del encargo corta igual que una cancelación, y el error dice cuál fue.
    #[test]
    fn el_plazo_que_vence_mientras_el_motor_calla_corta_y_cierra_la_conexion() {
        for calla in CALLADOS {
            for pedir in PETICIONES {
                let motivo = MotivoParaCortar::FueraDePlazo;
                let fallo = fallo_al_cortar_un_motor_callado(calla, motivo, pedir);
                assert!(
                    matches!(fallo, Error::MotorFueraDePlazo),
                    "{calla:?}: {fallo:?}"
                );
            }
        }
    }

    /// Hasta dónde llega un motor que calla.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Calla {
        /// Como `llama-server` mientras procesa el contexto: ha mandado las cabeceras.
        TrasLasCabeceras,
        /// Como cuando sigue con otra tarea: ni las cabeceras.
        DesdeElPrincipio,
        /// Rechaza la petición y no llega a decir por qué.
        AMitadDeUnRechazo,
    }

    const CALLADOS: [Calla; 3] = [
        Calla::TrasLasCabeceras,
        Calla::DesdeElPrincipio,
        Calla::AMitadDeUnRechazo,
    ];

    /// Lo que se le pide al motor y tiene que poder cortarse. Devuelve el error con que acaba.
    type Pedir = fn(&mut MotorLlama, &Vigilancia) -> Error;

    /// La respuesta y la cuenta de tokens, que van por la misma vía.
    const PETICIONES: [Pedir; 2] = [
        |motor, vigilancia| {
            motor
                .responder_vigilando(&turnos(&["hola"]), vigilancia)
                .unwrap_err()
        },
        |motor, vigilancia| {
            motor
                .contar_tokens(&turnos(&["hola"]), vigilancia)
                .unwrap_err()
        },
    ];

    /// Le pide algo a un motor que calla, lo corta por `motivo` a los 200 ms y comprueba que se
    /// deja de esperar enseguida y que el servidor ve cerrarse la conexión. Devuelve el error.
    fn fallo_al_cortar_un_motor_callado(
        calla: Calla,
        motivo: MotivoParaCortar,
        pedir: Pedir,
    ) -> Error {
        use std::io::{Read, Write};

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", escucha.local_addr().unwrap().port());
        // Las cabeceras, con el cuerpo por trozos (`set_chunked_content_provider`,
        // `server-http.cpp`), y nada más. Devuelve si vio la conexión cerrada y cuánto tardó.
        let cabeceras: &[u8] = match calla {
            Calla::DesdeElPrincipio => b"",
            Calla::TrasLasCabeceras => {
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                  Transfer-Encoding: chunked\r\n\r\n"
            }
            Calla::AMitadDeUnRechazo => {
                b"HTTP/1.1 400 Bad Request\r\nTransfer-Encoding: chunked\r\n\r\n"
            }
        };
        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            leer_la_peticion(&conexion);
            let mut buffer = [0u8; 64];
            conexion.write_all(cabeceras).unwrap();
            conexion
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let inicio = std::time::Instant::now();
            let cerrada = matches!(conexion.read(&mut buffer), Ok(0) | Err(_));
            (cerrada, inicio.elapsed())
        });

        let pedida = std::time::Instant::now();
        let cortar =
            move || (pedida.elapsed() >= Duration::from_millis(200)).then(|| motivo.clone());
        let vigilancia = Vigilancia {
            cortar: &cortar,
            mirar_cada: Duration::from_millis(50),
        };
        let mut motor = MotorLlama::nuevo(&url, "devstral");
        let fallo = pedir(&mut motor, &vigilancia);
        let tardanza = pedida.elapsed();

        assert!(tardanza < Duration::from_secs(2), "tardó {tardanza:?}");
        let (cerrada, en) = hilo.join().unwrap();
        assert!(
            cerrada && en < Duration::from_secs(2),
            "el servidor vio {cerrada} en {en:?}"
        );
        fallo
    }

    const RESPUESTA_BUENA: &str = r#"{"choices":[{"message":{"content":"hecho"}}]}"#;

    fn turnos(textos: &[&str]) -> Vec<Mensaje> {
        textos
            .iter()
            .map(|t| Mensaje::nuevo(Papel::Usuario, *t))
            .collect()
    }

    fn caches_mandadas(recibidos: &[serde_json::Value]) -> Vec<bool> {
        recibidos
            .iter()
            .map(|c| c["cache_prompt"].as_bool().unwrap())
            .collect()
    }

    #[test]
    fn la_primera_peticion_va_en_frio_y_la_que_la_continua_reutiliza() {
        let (url, hilo) = servidor_que_anota(vec![(200, RESPUESTA_BUENA), (200, RESPUESTA_BUENA)]);
        let mut motor = MotorLlama::nuevo(&url, "devstral");

        motor.responder(&turnos(&["normas", "encargo"])).unwrap();
        motor
            .responder(&turnos(&["normas", "encargo", "hecho", "sigue"]))
            .unwrap();

        assert_eq!(caches_mandadas(&hilo.join().unwrap()), vec![false, true]);
    }

    #[test]
    fn tras_un_fallo_del_servidor_la_siguiente_va_en_frio() {
        let (url, hilo) = servidor_que_anota(vec![
            (200, RESPUESTA_BUENA),
            (500, "{}"),
            (200, RESPUESTA_BUENA),
        ]);
        let mut motor = MotorLlama::nuevo(&url, "devstral");

        motor.responder(&turnos(&["normas", "encargo"])).unwrap();
        assert!(motor
            .responder(&turnos(&["normas", "encargo", "hecho", "sigue"]))
            .is_err());
        motor
            .responder(&turnos(&[
                "normas", "encargo", "hecho", "sigue", "otra vez",
            ]))
            .unwrap();

        assert_eq!(
            caches_mandadas(&hilo.join().unwrap()),
            vec![false, true, false]
        );
    }

    #[test]
    fn sin_empezar_en_frio_se_reutiliza_siempre_la_cache() {
        let (url, hilo) = servidor_que_anota(vec![(200, RESPUESTA_BUENA), (200, RESPUESTA_BUENA)]);
        let mut motor = MotorLlama::nuevo(&url, "devstral").con_inicio(Inicio::ConLaCache);

        motor
            .responder(&turnos(&["normas", "encargo uno"]))
            .unwrap();
        motor
            .responder(&turnos(&["normas", "encargo dos"]))
            .unwrap();

        assert_eq!(caches_mandadas(&hilo.join().unwrap()), vec![true, true]);
    }

    #[test]
    fn el_cuerpo_lleva_la_cache_que_se_le_pide() {
        let muestreo = crate::config::Muestreo::default();
        let fria = cuerpo_peticion(&[], "devstral", &[], &muestreo, Cache::EnFrio);
        let caliente = cuerpo_peticion(&[], "devstral", &[], &muestreo, Cache::Reutilizar);

        assert_eq!(fria["cache_prompt"], false);
        assert_eq!(caliente["cache_prompt"], true);
    }
}
