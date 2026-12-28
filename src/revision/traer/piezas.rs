//! Qué ficheros hay que tener para tener un modelo, y con qué nombre queda cada uno.
//!
//! Puro. Los nombres vienen de Hugging Face, a través de unas listas que además se pueden editar:
//! aquí se comprueban todos antes de que nadie los una a una carpeta, pida nada o escriba nada.

use super::super::mensajes;
use super::super::tabla::lista::{EnFicheros, FicheroGuardado, PartesGuardadas};
use crate::error::{Error, Resultado};
use crate::motor::fichero_de_modelo::con_extension;
use crate::motor::partes::{leer_parte, nombre_del_modelo, PRIMERA_PARTE};
use crate::plataforma::nombres::{comprobar_ruta_relativa, RutaRelativaNoValida, TramoNoValido};

/// En cuántos ficheros puede venir partido un modelo que se descarga. En partes de 2 GiB, mil son
/// 2 TiB, más que cualquier modelo publicado; un total mayor es un nombre mal puesto, y el formato
/// del nombre admite hasta 99 999.
pub(crate) const TOPE_DE_PARTES: usize = 1000;

/// Un fichero que se trae, con la huella y el tamaño que ya se saben.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pieza {
    /// Su nombre en el repositorio, con su subcarpeta si la tiene.
    pub en_el_sitio: String,
    /// Su nombre en la carpeta de modelos, sin carpetas.
    pub nombre: String,
    pub huella: String,
    pub tamano: u64,
}

impl Pieza {
    /// Si en su repositorio está en una subcarpeta.
    pub fn va_en_subcarpeta(&self) -> bool {
        self.en_el_sitio.contains('/')
    }
}

/// Un modelo que se trae entero, aunque esté en varios ficheros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModeloPedido {
    repositorio: String,
    primera: Pieza,
    demas: Vec<Pieza>,
}

impl ModeloPedido {
    /// El modelo `elegido` de `repositorio`, con todos sus nombres comprobados.
    pub fn nuevo(repositorio: &str, elegido: &FicheroGuardado) -> Resultado<Self> {
        let no_vale = |motivo: String| Err(Error::Revision(motivo));
        if anuncia_demasiadas(elegido) {
            return no_vale(mensajes::demasiadas_partes(&elegido.nombre, TOPE_DE_PARTES));
        }
        let ficheros = match elegido.en_ficheros() {
            EnFicheros::Uno if partes_que_anuncia(&elegido.nombre) > 1 => {
                return no_vale(mensajes::partido_sin_detalle(partes_que_anuncia(
                    &elegido.nombre,
                )));
            }
            EnFicheros::Uno => vec![(
                &elegido.nombre,
                elegido.tamano,
                elegido.huella_sha256.as_deref(),
            )],
            EnFicheros::Partido(partes) => partes
                .iter()
                .map(|p| (&p.nombre, p.tamano, p.huella_sha256.as_deref()))
                .collect(),
            EnFicheros::Incompleto(que_le_pasa) => {
                return no_vale(mensajes::partido_incompleto(&elegido.nombre, &que_le_pasa));
            }
            EnFicheros::SinDetalle(partes) => {
                return no_vale(mensajes::partido_sin_detalle(partes));
            }
        };
        let piezas = ficheros
            .into_iter()
            .map(|(en_el_sitio, tamano, huella)| pieza(repositorio, en_el_sitio, tamano, huella))
            .collect::<Resultado<Vec<Pieza>>>()?;
        if !cuadra_con_sus_partes(elegido) {
            return no_vale(mensajes::lista_que_no_cuadra(repositorio, &elegido.nombre));
        }
        let mut piezas = piezas.into_iter();
        match piezas.next() {
            Some(primera) => Ok(Self {
                repositorio: repositorio.to_string(),
                primera,
                demas: piezas.collect(),
            }),
            None => no_vale(mensajes::sin_huella_o_tamano(repositorio, &elegido.nombre)),
        }
    }

