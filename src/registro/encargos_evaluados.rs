//! De qué encargos, y con qué semillas, sale cada nota del registro.
//!
//! Una media solo se compara con otra si las dos salen de los mismos encargos: con un banco más
//! corto, o sin un lenguaje instalado, sale de menos, y puede ser más alta sin que el modelo sea
//! mejor. Puro: no lee ni escribe nada.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::modelo::{CodigoPuntuadoCon, EntradaDeModelo};
use crate::banco::ficha::{forma_de_puntuar, ClaseDeUso, Familia, FormaDePuntuar};
use crate::banco::resultados::{EstadoDeNota, PuntuadaCon, ResultadoDeEncargo, ResultadoDeSemilla};

/// Un encargo que dio nota, y con qué semillas la dio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncargoEvaluado {
    pub id: String,
    pub familia: Familia,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clase: Option<ClaseDeUso>,
    pub semillas: Vec<i64>,
    /// Con qué se puntuó cada una de `semillas`, en su orden, si el encargo es de código. Sin él, no
    /// se sabe, y vale lo que diga la entrada de toda la tanda.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub puntuadas_con: Option<Vec<PuntuadaCon>>,
}

impl EncargoEvaluado {
    fn es_de_codigo(&self) -> bool {
        es_de_codigo(self.familia, self.clase)
    }
}

/// Si un encargo de esa familia y clase se puntúa ejecutando pruebas ocultas o, donde no se puede,
/// leyendo su código con la rúbrica.
pub(super) fn es_de_codigo(familia: Familia, clase: Option<ClaseDeUso>) -> bool {
    forma_de_puntuar(familia, clase) == Some(FormaDePuntuar::Comprobaciones)
}

/// Una pasada que dio nota: el encargo y la semilla.
pub type Pasada<'a> = (&'a str, i64);

/// Los encargos de una tanda que dieron nota. Los que se quedaron sin evaluar no están: la media se
/// hizo sin ellos.
pub fn encargos_evaluados(encargos: &[ResultadoDeEncargo]) -> Vec<EncargoEvaluado> {
    encargos
        .iter()
        .map(|encargo| {
            let con_nota = || {
                let evaluada = |s: &&ResultadoDeSemilla| s.estado == EstadoDeNota::Evaluada;
                encargo.semillas.iter().filter(evaluada)
            };
            EncargoEvaluado {
                id: encargo.id.clone(),
                familia: encargo.familia,
                clase: encargo.clase,
                semillas: con_nota().map(|s| s.semilla).collect(),
                puntuadas_con: es_de_codigo(encargo.familia, encargo.clase)
                    .then(|| con_nota().map(|s| s.puntuada_con).collect())
                    .flatten(),
            }
        })
        .filter(|encargo| !encargo.semillas.is_empty())
        .collect()
}

/// Las pasadas de los encargos que cumplen `cuenta`, sin orden ni repetidas.
pub fn pasadas_de(
    encargos: &[EncargoEvaluado],
    cuenta: impl Fn(&EncargoEvaluado) -> bool,
) -> BTreeSet<Pasada<'_>> {
    encargos
        .iter()
        .filter(|encargo| cuenta(encargo))
        .flat_map(|encargo| {
            encargo
                .semillas
                .iter()
                .map(|&semilla| (encargo.id.as_str(), semilla))
        })
        .collect()
}

/// Con qué se puntuó cada pasada de código de los encargos que cumplen `cuenta`; `None`, no se sabe.
pub fn formas_del_codigo(
    entrada: &EntradaDeModelo,
    cuenta: impl Fn(&EncargoEvaluado) -> bool,
) -> BTreeMap<Pasada<'_>, Option<PuntuadaCon>> {
    let de_toda_la_tanda = la_misma_en_todas(entrada.codigo_puntuado_con);
    entrada
        .encargos_evaluados
        .iter()
        .flatten()
        .filter(|encargo| encargo.es_de_codigo() && cuenta(encargo))
        .flat_map(|encargo| {
            encargo
                .semillas
                .iter()
                .enumerate()
                .map(move |(n, &semilla)| {
                    let forma = match &encargo.puntuadas_con {
                        Some(formas) => formas.get(n).copied(),
                        None => de_toda_la_tanda,
                    };
                    ((encargo.id.as_str(), semilla), forma)
                })
        })
        .collect()
}

/// La forma de cada pasada cuando solo se sabe la de toda la tanda. Mezclada no dice cuál es cuál.
fn la_misma_en_todas(forma: Option<CodigoPuntuadoCon>) -> Option<PuntuadaCon> {
    match forma? {
        CodigoPuntuadoCon::PruebasOcultas => Some(PuntuadaCon::PruebasOcultas),
        CodigoPuntuadoCon::Rubrica => Some(PuntuadaCon::Rubrica),
        CodigoPuntuadoCon::SinEntregas => Some(PuntuadaCon::SinEntrega),
        CodigoPuntuadoCon::Mixto => None,
    }
}

