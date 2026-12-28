//! `--registro-anotar`: lee una tanda del disco, la anota y escribe el registro.
//!
//! Solo entrada y salida: lo que se decide está en [`super::anotar`].

use std::path::Path;

use crate::banco::resultados::{leer_con_las_rubricas, DatosDeTanda, NOMBRE_RESULTADOS};
use crate::error::Resultado;

use super::anotar::{
    anotar, entrada_de_la_tanda, tanda_que_se_conserva, Anotacion, MotivoParaNoAnotar,
};
use super::con_sus_tandas::leer_con_las_tandas;
use super::modelo::{self, EntradaDeModelo};

/// Lo que salió de anotar una tanda.
#[derive(Debug, Clone, PartialEq)]
pub enum Desenlace {
    Anotada(Anotacion, Box<EntradaDeModelo>),
    NoSeAnota {
        motivo: MotivoParaNoAnotar,
        /// La tanda con que el modelo ya estaba anotado en la misma tarjeta, que sigue valiendo.
        conserva: Option<String>,
    },
}

/// Anota la tanda de `carpeta` en el registro de `ruta_del_registro`. Lee las notas de las
/// rúbricas tal como están ahora, aunque no se haya rehecho el informe. Si la tanda no se puede
/// anotar, el registro no se toca.
pub fn anotar_tanda(carpeta: &Path, ruta_del_registro: &Path) -> Resultado<Desenlace> {
    let resultados = leer_con_las_rubricas(&carpeta.join(NOMBRE_RESULTADOS))?;
    let nombre = carpeta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| carpeta.display().to_string());
    let entrada = match entrada_de_la_tanda(&resultados, &nombre) {
        Ok(entrada) => entrada,
        Err(motivo) => {
            return Ok(Desenlace::NoSeAnota {
                motivo,
                conserva: lo_ya_anotado(carpeta, &resultados.tanda, ruta_del_registro),
            })
        }
    };
    let mut registro = modelo::leer_tal_cual(ruta_del_registro)?;
    let anotacion = anotar(&mut registro, entrada.clone());
    modelo::escribir(ruta_del_registro, &registro)?;
    Ok(Desenlace::Anotada(anotacion, Box::new(entrada)))
}

