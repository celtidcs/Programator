//! Qué modelos hay que medir para decidir sobre los que no se han podido comparar, y cómo. Puro.
//!
//! De cada duda se miran el modelo y los que deciden la categoría, y se nombra al que se aparta: del
//! banco de ahora, si la nota sale de otros encargos, o de las pruebas ocultas, si el código no se
//! puntuó igual. A los demás no les hace falta volver a medirse.

pub mod en_el_disco;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::comparables::es_de;
use super::comparables::por_forma::encargos_de_otra_forma;
use super::dudas::{Duda, PorQue};
use super::propuesta::{que_cuentan, tiene_nota, Categoria, Entrada, Propuesta};
use crate::banco::resultados::PuntuadaCon;
use crate::registro::encargos_evaluados::{formas_del_codigo, pasadas_de, EncargoEvaluado, Pasada};
use crate::registro::modelo::EntradaDeModelo;

/// Un modelo que hay que medir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PorMedir {
    pub modelo: String,
    pub como: ComoSeMide,
}

/// De menos a más trabajo: el que por un motivo tiene que volver a pasar el banco no se ahorra nada
/// comprobando su tanda por otro.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ComoSeMide {
    /// Las respuestas de su tanda valen: basta con comprobar otra vez la de esa carpeta y anotarla.
    ComprobandoSuTanda(PathBuf),
    PasandoElBanco,
}

/// La tanda con que se midió un modelo, si sigue en su sitio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TandaGuardada {
    pub carpeta: PathBuf,
    /// Las pasadas que se hicieron y no se pudieron evaluar.
    pub sin_evaluar: BTreeSet<(String, i64)>,
}

/// Lo que se sabe del banco y de sus tandas.
pub struct LoQueHay<'a> {
    /// Lo que pide el banco de ahora. `None` si no se puede leer.
    pub banco: Option<Vec<EncargoEvaluado>>,
    pub su_tanda: &'a dyn Fn(&EntradaDeModelo) -> Option<TandaGuardada>,
}

/// Los que hay que medir para resolver las dudas de la propuesta, en el orden del registro.
pub fn que_medir(entrada: &Entrada, propuesta: &Propuesta, hay: &LoQueHay) -> Vec<PorMedir> {
    let mut cuentan = que_cuentan(entrada);
    // A los que se van a retirar ya se les ha comparado en todo.
    let se_retira =
        |e: &EntradaDeModelo| propuesta.para_retirar.iter().any(|r| r.nombre == e.nombre);
    cuentan.retain(|e| !se_retira(e));
    let mut por_modelo: BTreeMap<&str, ComoSeMide> = BTreeMap::new();
    for duda in &propuesta.dudas {
        for (modelo, como) in de_una_duda(duda, &cuentan, propuesta, hay) {
            let antes = por_modelo.remove(modelo);
            por_modelo.insert(modelo, antes.max(Some(como.clone())).unwrap_or(como));
        }
    }
    cuentan
        .iter()
        .filter_map(|e| {
            Some(PorMedir {
                modelo: e.nombre.clone(),
                como: por_modelo.remove(e.nombre.as_str())?,
            })
        })
        .collect()
}

fn de_una_duda<'a>(
    duda: &'a Duda,
    cuentan: &[&'a EntradaDeModelo],
    propuesta: &Propuesta,
    hay: &LoQueHay,
) -> Vec<(&'a str, ComoSeMide)> {
    let juntos = con_quien_se_compara(duda, cuentan, propuesta);
    let como = |modelo: &EntradaDeModelo| match duda.porque {
        PorQue::DeOtrosEncargos | PorQue::SinNota => frente_al_banco(modelo, duda.categoria, hay),
        PorQue::PuntuadoDeOtraForma => por_su_forma(modelo, duda.categoria, &juntos, hay),
    };
    let los_que_se_apartan: Vec<(&str, ComoSeMide)> = juntos
        .iter()
        .filter_map(|modelo| Some((modelo.nombre.as_str(), como(modelo)?)))
        .collect();
    if los_que_se_apartan.is_empty() {
        // Sin el banco delante no se sabe quién se aparta.
        return vec![(&duda.modelo, ComoSeMide::PasandoElBanco)];
    }
    los_que_se_apartan
}

