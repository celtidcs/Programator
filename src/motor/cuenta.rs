//! La cuenta exacta de los tokens de una conversación, pedida al propio `llama-server`: los
//! cuerpos de las dos peticiones y la lectura de sus respuestas. Sin E/S: la red la pone
//! `MotorLlama::contar_tokens`.
//!
//! Hasta la 1.4.0 la ocupación se estimaba a 4 bytes por token, pero con el Devstral, en español
//! y con código, sale a unos 2,8 (medido sobre una conversación de unos 257.000 bytes que ocupó
//! 91.725 tokens): la estimación decía que cabía lo que no cabía. La cuenta del motor no depende
//! de esa razón.
//!
//! Las dos rutas y sus campos son los de `llama-server` b13368, iguales que en b10993 y b12977:
//! `POST /apply-template` pasa el
//! cuerpo entero a `oaicompat_chat_params_parse`, que lee `messages` y `tools` y aplica la
//! plantilla del modelo, y devuelve `{"prompt"}`; `POST /tokenize` lee `content`, `add_special`
//! (por defecto `false`) y `parse_special` (por defecto `true`) y devuelve `{"tokens"}`
//! (en `tools/server/` de la etiqueta `b13368` de ggml-org/llama.cpp: las rutas se registran en
//! `server.cpp:231` (`/apply-template`) y `:229` (`/tokenize`); sus manejadores están en
//! `server-context.cpp:6435` y `:6462`, y `oaicompat_chat_params_parse` empieza en
//! `server-common.cpp:1518`).

use super::declaracion::Declaracion;
use super::Mensaje;
use serde_json::Value;

/// La ruta que aplica la plantilla del modelo a una conversación (`llama-server` b13368).
pub(crate) const RUTA_DE_LA_PLANTILLA: &str = "/apply-template";

/// La ruta que convierte un texto en tokens (`llama-server` b13368).
pub(crate) const RUTA_DE_LA_TOKENIZACION: &str = "/tokenize";

/// El cuerpo de `/apply-template`: los mismos `messages` y `tools` que la petición de chat, para
/// que la cuenta incluya las definiciones de las herramientas.
pub(crate) fn cuerpo_de_la_plantilla(
    conversacion: &[Mensaje],
    herramientas: &[Declaracion],
) -> Value {
    let mensajes: Vec<Value> = conversacion
        .iter()
        .map(super::llama::mensaje_de_la_api)
        .collect();
    let declaradas: Vec<Value> = herramientas
        .iter()
        .map(super::llama::herramienta_de_la_api)
        .collect();
    serde_json::json!({ "messages": mensajes, "tools": declaradas })
}

/// El cuerpo de `/tokenize` para el texto ya con la plantilla. Con `add_special`, como lo
/// tokeniza el servidor al atender la petición de chat; con `parse_special`, para que las marcas
/// de la plantilla cuenten como un token cada una.
pub(crate) fn cuerpo_de_la_tokenizacion(prompt: &str) -> Value {
    serde_json::json!({ "content": prompt, "add_special": true, "parse_special": true })
}

/// El texto con la plantilla que devuelve `/apply-template`, si lo trae.
pub(crate) fn prompt_de(respuesta: &Value) -> Option<&str> {
    respuesta.get("prompt").and_then(Value::as_str)
}

/// Cuántos tokens devuelve `/tokenize`, si trae la lista.
pub(crate) fn cuenta_de(respuesta: &Value) -> Option<u32> {
    respuesta
        .get("tokens")
        .and_then(Value::as_array)
        .and_then(|tokens| u32::try_from(tokens.len()).ok())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::Papel;

    #[test]
    fn la_plantilla_lleva_los_mensajes_y_las_herramientas() {
        let conversacion = [Mensaje {
            papel: Papel::Usuario,
            contenido: "hola".into(),
            llamada: None,
        }];
        let herramientas = [Declaracion {
            nombre: "leer_fichero",
            para_que: "lee",
            obligatorios: Vec::new(),
            opcionales: Vec::new(),
        }];
        let cuerpo = cuerpo_de_la_plantilla(&conversacion, &herramientas);
        assert_eq!(cuerpo["messages"][0]["content"], "hola");
        assert_eq!(cuerpo["tools"][0]["function"]["name"], "leer_fichero");
    }

    #[test]
    fn la_tokenizacion_cuenta_las_marcas_especiales() {
        let cuerpo = cuerpo_de_la_tokenizacion("<s>[INST]hola");
        assert_eq!(cuerpo["content"], "<s>[INST]hola");
        assert_eq!(cuerpo["add_special"], true);
        assert_eq!(cuerpo["parse_special"], true);
    }

    #[test]
    fn se_leen_el_prompt_y_la_cuenta() {
        assert_eq!(
            prompt_de(&serde_json::json!({ "prompt": "texto" })),
            Some("texto")
        );
        assert_eq!(prompt_de(&serde_json::json!({ "otro": 1 })), None);
        assert_eq!(
            cuenta_de(&serde_json::json!({ "tokens": [1, 2, 3] })),
            Some(3)
        );
        assert_eq!(cuenta_de(&serde_json::json!({ "tokens": "x" })), None);
    }
}
