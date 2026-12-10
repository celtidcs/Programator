//! Si el motor instalado puede cargar un modelo: su arquitectura y su pre-tokenizador frente a lo
//! que reconoce la compilación, antes de cargarlo, y la línea con que el motor lo dice si ya lo
//! intentó.
//!
//! Puro: recibe la cabecera ya leída, la compilación y las líneas; no toca disco ni procesos.
//! Del texto del motor solo se queda el nombre que no reconoce, y solo si es un nombre: nunca el
//! resto de la línea ni una ruta.

pub mod instalado;

use crate::motor::compilacion::{Compilacion, ListaDeCompatibles, NumeroDeCompilacion};
use crate::motor::mensajes;

/// Lo que escribe llama.cpp cuando no puede cargar un modelo:
/// `LLAMA_LOG_ERROR("%s: error loading model: %s\n", ...)` en `llama_model_load`
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama.cpp#L374).
const SENAL_DE_CARGA_FALLIDA: &str = "error loading model: ";

/// La causa cuando no conoce la arquitectura
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-model.cpp#L436).
const SENAL_DE_ARQUITECTURA: &str = "unknown model architecture: '";

/// La causa cuando no conoce el pre-tokenizador
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-vocab.cpp#L2787), envuelta en
/// «error loading model vocabulary: »
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama.cpp#L357).
const SENAL_DE_PRE_TOKENIZADOR: &str = "unknown pre-tokenizer type: '";

/// El cierre del nombre en las dos causas.
const CIERRE_DEL_NOMBRE: char = '\'';

/// El nombre más largo que se acepta. Los de llama.cpp no pasan de veinte caracteres
/// (`gemma4-assistant`, `granite-embed-multi-311m`); uno más largo no es un nombre y no se copia.
const LARGO_MAXIMO_DEL_NOMBRE: usize = 64;

/// Qué parte del modelo no reconoce el motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desconocido {
    /// `general.architecture`.
    Arquitectura,
    /// `tokenizer.ggml.pre`.
    PreTokenizador,
}

/// Un modelo más nuevo que el motor: lo que no reconoce y su nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeloMasNuevo {
    pub que: Desconocido,
    pub nombre: String,
}

/// Lo que dice una línea del motor sobre un modelo que no pudo cargar; `None` si no es esa línea
/// o si lo que nombra no tiene forma de nombre.
pub fn en_la_linea(linea: &str) -> Option<ModeloMasNuevo> {
    let (_, causa) = linea.split_once(SENAL_DE_CARGA_FALLIDA)?;
    let (que, resto) = if let Some((_, resto)) = causa.split_once(SENAL_DE_ARQUITECTURA) {
        (Desconocido::Arquitectura, resto)
    } else {
        let (_, resto) = causa.split_once(SENAL_DE_PRE_TOKENIZADOR)?;
        (Desconocido::PreTokenizador, resto)
    };
    let (nombre, _) = resto.split_once(CIERRE_DEL_NOMBRE)?;
    es_nombre(nombre).then(|| ModeloMasNuevo {
        que,
        nombre: nombre.to_string(),
    })
}

/// Lo que la compilación no reconoce de un modelo con esa arquitectura y ese pre-tokenizador,
/// mirando primero la arquitectura, que es lo primero que comprueba llama.cpp al cargar. Lo que la
/// cabecera no dice no se da por desconocido.
pub fn frente_a(
    compilacion: &Compilacion,
    arquitectura: Option<&str>,
    pre_tokenizador: Option<&str>,
) -> Option<ModeloMasNuevo> {
    let falta = |que, nombre: &str| ModeloMasNuevo {
        que,
        nombre: nombre.to_string(),
    };
    if let Some(arquitectura) =
        arquitectura.filter(|nombre| !compilacion.reconoce_arquitectura(nombre))
    {
        return Some(falta(Desconocido::Arquitectura, arquitectura));
    }
    pre_tokenizador
        .filter(|nombre| !compilacion.reconoce_pre_tokenizador(nombre))
        .map(|nombre| falta(Desconocido::PreTokenizador, nombre))
}

/// Si `compilacion` reconoce lo que falta.
fn lo_reconoce(compilacion: &Compilacion, falta: &ModeloMasNuevo) -> bool {
    match falta.que {
        Desconocido::Arquitectura => compilacion.reconoce_arquitectura(&falta.nombre),
        Desconocido::PreTokenizador => compilacion.reconoce_pre_tokenizador(&falta.nombre),
    }
}

/// La compilación más nueva de la lista que sí reconoce lo que falta; `None` si ninguna.
pub fn la_que_lo_reconoce(
    lista: &ListaDeCompatibles,
    falta: &ModeloMasNuevo,
) -> Option<NumeroDeCompilacion> {
    lista
        .compilaciones()
        .iter()
        .filter(|compilacion| lo_reconoce(compilacion, falta))
        .map(Compilacion::version)
        .max()
}

