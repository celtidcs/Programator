//! `modelos.toml`: lo que se sacó de Hugging Face para la tabla, para reutilizarlo sin preguntar y
//! para que la descarga compruebe contra él el nombre, la huella y el tamaño (apartado 4.8).
//!
//! Guarda solo hechos de Hugging Face. Lo que depende de este equipo o de la configuración (dónde
//! cabe, la clase de la licencia, en qué destaca, lo medido) se calcula al componer la tabla, para
//! que una tabla guardada salga al día.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Resultado};
use crate::revision::mensajes;

/// El fichero de la lista dentro de la carpeta de la tabla.
pub const NOMBRE_DE_LA_LISTA_DE_MODELOS: &str = "modelos.toml";
/// Cómo se guarda la hora de la tabla.
pub const FORMATO_DE_LA_HECHURA: &str = "%Y-%m-%dT%H:%M:%S";

/// La lista entera.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ListaDeModelos {
    /// Cuándo se pidió a Hugging Face, en [`FORMATO_DE_LA_HECHURA`].
    pub hecha_el: String,
    /// Las procedencias que no se pidieron enteras, porque se acabó la cuota.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sin_pedir: Vec<String>,
    #[serde(default, rename = "modelo")]
    pub modelos: Vec<ModeloGuardado>,
}

/// Un repositorio que entró en la tabla.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeloGuardado {
    pub repositorio: String,
    pub modelo_base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultima_modificacion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub me_gusta: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descargas: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tarea: Option<String>,
    #[serde(default)]
    pub etiquetas: Vec<String>,
    /// El nombre con que se compara: el `license_name` de una `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licencia: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parametros: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arquitectura: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contexto: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muestreo: Option<MuestreoGuardado>,
    #[serde(default, rename = "fichero")]
    pub ficheros: Vec<FicheroGuardado>,
}

/// El muestreo que publica el autor del modelo base.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MuestreoGuardado {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperatura: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
}

/// Un fichero de una cuantización.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheroGuardado {
    pub nombre: String,
    pub cuantizacion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_sha256: Option<String>,
    /// En cuántos ficheros está partido; partido, no se usa.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partes: Option<usize>,
}

impl ListaDeModelos {
    /// El fichero `nombre` de `repositorio`, si está entero, con huella y con tamaño: lo único que
    /// se deja descargar.
    pub fn descargable(&self, repositorio: &str, nombre: &str) -> Option<&FicheroGuardado> {
        self.modelos
            .iter()
            .filter(|m| m.repositorio == repositorio)
            .flat_map(|m| &m.ficheros)
            .find(|f| {
                f.nombre == nombre
                    && f.partes.is_none()
                    && f.huella_sha256.is_some()
                    && f.tamano.is_some()
            })
    }

    /// El repositorio guardado, si está.
    pub fn modelo(&self, repositorio: &str) -> Option<&ModeloGuardado> {
        self.modelos.iter().find(|m| m.repositorio == repositorio)
    }
}

pub fn escribir(lista: &ListaDeModelos) -> Resultado<String> {
    toml::to_string(lista).map_err(|causa| Error::Revision(mensajes::tabla_sin_componer(&causa)))
}

pub fn leer(texto: &str) -> Resultado<ListaDeModelos> {
    toml::from_str(texto)
        .map_err(|causa| Error::Revision(mensajes::tabla_que_no_se_entiende(&causa)))
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub(crate) fn fichero(
        nombre: &str,
        huella: Option<&str>,
        tamano: Option<u64>,
    ) -> FicheroGuardado {
        FicheroGuardado {
            nombre: nombre.into(),
            cuantizacion: "Q4_K_M".into(),
            tamano,
            huella_sha256: huella.map(str::to_string),
            partes: None,
        }
    }

    pub(crate) fn modelo(repositorio: &str, ficheros: Vec<FicheroGuardado>) -> ModeloGuardado {
        ModeloGuardado {
            repositorio: repositorio.into(),
            modelo_base: repositorio.into(),
            ultima_modificacion: Some("2026-11-01T10:00:00.000Z".into()),
            me_gusta: Some(10),
            descargas: Some(100),
            tarea: None,
            etiquetas: vec!["gguf".into()],
            licencia: Some("apache-2.0".into()),
            parametros: Some(8_000_000_000),
            arquitectura: Some("llama".into()),
            contexto: Some(131_072),
            muestreo: Some(MuestreoGuardado {
                temperatura: Some(0.15),
                top_k: None,
                top_p: Some(0.95),
            }),
            ficheros,
        }
    }

    #[test]
    fn la_lista_se_escribe_y_se_lee_igual() {
        let lista = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: vec!["nvidia".into()],
            modelos: vec![modelo(
                "a/b",
                vec![fichero("b-Q4_K_M.gguf", Some("ab"), Some(5))],
            )],
        };
        assert_eq!(leer(&escribir(&lista).unwrap()).unwrap(), lista);
    }

    #[test]
    fn t10_solo_se_descarga_un_fichero_entero_con_huella_y_tamano() {
        let mut partido = fichero("p-00001-of-00002.gguf", Some("cd"), Some(5));
        partido.partes = Some(2);
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![
                    fichero("bueno.gguf", Some("ab"), Some(5)),
                    fichero("sin-huella.gguf", None, Some(5)),
                    fichero("sin-tamano.gguf", Some("ab"), None),
                    partido,
                ],
            )],
        };
        assert!(lista.descargable("a/b", "bueno.gguf").is_some());
        assert!(lista.descargable("a/b", "sin-huella.gguf").is_none());
        assert!(lista.descargable("a/b", "sin-tamano.gguf").is_none());
        assert!(lista.descargable("a/b", "p-00001-of-00002.gguf").is_none());
        assert!(lista.descargable("a/c", "bueno.gguf").is_none());
    }

    #[test]
    fn una_lista_que_no_se_entiende_es_un_error() {
        assert!(leer("modelo = 3").is_err());
    }
}
