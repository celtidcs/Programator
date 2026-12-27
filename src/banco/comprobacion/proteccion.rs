//! Lo que el código del modelo no puede borrar ni renombrar de la carpeta de la comprobación.
//!
//! En Windows, el código va con integridad baja, y la carpeta de la comprobación llevaba entera la
//! etiqueta baja para que pudiera escribir en la suya. Con eso, renombraba también la carpeta de
//! cachés de la tanda, y las órdenes siguientes, las de las pruebas ocultas de las demás entregas
//! incluidas, no se podían lanzar. Ahora las carpetas comunes llevan la etiqueta media, solo
//! ellas ([`crate::aislamiento_windows::marcar_carpeta_de_integridad_media`]), y las de cada
//! entrega, la baja, heredable, para que el código escriba en ellas.
//!
//! En Linux no hace falta nada aquí: Landlock solo deja al código escribir en su carpeta y en sus
//! cachés, y no en las que las contienen.
//!
//! Tampoco puede leer lo que esperan las fichas ([`ocultar_lo_esperado`]).

use std::path::Path;

use crate::error::Resultado;

/// Qué carpeta se protege.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proteccion {
    /// Una común: la de la comprobación y las dos de cachés. El código no la borra, no la renombra
    /// ni crea o saca nada de ella.
    Comun,
    /// La de una entrega o una de sus cachés: el código escribe en ella.
    DeUnaEntrega,
}

impl Proteccion {
    /// Si el código del modelo escribe en la carpeta.
    pub fn la_escribe_el_codigo(self) -> bool {
        self == Self::DeUnaEntrega
    }
}

/// Protege `carpeta` como dice `proteccion`. En Windows, con su etiqueta de integridad: media,
/// solo para ella, en una común; baja y heredable en la de una entrega. En los demás sistemas no
/// hace nada.
pub fn proteger(carpeta: &Path, proteccion: Proteccion) -> Resultado<()> {
    #[cfg(windows)]
    {
        if proteccion.la_escribe_el_codigo() {
            crate::aislamiento_windows::marcar_carpeta_de_integridad_baja(carpeta)
        } else {
            crate::aislamiento_windows::marcar_carpeta_de_integridad_media(carpeta)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (carpeta, proteccion);
        Ok(())
    }
}

/// Deja `encargos` fuera del alcance del código del modelo: la carpeta de las fichas, con lo que
/// esperan sus pruebas, sus pruebas y sus referencias, o la de las entregas de una tanda. En Windows, con la etiqueta de integridad
/// media que impide leer ([`crate::aislamiento_windows::ocultar_a_la_integridad_baja`]): el bash de
/// Git, con el que van las órdenes de las fichas, corre con integridad baja fuera del AppContainer.
/// Lo que se copia de ahí a la carpeta de pruebas lo crea Programator, y lleva la etiqueta de su
/// destino. En Linux no hace nada: Landlock no deja al código leer la carpeta del banco.
pub fn ocultar_lo_esperado(encargos: &Path) -> Resultado<()> {
    #[cfg(windows)]
    {
        crate::aislamiento_windows::ocultar_a_la_integridad_baja(encargos)
    }
    #[cfg(not(windows))]
    {
        let _ = encargos;
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El código escribe en las de una entrega, no en las comunes.
    #[test]
    fn el_codigo_solo_escribe_en_las_de_una_entrega() {
        assert!(Proteccion::DeUnaEntrega.la_escribe_el_codigo());
        assert!(!Proteccion::Comun.la_escribe_el_codigo());
    }
}
