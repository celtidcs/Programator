//! El muestreo que recomienda el autor de un modelo, de su `generation_config.json` (apartado
//! 4.4, T8).
//!
//! Puro: lee un texto ya bajado. Lo que falta o no se entiende no es un error: la tabla dice «no
//! lo publica».

use serde_json::Value;

use crate::revision::catalogo::ruta_del_repositorio;

/// El fichero de un repositorio de Hugging Face con los parámetros de generación del autor.
const FICHERO_DE_GENERACION: &str = "generation_config.json";
/// Las claves de `generation_config.json` que se leen, como las escribe `transformers`.
const CLAVE_DE_TEMPERATURA: &str = "temperature";
const CLAVE_DE_TOP_K: &str = "top_k";
const CLAVE_DE_TOP_P: &str = "top_p";

/// Lo que el autor publica; cada parámetro, si lo publica.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Muestreo {
    pub temperatura: Option<f64>,
    pub top_k: Option<u64>,
    pub top_p: Option<f64>,
}

/// Dónde está el `generation_config.json` de un repositorio, en la web de Hugging Face.
pub fn url_de_generacion(sitio: &str, repositorio: &str) -> String {
    format!(
        "{sitio}/{}/resolve/main/{FICHERO_DE_GENERACION}",
        ruta_del_repositorio(repositorio)
    )
}

/// El muestreo de un `generation_config.json`. `None` si no se entiende o no trae ninguno de los
/// tres parámetros; un parámetro de un tipo que no es el suyo se toma por no publicado.
pub fn leer_muestreo(texto: &str) -> Option<Muestreo> {
    let valor: Value = serde_json::from_str(texto).ok()?;
    let muestreo = Muestreo {
        temperatura: valor.get(CLAVE_DE_TEMPERATURA).and_then(Value::as_f64),
        top_k: valor.get(CLAVE_DE_TOP_K).and_then(Value::as_u64),
        top_p: valor.get(CLAVE_DE_TOP_P).and_then(Value::as_f64),
    };
    let publica_algo =
        muestreo.temperatura.is_some() || muestreo.top_k.is_some() || muestreo.top_p.is_some();
    publica_algo.then_some(muestreo)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El de `Qwen/Qwen3.8-27B`, bajado el 28/11/2026.
    const GENERACION: &str = include_str!("../pruebas/generation-config.json");

    #[test]
    fn t8_de_un_fichero_real_salen_los_tres_parametros() {
        assert_eq!(
            leer_muestreo(GENERACION),
            Some(Muestreo {
                temperatura: Some(1.0),
                top_k: Some(20),
                top_p: Some(0.95),
            })
        );
    }

    #[test]
    fn t8_lo_que_falta_queda_sin_publicar() {
        assert_eq!(
            leer_muestreo(r#"{"temperature": 0.15}"#),
            Some(Muestreo {
                temperatura: Some(0.15),
                top_k: None,
                top_p: None,
            })
        );
    }

    #[test]
    fn t8_sin_ninguno_o_sin_entenderse_es_que_no_lo_publica() {
        assert_eq!(leer_muestreo(r#"{"bos_token_id": 1}"#), None);
        assert_eq!(leer_muestreo("<html>404</html>"), None);
        assert_eq!(leer_muestreo(""), None);
        assert_eq!(leer_muestreo("[1, 2]"), None);
    }

    #[test]
    fn t8_un_parametro_de_otro_tipo_se_toma_por_no_publicado() {
        assert_eq!(
            leer_muestreo(r#"{"temperature": "alta", "top_k": -3, "top_p": 0.9}"#),
            Some(Muestreo {
                temperatura: None,
                top_k: None,
                top_p: Some(0.9),
            })
        );
    }

    #[test]
    fn t8_la_url_es_la_del_fichero_en_la_rama_principal() {
        assert_eq!(
            url_de_generacion("https://huggingface.co", "Qwen/Qwen3.8-27B"),
            "https://huggingface.co/Qwen/Qwen3.8-27B/resolve/main/generation_config.json"
        );
    }
}