/// El aviso antes de cargar un modelo con esa arquitectura y ese pre-tokenizador en el motor de la
/// compilación `instalada`; `None` si lo reconoce o si la lista no trae esa compilación, porque
/// entonces no se sabe qué reconoce y no se inventa.
pub fn aviso_antes_de_cargar(
    lista: &ListaDeCompatibles,
    instalada: NumeroDeCompilacion,
    arquitectura: Option<&str>,
    pre_tokenizador: Option<&str>,
) -> Option<String> {
    let falta = frente_a(lista.compilacion(instalada)?, arquitectura, pre_tokenizador)?;
    Some(mensajes::modelo_mas_nuevo_que_el_motor(
        Some(instalada),
        &falta,
        la_que_lo_reconoce(lista, &falta),
    ))
}

/// El aviso cuando el motor ya dijo, al cargar, que no reconoce algo del modelo. Sin lista, no
/// nombra ninguna compilación que lo reconozca.
pub fn aviso_tras_la_carga(
    lista: Option<&ListaDeCompatibles>,
    instalada: Option<NumeroDeCompilacion>,
    falta: &ModeloMasNuevo,
) -> String {
    let reconoce = lista.and_then(|lista| la_que_lo_reconoce(lista, falta));
    mensajes::modelo_mas_nuevo_que_el_motor(instalada, falta, reconoce)
}