/// El de la duda y los que deciden la categoría o, si no la decide nadie, todos los que tienen nota.
fn con_quien_se_compara<'a>(
    duda: &Duda,
    cuentan: &[&'a EntradaDeModelo],
    propuesta: &Propuesta,
) -> Vec<&'a EntradaDeModelo> {
    let fuera: Vec<&str> = propuesta
        .fuera
        .iter()
        .filter(|f| f.categoria == duda.categoria)
        .flat_map(|f| f.modelos.iter().map(|(nombre, _)| nombre.as_str()))
        .collect();
    let decide =
        |e: &EntradaDeModelo| tiene_nota(e, duda.categoria) && !fuera.contains(&e.nombre.as_str());
    let decide_alguien = cuentan.iter().any(|e| decide(e));
    cuentan
        .iter()
        .copied()
        .filter(|e| {
            let entra = if decide_alguien {
                decide(e)
            } else {
                tiene_nota(e, duda.categoria)
            };
            entra || e.nombre == duda.modelo
        })
        .collect()
}

/// `None` si su nota sale de lo que pide el banco de ahora, o si no se sabe lo que pide.
fn frente_al_banco(
    modelo: &EntradaDeModelo,
    categoria: Categoria,
    hay: &LoQueHay,
) -> Option<ComoSeMide> {
    let banco = hay.banco.as_deref()?;
    let Some(encargos) = modelo.encargos_evaluados.as_deref() else {
        return Some(ComoSeMide::PasandoElBanco);
    };
    let suyas = pasadas_de(encargos, |encargo| es_de(categoria, encargo));
    let pedidas = pasadas_de(banco, |encargo| es_de(categoria, encargo));
    if suyas == pedidas {
        return None;
    }
    let faltan: Vec<&Pasada> = pedidas.difference(&suyas).collect();
    let basta_con = |tanda: &TandaGuardada| {
        let evaluable = |(id, semilla): &Pasada| {
            let pasada = (id.to_string(), *semilla);
            tanda.sin_evaluar.contains(&pasada)
        };
        suyas.is_subset(&pedidas) && faltan.iter().all(|pasada| evaluable(pasada))
    };
    let tanda = (hay.su_tanda)(modelo).filter(basta_con);
    Some(con_su_tanda(tanda))
}

/// Al que no se le sabe la forma, primero: medido hoy, puede quedar como los demás. Si se saben todas,
/// a los que se leyó el código con la rúbrica, porque el de los otros ya se ejecutó.
fn por_su_forma(
    modelo: &EntradaDeModelo,
    categoria: Categoria,
    juntos: &[&EntradaDeModelo],
    hay: &LoQueHay,
) -> Option<ComoSeMide> {
    let distintos = encargos_de_otra_forma(categoria, juntos);
    let formas_de = |e: &EntradaDeModelo| -> BTreeSet<Option<PuntuadaCon>> {
        let en_duda = |encargo: &EncargoEvaluado| {
            es_de(categoria, encargo) && distintos.contains(encargo.id.as_str())
        };
        formas_del_codigo(e, en_duda).into_values().collect()
    };
    let suyas = formas_de(modelo);
    if suyas.contains(&None) {
        return Some(ComoSeMide::PasandoElBanco);
    }
    let falta_saber = juntos.iter().any(|e| formas_de(e).contains(&None));
    (!falta_saber && suyas.contains(&Some(PuntuadaCon::Rubrica)))
        .then(|| con_su_tanda((hay.su_tanda)(modelo)))
}

