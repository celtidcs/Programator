//! `revisión: cerrar`: terminar las tandas que quedaron sin comprobar, rehacer los informes,
//! anotar las tandas en el registro y aplicar la regla: se queda quien gana algo, se retira quien no
//! gana nada y, si el modelo por defecto no gana nada y hay sustituto, se cambia.
//!
//! Aquí solo se decide el recorrido. Lo que toca disco y procesos va en el rasgo [`Mesa`], y las
//! piezas de verdad son las mismas de `--banco-comprobar`, `--registro-anotar`,
//! `--revision-proponer` y `--retirar-modelo`.

use std::path::{Path, PathBuf};

use super::ausentes::Ausentes;
use super::lo_medido::{FicherosDeLosModelos, LoMedido};
use super::probados::{Estado, Probados};
use super::propuesta::{EnUsoSinVictorias, ParaRetirar, Propuesta};
use super::que_medir::PorMedir;
use super::suplente::{suplente_de, Respaldo};
use crate::error::Resultado;

/// Lo que `cerrar` necesita del mundo.
pub trait Mesa: FicherosDeLosModelos {
    /// La fase 2 del banco sobre una tanda guardada.
    fn comprobar_tanda(&mut self, tanda: &Path) -> Resultado<()>;
    /// Las rúbricas de la tanda que siguen sin nota.
    fn rubricas_sin_puntuar(&mut self, tanda: &Path) -> Resultado<Vec<PathBuf>>;
    fn rehacer_informe(&mut self, tanda: &Path) -> Resultado<()>;
    /// Anota la tanda en el registro. `Err` de dentro: por qué no se anota, que no para el cierre.
    fn anotar(&mut self, tanda: &Path) -> Resultado<Result<(), String>>;
    /// Escribe la propuesta del mes con ese modelo en uso y la devuelve.
    fn proponer(&mut self, modelo_en_uso: Option<&str>) -> Resultado<Propuesta>;
    /// Cambia `[motor] modelo` de `programator.toml` al modelo de ese nombre.
    fn cambiar_el_modelo_por_defecto(&mut self, nombre: &str) -> Resultado<()>;
    /// Si de verdad falta el fichero del modelo de `programator.toml`: puede estar en otra carpeta,
    /// que no es la de los modelos.
    fn falta_el_modelo_por_defecto(&self) -> bool;
    /// Retira el modelo, si su fichero sigue siendo el que se midió. Devuelve los bytes que liberó.
    fn retirar(&mut self, cual: &ParaRetirar, modelo_en_uso: Option<&str>) -> Resultado<u64>;
    fn guardar_lo_probado(&mut self, probados: &Probados) -> Resultado<()>;
    /// Los modelos del registro medidos en `tarjeta` que faltan en la carpeta de modelos.
    fn ausentes(&mut self, tarjeta: &str, modelo_en_uso: Option<&str>) -> Resultado<Ausentes>;
    /// Marca retirados en `tarjeta` los ausentes que no ganan nada. Devuelve sus nombres.
    fn sacar_del_registro(
        &mut self,
        tarjeta: &str,
        no_utiles: &[ParaRetirar],
    ) -> Resultado<Vec<String>>;
}

/// Lo que pasó al cerrar.
#[derive(Debug, Clone, PartialEq)]
pub struct Cerrado {
    /// Las tandas que estaban sin comprobar y ahora sí lo están.
    pub comprobadas_ahora: Vec<PathBuf>,
    /// Las que siguen sin comprobar, con el motivo.
    pub sin_comprobar: Vec<(PathBuf, String)>,
    pub desenlace: Desenlace,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Desenlace {
    /// Quedan rúbricas sin nota: no se ha anotado, propuesto ni retirado nada.
    FaltanRubricas(Vec<PathBuf>),
    Aplicada(Box<Regla>),
}

/// La regla aplicada.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Regla {
    /// Las tandas que no se anotaron en el registro, con el motivo.
    pub sin_anotar: Vec<(PathBuf, String)>,
    pub se_quedan: Vec<String>,
    /// Los que no se han podido comparar en todo: ni se retiran ni se cambian por otro.
    pub sin_decidir: Vec<String>,
    /// Los que hay que medir para poder decidir sobre ellos.
    pub por_medir: Vec<PorMedir>,
    /// El modelo por defecto que se cambió, y por cuál.
    pub cambio_de_modelo: Option<(String, String)>,
    /// El modelo por defecto no gana nada, pero no hay quien lo sustituya.
    pub en_uso_sin_sustituto: Option<String>,
    /// Los retirados, con los bytes liberados.
    pub retirados: Vec<(String, u64)>,
    /// Los que tocaba retirar y no se pudo, con el motivo.
    pub sin_retirar: Vec<(String, String)>,
    /// Aquellos por cuyas notas no se ha cambiado ni retirado nada, porque su fichero no es el que se
    /// midió o no se ha podido comprobar, con el motivo.
    pub no_son_los_medidos: Vec<(String, String)>,
    /// El modelo por defecto falta en la carpeta de modelos y no se pudo reponer.
    pub en_uso_ausente: Option<EnUsoAusente>,
    /// El modelo por defecto está, pero en otra carpeta: no se compara ni se cambia.
    pub en_uso_en_otra_carpeta: Option<String>,
    /// El sustituto del que falta es provisional: nadie gana nada. No se retira ninguno.
    pub sustituto_provisional: bool,
    /// El único que podría sustituirlo no tiene ninguna nota que cuente: no se pone por defecto.
    pub suplente_sin_notas: Option<String>,
    /// Los ausentes que no ganan nada, que se han marcado retirados en el registro.
    pub fuera_del_registro: Vec<String>,
    /// Los ausentes útiles, que la siguiente `revisión: buscar` intentará reponer.
    pub faltan_utiles: Vec<String>,
}