/// La tanda con que ya está anotado el modelo de `datos` en su tarjeta, si sus notas cuentan: no las
/// de uno retirado ni las de una tanda cortada. Un registro que no se puede leer no cambia que la
/// nueva no se anote: solo deja de decirse.
fn lo_ya_anotado(carpeta: &Path, datos: &DatosDeTanda, ruta_del_registro: &Path) -> Option<String> {
    // Las demás tandas del banco están al lado de esta, que puede venir escrita solo con su nombre.
    let carpeta = std::path::absolute(carpeta).ok()?;
    let registro = leer_con_las_tandas(ruta_del_registro, carpeta.parent()?).ok()?;
    tanda_que_se_conserva(&registro, |entrada| {
        entrada.huella_sha256 == datos.huella_sha256
            && Some(&entrada.tarjeta) == datos.tarjeta.as_ref()
    })
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::banco::ficha::{NOMBRE_ENUNCIADO, NOMBRE_FICHA, NOMBRE_RUBRICA};
    use crate::banco::resultados::pruebas::tanda_de_ejemplo;
    use crate::banco::resultados::ResultadoDeSemilla;
    use crate::banco::resultados::{guardar, AjustesDelMotor, TandaIncompleta};
    use crate::banco::tanda::{CARPETA_DE_ENCARGOS, CARPETA_DE_RESULTADOS};
    use crate::registro::con_sus_tandas::pruebas::{
        Antiguo, BANCO_DE_UNA_CORTADA, BANCO_DE_UNA_ENTERA,
    };

    /// Las que tiene la tanda de [`guardar_tanda`]: un encargo con dos semillas y otro con una.
    pub(crate) const PASADAS_DE_LA_TANDA_GUARDADA: usize = 3;

    /// Escribe en `banco` tantos encargos, sin nada más que lo que hace falta para leerlos.
    pub(crate) fn escribir_encargos(banco: &Path, cuantos: usize) {
        for n in 1..=cuantos {
            let id = format!("E{n:02}");
            let carpeta = banco.join(CARPETA_DE_ENCARGOS).join(&id);
            std::fs::create_dir_all(&carpeta).unwrap();
            let ficha = format!("id = \"{id}\"\ntitulo = \"{id}\"\nfamilia = \"criterio\"\n");
            std::fs::write(carpeta.join(NOMBRE_FICHA), ficha).unwrap();
            std::fs::write(carpeta.join(NOMBRE_ENUNCIADO), "Haz el encargo.\n").unwrap();
            std::fs::write(carpeta.join(NOMBRE_RUBRICA), "- **5**: bien\n").unwrap();
        }
    }

    /// Guarda en `carpeta` una tanda de ejemplo que se puede anotar (con `con_tarjeta`).
    pub(crate) fn guardar_tanda(carpeta: &Path, con_tarjeta: bool) {
        let mut resultados = tanda_de_ejemplo();
        // La de ejemplo deja una rúbrica pendiente: se quita para que se pueda anotar.
        resultados.encargos.retain(|e| e.id != "E01");
        resultados.tanda.pasadas_pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
        resultados.tanda.tarjeta = con_tarjeta.then(|| "NVIDIA de prueba".to_string());
        resultados.tanda.ajustes_del_motor = Some(AjustesDelMotor {
            contexto: 32768,
            cache_kv: "q8_0".into(),
            paralelo: 1,
            empezar_en_frio: true,
            top_k: 40,
            top_p: 0.95,
            min_p: 0.05,
            penalizacion_repeticion: 1.0,
        });
        std::fs::create_dir_all(carpeta).unwrap();
        guardar(&resultados, carpeta).unwrap();
    }

    #[test]
    fn anotar_una_tanda_escribe_el_registro_con_el_nombre_de_su_carpeta() {
        let carpeta = tempfile::tempdir().unwrap();
        let tanda = carpeta.path().join("2026-11-12-1219-modelo");
        guardar_tanda(&tanda, true);
        let registro = carpeta.path().join("registro-de-modelos.toml");

        let desenlace = anotar_tanda(&tanda, &registro).unwrap();

        assert!(matches!(desenlace, Desenlace::Anotada(Anotacion::Nueva, _)));
        let leido = modelo::leer(&registro).unwrap();
        assert_eq!(leido.modelo.len(), 1);
        assert_eq!(leido.modelo[0].tanda, "2026-11-12-1219-modelo");
    }

    /// Anotar una tanda no borra del fichero las notas que otra entrada midió con un banco
    /// anterior.
    #[test]
    fn anotar_una_tanda_conserva_las_notas_de_un_banco_anterior() {
        let carpeta = tempfile::tempdir().unwrap();
        let tanda = carpeta.path().join("2026-11-12-1219-modelo");
        guardar_tanda(&tanda, true);
        let registro = carpeta.path().join("registro-de-modelos.toml");
        let antigua = modelo::pruebas::anadir_una_entrada_de_un_banco_anterior(&registro);

        let desenlace = anotar_tanda(&tanda, &registro).unwrap();

        assert!(matches!(desenlace, Desenlace::Anotada(Anotacion::Nueva, _)));
        assert!(modelo::pruebas::conserva(&registro, &antigua));
    }

    #[test]
    fn una_tanda_que_no_se_anota_no_toca_el_registro() {
        let carpeta = tempfile::tempdir().unwrap();
        let tanda = carpeta.path().join("antigua");
        guardar_tanda(&tanda, false);
        let registro = carpeta.path().join("registro-de-modelos.toml");

        let desenlace = anotar_tanda(&tanda, &registro).unwrap();

        assert_eq!(
            desenlace,
            Desenlace::NoSeAnota {
                motivo: MotivoParaNoAnotar::FaltaLaTarjeta,
                conserva: None
            }
        );
        assert!(!registro.exists());
    }

    /// De lo que el registro ya tenía solo se dice que se conserva si cuenta: no de un modelo
    /// retirado, ni si se anotó con una tanda cortada.
    #[test]
    fn no_se_dice_que_conserva_unas_notas_que_no_cuentan() {
        let de_la_rechazada = |antiguo: &Antiguo| {
            let parada = antiguo.tanda().with_file_name("parada");
            let mut resultados =
                leer_con_las_rubricas(&antiguo.tanda().join(NOMBRE_RESULTADOS)).unwrap();
            resultados.tanda.pasadas_pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA + 1);
            std::fs::create_dir_all(&parada).unwrap();
            guardar(&resultados, &parada).unwrap();
            match anotar_tanda(&parada, &antiguo.registro()).unwrap() {
                Desenlace::NoSeAnota { conserva, .. } => conserva,
                otro => panic!("{otro:?}"),
            }
        };
        let entera = Antiguo::con_un_banco_de(BANCO_DE_UNA_ENTERA);
        assert_eq!(de_la_rechazada(&entera).as_deref(), Some("antigua"));

        entera.cambiar(|entrada| entrada.retirado_el = Some("2026-12-01".into()));
        assert_eq!(de_la_rechazada(&entera), None);

        let cortada = Antiguo::con_un_banco_de(BANCO_DE_UNA_CORTADA);
        assert_eq!(de_la_rechazada(&cortada), None);
    }

    /// Una tanda a la que le faltan pasadas no sustituye a la que ya estaba, y se dice cuál queda.
    #[test]
    fn una_tanda_incompleta_no_se_anota_y_dice_que_conserva_la_anterior() {
        let carpeta = tempfile::tempdir().unwrap();
        let registro = carpeta.path().join("registro-de-modelos.toml");
        let entera = carpeta.path().join("entera");
        guardar_tanda(&entera, true);
        let parada = carpeta.path().join("parada");
        let mut resultados = leer_con_las_rubricas(&entera.join(NOMBRE_RESULTADOS)).unwrap();
        let hechas: usize = resultados.encargos.iter().map(|e| e.semillas.len()).sum();
        resultados.tanda.pasadas_pedidas = Some(hechas + 1);
        std::fs::create_dir_all(&parada).unwrap();
        guardar(&resultados, &parada).unwrap();

        let sin_nada = anotar_tanda(&parada, &registro).unwrap();
        assert!(!registro.exists());
        anotar_tanda(&entera, &registro).unwrap();
        let antes = std::fs::read(&registro).unwrap();
        let con_nota = anotar_tanda(&parada, &registro).unwrap();

        let rechazo = |conserva: Option<&str>| Desenlace::NoSeAnota {
            motivo: MotivoParaNoAnotar::Incompleta(TandaIncompleta {
                hechas,
                pedidas: hechas + 1,
                segun_el_banco: false,
            }),
            conserva: conserva.map(str::to_string),
        };
        assert_eq!(sin_nada, rechazo(None));
        assert_eq!(con_nota, rechazo(Some("entera")));
        assert_eq!(std::fs::read(&registro).unwrap(), antes);
    }

    /// Una tanda de antes de la 1.8.0 no guarda cuántas pasadas pidió: se cuentan las del banco en
    /// que está, con las semillas de la tanda. Si no se puede leer el banco, tampoco se anota.
    #[test]
    fn una_tanda_antigua_se_cuenta_con_los_encargos_de_su_banco() {
        let semillas = tanda_de_ejemplo().tanda.semillas.len();
        let hechas = PASADAS_DE_LA_TANDA_GUARDADA;
        for encargos in [Some(1), Some(2), None] {
            let raiz = tempfile::tempdir().unwrap();
            let banco = raiz.path().join("banco");
            let tanda = banco.join(CARPETA_DE_RESULTADOS).join("antigua");
            guardar_tanda(&tanda, true);
            escribir_encargos(&banco, encargos.unwrap_or_default());
            let fichero = tanda.join(NOMBRE_RESULTADOS);
            let mut antigua = leer_con_las_rubricas(&fichero).unwrap();
            antigua.tanda.pasadas_pedidas = None;
            guardar(&antigua, &tanda).unwrap();
            let registro = raiz.path().join("registro-de-modelos.toml");

            let desenlace = anotar_tanda(&tanda, &registro).unwrap();

            let no_se_anota = |motivo| Desenlace::NoSeAnota {
                motivo,
                conserva: None,
            };
            match encargos.map(|n| n * semillas) {
                Some(pedidas) if pedidas <= hechas => {
                    assert!(matches!(desenlace, Desenlace::Anotada(..)), "{desenlace:?}");
                }
                Some(pedidas) => assert_eq!(
                    desenlace,
                    no_se_anota(MotivoParaNoAnotar::Incompleta(TandaIncompleta {
                        hechas,
                        pedidas,
                        segun_el_banco: true,
                    }))
                ),
                None => assert_eq!(
                    desenlace,
                    no_se_anota(MotivoParaNoAnotar::NoSeSabeSiEstaEntera)
                ),
            }
        }
    }

    /// Una tanda antigua de varias semillas dice ella misma si está entera, aunque el banco haya
    /// crecido o no se pueda leer. Con una sola semilla decide el banco.
    #[test]
    fn una_tanda_antigua_que_termino_sus_semillas_esta_entera_aunque_el_banco_haya_crecido() {
        let con = |pedidas: &[i64], hechas: &[&[i64]], del_banco: Option<usize>| {
            let mut resultados = tanda_de_ejemplo();
            resultados.tanda.pasadas_pedidas = None;
            resultados.tanda.pasadas_segun_el_banco = del_banco;
            resultados.tanda.semillas = pedidas.to_vec();
            let modelo = resultados.encargos[0].clone();
            resultados.encargos = hechas
                .iter()
                .enumerate()
                .map(|(n, semillas)| {
                    let mut encargo = modelo.clone();
                    encargo.id = format!("E{n}");
                    let pasada = encargo.semillas[0].clone();
                    encargo.semillas = semillas
                        .iter()
                        .map(|&semilla| ResultadoDeSemilla {
                            semilla,
                            ..pasada.clone()
                        })
                        .collect();
                    encargo
                })
                .collect();
            (
                resultados.incompleta().is_none(),
                resultados.se_sabe_lo_pedido(),
            )
        };
        let crecido = Some(99);
        let entera = (true, true);
        let cortada = (false, true);
        assert_eq!(con(&[1, 2], &[&[1, 2], &[1, 2]], crecido), entera);
        assert_eq!(con(&[1, 2], &[&[1, 2], &[1, 2]], None), entera);
        assert_eq!(con(&[1, 2], &[&[1, 2], &[1]], crecido), cortada);
        // Se cortó justo al acabar una semilla: le falta la otra.
        assert_eq!(con(&[1, 2], &[&[1], &[1]], crecido), cortada);
        assert_eq!(con(&[1, 2, 3], &[&[1, 2], &[1, 2]], crecido), cortada);
        assert_eq!(con(&[1], &[&[1], &[1]], crecido), cortada);
        assert_eq!(con(&[1], &[&[1], &[1]], Some(2)), entera);
        assert_eq!(con(&[1], &[&[1], &[1]], None), (true, false));
        assert_eq!(con(&[1, 2], &[], crecido), cortada);
    }

    #[test]
    fn una_tanda_con_menos_pasadas_de_las_pedidas_esta_incompleta() {
        let mut resultados = tanda_de_ejemplo();
        let pedidas = resultados.encargos.iter().map(|e| e.semillas.len()).sum();
        assert_eq!(
            resultados.incompleta(),
            None,
            "sin saber lo pedido no se puede decir"
        );
        assert!(!resultados.se_sabe_lo_pedido());
        resultados.tanda.pasadas_pedidas = Some(pedidas);
        assert_eq!(resultados.incompleta(), None);

        resultados.encargos[0].semillas.pop();

        assert_eq!(
            resultados.incompleta(),
            Some(TandaIncompleta {
                hechas: pedidas - 1,
                pedidas,
                segun_el_banco: false,
            })
        );
    }
}
