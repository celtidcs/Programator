//! De los modelos con la nota sacada de los mismos encargos, cuáles tienen el código puntuado igual.
//! Puro.
//!
//! Una nota de pruebas y una de rúbrica no son comparables, y de una que no se sabe no se puede decir.
//! Se mira pasada a pasada: un código puntuado de las dos formas se compara con otro que las reparte
//! igual. Una pasada sin entrega vale 0 de cualquier forma, y se compara con todas.

use std::collections::{BTreeMap, BTreeSet};

use super::{es_de, Diferencia};
use crate::banco::resultados::PuntuadaCon;
use crate::registro::encargos_evaluados::{formas_del_codigo, Pasada};
use crate::registro::modelo::EntradaDeModelo;
use crate::revision::propuesta::{Categoria, Excluida};

pub(super) enum Separados<'a> {
    Deciden {
        deciden: Vec<&'a EntradaDeModelo>,
        fuera: Vec<(String, Diferencia)>,
    },
    Nadie(Excluida),
}

/// Con quiénes se compara el modelo en uso o, si no está, el grupo más grande. No hay a quién dejar
/// fuera si el que está en uso no se compara con ninguno, ni si nadie se compara con otro o empatan
/// dos grupos: entonces no decide nadie.
pub(super) fn separar<'a>(
    categoria: Categoria,
    modelos: &[&'a EntradaDeModelo],
    en_uso: Option<&str>,
) -> Separados<'a> {
    let distintos = encargos_de_otra_forma(categoria, modelos);
    if distintos.is_empty() {
        return Separados::Deciden {
            deciden: modelos.to_vec(),
            fuera: Vec::new(),
        };
    }
    let Some(deciden) = los_que_deciden(categoria, modelos, en_uso) else {
        return Separados::Nadie(Excluida {
            categoria,
            formas: modelos
                .iter()
                .map(|e| (e.nombre.clone(), e.codigo_puntuado_con))
                .collect(),
            encargos: distintos.into_iter().map(str::to_string).collect(),
        });
    };
    let decide = |modelo: &EntradaDeModelo| deciden.iter().any(|d| std::ptr::eq(*d, modelo));
    let fuera = modelos
        .iter()
        .filter(|modelo| !decide(modelo))
        .map(|modelo| {
            let con_el: Vec<&EntradaDeModelo> = deciden.iter().chain([modelo]).copied().collect();
            let encargos = encargos_de_otra_forma(categoria, &con_el);
            let encargos = encargos.into_iter().map(str::to_string).collect();
            (
                modelo.nombre.clone(),
                Diferencia::CodigoDeOtraForma(encargos),
            )
        })
        .collect();
    Separados::Deciden { deciden, fuera }
}

/// Los encargos de la categoría cuyo código no se puntuó igual a todos esos modelos, o de los que de
/// alguno no se sabe.
pub fn encargos_de_otra_forma<'a>(
    categoria: Categoria,
    modelos: &[&'a EntradaDeModelo],
) -> BTreeSet<&'a str> {
    let mut formas: BTreeMap<Pasada, Vec<Option<PuntuadaCon>>> = BTreeMap::new();
    for &modelo in modelos {
        for (pasada, forma) in formas_del_codigo(modelo, |encargo| es_de(categoria, encargo)) {
            if forma != Some(PuntuadaCon::SinEntrega) {
                formas.entry(pasada).or_default().push(forma);
            }
        }
    }
    formas
        .into_iter()
        .filter(|(_, formas)| !es_la_misma(formas))
        .map(|((id, _), _)| id)
        .collect()
}

/// La de uno solo vale aunque no se sepa: no hay otra con la que se confunda.
fn es_la_misma(formas: &[Option<PuntuadaCon>]) -> bool {
    match formas {
        [] | [_] => true,
        [primera, demas @ ..] => primera.is_some() && demas.iter().all(|forma| forma == primera),
    }
}