/// El modelo por defecto que falta, y por cuál se cambió.
#[derive(Debug, Clone, PartialEq)]
pub struct EnUsoAusente {
    pub nombre: String,
    /// Su suplente ([`super::suplente`]). `None`: no hay quien lo sustituya y no se ha cambiado.
    pub sustituto: Option<String>,
}

/// Cierra la revisión del mes. `modelo_en_uso` es el nombre, sin extensión, del modelo de
/// `programator.toml`.
pub fn cerrar(
    probados: &mut Probados,
    modelo_en_uso: Option<&str>,
    mesa: &mut dyn Mesa,
) -> Resultado<Cerrado> {
    let (comprobadas_ahora, sin_comprobar) = comprobar_lo_pendiente(probados, mesa)?;
    let tandas: Vec<PathBuf> = probados
        .probados
        .iter()
        .filter(|p| p.estado == Estado::Comprobada)
        .filter_map(|p| p.tanda.clone())
        .collect();
    let mut faltan = Vec::new();
    for tanda in &tandas {
        faltan.extend(mesa.rubricas_sin_puntuar(tanda)?);
    }
    let desenlace = if faltan.is_empty() {
        Desenlace::Aplicada(Box::new(aplicar_la_regla(&tandas, modelo_en_uso, mesa)?))
    } else {
        Desenlace::FaltanRubricas(faltan)
    };
    Ok(Cerrado {
        comprobadas_ahora,
        sin_comprobar,
        desenlace,
    })
}

type Comprobacion = (Vec<PathBuf>, Vec<(PathBuf, String)>);

/// Una sola vez por tanda: si vuelve a fallar, ya se intentará en el siguiente `cerrar`.
fn comprobar_lo_pendiente(probados: &mut Probados, mesa: &mut dyn Mesa) -> Resultado<Comprobacion> {
    let mut comprobadas = Vec::new();
    let mut sin_comprobar = Vec::new();
    for probado in probados
        .probados
        .iter_mut()
        .filter(|p| p.estado == Estado::SinComprobar)
    {
        let Some(tanda) = probado.tanda.clone() else {
            continue;
        };
        match mesa.comprobar_tanda(&tanda) {
            Ok(()) => {
                probado.estado = Estado::Comprobada;
                probado.motivo = None;
                comprobadas.push(tanda);
            }
            Err(fallo) => {
                probado.motivo = Some(fallo.to_string());
                sin_comprobar.push((tanda, fallo.to_string()));
            }
        }
    }
    if !comprobadas.is_empty() || !sin_comprobar.is_empty() {
        mesa.guardar_lo_probado(probados)?;
    }
    Ok((comprobadas, sin_comprobar))
}

