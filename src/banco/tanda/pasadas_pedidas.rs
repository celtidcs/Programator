//! Cuántas pasadas se le pidieron a una tanda: con menos hechas, está incompleta y no se compara.
//!
//! Desde la 1.8.0 lo guarda la propia tanda. A las de antes se les cuentan las del banco de ahora,
//! que puede haber cambiado. Solo decide si la tanda no terminó todas sus semillas o se pasó con una
//! sola (`ResultadosDeTanda::incompleta`): si entonces el banco ha crecido, una entera se toma por
//! incompleta. Es preferible a comparar las medias de una cortada con las de otras enteras.

use std::path::Path;

use super::carga_del_banco::carpeta_del_banco;
use super::CARPETA_DE_ENCARGOS;
use crate::banco::ficha::cargar_encargos;
use crate::banco::resultados::DatosDeTanda;

/// Las pasadas de un banco: cada encargo con cada semilla.
pub(super) fn pasadas_del_banco(encargos: usize, semillas: &[i64]) -> usize {
    encargos * semillas.len()
}

/// A una tanda que no guardó cuántas se pidieron, le pone las que pide ahora el banco en que está.
/// Si el banco no se puede leer, no le pone nada y sigue sin saberse.
pub(in crate::banco) fn poner_las_del_banco(datos: &mut DatosDeTanda, carpeta_de_la_tanda: &Path) {
    if datos.pasadas_pedidas.is_some() {
        return;
    }
    // La carpeta puede venir escrita solo con su nombre, y el banco está dos por encima.
    datos.pasadas_segun_el_banco = std::path::absolute(carpeta_de_la_tanda)
        .ok()
        .and_then(|carpeta| carpeta_del_banco(&carpeta).ok())
        .and_then(|banco| cargar_encargos(&banco.join(CARPETA_DE_ENCARGOS)).ok())
        .map(|encargos| pasadas_del_banco(encargos.len(), &datos.semillas))
        .filter(|&pasadas| pasadas > 0);
}