fn los_que_deciden<'a>(
    categoria: Categoria,
    modelos: &[&'a EntradaDeModelo],
    en_uso: Option<&str>,
) -> Option<Vec<&'a EntradaDeModelo>> {
    let el_en_uso = |m: &EntradaDeModelo| en_uso == Some(m.nombre.as_str());
    let esta_el_en_uso = modelos.iter().any(|m| el_en_uso(m));
    let mut grupos: Vec<Vec<&EntradaDeModelo>> = Vec::new();
    for semilla in modelos {
        let grupo = grupo_de(categoria, semilla, modelos);
        let cuenta = grupo.len() > 1 && (!esta_el_en_uso || grupo.iter().any(|m| el_en_uso(m)));
        if cuenta && !grupos.contains(&grupo) {
            grupos.push(grupo);
        }
    }
    let mayor = grupos.iter().map(Vec::len).max()?;
    grupos.retain(|grupo| grupo.len() == mayor);
    let elegido = grupos.pop()?;
    grupos.is_empty().then_some(elegido)
}

/// Un grupo con `semilla` en el que todos se comparan con todos, en el orden de `modelos`. El que no
/// entregó en alguna pasada va detrás: se compara con más, y podría meterse en medio de dos que no se
/// comparan entre sí. Al final el nombre, para que no dependa del orden del registro.
fn grupo_de<'a>(
    categoria: Categoria,
    semilla: &'a EntradaDeModelo,
    modelos: &[&'a EntradaDeModelo],
) -> Vec<&'a EntradaDeModelo> {
    let sin_entrega = |modelo: &EntradaDeModelo| {
        formas_del_codigo(modelo, |encargo| es_de(categoria, encargo))
            .values()
            .filter(|forma| **forma == Some(PuntuadaCon::SinEntrega))
            .count()
    };
    let mut por_probar = modelos.to_vec();
    por_probar.retain(|m| !std::ptr::eq(*m, semilla));
    por_probar.sort_by(|a, b| {
        let primero = sin_entrega(a).cmp(&sin_entrega(b));
        primero.then(a.nombre.cmp(&b.nombre))
    });
    let mut grupo = vec![semilla];
    for modelo in por_probar {
        grupo.push(modelo);
        if !encargos_de_otra_forma(categoria, &grupo).is_empty() {
            grupo.pop();
        }
    }
    modelos
        .iter()
        .copied()
        .filter(|m| grupo.iter().any(|g| std::ptr::eq(*g, *m)))
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::ficha::Familia;
    use crate::registro::encargos_evaluados::pruebas::de_todas_las_categorias;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::CodigoPuntuadoCon;

    /// Con el código de tres pasadas: `P`, con las pruebas; `R`, con la rúbrica, y `-`, sin entrega.
    fn modelo(nombre: &str, formas: &str) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::Mixto);
        let mut encargos = de_todas_las_categorias(&[1, 2, 3]);
        encargos.retain(|encargo| encargo.familia == Familia::Oficio);
        let formas = formas.chars().map(|forma| match forma {
            'P' => PuntuadaCon::PruebasOcultas,
            'R' => PuntuadaCon::Rubrica,
            _ => PuntuadaCon::SinEntrega,
        });
        encargos[0].puntuadas_con = Some(formas.collect());
        e.encargos_evaluados = Some(encargos);
        e
    }

    /// Los que no entregaron casi nada se comparan con casi todos. Si entraran antes en un grupo, por
    /// su nombre o por ir delante en el registro, dejarían fuera a los que sí se comparan entre sí.
    #[test]
    fn el_grupo_mas_grande_no_lo_deshacen_los_que_casi_no_entregaron() {
        let mut modelos = [
            modelo("a", "R--"),
            modelo("b", "-R-"),
            modelo("c", "--R"),
            modelo("w", "-PP"),
            modelo("x", "P-P"),
            modelo("y", "PP-"),
            modelo("z", "-P-"),
        ];
        for _ in 0..2 {
            let todos: Vec<&EntradaDeModelo> = modelos.iter().collect();
            let Separados::Deciden { deciden, .. } =
                separar(Categoria::Familia(Familia::Oficio), &todos, None)
            else {
                panic!("tenía que decidir un grupo");
            };
            let mut nombres: Vec<&str> = deciden.iter().map(|m| m.nombre.as_str()).collect();
            nombres.sort_unstable();
            assert_eq!(nombres, ["w", "x", "y", "z"]);
            modelos.reverse();
        }
    }
}
