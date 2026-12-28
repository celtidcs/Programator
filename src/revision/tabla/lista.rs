//! `modelos.toml`: lo que se sacó de Hugging Face para la tabla, para reutilizarlo sin preguntar y
//! para que la descarga compruebe contra él el nombre, la huella y el tamaño.
//!
//! Guarda solo hechos de Hugging Face. Lo que depende de este equipo o de la configuración (dónde
//! cabe, la clase de la licencia, en qué destaca, lo medido) se calcula al componer la tabla, para
//! que una tabla guardada salga al día.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Resultado};
use crate::motor::carpeta_de_modelos::que_le_pasa;
use crate::motor::partes::{agrupar, huella_del_conjunto};
use crate::revision::catalogo::FicheroDelRepositorio;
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

/// El modelo de una cuantización: un fichero o, si está partido, varios.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheroGuardado {
    /// El fichero o, si está partido, el de la primera de las partes que hay.
    pub nombre: String,
    pub cuantizacion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    /// La del fichero o, si está partido, la del conjunto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_sha256: Option<String>,
    /// Sus ficheros, si está partido. `tamano` es entonces la suma.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partes: Option<PartesGuardadas>,
}

/// Lo que la tabla guarda de un modelo partido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PartesGuardadas {
    /// Cuántas son, y nada más: lo que guardaban las versiones anteriores a la 1.8.0. No dice si
    /// están todas.
    SinDetalle(usize),
    /// Cada una, por orden de número.
    Detalle(Vec<FicheroDelRepositorio>),
}

/// En qué ficheros está un modelo de la tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnFicheros<'a> {
    Uno,
    /// Todas sus partes, por orden de número.
    Partido(&'a [FicheroDelRepositorio]),
    /// No están todas en el repositorio, o sobra alguna: qué le pasa.
    Incompleto(String),
    /// Lo guardó una versión anterior: solo se sabe cuántas partes son.
    SinDetalle(usize),
}

impl FicheroGuardado {
    pub fn entero(fichero: &FicheroDelRepositorio, cuantizacion: &str) -> Self {
        Self {
            nombre: fichero.nombre.clone(),
            cuantizacion: cuantizacion.to_string(),
            tamano: fichero.tamano,
            huella_sha256: fichero.huella_sha256.clone(),
            partes: None,
        }
    }

    /// Uno partido, con las partes que hay en el repositorio por orden de número. Solo tiene huella
    /// si están todas. Sin ninguna parte, nada.
    pub fn partido(partes: Vec<FicheroDelRepositorio>, cuantizacion: &str) -> Option<Self> {
        let mut guardado = Self {
            nombre: partes.first()?.nombre.clone(),
            cuantizacion: cuantizacion.to_string(),
            tamano: sumar_los_tamanos(partes.iter().map(|parte| parte.tamano)),
            huella_sha256: None,
            partes: Some(PartesGuardadas::Detalle(partes)),
        };
        guardado.huella_sha256 = match guardado.en_ficheros() {
            EnFicheros::Partido(partes) => partes
                .iter()
                .map(|parte| parte.huella_sha256.as_deref())
                .collect::<Option<Vec<&str>>>()
                .map(|huellas| huella_del_conjunto(&huellas)),
            _ => None,
        };
        Some(guardado)
    }

    /// Si está partido y con todas sus partes lo dicen los nombres, que es lo que mira el motor.
    pub fn en_ficheros(&self) -> EnFicheros<'_> {
        let partes = match &self.partes {
            None => return EnFicheros::Uno,
            Some(PartesGuardadas::SinDetalle(cuantas)) => return EnFicheros::SinDetalle(*cuantas),
            Some(PartesGuardadas::Detalle(partes)) => partes,
        };
        let agrupados = agrupar(partes.iter().map(|parte| parte.nombre.as_str()));
        match &agrupados.juegos[..] {
            [juego] if juego.esta_completo() => EnFicheros::Partido(partes),
            [juego] => EnFicheros::Incompleto(que_le_pasa(juego)),
            _ => EnFicheros::Incompleto(mensajes::partes_que_no_son_de_un_modelo()),
        }
    }
}

/// Lo que pesan varios ficheros juntos. Nada si de alguno no se sabe o si no hay disco que lo tenga:
/// los tamaños los dice Hugging Face.
pub(crate) fn sumar_los_tamanos(tamanos: impl IntoIterator<Item = Option<u64>>) -> Option<u64> {
    tamanos
        .into_iter()
        .try_fold(0u64, |suma, tamano| suma.checked_add(tamano?))
}

impl ModeloGuardado {
    /// Si de algún partido no se guardó qué partes tiene: hay que volver a preguntar.
    pub fn sin_el_detalle_de_las_partes(&self) -> bool {
        self.ficheros
            .iter()
            .any(|f| matches!(f.partes, Some(PartesGuardadas::SinDetalle(_))))
    }
}