    /// El mismo modelo con otro nombre en la carpeta de modelos: el que ya tiene en el registro.
    pub fn con_el_nombre(mut self, nombre: &str) -> Result<Self, RutaRelativaNoValida> {
        for pieza in std::iter::once(&mut self.primera).chain(&mut self.demas) {
            let fichero = match leer_parte(&pieza.nombre) {
                Some(mut parte) if parte.total > PRIMERA_PARTE => {
                    parte.prefijo = nombre;
                    parte.nombre_de_la_parte(parte.numero)
                }
                _ => con_extension(nombre),
            };
            comprobar_el_nombre_en_modelos(&fichero)?;
            pieza.nombre = fichero;
        }
        Ok(self)
    }

    pub fn repositorio(&self) -> &str {
        &self.repositorio
    }

    /// La que se le pasa al motor.
    pub fn primera(&self) -> &Pieza {
        &self.primera
    }

    /// Todas, por orden.
    pub fn piezas(&self) -> impl Iterator<Item = &Pieza> {
        std::iter::once(&self.primera).chain(&self.demas)
    }

    pub fn cuantas(&self) -> usize {
        1 + self.demas.len()
    }
}

/// Por lo que dice el nombre o por lo que trae la lista.
fn anuncia_demasiadas(elegido: &FicheroGuardado) -> bool {
    let en_la_lista = match &elegido.partes {
        Some(PartesGuardadas::Detalle(partes)) => partes.len(),
        Some(PartesGuardadas::SinDetalle(cuantas)) => *cuantas,
        None => 0,
    };
    en_la_lista.max(partes_que_anuncia(&elegido.nombre)) > TOPE_DE_PARTES
}

/// Cuántas partes dice el nombre de un fichero que hay; 0 si no es el de una parte.
fn partes_que_anuncia(nombre: &str) -> usize {
    leer_parte(nombre).map_or(0, |parte| parte.total as usize)
}

/// Si la huella y el tamaño del conjunto son los que salen de sus partes. Una lista editada a medias
/// daría por bueno un modelo que no es el que dice.
fn cuadra_con_sus_partes(elegido: &FicheroGuardado) -> bool {
    let EnFicheros::Partido(partes) = elegido.en_ficheros() else {
        return true;
    };
    FicheroGuardado::partido(partes.to_vec(), &elegido.cuantizacion).is_some_and(|de_nuevo| {
        let iguales = |a: &Option<String>, b: &Option<String>| match (a, b) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        de_nuevo.nombre == elegido.nombre
            && de_nuevo.tamano.is_some()
            && de_nuevo.tamano == elegido.tamano
            && iguales(&de_nuevo.huella_sha256, &elegido.huella_sha256)
    })
}

fn pieza(
    repositorio: &str,
    en_el_sitio: &str,
    tamano: Option<u64>,
    huella: Option<&str>,
) -> Resultado<Pieza> {
    let nombre = nombre_en_modelos(en_el_sitio).map_err(|motivo| {
        Error::Revision(mensajes::nombre_de_fichero_no_valido(en_el_sitio, &motivo))
    })?;
    if nombre_del_modelo(nombre).is_none_or(str::is_empty) {
        return Err(Error::Revision(mensajes::no_es_el_nombre_de_un_modelo(
            en_el_sitio,
        )));
    }
    let (Some(huella), Some(tamano)) = (huella, tamano.filter(|t| *t > 0)) else {
        return Err(Error::Revision(mensajes::sin_huella_o_tamano(
            repositorio,
            en_el_sitio,
        )));
    };
    Ok(Pieza {
        en_el_sitio: en_el_sitio.to_string(),
        nombre: nombre.to_string(),
        huella: huella.to_string(),
        tamano,
    })
}

/// El nombre que tiene en la carpeta de modelos un fichero de un repositorio: el suyo, sin la
/// subcarpeta. Se comprueba la ruta entera, porque también se busca donde la dejaban las versiones
/// anteriores.
fn nombre_en_modelos(en_el_sitio: &str) -> Result<&str, RutaRelativaNoValida> {
    comprobar_ruta_relativa(en_el_sitio)?;
    // En Hugging Face es un carácter más del nombre; en Windows separaría carpetas.
    if en_el_sitio.contains('\\') {
        return Err(separador_en_el_nombre(en_el_sitio, '\\'));
    }
    let nombre = en_el_sitio.rsplit('/').next().unwrap_or_default();
    if nombre.is_empty() {
        return Err(RutaRelativaNoValida::Tramo(TramoNoValido::Vacio));
    }
    Ok(nombre)
}

