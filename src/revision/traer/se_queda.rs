//! Por qué un modelo entero se queda en la subcarpeta donde lo dejaron las versiones anteriores a la
//! 1.8.0 en vez de pasar a la carpeta de modelos.

use std::path::{Path, PathBuf};

use super::super::retirada::proteccion::{que_les_impide_irse, Impide};
use super::Entorno;

/// Un modelo que no se mueve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeQueda {
    /// Lo que se le pasa al motor: su primera parte.
    pub ruta: PathBuf,
    pub por_que: PorQueSeQueda,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PorQueSeQueda {
    LoBuscaLaConfiguracion {
        fichero: PathBuf,
    },
    /// Un enlace de la carpeta de modelos que dejaría de funcionar.
    LeLlevaUnEnlace {
        fichero: PathBuf,
        enlace: String,
    },
    /// Pesa lo mismo que `usado`, el modelo en uso o un enlace de la carpeta, y el disco no dice si son el
    /// mismo fichero visto por dos caminos.
    PuedeSerElQueSeUsa {
        fichero: PathBuf,
        usado: PathBuf,
    },
    /// No se ha podido mirar si algo lo usa ahí.
    NoSeSabe {
        fichero: PathBuf,
        causa: String,
    },
    /// En Windows, otro programa lo tiene abierto y no deja moverlo.
    LoTieneAbiertoOtro {
        fichero: PathBuf,
    },
    /// Lo mismo, y el disco tampoco admite un enlace con que compartirlo.
    AbiertoYSinEnlaces {
        fichero: PathBuf,
        causa: String,
    },
}

/// Qué se hace con un modelo entero que solo se queda porque otro programa lo tiene abierto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SiLoTienenAbierto {
    /// Vale donde está: quien lo ha pedido puede cerrar ese programa y repetir la orden.
    SeQueda,
    /// Se le da además su nombre en la carpeta de modelos, si se puede sin copiarlo.
    SeComparte,
}

/// Qué usa `fichero` donde está: el modelo de la configuración o un enlace de la carpeta. Si no se puede
/// saber, cuenta como que sí.
pub(super) fn quien_lo_usa(entorno: &Entorno, fichero: &Path) -> Option<PorQueSeQueda> {
    let impide = que_les_impide_irse(
        &[fichero.to_path_buf()],
        &entorno.ficheros_en_uso,
        &entorno.carpeta_de_modelos,
        entorno.ficha,
    )?;
    let fichero = fichero.to_path_buf();
    Some(match impide {
        Impide::LaConfiguracion { .. } => PorQueSeQueda::LoBuscaLaConfiguracion { fichero },
        Impide::Enlaces(enlaces) => PorQueSeQueda::LeLlevaUnEnlace {
            fichero,
            enlace: enlaces
                .into_iter()
                .next()
                .map(|(enlace, _)| enlace)
                .unwrap_or_default(),
        },
        Impide::SinMirar { ruta, causa } => PorQueSeQueda::NoSeSabe {
            fichero: ruta,
            causa: causa.to_string(),
        },
        Impide::PuedeSerOtro { usado, .. } => PorQueSeQueda::PuedeSerElQueSeUsa { fichero, usado },
        Impide::Fallo(fallo) => PorQueSeQueda::NoSeSabe {
            fichero,
            causa: fallo.to_string(),
        },
    })
}