impl ListaDeModelos {
    /// El modelo de `repositorio` cuyo fichero, o cuya primera parte, es `nombre`, si está completo,
    /// con huella y con tamaño: lo único que se deja descargar.
    pub fn descargable(&self, repositorio: &str, nombre: &str) -> Option<&FicheroGuardado> {
        self.modelos
            .iter()
            .filter(|m| m.repositorio == repositorio)
            .flat_map(|m| &m.ficheros)
            .find(|f| {
                f.nombre == nombre
                    && matches!(f.en_ficheros(), EnFicheros::Uno | EnFicheros::Partido(_))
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

    /// Un modelo partido en esos ficheros, de 1 byte cada uno y con la huella de su puesto.
    pub(crate) fn partido(nombres: &[&str]) -> FicheroGuardado {
        let partes = nombres.iter().zip(1..).map(|(nombre, puesto)| {
            let puesto: u8 = puesto;
            FicheroDelRepositorio {
                nombre: nombre.to_string(),
                tamano: Some(1),
                huella_sha256: Some(format!("{puesto:064x}")),
            }
        });
        FicheroGuardado::partido(partes.collect(), "Q4_K_M").unwrap()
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

    /// Uno sin su segunda parte, al que alguien ha puesto una huella a mano.
    fn partido_falto() -> FicheroGuardado {
        let mut falto = partido(&["f-00001-of-00002.gguf"]);
        falto.huella_sha256 = Some("ab".into());
        falto
    }

    #[test]
    fn t10_solo_se_descarga_un_modelo_completo_con_huella_y_tamano() {
        let mut antiguo = fichero("v-00001-of-00002.gguf", Some("cd"), Some(5));
        antiguo.partes = Some(PartesGuardadas::SinDetalle(2));
        let partido = partido(&["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"]);
        let falta = partido_falto();
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![
                    fichero("bueno.gguf", Some("ab"), Some(5)),
                    fichero("sin-huella.gguf", None, Some(5)),
                    fichero("sin-tamano.gguf", Some("ab"), None),
                    antiguo,
                    partido.clone(),
                    falta,
                ],
            )],
        };
        assert!(lista.descargable("a/b", "bueno.gguf").is_some());
        assert!(lista.descargable("a/b", "sin-huella.gguf").is_none());
        assert!(lista.descargable("a/b", "sin-tamano.gguf").is_none());
        assert!(lista.descargable("a/b", "v-00001-of-00002.gguf").is_none());
        assert!(lista.descargable("a/b", "f-00001-of-00002.gguf").is_none());
        assert_eq!(
            lista.descargable("a/b", "p-00001-of-00002.gguf"),
            Some(&partido)
        );
        assert!(lista.descargable("a/c", "bueno.gguf").is_none());
    }

    #[test]
    fn las_partes_de_un_partido_se_escriben_y_se_leen_igual() {
        let lista = ListaDeModelos {
            hecha_el: "2026-12-27T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![
                    partido(&["Q4/p-00001-of-00002.gguf", "Q4/p-00002-of-00002.gguf"]),
                    fichero("b-Q8_0.gguf", Some("ab"), Some(5)),
                ],
            )],
        };
        assert_eq!(leer(&escribir(&lista).unwrap()).unwrap(), lista);
    }

    /// Hasta la 1.7.1, `partes` era cuántas.
    #[test]
    fn una_tabla_de_una_version_anterior_se_lee_y_dice_que_le_falta_el_detalle() {
        let antigua = |partes: &str| {
            format!(
                "hecha_el = \"2026-12-20T20:00:00\"\n[[modelo]]\nrepositorio = \"a/b\"\n\
                 modelo_base = \"a/b\"\n[[modelo.fichero]]\nnombre = \"p-00001-of-00003.gguf\"\n\
                 cuantizacion = \"Q4_K_M\"\ntamano = 7\n{partes}"
            )
        };
        let con_partes = &leer(&antigua("partes = 3\n")).unwrap().modelos[0];
        assert_eq!(
            con_partes.ficheros[0].en_ficheros(),
            EnFicheros::SinDetalle(3)
        );
        assert!(con_partes.sin_el_detalle_de_las_partes());
        let entero = &leer(&antigua("")).unwrap().modelos[0];
        assert_eq!(entero.ficheros[0].en_ficheros(), EnFicheros::Uno);
        assert!(!entero.sin_el_detalle_de_las_partes());
    }

    #[test]
    fn un_partido_solo_vale_con_todas_sus_partes_y_solo_entonces_tiene_huella() {
        let completo = partido(&["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"]);
        assert!(matches!(completo.en_ficheros(), EnFicheros::Partido(partes) if partes.len() == 2));
        assert_eq!(completo.tamano, Some(2));
        assert_eq!(
            completo.huella_sha256,
            Some(huella_del_conjunto(&[
                format!("{:064x}", 1),
                format!("{:064x}", 2)
            ]))
        );
        let casos: [(&[&str], &str); 3] = [
            (&["p-00001-of-00002.gguf"], "falta la parte 2 de 2"),
            (&["p-00002-of-00002.gguf"], "falta la parte 1 de 2"),
            (
                &["p-00001-of-00002.gguf", "q-00002-of-00002.gguf"],
                "no son de un mismo modelo",
            ),
        ];
        for (nombres, dice) in casos {
            let incompleto = partido(nombres);
            assert_eq!(incompleto.huella_sha256, None, "{nombres:?}");
            assert_eq!(incompleto.nombre, nombres[0]);
            match incompleto.en_ficheros() {
                EnFicheros::Incompleto(que) => assert!(que.contains(dice), "{que}"),
                otro => panic!("{nombres:?}: {otro:?}"),
            }
        }
    }

    #[test]
    fn sin_la_huella_o_el_tamano_de_una_parte_no_se_inventan_los_del_modelo() {
        let parte = |numero: u8, tamano, huella: Option<&str>| FicheroDelRepositorio {
            nombre: format!("p-0000{numero}-of-00002.gguf"),
            tamano,
            huella_sha256: huella.map(str::to_string),
        };
        let partes = vec![parte(1, Some(1), Some("aa")), parte(2, None, None)];
        let guardado = FicheroGuardado::partido(partes, "Q4_K_M").unwrap();
        assert_eq!((guardado.tamano, guardado.huella_sha256), (None, None));
    }

    #[test]
    fn una_lista_que_no_se_entiende_es_un_error() {
        assert!(leer("modelo = 3").is_err());
    }
}