/// Si `nombre` tiene la forma de un nombre de llama.cpp: letras, cifras, `-`, `_` y `.`, sin pasar
/// de [`LARGO_MAXIMO_DEL_NOMBRE`].
fn es_nombre(nombre: &str) -> bool {
    !nombre.is_empty()
        && nombre.len() <= LARGO_MAXIMO_DEL_NOMBRE
        && nombre
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// La línea real de b10993 al cargar el Qwen4-35B-A3B, con su marca de tiempo y su nivel.
    const LINEA_DEL_PRE_TOKENIZADOR: &str =
        "0.00.544.106 E llama_model_load: error loading model: \
         error loading model vocabulary: unknown pre-tokenizer type: 'qwen4'";
    /// La de una arquitectura desconocida, compuesta con el formato de las fuentes de b10993: no
    /// hay a mano un modelo cuya arquitectura no conozca.
    const LINEA_DE_LA_ARQUITECTURA: &str =
        "0.00.398.112 E llama_model_load: error loading model: unknown model architecture: 'qwen5'";

    fn mas_nuevo(que: Desconocido, nombre: &str) -> Option<ModeloMasNuevo> {
        Some(ModeloMasNuevo {
            que,
            nombre: nombre.to_string(),
        })
    }

    /// Una lista con dos compilaciones: la 1 no conoce `qwen4` ni `qwen5`, y la 2 conoce `qwen4`.
    fn lista() -> ListaDeCompatibles {
        let entrada = |version: &str, arquitecturas: &str, pre: &str| {
            format!(
                "[[compilacion]]\nversion = \"{version}\"\nfecha = \"2026-09-16\"\n\
                 programator = \"1.6.0\"\narquitecturas = [{arquitecturas}]\n\
                 pre_tokenizadores = [{pre}]\n\n[[compilacion.paquete]]\n\
                 variante = \"windows-cuda-12.4-x64\"\nnombre = \"m-{version}.zip\"\n\
                 sha256 = \"{}\"\nbytes = 1\n\n",
                "a".repeat(64)
            )
        };
        let texto = format!(
            "fabrica = \"b1\"\n\n{}{}",
            entrada("b1", "\"llama\", \"qwen4exp\"", "\"llama3\", \"qwen2\""),
            entrada(
                "b2",
                "\"llama\", \"qwen4exp\"",
                "\"llama3\", \"qwen2\", \"qwen4\""
            ),
        );
        ListaDeCompatibles::leer(&texto).unwrap()
    }

    fn numero(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    #[test]
    fn la_linea_del_pre_tokenizador_da_su_nombre() {
        assert_eq!(
            en_la_linea(LINEA_DEL_PRE_TOKENIZADOR),
            mas_nuevo(Desconocido::PreTokenizador, "qwen4")
        );
    }

    #[test]
    fn la_linea_de_la_arquitectura_da_su_nombre() {
        assert_eq!(
            en_la_linea(LINEA_DE_LA_ARQUITECTURA),
            mas_nuevo(Desconocido::Arquitectura, "qwen5")
        );
    }

    #[test]
    fn otras_lineas_del_motor_no_dicen_nada() {
        for linea in [
            "0.00.001.000 I srv  load_model: loading model",
            "0.00.002.000 E llama_model_load: error loading model: failed to open file",
            "unknown model architecture: 'qwen5'",
            "",
        ] {
            assert_eq!(en_la_linea(linea), None, "{linea}");
        }
    }

    /// Lo que no tiene forma de nombre no se copia: ni una ruta, ni espacios, ni un texto largo,
    /// ni un nombre vacío o sin cerrar.
    #[test]
    fn lo_que_no_es_un_nombre_no_se_copia() {
        let largo = "a".repeat(LARGO_MAXIMO_DEL_NOMBRE + 1);
        for nombre in [
            "C:\\modelos\\secreto",
            "/home/x/modelo",
            "dos palabras",
            largo.as_str(),
            "",
        ] {
            let linea = format!(
                "E llama_model_load: error loading model: {SENAL_DE_ARQUITECTURA}{nombre}'"
            );
            assert_eq!(en_la_linea(&linea), None, "{linea}");
        }
        let sin_cerrar =
            format!("E llama_model_load: error loading model: {SENAL_DE_ARQUITECTURA}qwen5");
        assert_eq!(en_la_linea(&sin_cerrar), None);
        let justo = "a".repeat(LARGO_MAXIMO_DEL_NOMBRE);
        let linea = format!("error loading model: {SENAL_DE_ARQUITECTURA}{justo}'");
        assert_eq!(
            en_la_linea(&linea),
            mas_nuevo(Desconocido::Arquitectura, &justo)
        );
        assert!(es_nombre("granite-embed-multi-311m"));
        assert!(es_nombre("a.x-4.0"));
        assert!(es_nombre("nemotron_h"));
    }

    #[test]
    fn antes_de_cargar_se_mira_la_arquitectura_y_luego_el_pre_tokenizador() {
        let lista = lista();
        let instalada = lista.compilacion(numero("b1")).unwrap();
        assert_eq!(
            frente_a(instalada, Some("qwen5"), Some("qwen4")),
            mas_nuevo(Desconocido::Arquitectura, "qwen5")
        );
        assert_eq!(
            frente_a(instalada, Some("qwen4exp"), Some("qwen4")),
            mas_nuevo(Desconocido::PreTokenizador, "qwen4")
        );
        assert_eq!(frente_a(instalada, Some("llama"), Some("llama3")), None);
        assert_eq!(frente_a(instalada, None, None), None, "lo que no se sabe");
        assert_eq!(frente_a(instalada, Some("llama"), None), None);
    }

    #[test]
    fn la_compilacion_que_lo_reconoce_es_la_mas_nueva_que_lo_lista() {
        let lista = lista();
        assert_eq!(
            la_que_lo_reconoce(
                &lista,
                &ModeloMasNuevo {
                    que: Desconocido::PreTokenizador,
                    nombre: "qwen4".into()
                }
            ),
            Some(numero("b2"))
        );
        assert_eq!(
            la_que_lo_reconoce(
                &lista,
                &ModeloMasNuevo {
                    que: Desconocido::Arquitectura,
                    nombre: "qwen5".into()
                }
            ),
            None
        );
        assert_eq!(
            la_que_lo_reconoce(
                &lista,
                &ModeloMasNuevo {
                    que: Desconocido::Arquitectura,
                    nombre: "qwen4".into()
                }
            ),
            None,
            "qwen4 es un pre-tokenizador, no una arquitectura"
        );
        // Si la reconocen las dos, es la más nueva.
        assert_eq!(
            la_que_lo_reconoce(
                &lista,
                &ModeloMasNuevo {
                    que: Desconocido::Arquitectura,
                    nombre: "qwen4exp".into()
                }
            ),
            Some(numero("b2"))
        );
    }

    #[test]
    fn el_aviso_antes_de_cargar_nombra_la_compilacion_que_lo_reconoce() {
        let lista = lista();
        let aviso = aviso_antes_de_cargar(&lista, numero("b1"), Some("qwen4exp"), Some("qwen4"))
            .unwrap_or_default();
        for parte in ["(b1)", "«qwen4»", "la b2"] {
            assert!(aviso.contains(parte), "{parte}: {aviso}");
        }
        assert_eq!(
            aviso_antes_de_cargar(&lista, numero("b2"), Some("qwen4exp"), Some("qwen4")),
            None,
            "la b2 lo reconoce"
        );
        assert_eq!(
            aviso_antes_de_cargar(&lista, numero("b9"), Some("qwen5"), Some("qwen4")),
            None,
            "de una compilación que no está en la lista no se sabe qué reconoce"
        );
    }

    #[test]
    fn el_aviso_tras_la_carga_nombra_el_motor_y_la_que_lo_reconoce() {
        let lista = lista();
        let falta = ModeloMasNuevo {
            que: Desconocido::PreTokenizador,
            nombre: "qwen4".into(),
        };
        let aviso = aviso_tras_la_carga(Some(&lista), Some(numero("b1")), &falta);
        for parte in ["(b1)", "«qwen4»", "la b2"] {
            assert!(aviso.contains(parte), "{parte}: {aviso}");
        }
        let sin_lista = aviso_tras_la_carga(None, None, &falta);
        assert!(sin_lista.contains("«qwen4»"), "{sin_lista}");
        assert!(sin_lista.contains("ninguna compilación"), "{sin_lista}");
    }
}