fn con_su_tanda(tanda: Option<TandaGuardada>) -> ComoSeMide {
    tanda.map_or(ComoSeMide::PasandoElBanco, |tanda| {
        ComoSeMide::ComprobandoSuTanda(tanda.carpeta)
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::ficha::Familia;
    use crate::registro::encargos_evaluados::pruebas::de_todas_las_categorias;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::{CodigoPuntuadoCon, NotasDeFamilia, Registro};
    use crate::revision::propuesta::{lo_carga_todo, proponer};
    use crate::revision::pruebas_comunes::TARJETA;

    const SEMILLAS: [i64; 2] = [1, 2];

    fn modelo(nombre: &str, nota: f64) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.tarjeta = TARJETA.into();
        e.tanda = format!("tanda-{nombre}");
        e.clase.clear();
        e.familias = NotasDeFamilia {
            oficio: Some(nota),
            criterio: Some(nota),
            uso: Some(nota),
        };
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::PruebasOcultas);
        e.encargos_evaluados = Some(de_todas_las_categorias(&SEMILLAS));
        e.retirado_el = None;
        e
    }

    fn con(mut e: EntradaDeModelo, cambio: impl Fn(&mut EntradaDeModelo)) -> EntradaDeModelo {
        cambio(&mut e);
        e
    }

    fn sin_el_oficio(e: &mut EntradaDeModelo) {
        e.familias.oficio = None;
        let encargos = e.encargos_evaluados.as_mut().unwrap();
        encargos.retain(|encargo| encargo.familia != Familia::Oficio);
    }

    fn con_rubrica(e: &mut EntradaDeModelo) {
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::Rubrica);
    }

    /// Quién hay que medir con `modelos`, el primero en uso. De los de `con_tanda` sigue la carpeta de
    /// su tanda, con el oficio sin evaluar.
    fn medir(modelos: Vec<EntradaDeModelo>, con_tanda: &[&str], banco: bool) -> Vec<String> {
        let en_modelos: Vec<(String, u64)> = modelos
            .iter()
            .map(|m| (format!("{}.gguf", m.nombre), 1))
            .collect();
        let en_uso = modelos[0].nombre.clone();
        let registro = Registro { modelo: modelos };
        let entrada = Entrada {
            registro: &registro,
            tarjeta: TARJETA,
            en_modelos: &en_modelos,
            modelo_en_uso: Some(&en_uso),
            lo_carga: &lo_carga_todo,
        };
        let su_tanda = |e: &EntradaDeModelo| {
            con_tanda
                .contains(&e.nombre.as_str())
                .then(|| TandaGuardada {
                    carpeta: e.tanda.clone().into(),
                    sin_evaluar: SEMILLAS.iter().map(|&s| ("E03".to_string(), s)).collect(),
                })
        };
        let hay = LoQueHay {
            banco: banco.then(|| de_todas_las_categorias(&SEMILLAS)),
            su_tanda: &su_tanda,
        };
        que_medir(&entrada, &proponer(&entrada), &hay)
            .into_iter()
            .map(|m| match m.como {
                ComoSeMide::ComprobandoSuTanda(tanda) => format!("comprobar {}", tanda.display()),
                ComoSeMide::PasandoElBanco => format!("pasar {}", m.modelo),
            })
            .collect()
    }

    #[test]
    fn si_todos_se_comparan_no_hay_que_medir_a_nadie() {
        let modelos = vec![modelo("a", 2.0), modelo("b", 3.0)];
        assert_eq!(medir(modelos, &[], true), Vec::<String>::new());
    }

    /// El banco creció, o cambiaron sus semillas: el que se mide es el que no tiene las de ahora,
    /// aunque sea el que está en uso y los que se quedan fuera sean los otros.
    #[test]
    fn se_mide_al_que_no_tiene_lo_que_pide_el_banco_de_ahora() {
        let corto = |e: &mut EntradaDeModelo| {
            for encargo in e.encargos_evaluados.iter_mut().flatten() {
                encargo.semillas = vec![1];
            }
        };
        for (en_uso, otro, esperado) in [
            (con(modelo("a", 2.0), corto), modelo("b", 3.0), "pasar a"),
            (modelo("a", 3.0), con(modelo("b", 2.0), corto), "pasar b"),
        ] {
            let modelos = vec![en_uso, modelo("c", 1.0), otro];
            let resto = medir(modelos.clone(), &["a", "b", "c"], true);
            assert_eq!(resto, [esperado]);
        }
    }

    /// Sin su lenguaje, el oficio se quedó sin evaluar: basta con comprobar la tanda, si sigue.
    #[test]
    fn al_que_solo_le_falta_evaluar_le_basta_con_su_tanda() {
        let modelos = vec![modelo("a", 3.0), con(modelo("b", 2.0), sin_el_oficio)];
        assert_eq!(
            medir(modelos.clone(), &["a", "b"], true),
            ["comprobar tanda-b"]
        );
        assert_eq!(medir(modelos.clone(), &["a"], true), ["pasar b"]);
        // Sin saber qué pide el banco, el que se ha quedado en duda.
        assert_eq!(medir(modelos, &["a", "b"], false), ["pasar b"]);
    }

    /// Solo se nombra al que se le leyó el código, esté en uso o no; y si de alguno no se sabe, a ese.
    #[test]
    fn se_mide_al_que_no_se_le_ejecuto_el_codigo() {
        let sin_saberse = |e: &mut EntradaDeModelo| e.codigo_puntuado_con = None;
        let todas = &["a", "b", "c"];
        for (del_primero, de_los_otros, esperado) in [
            (true, false, vec!["comprobar tanda-a"]),
            (false, true, vec!["comprobar tanda-b", "comprobar tanda-c"]),
        ] {
            let segun = |e, rubrica| if rubrica { con(e, con_rubrica) } else { e };
            let modelos = vec![
                segun(modelo("a", 2.0), del_primero),
                segun(modelo("b", 3.0), de_los_otros),
                segun(modelo("c", 1.0), de_los_otros),
            ];
            assert_eq!(medir(modelos, todas, true), esperado);
        }
        let modelos = vec![
            con(modelo("a", 2.0), con_rubrica),
            con(modelo("b", 3.0), con_rubrica),
            con(modelo("c", 1.0), sin_saberse),
        ];
        assert_eq!(medir(modelos, todas, true), ["pasar c"]);
    }

    /// Si su tanda tiene encargos que el banco ya no pide, comprobarla otra vez no la iguala.
    #[test]
    fn no_basta_la_tanda_de_un_banco_que_pedia_otras_cosas() {
        let de_otro_banco = |e: &mut EntradaDeModelo| {
            sin_el_oficio(e);
            let encargos = e.encargos_evaluados.as_mut().unwrap();
            let mut quitado = encargos[0].clone();
            quitado.id = "E99".into();
            encargos.push(quitado);
        };
        let modelos = vec![modelo("a", 3.0), con(modelo("b", 2.0), de_otro_banco)];
        assert_eq!(medir(modelos, &["a", "b"], true), ["pasar b"]);
    }

    /// Los demás se comparan entre sí: basta con medir al único del que no se sabe la forma.
    #[test]
    fn si_del_que_esta_en_uso_no_se_sabe_la_forma_se_mide_solo_a_ese() {
        let sin_saberse = |e: &mut EntradaDeModelo| e.codigo_puntuado_con = None;
        let modelos = vec![
            con(modelo("a", 2.0), sin_saberse),
            modelo("b", 3.0),
            modelo("c", 1.0),
        ];
        assert_eq!(medir(modelos, &["a", "b", "c"], true), ["pasar a"]);
    }

    /// Otro que se queda fuera, pero que gana algo y no está en duda, no cuenta para decidir sobre el
    /// que sí lo está, y no se pide medirlo.
    #[test]
    fn no_se_pide_medir_al_que_se_queda_fuera_y_no_esta_en_duda() {
        let gana_el_criterio = |e: &mut EntradaDeModelo| {
            e.codigo_puntuado_con = None;
            e.familias.criterio = Some(5.0);
        };
        let modelos = vec![
            modelo("a", 3.0),
            modelo("d", 2.5),
            con(modelo("b", 2.0), con_rubrica),
            con(modelo("c", 1.0), gana_el_criterio),
        ];
        assert_eq!(
            medir(modelos, &["a", "b", "c", "d"], true),
            ["comprobar tanda-b"]
        );
    }

    /// De los que se puntuaron de otra forma, al que se retira no se le pide nada.
    #[test]
    fn no_se_pide_medir_al_que_se_retira() {
        let modelos = vec![
            con(modelo("a", 3.0), con_rubrica),
            con(modelo("b", 1.0), con_rubrica),
            modelo("c", 2.0),
        ];
        assert_eq!(
            medir(modelos, &["a", "b", "c"], true),
            ["comprobar tanda-a"]
        );
    }

    /// Al que le falta por dos motivos se le nombra una vez, con lo que cuesta más.
    #[test]
    fn a_cada_modelo_se_le_pide_una_sola_cosa() {
        let otras_semillas = |e: &mut EntradaDeModelo| {
            con_rubrica(e);
            for encargo in e.encargos_evaluados.iter_mut().flatten() {
                if encargo.familia == Familia::Criterio {
                    encargo.semillas = vec![1];
                }
            }
        };
        let modelos = vec![
            modelo("a", 3.0),
            modelo("b", 1.0),
            con(modelo("c", 2.0), otras_semillas),
        ];
        assert_eq!(medir(modelos, &["a", "b", "c"], true), ["pasar c"]);
    }
}
