//! Las semillas de un encargo de código cuyas pruebas ocultas no llegaron a ejecutarse y llevan un 0.
//! No traen comprobaciones: sin contarlas aparte, un encargo con una de tres sin compilar diría que
//! superó todas y su nota no se entendería.

use super::{PuntuadaCon, ResultadoDeEncargo, ResultadoDeSemilla};

/// Por qué no se ejecutaron las pruebas de una semilla con un 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SinEjecutar {
    NoCompila,
    /// No entregó el fichero, o no a tiempo.
    NoEntrega,
    /// El motor se cayó con ella también al repetirla.
    TumbaElMotor,
}

/// Por qué no se ejecutaron las pruebas de `semilla`; `None` si se ejecutaron o no se puntuó con ellas.
pub(super) fn por_que_no_se_ejecuto(semilla: &ResultadoDeSemilla) -> Option<SinEjecutar> {
    match semilla.puntuada_con? {
        PuntuadaCon::PruebasOcultas if semilla.comprobaciones_total.is_none() => {
            Some(SinEjecutar::NoCompila)
        }
        PuntuadaCon::SinEntrega if semilla.caidas > 1 => Some(SinEjecutar::TumbaElMotor),
        PuntuadaCon::SinEntrega => Some(SinEjecutar::NoEntrega),
        PuntuadaCon::PruebasOcultas | PuntuadaCon::Rubrica => None,
    }
}

/// Cuántas de `semillas` no se ejecutaron por `motivo`.
pub(super) fn cuantas(semillas: &[&ResultadoDeSemilla], motivo: SinEjecutar) -> usize {
    semillas
        .iter()
        .filter(|semilla| por_que_no_se_ejecuto(semilla) == Some(motivo))
        .count()
}

/// Las comprobaciones que tenía cada semilla de `encargo`. Las de una sin ejecutar son las mismas que
/// las de las demás, porque salen de su ficha; si no se ejecutó ninguna, no se sabe.
pub(super) fn comprobaciones_pedidas(
    encargo: &ResultadoDeEncargo,
) -> impl Iterator<Item = Option<usize>> + '_ {
    let de_las_demas = encargo
        .semillas
        .iter()
        .filter_map(|semilla| semilla.comprobaciones_total)
        .max();
    encargo.semillas.iter().map(move |semilla| {
        semilla
            .comprobaciones_total
            .or_else(|| por_que_no_se_ejecuto(semilla).and(de_las_demas))
    })
}