/// Si la tanda se puntuó de dos formas y sus encargos no dicen cuál fue la de cada uno.
pub(super) fn falta_saber_las_formas(
    encargos: &[EncargoEvaluado],
    codigo: Option<CodigoPuntuadoCon>,
) -> bool {
    codigo == Some(CodigoPuntuadoCon::Mixto)
        && encargos
            .iter()
            .any(|encargo| encargo.es_de_codigo() && encargo.puntuadas_con.is_none())
}

/// Los mismos encargos sin decir con qué se puntuó cada uno.
pub(super) fn sin_las_formas(encargos: &[EncargoEvaluado]) -> Vec<EncargoEvaluado> {
    encargos
        .iter()
        .map(|encargo| EncargoEvaluado {
            puntuadas_con: None,
            ..encargo.clone()
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::banco::resultados::pruebas::tanda_de_ejemplo;

    /// Un encargo de cada familia y uno de cada clase de uso, con las mismas semillas.
    pub(crate) fn de_todas_las_categorias(semillas: &[i64]) -> Vec<EncargoEvaluado> {
        let encargo = |id: &str, familia, clase| EncargoEvaluado {
            id: id.into(),
            familia,
            clase,
            semillas: semillas.to_vec(),
            puntuadas_con: None,
        };
        let uso = |id, clase| encargo(id, Familia::Uso, Some(clase));
        vec![
            encargo("E01", Familia::Criterio, None),
            encargo("E03", Familia::Oficio, None),
            uso("U01", ClaseDeUso::Formas),
            uso("U02", ClaseDeUso::Validaciones),
            uso("U03", ClaseDeUso::FuncionAcotada),
            uso("U04", ClaseDeUso::Diagnostico),
            uso("U05", ClaseDeUso::FicheroLimpio),
        ]
    }

    /// Lo dice cada semilla de código con nota. Si alguna no lo dice, no se sabe la del encargo.
    #[test]
    fn se_guarda_con_que_se_puntuo_cada_semilla_de_codigo() {
        let mut encargos = tanda_de_ejemplo().encargos;
        encargos.retain(|e| es_de_codigo(e.familia, e.clase) && e.semillas.len() == 2);
        encargos.truncate(1);
        let formas = |primera, segunda, estado| {
            let mut encargos = encargos.clone();
            let semillas = &mut encargos[0].semillas;
            (semillas[0].puntuada_con, semillas[1].puntuada_con) = (primera, segunda);
            semillas[0].estado = EstadoDeNota::Evaluada;
            semillas[1].estado = estado;
            encargos_evaluados(&encargos)[0].puntuadas_con.clone()
        };
        let (rubrica, pruebas) = (PuntuadaCon::Rubrica, PuntuadaCon::PruebasOcultas);
        let (si, no) = (EstadoDeNota::Evaluada, EstadoDeNota::NoEvaluado);
        assert_eq!(
            formas(Some(rubrica), Some(pruebas), si),
            Some(vec![rubrica, pruebas])
        );
        assert_eq!(formas(Some(rubrica), None, no), Some(vec![rubrica]));
        assert_eq!(formas(Some(rubrica), None, si), None);
    }

    #[test]
    fn cada_semilla_de_codigo_tiene_su_forma() {
        let mut entrada = crate::registro::modelo::pruebas::entrada_de_ejemplo();
        let mut encargos = de_todas_las_categorias(&[1, 2]);
        encargos.retain(|encargo| encargo.familia == Familia::Oficio);
        let (rubrica, pruebas) = (PuntuadaCon::Rubrica, PuntuadaCon::PruebasOcultas);
        encargos[0].puntuadas_con = Some(vec![rubrica, pruebas]);
        entrada.encargos_evaluados = Some(encargos);
        let formas = formas_del_codigo(&entrada, |_| true);
        assert_eq!(
            Vec::from_iter(formas),
            [(("E03", 1), Some(rubrica)), (("E03", 2), Some(pruebas))]
        );
    }

    /// Lo que no se evaluó no da nota, así que no se cuenta entre lo que la dio.
    #[test]
    fn solo_cuentan_las_semillas_que_dieron_nota() {
        let mut encargos = tanda_de_ejemplo().encargos;
        for semilla in encargos.iter_mut().flat_map(|e| e.semillas.iter_mut()) {
            semilla.estado = EstadoDeNota::Evaluada;
        }
        let todos = encargos_evaluados(&encargos);
        assert_eq!(todos.len(), encargos.len());

        let con_dos = encargos.iter().position(|e| e.semillas.len() == 2).unwrap();
        encargos[con_dos].semillas[0].estado = EstadoDeNota::NoEvaluado;
        let una_menos = encargos_evaluados(&encargos);
        assert_eq!(una_menos[con_dos].semillas.len(), 1);

        encargos[con_dos].semillas[1].estado = EstadoDeNota::NoEvaluado;
        let sin_el = encargos_evaluados(&encargos);
        assert_eq!(sin_el.len(), todos.len() - 1);
        assert!(sin_el.iter().all(|e| e.id != encargos[con_dos].id));
    }
}
