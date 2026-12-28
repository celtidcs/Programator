//! Qué modelos se comparan entre sí en una categoría: los que sacaron la nota de los mismos
//! encargos y semillas, con el código puntuado igual ([`por_forma`]). Puro.
//!
//! Los que quedan fuera no ganan ni pierden, y se dice por qué. Uno medido con un banco más corto, o
//! con el código puntuado de otra forma, no quita la elección que ya había entre los demás.

pub mod por_forma;
pub mod texto;

use std::collections::BTreeSet;

use super::propuesta::{Categoria, Excluida};
use crate::registro::encargos_evaluados::{pasadas_de, EncargoEvaluado, Pasada};
use crate::registro::modelo::EntradaDeModelo;

/// Los modelos con nota en una categoría que no se comparan con los que la deciden.
#[derive(Debug, Clone, PartialEq)]
pub struct Fuera {
    pub categoria: Categoria,
    pub modelos: Vec<(String, Diferencia)>,
}

/// En qué se distinguen los encargos de un modelo de los de quienes deciden la categoría o, si no la
/// decide nadie, de los de todos juntos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diferencia {
    /// El registro no guarda de qué encargos sale su nota, y su tanda no está.
    NoSeSabe,
    Encargos {
        faltan: Vec<String>,
        sobran: Vec<String>,
    },
    /// Los encargos cuyo código no se puntuó como a los demás, o de los que no se sabe.
    CodigoDeOtraForma(Vec<String>),
}

/// Lo que se compara en una categoría y lo que no.
pub(super) struct Reparto<'a> {
    pub deciden: Vec<&'a EntradaDeModelo>,
    pub fuera: Option<Fuera>,
    /// Si no la gana nadie porque el código no se puntuó igual y no hay a quién dejar fuera.
    pub excluida: Option<Excluida>,
}

/// Modelos con la nota sacada de lo mismo. Los que no lo guardan van cada uno en el suyo.
struct Grupo<'a> {
    pasadas: Option<BTreeSet<Pasada<'a>>>,
    modelos: Vec<&'a EntradaDeModelo>,
}

impl Grupo<'_> {
    /// Cuántos encargos distintos y cuántas pasadas. Sin saberse, menos que ninguno que se sepa.
    fn tamano(&self) -> (usize, usize) {
        self.pasadas.as_ref().map_or((0, 0), |pasadas| {
            let encargos: BTreeSet<&str> = pasadas.iter().map(|(id, _)| *id).collect();
            (encargos.len(), pasadas.len())
        })
    }
}

/// Reparte los modelos con nota en `categoria`: primero por los encargos de que sale y después, entre
/// los que la deciden, por cómo se puntuó su código.
pub(super) fn repartir<'a>(
    categoria: Categoria,
    con_nota: &[&'a EntradaDeModelo],
    en_uso: Option<&str>,
) -> Reparto<'a> {
    let (de_los_mismos, mut modelos) = por_encargos(categoria, con_nota, en_uso);
    let (deciden, excluida) = match por_forma::separar(categoria, &de_los_mismos, en_uso) {
        por_forma::Separados::Deciden { deciden, fuera } => {
            modelos.extend(fuera);
            (deciden, None)
        }
        por_forma::Separados::Nadie(excluida) => (de_los_mismos, Some(excluida)),
    };
    Reparto {
        deciden,
        fuera: (!modelos.is_empty()).then_some(Fuera { categoria, modelos }),
        excluida,
    }
}

/// Los que deciden y los que se quedan fuera, por los encargos de que sale su nota. Decide el grupo
/// del modelo en uso; si no tiene nota en la categoría, el de más encargos y, a igualdad, el de más
/// pasadas; si empatan, nadie.
fn por_encargos<'a>(
    categoria: Categoria,
    con_nota: &[&'a EntradaDeModelo],
    en_uso: Option<&str>,
) -> (Vec<&'a EntradaDeModelo>, Vec<(String, Diferencia)>) {
    let mut grupos = agrupar(categoria, con_nota);
    let deciden = el_que_decide(&grupos, en_uso).map(|n| grupos.remove(n));
    let referencia = match &deciden {
        Some(grupo) => grupo.pasadas.clone(),
        None => Some(
            grupos
                .iter()
                .filter_map(|g| g.pasadas.clone())
                .flatten()
                .collect(),
        ),
    };
    let fuera = grupos
        .iter()
        .flat_map(|grupo| {
            let diferencia = diferencia(grupo.pasadas.as_ref(), referencia.as_ref());
            grupo
                .modelos
                .iter()
                .map(move |modelo| (modelo.nombre.clone(), diferencia.clone()))
        })
        .collect();
    (deciden.map(|g| g.modelos).unwrap_or_default(), fuera)
}

fn agrupar<'a>(categoria: Categoria, con_nota: &[&'a EntradaDeModelo]) -> Vec<Grupo<'a>> {
    let mut grupos: Vec<Grupo> = Vec::new();
    for modelo in con_nota {
        let pasadas = modelo
            .encargos_evaluados
            .as_deref()
            .map(|encargos| pasadas_de(encargos, |encargo| es_de(categoria, encargo)));
        let el_suyo = grupos
            .iter_mut()
            .find(|grupo| pasadas.is_some() && grupo.pasadas == pasadas);
        match el_suyo {
            Some(grupo) => grupo.modelos.push(modelo),
            None => grupos.push(Grupo {
                pasadas,
                modelos: vec![modelo],
            }),
        }
    }
    grupos
}

/// Si se sabe que el modelo dio nota en algún encargo de la categoría.
pub(super) fn se_evaluo_en(modelo: &EntradaDeModelo, categoria: Categoria) -> bool {
    modelo
        .encargos_evaluados
        .iter()
        .flatten()
        .any(|encargo| es_de(categoria, encargo))
}

/// Si la nota de la categoría cuenta con ese encargo.
pub(super) fn es_de(categoria: Categoria, encargo: &EncargoEvaluado) -> bool {
    match categoria {
        Categoria::Clase(fila) => encargo.clase.is_some_and(|c| fila.clases().contains(&c)),
        Categoria::Familia(familia) => encargo.familia == familia,
    }
}

fn el_que_decide(grupos: &[Grupo], en_uso: Option<&str>) -> Option<usize> {
    let es_el_suyo =
        |grupo: &Grupo| en_uso.is_some_and(|uso| grupo.modelos.iter().any(|m| m.nombre == uso));
    if let Some(suyo) = grupos.iter().position(es_el_suyo) {
        return Some(suyo);
    }
    let mayor = grupos.iter().map(Grupo::tamano).max()?;
    let mut los_mayores = grupos
        .iter()
        .enumerate()
        .filter(|(_, grupo)| grupo.tamano() == mayor)
        .map(|(n, _)| n);
    let primero = los_mayores.next();
    primero.filter(|_| los_mayores.next().is_none())
}

fn diferencia(
    suyas: Option<&BTreeSet<Pasada>>,
    referencia: Option<&BTreeSet<Pasada>>,
) -> Diferencia {
    let Some(suyas) = suyas else {
        return Diferencia::NoSeSabe;
    };
    let nada = BTreeSet::new();
    let referencia = referencia.unwrap_or(&nada);
    let encargos = |de: &BTreeSet<Pasada>, sin: &BTreeSet<Pasada>| -> Vec<String> {
        let ids: BTreeSet<&str> = de.difference(sin).map(|(id, _)| *id).collect();
        ids.into_iter().map(str::to_string).collect()
    };
    Diferencia::Encargos {
        faltan: encargos(referencia, suyas),
        sobran: encargos(suyas, referencia),
    }
}
