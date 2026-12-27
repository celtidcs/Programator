//! La denegación de una herramienta: el motivo que se le explica al modelo y su categoría.
//!
//! El motivo es texto para el modelo y puede llevar la ruta o el argumento que pidió: no sale del
//! arnés más que hacia él y hacia el canal. La categoría es una lista cerrada, sin nada del
//! encargo, y es lo único que va al registro técnico de la sesión, para saber por qué se denegó
//! sin nombrar nada del usuario ni de su trabajo: concedida o denegada, y el motivo como
//! enumeración.

use crate::error::Error;

/// Por qué se denegó una herramienta, sin nada de lo que pidió el modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoriaDeLaDenegacion {
    /// La herramienta no está en el repertorio, o no se reconoce la solicitud.
    FueraDelRepertorio,
    /// Su ficha la deniega siempre.
    Prohibida,
    /// Su ficha la tiene pendiente: hoy no la atiende nadie.
    Pendiente,
    /// Falta un argumento, no es del tipo que pide o no vale (un rango al revés).
    ArgumentoNoValido,
    /// La ruta pedida queda fuera de la carpeta de trabajo o de la de candidatos.
    FueraDeLaCarpeta,
    /// La ruta pedida no existe.
    NoEncontrado,
    /// Un error de entrada y salida, con su tipo.
    EntradaSalida(std::io::ErrorKind),
    /// El nombre de la propuesta está reservado.
    NombreReservado,
    /// No queda ningún nombre libre para la propuesta.
    SinNombreLibre,
    /// La verificación pedida no está en la lista blanca.
    FueraDeLaListaBlanca,
    /// Otro error de Programator, sin tipo de E/S.
    Otra,
}

impl CategoriaDeLaDenegacion {
    /// La categoría de un fallo de E/S: si no existe, [`Self::NoEncontrado`]; si no, su tipo.
    pub fn de_la_entrada_salida(fallo: &std::io::Error) -> Self {
        match fallo.kind() {
            std::io::ErrorKind::NotFound => Self::NoEncontrado,
            tipo => Self::EntradaSalida(tipo),
        }
    }

    /// La categoría de un error de Programator al resolver o usar una ruta.
    pub fn del_error(fallo: &Error) -> Self {
        match fallo {
            Error::FueraDeAmbito(_) => Self::FueraDeLaCarpeta,
            Error::NombreNoValido { .. } => Self::ArgumentoNoValido,
            Error::Lectura { causa, .. } | Error::Escritura { causa, .. } => {
                Self::de_la_entrada_salida(causa)
            }
            _ => Self::Otra,
        }
    }
}

/// Una denegación: el motivo para el modelo y su categoría. Se lee como su motivo (`Deref` a
/// `str`), que es lo que ve quien la recibe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denegacion {
    motivo: String,
    categoria: CategoriaDeLaDenegacion,
}

impl Denegacion {
    pub fn nueva(categoria: CategoriaDeLaDenegacion, motivo: String) -> Self {
        Self { motivo, categoria }
    }

    pub fn categoria(&self) -> CategoriaDeLaDenegacion {
        self.categoria
    }
}

impl std::ops::Deref for Denegacion {
    type Target = str;

    fn deref(&self) -> &str {
        &self.motivo
    }
}

impl std::fmt::Display for Denegacion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.motivo)
    }
}

impl PartialEq<&str> for Denegacion {
    fn eq(&self, otro: &&str) -> bool {
        self.motivo == *otro
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn la_categoria_de_un_error_dice_por_que_sin_la_ruta() {
        let lectura = |tipo| Error::Lectura {
            ruta: PathBuf::from("CENTINELA-RUTA"),
            causa: std::io::Error::from(tipo),
        };
        assert_eq!(
            CategoriaDeLaDenegacion::del_error(&lectura(std::io::ErrorKind::NotFound)),
            CategoriaDeLaDenegacion::NoEncontrado
        );
        assert_eq!(
            CategoriaDeLaDenegacion::del_error(&lectura(std::io::ErrorKind::PermissionDenied)),
            CategoriaDeLaDenegacion::EntradaSalida(std::io::ErrorKind::PermissionDenied)
        );
        assert_eq!(
            CategoriaDeLaDenegacion::del_error(&Error::FueraDeAmbito(PathBuf::from("x"))),
            CategoriaDeLaDenegacion::FueraDeLaCarpeta
        );
        assert_eq!(
            CategoriaDeLaDenegacion::del_error(&Error::Banco("x".into())),
            CategoriaDeLaDenegacion::Otra
        );
    }
}
