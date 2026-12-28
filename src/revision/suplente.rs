//! Quién hace el trabajo del modelo por defecto cuando falta su fichero. Puro.
//!
//! Lo usan el ciclo, al atender un encargo, y el cierre de la revisión, para que los dos elijan
//! siempre el mismo.

use std::cmp::Ordering;

use super::propuesta::{media_de_las_notas, proponer, sustituto, Entrada, Propuesta};
use crate::registro::modelo::EntradaDeModelo;

/// El modelo que ocupa el sitio del que falta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suplente {
    pub nombre: String,
    pub respaldo: Respaldo,
}

/// En qué se apoya la elección del suplente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Respaldo {
    /// Es el que más gana.
    Gana,
    /// Nadie gana nada, porque las notas no se han podido comparar: es provisional.
    SinComparar,
    /// No tiene ninguna nota que cuente, como el de una tanda cortada, que pudo cortarse porque ese
    /// modelo tumba el motor. Atiende si no hay otro, pero no se pone por defecto.
    SinNotas,
}

/// El suplente del modelo en uso de `entrada`, que no está.
pub fn suplente(entrada: &Entrada) -> Option<Suplente> {
    suplente_de(&proponer(entrada))
}

/// El que más gana de los presentes y, si nadie gana nada, el provisional.
pub(super) fn suplente_de(propuesta: &Propuesta) -> Option<Suplente> {
    let ganador = sustituto(&propuesta.se_quedan).map(|nombre| Suplente {
        nombre,
        respaldo: Respaldo::Gana,
    });
    ganador.or_else(|| propuesta.provisional.clone())
}

/// Entre modelos que no se pueden comparar: el de más encargos evaluados que se sepan; a igualdad,
/// el de mejor media; después, el nombre, para que sea siempre el mismo. Los que no tienen notas que
/// cuenten, como las de una tanda cortada, van los últimos: sirven antes que no atender.
pub(super) fn provisional(medidos: &[&EntradaDeModelo]) -> Option<Suplente> {
    medidos
        .iter()
        .min_by(|a, b| primero_el_mejor_conocido(a, b))
        .map(|modelo| Suplente {
            nombre: modelo.nombre.clone(),
            respaldo: match media_de_las_notas(modelo) {
                Some(_) => Respaldo::SinComparar,
                None => Respaldo::SinNotas,
            },
        })
}

fn primero_el_mejor_conocido(a: &EntradaDeModelo, b: &EntradaDeModelo) -> Ordering {
    let encargos = |e: &EntradaDeModelo| e.encargos_evaluados.as_ref().map_or(0, Vec::len);
    let (media_a, media_b) = (media_de_las_notas(a), media_de_las_notas(b));
    media_b
        .is_some()
        .cmp(&media_a.is_some())
        .then(encargos(b).cmp(&encargos(a)))
        .then(
            media_b
                .unwrap_or_default()
                .total_cmp(&media_a.unwrap_or_default()),
        )
        .then(a.nombre.cmp(&b.nombre))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::NotasDeFamilia;

    fn modelo(nombre: &str, nota: Option<f64>, encargos: Option<usize>) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.familias = NotasDeFamilia {
            criterio: nota,
            ..NotasDeFamilia::default()
        };
        e.clase.clear();
        e.encargos_evaluados = e
            .encargos_evaluados
            .zip(encargos)
            .map(|(todos, cuantos)| todos.into_iter().take(cuantos).collect());
        e
    }

    fn elegido(modelos: &[EntradaDeModelo]) -> Option<(String, Respaldo)> {
        let directo = provisional(&modelos.iter().collect::<Vec<_>>());
        let al_reves = provisional(&modelos.iter().rev().collect::<Vec<_>>());
        assert_eq!(directo, al_reves, "depende del orden del registro");
        directo.map(|suplente| (suplente.nombre, suplente.respaldo))
    }

    #[test]
    fn va_por_los_encargos_la_media_y_el_nombre_y_el_que_no_tiene_notas_el_ultimo() {
        let cortada = || modelo("a-cortada", None, None);
        let desconocido = || modelo("b-desconocido", Some(5.0), None);
        let flojo = || modelo("d-flojo", Some(1.0), Some(2));
        let bueno = || modelo("c-bueno", Some(2.0), Some(2));
        let igual = || modelo("e-igual", Some(2.0), Some(2));
        let largo = || modelo("f-largo", Some(1.0), Some(3));
        for (modelos, esperado) in [
            (vec![bueno(), largo()], "f-largo"),
            (vec![flojo(), bueno()], "c-bueno"),
            (vec![igual(), bueno()], "c-bueno"),
            (vec![desconocido(), flojo()], "d-flojo"),
            (vec![cortada(), desconocido()], "b-desconocido"),
            (vec![cortada()], "a-cortada"),
        ] {
            let respaldo = if esperado == "a-cortada" {
                Respaldo::SinNotas
            } else {
                Respaldo::SinComparar
            };
            assert_eq!(elegido(&modelos), Some((esperado.to_string(), respaldo)));
        }
        assert_eq!(elegido(&[]), None);
    }
}