fn aplicar_la_regla(
    tandas: &[PathBuf],
    modelo_en_uso: Option<&str>,
    mesa: &mut dyn Mesa,
) -> Resultado<Regla> {
    let mut regla = Regla::default();
    for tanda in tandas {
        mesa.rehacer_informe(tanda)?;
        if let Err(motivo) = mesa.anotar(tanda)? {
            regla.sin_anotar.push((tanda.clone(), motivo));
        }
    }
    let mut en_uso = modelo_en_uso.map(str::to_string);
    let mut propuesta = mesa.proponer(en_uso.as_deref())?;
    let mut lo_medido = LoMedido::default();
    // Con el modelo en uso de antes: si falta, es útil y sigue en el registro aunque se cambie.
    let mut ausentes = mesa.ausentes(&propuesta.tarjeta, en_uso.as_deref())?;
    let en_uso_que_falta = ausentes
        .utiles
        .iter()
        .find(|u| u.en_uso)
        .map(|u| u.nombre.clone());
    match (propuesta.en_uso_sin_victorias.clone(), en_uso_que_falta) {
        (
            Some(EnUsoSinVictorias {
                nombre,
                sustituto: Some(sustituto),
                le_ganan,
            }),
            _,
        ) => {
            let por_sus_notas = [&nombre, &sustituto].into_iter().chain(&le_ganan);
            let procedencia = &propuesta.procedencia;
            if lo_medido.siguen(por_sus_notas.map(String::as_str), procedencia, mesa) {
                // Con el sustituto en uso, el viejo ya cuenta como cualquier otro: si no gana nada,
                // sale en las retiradas de la propuesta nueva, con su motivo.
                propuesta = cambiar_a(&sustituto, mesa)?;
                en_uso = Some(sustituto.clone());
                regla.cambio_de_modelo = Some((nombre, sustituto));
            }
        }
        (
            Some(EnUsoSinVictorias {
                nombre,
                sustituto: None,
                ..
            }),
            _,
        ) => regla.en_uso_sin_sustituto = Some(nombre),
        // Está, aunque no en la carpeta de modelos: solo se cambia comparándolo.
        (None, Some(nombre)) if !mesa.falta_el_modelo_por_defecto() => {
            ausentes.utiles.retain(|util| !util.en_uso);
            regla.en_uso_en_otra_carpeta = Some(nombre);
        }
        // Falta y no se pudo reponer: lo sustituye su suplente. El viejo sigue en el
        // registro, para reponerlo en la revisión siguiente.
        (None, Some(nombre)) => {
            let sustituto = match suplente_de(&propuesta) {
                Some(suplente) if suplente.respaldo == Respaldo::SinNotas => {
                    regla.suplente_sin_notas = Some(suplente.nombre);
                    None
                }
                Some(suplente)
                    if !lo_medido.siguen(
                        [suplente.nombre.as_str()],
                        &propuesta.procedencia,
                        mesa,
                    ) =>
                {
                    None
                }
                Some(suplente) => {
                    regla.sustituto_provisional = suplente.respaldo == Respaldo::SinComparar;
                    Some(suplente.nombre)
                }
                None => None,
            };
            if let Some(sustituto) = &sustituto {
                propuesta = cambiar_a(sustituto, mesa)?;
                en_uso = Some(sustituto.clone());
            }
            regla.en_uso_ausente = Some(EnUsoAusente { nombre, sustituto });
        }
        (None, None) => {}
    }
    // Con uno provisional se compara ya con sus notas, que nadie había elegido: retirar por ellas
    // espera a la revisión siguiente.
    if regla.sustituto_provisional {
        propuesta.para_retirar.clear();
        ausentes.no_utiles.clear();
        ausentes.utiles.retain(|util| !util.en_uso);
    }
    let mut se_retira_por_lo_medido = |retirar: &ParaRetirar, mesa: &mut dyn Mesa| {
        let en_uso = en_uso.as_deref();
        lo_medido.dejan_retirar(retirar, en_uso, &propuesta.procedencia, mesa)
    };
    for retirar in &propuesta.para_retirar {
        if !se_retira_por_lo_medido(retirar, mesa) {
            continue;
        }
        match mesa.retirar(retirar, en_uso.as_deref()) {
            Ok(liberados) => regla.retirados.push((retirar.nombre.clone(), liberados)),
            Err(fallo) => regla
                .sin_retirar
                .push((retirar.nombre.clone(), fallo.to_string())),
        }
    }
    ausentes
        .no_utiles
        .retain(|ausente| se_retira_por_lo_medido(ausente, mesa));
    regla.no_son_los_medidos = lo_medido.los_que_no();
    regla.se_quedan = propuesta
        .se_quedan
        .iter()
        .map(|q| q.nombre.clone())
        .collect();
    regla.sin_decidir = propuesta.sin_decidir;
    regla.por_medir = propuesta.por_medir;
    if !ausentes.no_utiles.is_empty() {
        regla.fuera_del_registro =
            mesa.sacar_del_registro(&propuesta.tarjeta, &ausentes.no_utiles)?;
    }
    regla.faltan_utiles = ausentes.utiles.into_iter().map(|u| u.nombre).collect();
    Ok(regla)
}

