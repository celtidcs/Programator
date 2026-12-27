//! El turno para tocar el motor y sus descargas: uno solo a la vez por carpeta de las herramientas.
//!
//! Dos Programator con la misma carpeta (el mismo abierto dos veces, o dos versiones que la
//! comparten) podían bajar la misma compilación en la misma carpeta, borrar la que el otro estaba
//! comprobando o vaciar la anterior recién guardada. Con el cerrojo de la carpeta
//! ([`crate::cerrojo`]), quien adopta, quien descarga y quien vuelve atrás se esperan: el que no lo
//! consigue no toca nada, lo dice, y Programator arranca igual. La 1.6.0 publicada no lo conoce.

use std::path::Path;

use super::mensajes;
use crate::cerrojo::{CerrojoDeCarpeta, FalloDelCerrojo};
use crate::error::{Error, Resultado};

/// El fichero de la carpeta de las herramientas sobre el que se toma el cerrojo en Windows.
pub(super) const FICHERO_DEL_CERROJO: &str = ".cerrojo-del-motor";

/// Toma el turno sobre `herramientas`; se suelta al soltar el valor.
///
/// Errores: [`Error::PuestaAlDiaDelMotor`], que dice si lo tiene otro Programator o por qué no se
/// pudo tomar.
pub(super) fn tomar(herramientas: &Path) -> Resultado<CerrojoDeCarpeta> {
    CerrojoDeCarpeta::tomar(herramientas, FICHERO_DEL_CERROJO).map_err(|fallo| {
        Error::PuestaAlDiaDelMotor(match fallo {
            FalloDelCerrojo::Ocupado { .. } => mensajes::turno_ocupado(herramientas),
            FalloDelCerrojo::NoSePudo(causa) => mensajes::turno_imposible(&causa),
        })
    })
}
