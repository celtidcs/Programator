//! Cuándo no se puede decidir sobre un modelo. Puro.
//!
//! La regla, para todas las categorías y todos los motivos: un modelo solo se retira o se cambia por
//! otro si se ha comparado con el ganador en cada categoría en que tiene nota, y en las que no la
//! tiene tampoco la tiene ninguno de los que le ganan. Si no, puede ser mejor que ellos.

use super::comparables::{se_evaluo_en, Diferencia};
use super::propuesta::{tiene_nota, Categoria, Comparacion, Ganador};
use crate::registro::modelo::EntradaDeModelo;

/// Una categoría en la que no se ha podido comparar un modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duda {
    pub modelo: String,
    pub categoria: Categoria,
    pub porque: PorQue,
}

/// Por qué no se ha podido comparar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PorQue {
    /// Su nota sale de otros encargos o semillas.
    DeOtrosEncargos,
    /// Su código no se puntuó como el de los demás.
    PuntuadoDeOtraForma,
    /// No tiene nota, y alguno de los que le ganan sí.
    SinNota,
}

/// Las categorías en que `modelo` no se ha comparado. Con alguna, ni se retira ni se cambia por otro.
/// `sustituto` es el que se pondría en su sitio, si es el modelo en uso; `cuentan`, todos los que se
/// comparan.
pub(super) fn dudas_de(
    modelo: &EntradaDeModelo,
    comparacion: &Comparacion,
    sustituto: Option<&str>,
    cuentan: &[&EntradaDeModelo],
) -> Vec<Duda> {
    let le_ganan = los_que_le_ganan(modelo, comparacion, sustituto, cuentan);
    comparacion
        .ganadores
        .iter()
        .filter_map(|ganador| {
            Some(Duda {
                modelo: modelo.nombre.clone(),
                categoria: ganador.categoria,
                porque: por_que_no_se_compara(modelo, ganador, comparacion, &le_ganan)?,
            })
        })
        .collect()
}

/// Quienes ganan donde él tiene nota, y el que se pondría en su sitio.
fn los_que_le_ganan<'a>(
    modelo: &EntradaDeModelo,
    comparacion: &Comparacion,
    sustituto: Option<&str>,
    cuentan: &[&'a EntradaDeModelo],
) -> Vec<&'a EntradaDeModelo> {
    let nombres: Vec<&str> = comparacion
        .ganadores
        .iter()
        .filter(|g| tiene_nota(modelo, g.categoria))
        .filter_map(|g| Some(g.ganador.as_ref()?.nombre.as_str()))
        .chain(sustituto)
        .collect();
    cuentan
        .iter()
        .copied()
        .filter(|e| nombres.contains(&e.nombre.as_str()))
        .collect()
}

fn por_que_no_se_compara(
    modelo: &EntradaDeModelo,
    de: &Ganador,
    comparacion: &Comparacion,
    le_ganan: &[&EntradaDeModelo],
) -> Option<PorQue> {
    let diferencia = comparacion
        .fuera
        .iter()
        .filter(|f| f.categoria == de.categoria)
        .flat_map(|f| &f.modelos)
        .find(|(nombre, _)| *nombre == modelo.nombre)
        .map(|(_, diferencia)| diferencia);
    if let Some(diferencia) = diferencia {
        return Some(match diferencia {
            Diferencia::CodigoDeOtraForma(_) => PorQue::PuntuadoDeOtraForma,
            Diferencia::NoSeSabe | Diferencia::Encargos { .. } => PorQue::DeOtrosEncargos,
        });
    }
    if tiene_nota(modelo, de.categoria) {
        // Con nota y sin ganador no se ha comparado con nadie, sea cual sea el motivo.
        return de.ganador.is_none().then_some(PorQue::PuntuadoDeOtraForma);
    }
    // Una nota que se midió y otra regla anula, como las del fichero limpio de un banco anterior a
    // la 1.4.0, no es una que falte.
    let alguno_la_tiene = le_ganan.iter().any(|e| tiene_nota(e, de.categoria));
    (alguno_la_tiene && !se_evaluo_en(modelo, de.categoria)).then_some(PorQue::SinNota)
}