/// Cambia el modelo por defecto y vuelve a proponer con él en uso.
fn cambiar_a(sustituto: &str, mesa: &mut dyn Mesa) -> Resultado<Propuesta> {
    mesa.cambiar_el_modelo_por_defecto(sustituto)?;
    mesa.proponer(Some(sustituto))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::ficha::Familia;
    use crate::error::Error;
    use crate::revision::ausentes::Util;
    use crate::revision::probados::Probado;
    use crate::revision::propuesta::{Categoria, Procedencia, SeQueda, Vencedor};
    use crate::revision::suplente::Suplente;
    use std::collections::{BTreeMap, VecDeque};

    #[derive(Default)]
    struct MesaFalsa {
        llamadas: Vec<String>,
        comprobaciones: VecDeque<Resultado<()>>,
        sin_puntuar: BTreeMap<PathBuf, Vec<PathBuf>>,
        propuestas: VecDeque<Propuesta>,
        no_se_retira: Vec<String>,
        en_otra_carpeta: bool,
        /// Los que ya no son los que se midieron.
        cambiados: Vec<String>,
        /// Los que no se dejan leer.
        ilegibles: Vec<String>,
        /// Lo que contesta `ausentes`. Por defecto, ninguno: así quedan las pruebas de antes.
        ausentes: Ausentes,
    }

    impl FicherosDeLosModelos for MesaFalsa {
        fn con_que_se_carga(&self, nombre: &str) -> Resultado<PathBuf> {
            Ok(nombre.into())
        }
        fn es_el_medido(&mut self, _ruta: &Path, cual: &Procedencia) -> Resultado<bool> {
            self.llamadas.push(format!("huella {}", cual.nombre));
            if self.ilegibles.contains(&cual.nombre) {
                return Err(Error::Revision("no se deja leer".into()));
            }
            Ok(!self.cambiados.contains(&cual.nombre))
        }
    }

    impl Mesa for MesaFalsa {
        fn comprobar_tanda(&mut self, tanda: &Path) -> Resultado<()> {
            self.llamadas.push(format!("comprobar {}", tanda.display()));
            self.comprobaciones.pop_front().unwrap_or(Ok(()))
        }
        fn rubricas_sin_puntuar(&mut self, tanda: &Path) -> Resultado<Vec<PathBuf>> {
            Ok(self.sin_puntuar.get(tanda).cloned().unwrap_or_default())
        }
        fn rehacer_informe(&mut self, tanda: &Path) -> Resultado<()> {
            self.llamadas.push(format!("rehacer {}", tanda.display()));
            Ok(())
        }
        fn anotar(&mut self, tanda: &Path) -> Resultado<Result<(), String>> {
            self.llamadas.push(format!("anotar {}", tanda.display()));
            Ok(Ok(()))
        }
        fn proponer(&mut self, modelo_en_uso: Option<&str>) -> Resultado<Propuesta> {
            self.llamadas
                .push(format!("proponer con {}", modelo_en_uso.unwrap_or("nada")));
            Ok(self.propuestas.pop_front().unwrap_or_else(propuesta))
        }
        fn cambiar_el_modelo_por_defecto(&mut self, nombre: &str) -> Resultado<()> {
            self.llamadas.push(format!("por defecto {nombre}"));
            Ok(())
        }
        fn falta_el_modelo_por_defecto(&self) -> bool {
            !self.en_otra_carpeta
        }
        fn retirar(&mut self, cual: &ParaRetirar, modelo_en_uso: Option<&str>) -> Resultado<u64> {
            let nombre = &cual.nombre;
            self.llamadas.push(format!(
                "retirar {nombre} con {}",
                modelo_en_uso.unwrap_or("nada")
            ));
            if self.no_se_retira.iter().any(|n| n == nombre) {
                return Err(Error::Revision("no está en la carpeta".into()));
            }
            Ok(1000)
        }
        fn guardar_lo_probado(&mut self, _probados: &Probados) -> Resultado<()> {
            self.llamadas.push("guardar lo probado".into());
            Ok(())
        }
        fn ausentes(&mut self, _tarjeta: &str, _en_uso: Option<&str>) -> Resultado<Ausentes> {
            Ok(self.ausentes.clone())
        }
        fn sacar_del_registro(
            &mut self,
            tarjeta: &str,
            no_utiles: &[ParaRetirar],
        ) -> Resultado<Vec<String>> {
            let nombres: Vec<String> = no_utiles.iter().map(|r| r.nombre.clone()).collect();
            self.llamadas.push(format!(
                "sacar del registro {} en {tarjeta}",
                nombres.join(", ")
            ));
            Ok(nombres)
        }
    }

    fn util(nombre: &str, en_uso: bool) -> Util {
        Util {
            nombre: nombre.into(),
            gana: if en_uso {
                Vec::new()
            } else {
                vec![Categoria::Familia(Familia::Oficio)]
            },
            en_uso,
            huella: format!("huella-{nombre}"),
            origen: None,
        }
    }

    fn la_regla(cerrado: Cerrado) -> Regla {
        match cerrado.desenlace {
            Desenlace::Aplicada(regla) => *regla,
            otro => panic!("tenía que aplicarse la regla: {otro:?}"),
        }
    }

    #[test]
    fn cerrar_saca_del_registro_los_ausentes_que_dejan_de_ganar() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("devstral", true)],
                ..propuesta()
            }]),
            ausentes: Ausentes {
                no_utiles: vec![para_retirar("perdido")],
                ..Ausentes::default()
            },
            ..MesaFalsa::default()
        };

        let regla =
            la_regla(cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap());

        assert_eq!(
            mesa.llamadas,
            [
                "proponer con devstral",
                "sacar del registro perdido en NVIDIA de prueba"
            ]
        );
        assert_eq!(regla.fuera_del_registro, ["perdido"]);
        assert!(regla.retirados.is_empty());
    }

    #[test]
    fn cerrar_nombra_los_utiles_que_faltan() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("devstral", true)],
                ..propuesta()
            }]),
            ausentes: Ausentes {
                utiles: vec![util("bueno", false)],
                ..Ausentes::default()
            },
            ..MesaFalsa::default()
        };

        let regla =
            la_regla(cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap());

        assert_eq!(regla.faltan_utiles, ["bueno"]);
        assert_eq!(regla.en_uso_ausente, None);
        assert_eq!(mesa.llamadas, ["proponer con devstral"]);
    }

    #[test]
    fn con_el_modelo_en_uso_ausente_se_cambia_al_sustituto() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([
                Propuesta {
                    se_quedan: vec![se_queda("poco", false), se_queda("nuevo", false)],
                    ..propuesta()
                },
                Propuesta {
                    se_quedan: vec![se_queda("nuevo", true)],
                    ..propuesta()
                },
            ]),
            ausentes: Ausentes {
                utiles: vec![util("devstral", true)],
                ..Ausentes::default()
            },
            ..MesaFalsa::default()
        };
        mesa.propuestas[0].se_quedan[1]
            .gana
            .push(Categoria::Familia(Familia::Criterio));

        let regla =
            la_regla(cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap());

        assert_eq!(
            mesa.llamadas,
            [
                "proponer con devstral",
                "por defecto nuevo",
                "proponer con nuevo"
            ]
        );
        assert_eq!(
            regla.en_uso_ausente,
            Some(EnUsoAusente {
                nombre: "devstral".into(),
                sustituto: Some("nuevo".into()),
            })
        );
        // Sigue en el registro: no se saca, y se dice que falta.
        assert_eq!(regla.faltan_utiles, ["devstral"]);
        assert_eq!(regla.cambio_de_modelo, None);
        assert_eq!(regla.se_quedan, ["nuevo"]);
    }

    #[test]
    fn con_el_modelo_en_uso_ausente_y_nadie_que_gane_no_se_cambia() {
        let mut mesa = MesaFalsa {
            ausentes: Ausentes {
                utiles: vec![util("devstral", true)],
                ..Ausentes::default()
            },
            ..MesaFalsa::default()
        };

        let regla =
            la_regla(cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap());

        assert_eq!(mesa.llamadas, ["proponer con devstral"]);
        assert_eq!(
            regla.en_uso_ausente,
            Some(EnUsoAusente {
                nombre: "devstral".into(),
                sustituto: None,
            })
        );
    }

    /// Si nadie gana nada, el suplente es provisional y no se retira ni se saca a nadie por él. Si el
    /// fichero está en otra carpeta no hace falta suplente.
    #[test]
    fn con_un_suplente_provisional_no_se_retira_a_nadie() {
        let con = |en_otra_carpeta| {
            let mut mesa = MesaFalsa {
                propuestas: VecDeque::from([
                    Propuesta {
                        provisional: Some(Suplente {
                            nombre: "b".into(),
                            respaldo: Respaldo::SinComparar,
                        }),
                        ..propuesta()
                    },
                    Propuesta {
                        se_quedan: vec![se_queda("b", true)],
                        para_retirar: vec![para_retirar("c")],
                        ..propuesta()
                    },
                ]),
                ausentes: Ausentes {
                    utiles: vec![util("devstral", true)],
                    no_utiles: vec![para_retirar("viejo")],
                    ..Ausentes::default()
                },
                en_otra_carpeta,
                ..MesaFalsa::default()
            };
            let cerrado = cerrar(&mut Probados::default(), Some("devstral"), &mut mesa);
            (la_regla(cerrado.unwrap()), mesa.llamadas)
        };
        let (regla, llamadas) = con(false);
        assert_eq!(
            llamadas,
            ["proponer con devstral", "por defecto b", "proponer con b"]
        );
        assert!(regla.sustituto_provisional);
        assert_eq!(regla.se_quedan, ["b"]);

        let (regla, llamadas) = con(true);
        assert!(!llamadas.contains(&"por defecto b".to_string()));
        assert!(!regla.sustituto_provisional);
    }

    /// El que está en otra carpeta no se ha comparado: no se cambia aunque otro gane algo, no se dice
    /// que falte, y los demás se retiran como siempre.
    #[test]
    fn el_modelo_por_defecto_de_otra_carpeta_no_se_cambia_ni_se_da_por_ausente() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("b", false)],
                para_retirar: vec![para_retirar("c")],
                ..propuesta()
            }]),
            ausentes: Ausentes {
                utiles: vec![util("a", true), util("otro", false)],
                ..Ausentes::default()
            },
            en_otra_carpeta: true,
            ..MesaFalsa::default()
        };
        let regla = la_regla(cerrar(&mut Probados::default(), Some("a"), &mut mesa).unwrap());
        assert_eq!(mesa.llamadas, ["proponer con a", "retirar c con a"]);
        assert_eq!(regla.en_uso_en_otra_carpeta.as_deref(), Some("a"));
        assert_eq!(regla.en_uso_ausente, None);
        assert_eq!(regla.faltan_utiles, ["otro"]);
    }

    #[test]
    fn sin_ausentes_la_regla_no_cambia() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("devstral", true), se_queda("nuevo", false)],
                para_retirar: vec![para_retirar("viejo")],
                ..propuesta()
            }]),
            ..MesaFalsa::default()
        };

        let regla =
            la_regla(cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap());

        assert_eq!(
            regla,
            Regla {
                se_quedan: vec!["devstral".into(), "nuevo".into()],
                retirados: vec![("viejo".into(), 1000)],
                ..Regla::default()
            }
        );
    }

    fn propuesta() -> Propuesta {
        Propuesta {
            tarjeta: "NVIDIA de prueba".into(),
            procedencia: Vec::new(),
            ganadores: Vec::new(),
            se_quedan: Vec::new(),
            para_retirar: Vec::new(),
            sin_medir: Vec::new(),
            sin_fichero: Vec::new(),
            en_uso_sin_victorias: None,
            excluidas: Vec::new(),
            fuera: Vec::new(),
            sin_decidir: Vec::new(),
            dudas: Vec::new(),
            por_medir: Vec::new(),
            provisional: None,
            sin_comparar: Vec::new(),
            sin_datos_para_decidir: false,
        }
    }

    fn se_queda(nombre: &str, en_uso: bool) -> SeQueda {
        SeQueda {
            nombre: nombre.into(),
            gana: if en_uso {
                Vec::new()
            } else {
                vec![Categoria::Familia(Familia::Oficio)]
            },
            en_uso,
        }
    }

    fn para_retirar(nombre: &str) -> ParaRetirar {
        ParaRetirar {
            nombre: nombre.into(),
            huella_sha256: format!("huella de {nombre}"),
            mejor_nota: 2.0,
            en: Categoria::Familia(Familia::Oficio),
            le_gana: Vencedor {
                nombre: "nuevo".into(),
                nota: 4.0,
            },
            le_ganan: vec!["nuevo".into()],
        }
    }

    fn probado(tanda: &str, estado: Estado) -> Probado {
        Probado {
            repositorio: "autor/Modelo-GGUF".into(),
            fichero: format!("{tanda}.gguf"),
            estado,
            tanda: Some(PathBuf::from(tanda)),
            motivo: None,
        }
    }

    fn probados(lista: Vec<Probado>) -> Probados {
        Probados { probados: lista }
    }

    #[test]
    fn se_rehacen_y_anotan_las_tandas_comprobadas_y_se_retira_lo_que_no_gana_nada() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("devstral", true), se_queda("nuevo", false)],
                para_retirar: vec![para_retirar("viejo")],
                ..propuesta()
            }]),
            ..MesaFalsa::default()
        };
        let mut lo_probado = probados(vec![
            probado("t1", Estado::Comprobada),
            probado("t2", Estado::Fallido),
        ]);

        let cerrado = cerrar(&mut lo_probado, Some("devstral"), &mut mesa).unwrap();

        assert_eq!(
            mesa.llamadas,
            [
                "rehacer t1",
                "anotar t1",
                "proponer con devstral",
                "retirar viejo con devstral"
            ]
        );
        let Desenlace::Aplicada(regla) = cerrado.desenlace else {
            panic!("tenía que aplicarse la regla");
        };
        assert_eq!(regla.retirados, [("viejo".to_string(), 1000)]);
        assert_eq!(regla.se_quedan, ["devstral", "nuevo"]);
        assert_eq!(regla.cambio_de_modelo, None);
    }

    #[test]
    fn con_rubricas_sin_nota_no_se_anota_ni_se_retira_nada_y_se_dicen_cuales() {
        let mut mesa = MesaFalsa {
            sin_puntuar: BTreeMap::from([(
                PathBuf::from("t1"),
                vec![PathBuf::from("t1/rubricas/E01-42.md")],
            )]),
            ..MesaFalsa::default()
        };
        let mut lo_probado = probados(vec![probado("t1", Estado::Comprobada)]);

        let cerrado = cerrar(&mut lo_probado, Some("devstral"), &mut mesa).unwrap();

        assert_eq!(
            cerrado.desenlace,
            Desenlace::FaltanRubricas(vec![PathBuf::from("t1/rubricas/E01-42.md")])
        );
        assert!(mesa.llamadas.is_empty(), "{:?}", mesa.llamadas);
    }

    #[test]
    fn el_modelo_por_defecto_que_no_gana_nada_se_cambia_y_el_viejo_se_retira_despues() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([
                Propuesta {
                    se_quedan: vec![se_queda("devstral", true), se_queda("nuevo", false)],
                    en_uso_sin_victorias: Some(EnUsoSinVictorias {
                        nombre: "devstral".into(),
                        sustituto: Some("nuevo".into()),
                        le_ganan: vec!["nuevo".into()],
                    }),
                    ..propuesta()
                },
                Propuesta {
                    se_quedan: vec![se_queda("nuevo", false)],
                    para_retirar: vec![para_retirar("devstral")],
                    ..propuesta()
                },
            ]),
            ..MesaFalsa::default()
        };

        let cerrado = cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap();

        assert_eq!(
            mesa.llamadas,
            [
                "proponer con devstral",
                "por defecto nuevo",
                "proponer con nuevo",
                "retirar devstral con nuevo"
            ]
        );
        let Desenlace::Aplicada(regla) = cerrado.desenlace else {
            panic!("tenía que aplicarse la regla");
        };
        assert_eq!(
            regla.cambio_de_modelo,
            Some(("devstral".to_string(), "nuevo".to_string()))
        );
        assert_eq!(regla.se_quedan, ["nuevo"]);
    }

    fn medidos(nombres: &[&str]) -> Vec<Procedencia> {
        let de = |nombre: &&str| Procedencia {
            nombre: nombre.to_string(),
            tanda: format!("tanda de {nombre}"),
            medido_el: "2026-12-01 10:00".into(),
            huella_sha256: format!("huella de {nombre}"),
            tamano: None,
        };
        nombres.iter().map(de).collect()
    }

    /// El viejo pierde con «nuevo» y con «otro»; «flojo», solo con «nuevo», y «peor», solo con «otro».
    /// «perdido» falta en la carpeta y pierde con «nuevo».
    fn con_cambiados(cambiados: &[&str]) -> (Vec<String>, Regla) {
        let peor = ParaRetirar {
            le_ganan: vec!["otro".into()],
            ..para_retirar("peor")
        };
        let antes = Propuesta {
            procedencia: medidos(&["viejo", "nuevo", "otro", "flojo", "peor"]),
            en_uso_sin_victorias: Some(EnUsoSinVictorias {
                nombre: "viejo".into(),
                sustituto: Some("nuevo".into()),
                le_ganan: vec!["nuevo".into(), "otro".into()],
            }),
            para_retirar: vec![para_retirar("flojo"), peor],
            ..propuesta()
        };
        let mut despues = antes.clone();
        despues.en_uso_sin_victorias = None;
        despues.para_retirar.push(ParaRetirar {
            le_ganan: vec!["nuevo".into(), "otro".into()],
            ..para_retirar("viejo")
        });
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([antes, despues]),
            cambiados: cambiados.iter().map(|c| c.to_string()).collect(),
            ausentes: Ausentes {
                no_utiles: vec![para_retirar("perdido")],
                ..Ausentes::default()
            },
            ..MesaFalsa::default()
        };
        let regla = la_regla(cerrar(&mut Probados::default(), Some("viejo"), &mut mesa).unwrap());
        (mesa.llamadas, regla)
    }

    /// Las notas de un fichero que ya no es el que se midió no cambian ni retiran nada, y las de los
    /// demás siguen valiendo. Cada fichero se lee una vez, y siempre antes de tocar nada.
    #[test]
    fn por_las_notas_de_un_fichero_que_ha_cambiado_no_se_toca_nada() {
        for (cambiado, por_defecto, retirados, fuera) in [
            (None, Some("nuevo"), vec!["flojo", "peor", "viejo"], true),
            (Some("viejo"), None, vec![], false),
            (Some("nuevo"), None, vec!["peor"], false),
            (Some("otro"), None, vec!["flojo"], true),
        ] {
            let (llamadas, regla) = con_cambiados(cambiado.as_slice());
            let cambio = regla.cambio_de_modelo.map(|(_, nuevo)| nuevo);
            assert_eq!(cambio.as_deref(), por_defecto, "{cambiado:?}");
            let los_retirados: Vec<&str> = regla
                .retirados
                .iter()
                .map(|(nombre, _)| nombre.as_str())
                .collect();
            assert_eq!(los_retirados, retirados, "{cambiado:?}");
            assert_eq!(!regla.fuera_del_registro.is_empty(), fuera, "{cambiado:?}");
            let dichos = regla
                .no_son_los_medidos
                .iter()
                .map(|(nombre, _)| nombre.as_str());
            assert_eq!(dichos.collect::<Vec<_>>(), Vec::from_iter(cambiado));
            let leidos = llamadas.iter().filter(|l| l.starts_with("huella"));
            assert_eq!(
                leidos.collect::<Vec<_>>(),
                ["huella viejo", "huella nuevo", "huella otro"],
                "{cambiado:?}"
            );
            assert!(
                llamadas[1..4].iter().all(|l| l.starts_with("huella")),
                "{llamadas:?}"
            );
        }
    }

    /// Uno que no se puede leer no se da por bueno: ni se cambia ni se retira nada, y se dice por qué.
    /// El sustituto puede ganar solo donde al viejo se le anuló la nota, y no estar entre los que le
    /// ganan: se mira igual.
    #[test]
    fn el_sustituto_se_comprueba_siempre_y_el_que_no_se_lee_no_vale() {
        for (cambiado, ilegible, cambia) in [
            (false, false, true),
            (true, false, false),
            (false, true, false),
        ] {
            let antes = Propuesta {
                procedencia: medidos(&["viejo", "nuevo", "otro"]),
                en_uso_sin_victorias: Some(EnUsoSinVictorias {
                    nombre: "viejo".into(),
                    sustituto: Some("nuevo".into()),
                    le_ganan: vec!["otro".into()],
                }),
                para_retirar: vec![para_retirar("flojo")],
                ..propuesta()
            };
            let mut despues = antes.clone();
            despues.en_uso_sin_victorias = None;
            let el_nuevo = |esta: bool| Vec::from_iter(esta.then(|| "nuevo".to_string()));
            let mut mesa = MesaFalsa {
                propuestas: VecDeque::from([antes, despues]),
                cambiados: el_nuevo(cambiado),
                ilegibles: el_nuevo(ilegible),
                ..MesaFalsa::default()
            };
            let cerrado = cerrar(&mut Probados::default(), Some("viejo"), &mut mesa).unwrap();
            let regla = la_regla(cerrado);
            assert_eq!(regla.cambio_de_modelo.is_some(), cambia, "{regla:?}");
            assert_eq!(regla.retirados.len(), usize::from(cambia), "{regla:?}");
            assert_eq!(regla.no_son_los_medidos.len(), usize::from(!cambia));
            if ilegible {
                let (nombre, motivo) = &regla.no_son_los_medidos[0];
                assert_eq!(nombre, "nuevo");
                assert!(motivo.contains("no se deja leer"), "{motivo}");
            }
        }
    }

    /// Leer los modelos tarda: sin nada que cambiar ni retirar, no se lee ninguno.
    #[test]
    fn sin_nada_que_cambiar_ni_retirar_no_se_lee_ningun_modelo() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                procedencia: medidos(&["a", "b"]),
                ..propuesta()
            }]),
            ..MesaFalsa::default()
        };
        cerrar(&mut Probados::default(), Some("a"), &mut mesa).unwrap();
        assert_eq!(mesa.llamadas, ["proponer con a"]);
    }

    /// El suplente del que falta tampoco se pone por las notas de otro fichero.
    #[test]
    fn el_suplente_que_ha_cambiado_no_se_pone_por_defecto() {
        for cambiado in [false, true] {
            let mut mesa = MesaFalsa {
                propuestas: VecDeque::from([Propuesta {
                    procedencia: medidos(&["nuevo"]),
                    se_quedan: vec![se_queda("nuevo", false)],
                    ..propuesta()
                }]),
                ausentes: Ausentes {
                    utiles: vec![util("viejo", true)],
                    ..Ausentes::default()
                },
                cambiados: Vec::from_iter(cambiado.then(|| "nuevo".to_string())),
                ..MesaFalsa::default()
            };
            let cerrado = cerrar(&mut Probados::default(), Some("viejo"), &mut mesa).unwrap();
            let regla = la_regla(cerrado);
            let sustituto = regla.en_uso_ausente.unwrap().sustituto;
            assert_eq!(sustituto.is_none(), cambiado);
            assert_eq!(regla.no_son_los_medidos.len(), usize::from(cambiado));
        }
    }

    #[test]
    fn sin_sustituto_el_modelo_por_defecto_se_queda_y_se_dice() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                se_quedan: vec![se_queda("devstral", true)],
                en_uso_sin_victorias: Some(EnUsoSinVictorias {
                    nombre: "devstral".into(),
                    sustituto: None,
                    le_ganan: Vec::new(),
                }),
                ..propuesta()
            }]),
            ..MesaFalsa::default()
        };

        let cerrado = cerrar(&mut Probados::default(), Some("devstral"), &mut mesa).unwrap();

        let Desenlace::Aplicada(regla) = cerrado.desenlace else {
            panic!("tenía que aplicarse la regla");
        };
        assert_eq!(regla.en_uso_sin_sustituto, Some("devstral".to_string()));
        assert!(!mesa.llamadas.iter().any(|l| l.starts_with("por defecto")));
    }

    #[test]
    fn lo_que_estaba_sin_comprobar_se_intenta_una_vez_y_lo_que_vuelve_a_fallar_no_cuenta() {
        let mut mesa = MesaFalsa {
            comprobaciones: VecDeque::from([
                Ok(()),
                Err(Error::Banco("el intérprete no responde".into())),
            ]),
            ..MesaFalsa::default()
        };
        let mut lo_probado = probados(vec![
            probado("t1", Estado::SinComprobar),
            probado("t2", Estado::SinComprobar),
        ]);

        let cerrado = cerrar(&mut lo_probado, Some("devstral"), &mut mesa).unwrap();

        assert_eq!(cerrado.comprobadas_ahora, [PathBuf::from("t1")]);
        assert_eq!(cerrado.sin_comprobar.len(), 1);
        assert!(cerrado.sin_comprobar[0].1.contains("no responde"));
        assert_eq!(lo_probado.probados[0].estado, Estado::Comprobada);
        assert_eq!(lo_probado.probados[1].estado, Estado::SinComprobar);
        assert!(mesa.llamadas.contains(&"guardar lo probado".to_string()));
        assert!(mesa.llamadas.contains(&"anotar t1".to_string()));
        assert!(!mesa.llamadas.contains(&"anotar t2".to_string()));
    }

    #[test]
    fn una_retirada_que_falla_no_para_las_demas() {
        let mut mesa = MesaFalsa {
            propuestas: VecDeque::from([Propuesta {
                para_retirar: vec![para_retirar("a"), para_retirar("b")],
                ..propuesta()
            }]),
            no_se_retira: vec!["a".into()],
            ..MesaFalsa::default()
        };

        let cerrado = cerrar(&mut Probados::default(), None, &mut mesa).unwrap();

        let Desenlace::Aplicada(regla) = cerrado.desenlace else {
            panic!("tenía que aplicarse la regla");
        };
        assert_eq!(regla.retirados, [("b".to_string(), 1000)]);
        assert_eq!(regla.sin_retirar.len(), 1);
        assert!(regla.sin_retirar[0].1.contains("no está en la carpeta"));
    }
}