/// Comprueba que `fichero` es un nombre suelto que vale en la carpeta de modelos.
pub(crate) fn comprobar_el_nombre_en_modelos(fichero: &str) -> Result<(), RutaRelativaNoValida> {
    if nombre_en_modelos(fichero)? != fichero {
        return Err(separador_en_el_nombre(fichero, '/'));
    }
    Ok(())
}

fn separador_en_el_nombre(nombre: &str, separador: char) -> RutaRelativaNoValida {
    RutaRelativaNoValida::Tramo(TramoNoValido::CaracterNoPermitido(
        nombre.to_string(),
        separador,
    ))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::catalogo::FicheroDelRepositorio;
    use crate::revision::tabla::lista::pruebas::{fichero, partido};

    fn nombres(pedido: &ModeloPedido) -> Vec<&str> {
        pedido.piezas().map(|p| p.nombre.as_str()).collect()
    }

    fn fallo(elegido: &FicheroGuardado) -> String {
        ModeloPedido::nuevo("a/b", elegido).unwrap_err().to_string()
    }

    #[test]
    fn todo_queda_sin_la_subcarpeta_del_repositorio() {
        let entero = fichero("Q4/m.gguf", Some("ab"), Some(5));
        let pedido = ModeloPedido::nuevo("a/b", &entero).unwrap();
        assert_eq!(nombres(&pedido), ["m.gguf"]);
        assert_eq!(pedido.primera().en_el_sitio, "Q4/m.gguf");
        let partido = partido(&["x/y/m-00001-of-00002.gguf", "x/y/m-00002-of-00002.gguf"]);
        let pedido = ModeloPedido::nuevo("a/b", &partido).unwrap();
        assert_eq!(
            nombres(&pedido),
            ["m-00001-of-00002.gguf", "m-00002-of-00002.gguf"]
        );
        assert_eq!(pedido.cuantas(), 2);
        let sitio: Vec<&str> = pedido.piezas().map(|p| p.en_el_sitio.as_str()).collect();
        assert_eq!(sitio[1], "x/y/m-00002-of-00002.gguf");
    }

    /// Los nombres los elige quien publica: ninguno puede sacar lo que se escribe de su carpeta ni
    /// valer una cosa en un sistema y otra en otro.
    #[test]
    fn un_nombre_que_no_vale_se_rechaza_en_un_entero_y_en_un_partido() {
        for carpeta in [
            "../../",
            "../",
            "x/../../",
            "/",
            "/etc/",
            "\\\\servidor\\x\\",
            "C:/",
            "C:",
            "a\\",
            "NUL/",
            "x./",
            "x /",
            "a:b/",
            "x\u{0}/",
        ] {
            let entero = fichero(&format!("{carpeta}m.gguf"), Some("ab"), Some(5));
            assert!(fallo(&entero).contains("no se descarga"), "{carpeta:?}");
            let partes = [1, 2].map(|n| format!("{carpeta}m-0000{n}-of-00002.gguf"));
            let partido = partido(&[&partes[0], &partes[1]]);
            assert!(fallo(&partido).contains("no se descarga"), "{carpeta:?}");
        }
        for nombre in [
            "NUL.gguf",
            "com1.gguf",
            "m?.gguf",
            "m.gguf ",
            "m.bin",
            ".gguf",
            "x/",
        ] {
            let entero = fichero(nombre, Some("ab"), Some(5));
            assert!(fallo(&entero).contains("no se descarga"), "{nombre:?}");
        }
        for prefijo in ["NUL.", "a\\b", "a:b", "a|b"] {
            let partes = [1, 2].map(|n| format!("{prefijo}-0000{n}-of-00002.gguf"));
            let partido = partido(&[&partes[0], &partes[1]]);
            assert!(fallo(&partido).contains("no se descarga"), "{prefijo:?}");
        }
    }

    #[test]
    fn sin_todas_las_partes_o_con_demasiadas_no_se_pide() {
        let falta = partido(&["m-00001-of-00002.gguf"]);
        assert!(fallo(&falta).contains("falta la parte 2 de 2"));
        let anuncia = |total: usize| partido(&[&format!("m-00001-of-{total:05}.gguf")]);
        assert!(fallo(&anuncia(TOPE_DE_PARTES)).contains("faltan las partes"));
        assert!(fallo(&anuncia(TOPE_DE_PARTES + 1)).contains("1000"));
        let mut antigua = fichero("m-00001-of-00003.gguf", None, Some(5));
        antigua.partes = Some(PartesGuardadas::SinDetalle(3));
        assert!(fallo(&antigua).contains("--modelos"));
        // Una lista de otra versión, o editada, puede traer una parte suelta como si fuera un modelo.
        let suelta = fichero("m-00001-of-00003.gguf", Some("ab"), Some(5));
        assert!(fallo(&suelta).contains("partido en 3 ficheros"));
    }

    #[test]
    fn sin_huella_o_sin_tamano_de_alguna_parte_no_se_pide() {
        for sin in [0, 1] {
            let mut incompleto = partido(&["m-00001-of-00002.gguf", "m-00002-of-00002.gguf"]);
            if let Some(PartesGuardadas::Detalle(partes)) = &mut incompleto.partes {
                match sin {
                    0 => partes[1].tamano = None,
                    _ => partes[1].huella_sha256 = None,
                }
            }
            assert!(fallo(&incompleto).contains("no dio la huella o el tamaño"));
        }
        assert!(fallo(&fichero("m.gguf", Some("ab"), Some(0))).contains("el tamaño"));
    }

    /// La lista se puede editar: lo que dice del conjunto tiene que salir de sus partes.
    #[test]
    fn una_lista_que_no_cuadra_con_sus_partes_no_se_pide() {
        let bueno = partido(&["m-00001-of-00002.gguf", "m-00002-of-00002.gguf"]);
        let mut otra_huella = bueno.clone();
        otra_huella.huella_sha256 = Some("ab".into());
        let mut otro_tamano = bueno.clone();
        otro_tamano.tamano = Some(3);
        let mut otra_primera = bueno.clone();
        otra_primera.nombre = "n-00001-of-00002.gguf".into();
        for malo in [otra_huella, otro_tamano, otra_primera] {
            assert!(fallo(&malo).contains("no cuadra"), "{malo:?}");
        }
        let mut en_mayusculas = bueno;
        en_mayusculas.huella_sha256 = en_mayusculas.huella_sha256.map(|h| h.to_uppercase());
        assert!(ModeloPedido::nuevo("a/b", &en_mayusculas).is_ok());
    }

    #[test]
    fn con_el_nombre_del_registro_cambian_todas_las_partes() {
        let partido = partido(&["x/m-00001-of-00002.gguf", "x/m-00002-of-00002.gguf"]);
        let pedido = ModeloPedido::nuevo("a/b", &partido).unwrap();
        let otro = pedido.clone().con_el_nombre("Mi.Modelo").unwrap();
        assert_eq!(
            nombres(&otro),
            [
                "Mi.Modelo-00001-of-00002.gguf",
                "Mi.Modelo-00002-of-00002.gguf"
            ]
        );
        assert_eq!(otro.primera().en_el_sitio, "x/m-00001-of-00002.gguf");
        for malo in ["../fuera", "a/b", "a\\b", "NUL.x"] {
            assert!(pedido.clone().con_el_nombre(malo).is_err(), "{malo}");
        }
        // De una sola parte es un entero, y así se conoce en el registro.
        let solo = fichero("m-00001-of-00001.gguf", Some("ab"), Some(5));
        let solo = ModeloPedido::nuevo("a/b", &solo).unwrap();
        assert_eq!(nombres(&solo.con_el_nombre("m").unwrap()), ["m.gguf"]);
    }

    /// Los tamaños también los elige quien publica.
    #[test]
    fn unos_tamanos_que_no_se_pueden_sumar_no_se_piden() {
        let parte = |numero: u8| FicheroDelRepositorio {
            nombre: format!("m-0000{numero}-of-00002.gguf"),
            tamano: Some(u64::MAX),
            huella_sha256: Some("ab".into()),
        };
        let enorme = FicheroGuardado::partido(vec![parte(1), parte(2)], "Q4_K_M").unwrap();
        assert_eq!(enorme.tamano, None);
        assert!(ModeloPedido::nuevo("a/b", &enorme).is_err());
    }
}
