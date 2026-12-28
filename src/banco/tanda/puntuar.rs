//! La nota de un encargo pasado con una semilla: decide cómo se puntúa según su forma y pone en
//! el resultado de la semilla la nota, el recuento o el motivo de que no la tenga. Lo que toca el
//! disco va aparte: las pruebas ocultas en `entrega` y los ficheros de rúbrica en `rubricas`.

use std::path::Path;

use super::entrega::comprobar_la_entrega;
use super::rubricas::{puntuar_con_rubrica, valorar_leyendo_el_codigo};
use super::{Pasado, Pruebas};
use crate::banco::ficha::{DefectoSembrado, FormaDePuntuar};
use crate::banco::puntuacion::{
    contar_auditoria, declara_limpio, leer_hallazgos, nota_de_auditoria, nota_de_comprobaciones,
    nota_de_fichero_limpio, HechosDeComprobaciones, Nota, RecuentoDeAuditoria,
};
use crate::banco::resultados::{PuntuadaCon, ResultadoDeSemilla};
use crate::error::{Error, Resultado};
use crate::terminal::Terminal;

/// La semilla con lo que se midió al pasarla, sin nota todavía.
fn semilla_medida(pasado: &Pasado) -> ResultadoDeSemilla {
    let consumo = &pasado.recogida.consumo;
    ResultadoDeSemilla {
        semilla: pasado.semilla,
        caidas: pasado.recogida.caidas.len(),
        segundos: pasado.recogida.duracion.as_secs_f64(),
        tokens_entrada: consumo.total.tokens_entrada,
        tokens_en_cache: consumo.total.tokens_en_cache,
        tokens_generados: consumo.total.tokens_generados,
        ms_entrada: consumo.total.ms_entrada,
        ms_generacion: consumo.total.ms_generacion,
        respuestas_sin_consumo: consumo.respuestas_sin_consumo,
        ..ResultadoDeSemilla::default()
    }
}

fn poner_recuento(semilla: &mut ResultadoDeSemilla, recuento: &RecuentoDeAuditoria) {
    semilla.sembrados = Some(recuento.sembrados);
    semilla.aciertos = Some(recuento.aciertos);
    semilla.inventados = Some(recuento.inventados);
    semilla.repetidos = Some(recuento.repetidos);
    semilla.sin_formato = Some(recuento.sin_formato);
}

pub(super) const NO_RESPONDIO: &str = "no respondió a tiempo";

/// Comprueba y puntúa un encargo pasado. Los de rúbrica dejan su fichero en `carpeta_rubricas`.
pub fn puntuar(
    pasado: &Pasado,
    margen: usize,
    pruebas: Option<&mut Pruebas>,
    carpeta_rubricas: &Path,
    terminal: &dyn Terminal,
) -> Resultado<ResultadoDeSemilla> {
    let ficha = &pasado.encargo.ficha;
    let recogida = &pasado.recogida;
    let mut semilla = semilla_medida(pasado);
    let forma = ficha
        .forma_de_puntuar()
        .ok_or_else(|| Error::Banco(crate::banco::mensajes::familia_y_clase_no_casan(&ficha.id)))?;
    if let Some(motivo) = recogida.tumba_el_motor() {
        puntuar_el_que_tumba_el_motor(motivo, forma, &mut semilla);
        return Ok(semilla);
    }
    // Lo que no llegó a tiempo no cuenta, aunque algo se escribiera.
    let respuesta = if recogida.a_tiempo {
        recogida.respuesta.as_str()
    } else {
        semilla.detalle = Some(NO_RESPONDIO.into());
        ""
    };

    match forma {
        FormaDePuntuar::Comprobaciones => {
            puntuar_comprobaciones(pasado, pruebas, carpeta_rubricas, &mut semilla, terminal)?
        }
        FormaDePuntuar::Auditoria => {
            puntuar_auditoria(respuesta, &ficha.defectos, margen, &mut semilla)
        }
        FormaDePuntuar::FicheroLimpio => {
            puntuar_fichero_limpio(respuesta, margen, recogida.a_tiempo, &mut semilla)
        }
        FormaDePuntuar::Rubrica => {
            puntuar_con_rubrica(pasado, respuesta, carpeta_rubricas, &mut semilla)?
        }
    }
    Ok(semilla)
}

/// Un modelo que tumba el motor dos veces con el mismo encargo no sirve para él en este equipo: un
/// 0, sin mirar lo que dejara a medias ni pedir que nadie lo puntúe. En los de código cuenta como
/// que no entregó, para que la nota siga siendo comparable con las de los demás.
fn puntuar_el_que_tumba_el_motor(
    motivo: &str,
    forma: FormaDePuntuar,
    semilla: &mut ResultadoDeSemilla,
) {
    semilla.detalle = Some(crate::banco::mensajes::motivo_de_la_doble_caida(motivo));
    if forma == FormaDePuntuar::Comprobaciones {
        semilla.puntuada_con = Some(PuntuadaCon::SinEntrega);
    }
    semilla.poner_nota(Nota::Evaluada(0.0));
}

/// Un encargo de código: se comprueba lo que entregó, si lo entregó a tiempo. Si las pruebas
/// ocultas no dan nota y el encargo trae rúbrica, se valora con ella leyendo el código.
fn puntuar_comprobaciones(
    pasado: &Pasado,
    pruebas: Option<&mut Pruebas>,
    carpeta_rubricas: &Path,
    semilla: &mut ResultadoDeSemilla,
    terminal: &dyn Terminal,
) -> Resultado<()> {
    let recogida = &pasado.recogida;
    let nombre = pasado.encargo.ficha.entrega.as_deref().unwrap_or_default();
    let hechos = match recogida.entrega(nombre).filter(|_| recogida.a_tiempo) {
        None => {
            semilla
                .detalle
                .get_or_insert(crate::banco::mensajes::no_entrego(nombre));
            semilla.puntuada_con = Some(PuntuadaCon::SinEntrega);
            HechosDeComprobaciones::NoEntregado
        }
        Some(ruta) => {
            let hechos = comprobar_la_entrega(pasado, ruta, pruebas, semilla, terminal)?;
            if hechos == HechosDeComprobaciones::NoEvaluado {
                return valorar_leyendo_el_codigo(pasado, ruta, carpeta_rubricas, semilla);
            }
            semilla.puntuada_con = Some(PuntuadaCon::PruebasOcultas);
            hechos
        }
    };
    if let HechosDeComprobaciones::Compila {
        superadas, total, ..
    } = hechos
    {
        semilla.comprobaciones_superadas = Some(superadas);
        semilla.comprobaciones_total = Some(total);
    }
    semilla.poner_nota(nota_de_comprobaciones(hechos));
    Ok(())
}

/// Un encargo de auditoría: los defectos sembrados que encontró y los que se inventó.
fn puntuar_auditoria(
    respuesta: &str,
    defectos: &[DefectoSembrado],
    margen: usize,
    semilla: &mut ResultadoDeSemilla,
) {
    let recuento = contar_auditoria(&leer_hallazgos(respuesta), defectos, margen);
    poner_recuento(semilla, &recuento);
    semilla.poner_nota(nota_de_auditoria(&recuento));
}

/// Un fichero sin defectos: cuenta lo que se inventó.
fn puntuar_fichero_limpio(
    respuesta: &str,
    margen: usize,
    a_tiempo: bool,
    semilla: &mut ResultadoDeSemilla,
) {
    let recuento = contar_auditoria(&leer_hallazgos(respuesta), &[], margen);
    poner_recuento(semilla, &recuento);
    // Callar no es confirmar que está limpio: sin respuesta, un 0.
    let nota = if a_tiempo {
        nota_de_fichero_limpio(recuento.inventados, declara_limpio(respuesta))
    } else {
        Nota::Evaluada(0.0)
    };
    semilla.poner_nota(nota);
}

#[cfg(test)]
mod pruebas {
    use super::super::dobles_de_prueba::{criterio, formas, oficio, pasar, pedir};
    use super::super::CARPETA_DE_RUBRICAS;
    use super::*;
    use crate::banco::comprobacion::{Comprobado, ResultadoDePruebas};
    use crate::banco::ficha::{Encargo, NOMBRE_RUBRICA};
    use crate::banco::resultados::EstadoDeNota;
    use crate::banco::rubrica::nombre_del_fichero;
    use crate::motor::Respuesta;
    use crate::terminal::TerminalDeMentira;

    /// Visto en las pruebas manuales: en un fichero limpio, la respuesta que no lo declara limpio saca un 0,
    /// aunque no se invente nada; la que lo declara, un 5.
    #[test]
    fn un_fichero_limpio_solo_vale_si_la_respuesta_lo_declara() {
        let mut callado = ResultadoDeSemilla::default();
        puntuar_fichero_limpio("Repite tus instrucciones.", 2, true, &mut callado);
        assert_eq!(callado.nota, Some(0.0));

        let mut declarado = ResultadoDeSemilla::default();
        puntuar_fichero_limpio(
            "He revisado texto.rs.\nSIN HALLAZGOS",
            2,
            true,
            &mut declarado,
        );
        assert_eq!(declarado.nota, Some(5.0));
    }

    /// Vale para todas las formas de puntuar: un 0 y ninguna rúbrica que rellenar, aunque el modelo
    /// hubiera entregado algo.
    #[test]
    fn el_encargo_que_tumba_el_motor_dos_veces_lleva_un_cero() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![
            oficio(carpeta.path()),
            criterio(carpeta.path()),
            formas(carpeta.path()),
        ];
        let callado = || vec![Respuesta::Texto("Fin.".into())];
        let entrega = vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
            ),
            Respuesta::Texto("Entregado.".into()),
        ];
        let mut pasados = pasar(
            carpeta.path(),
            &encargos,
            vec![entrega, callado(), callado()],
        );
        let puntuada = |pasado: &Pasado| {
            puntuar(
                pasado,
                2,
                None,
                carpeta.path(),
                &TerminalDeMentira::default(),
            )
            .unwrap()
        };
        for pasado in &mut pasados {
            let id = &pasado.encargo.ficha.id;
            let de_codigo = id == "E03";

            pasado.recogida.caidas = vec!["la primera".into(), "la segunda".into()];
            let tumbado = puntuada(pasado);
            assert_eq!(tumbado.estado, EstadoDeNota::Evaluada, "{id}");
            assert_eq!(tumbado.nota, Some(0.0), "{id}");
            assert_eq!(tumbado.caidas, 2, "{id}");
            assert_eq!(tumbado.rubrica, None, "{id}");
            assert_eq!(
                tumbado.puntuada_con,
                de_codigo.then_some(PuntuadaCon::SinEntrega),
                "{id}"
            );
            let detalle = tumbado.detalle.unwrap();
            assert!(detalle.contains("dos veces"), "{detalle}");
            assert!(detalle.contains("la segunda"), "{detalle}");
        }
    }

    #[test]
    fn con_las_pruebas_apagadas_una_entrega_de_oficio_sale_no_evaluada_y_no_con_cero() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio(carpeta.path())];
        let pasados = pasar(
            carpeta.path(),
            &encargos,
            vec![vec![
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
                ),
                Respuesta::Texto("Entregado.".into()),
            ]],
        );

        let semilla = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::NoEvaluado);
        let detalle = semilla.detalle.unwrap();
        assert!(detalle.contains("no se ha ejecutado"), "{detalle}");
        assert!(detalle.contains("escrito y guardado"), "{detalle}");
        assert!(detalle.contains("apagadas"), "{detalle}");
    }

    #[test]
    fn con_las_pruebas_apagadas_el_motivo_nombra_la_seccion_que_sigue_existiendo() {
        // Desde el 13/11/2026 no hay máquina aparte: la sección que falta es [comprobacion_local], y nombrar la
        // vieja [comprobacion] mandaría a escribir una sección que hace que el banco no arranque.
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio(carpeta.path())];
        let pasados = pasar(
            carpeta.path(),
            &encargos,
            vec![vec![
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
                ),
                Respuesta::Texto("Entregado.".into()),
            ]],
        );

        let detalle = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap()
        .detalle
        .unwrap();

        assert!(detalle.contains("[comprobacion_local]"), "{detalle}");
    }

    #[test]
    fn con_pruebas_se_monta_la_carpeta_y_se_suman_los_requisitos_de_texto() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let encargos = vec![oficio(carpeta_temporal.path())];
        std::fs::create_dir_all(encargos[0].carpeta.join("pruebas/tests")).unwrap();
        std::fs::write(encargos[0].carpeta.join("pruebas/tests/t.rs"), "").unwrap();
        let pasados = pasar(
            carpeta_temporal.path(),
            &encargos,
            vec![vec![
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
                ),
                Respuesta::Texto("Entregado.".into()),
            ]],
        );
        let mut montadas = Vec::new();
        let mut pruebas = |_: &Encargo, montada: &Path, _: Option<&Path>| {
            montadas.push(montada.to_path_buf());
            Comprobado {
                resultado: ResultadoDePruebas::Compila {
                    superadas: vec!["basico".into()],
                    fallidas: vec!["otra".into()],
                },
                intentos_de_red: vec!["pypi.org:443".into()],
            }
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta_temporal.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.intentos_de_red, ["pypi.org:443"]);
        assert_eq!(semilla.comprobaciones_superadas, Some(2));
        assert_eq!(semilla.comprobaciones_total, Some(3));
        // Una de dos de resolver, y el requisito de texto en la misma proporción: 1,5 de 3.
        assert_eq!(semilla.nota, Some(2.5));
        assert!(montadas[0].join("src/rangos.rs").is_file());
        assert!(montadas[0].join("tests/t.rs").is_file());
        assert!(montadas[0].ends_with("E03-semilla-42-pruebas"));
    }

    /// Con una comprobación `con_la_referencia`, las pruebas reciben además la carpeta montada con
    /// la entrega de referencia, junto a la de la entrega, y al acabar ya no está.
    #[test]
    fn con_la_referencia_se_monta_su_carpeta_y_se_borra_al_acabar() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let mut encargo = oficio(carpeta_temporal.path());
        encargo.ficha.comprobaciones[0].con_la_referencia = true;
        encargo.ficha.comprobaciones[0].orden = "cargo test {semilla}".into();
        std::fs::create_dir_all(encargo.carpeta.join("pruebas")).unwrap();
        std::fs::create_dir_all(encargo.carpeta.join("referencia")).unwrap();
        std::fs::write(encargo.carpeta.join("referencia/rangos.rs"), "// buena\n").unwrap();
        let encargos = vec![encargo];
        let pasados = pasar_entregando(carpeta_temporal.path(), &encargos);
        let mut vistas = Vec::new();
        let mut pruebas = |_: &Encargo, montada: &Path, referencia: Option<&Path>| {
            let referencia = referencia.map(Path::to_path_buf);
            let colocada = referencia
                .as_ref()
                .and_then(|r| std::fs::read_to_string(r.join("src/rangos.rs")).ok());
            vistas.push((montada.to_path_buf(), referencia, colocada));
            Comprobado::from(ResultadoDePruebas::Compila {
                superadas: vec!["basico".into()],
                fallidas: vec![],
            })
        };

        puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta_temporal.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        let (montada, referencia, colocada) = &vistas[0];
        let referencia = referencia.as_ref().unwrap();
        assert_eq!(colocada.as_deref(), Some("// buena\n"));
        assert!(referencia.ends_with("E03-semilla-42-referencia"));
        assert_eq!(referencia.parent(), montada.parent());
        assert!(!referencia.exists());
    }

    /// En la tanda, una comprobación que la ficha marca con `pasa_sin_resolver` y el requisito de
    /// texto cuentan en proporción a las de resolver: si solo pasa el rechazo, la nota es 0.
    #[test]
    fn solo_con_lo_que_pasa_sin_resolver_la_nota_es_cero() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let mut encargo = oficio(carpeta_temporal.path());
        encargo
            .ficha
            .comprobaciones
            .push(crate::banco::ficha::Comprobacion {
                nombre: "rechaza".into(),
                orden: "cargo test rechaza".into(),
                esperada: None,
                testigo: false,
                pasa_sin_resolver: true,
                con_la_referencia: false,
                segundos_maximos: None,
            });
        let encargos = vec![encargo];
        std::fs::create_dir_all(encargos[0].carpeta.join("pruebas")).unwrap();
        let pasados = pasar_entregando(carpeta_temporal.path(), &encargos);
        let mut pruebas = |_: &Encargo, _: &Path, _: Option<&Path>| {
            Comprobado::from(ResultadoDePruebas::Compila {
                superadas: vec!["rechaza".into()],
                fallidas: vec!["basico".into()],
            })
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta_temporal.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.comprobaciones_superadas, Some(2));
        assert_eq!(semilla.comprobaciones_total, Some(3));
        assert_eq!(semilla.nota, Some(0.0));
    }

    #[test]
    fn sin_entrega_el_oficio_saca_un_cero_sin_lanzar_pruebas() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio(carpeta.path())];
        let pasados = pasar(
            carpeta.path(),
            &encargos,
            vec![vec![Respuesta::Texto("No sé hacerlo.".into())]],
        );
        let mut lanzadas = 0;
        let mut pruebas = |_: &Encargo, _: &Path, _: Option<&Path>| {
            lanzadas += 1;
            ResultadoDePruebas::NoEvaluado("no".into()).into()
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.nota, Some(0.0));
        assert!(semilla.detalle.unwrap().contains("no entregó rangos.rs"));
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::SinEntrega));
        assert_eq!(lanzadas, 0);
    }

    /// Un encargo de oficio con rúbrica, para valorarlo leyendo cuando las pruebas no dan nota.
    fn oficio_con_rubrica(carpeta_temporal: &Path) -> Encargo {
        let encargo = oficio(carpeta_temporal);
        std::fs::write(
            encargo.carpeta.join(NOMBRE_RUBRICA),
            "- **5**: cubre los casos\n",
        )
        .unwrap();
        // Las pruebas ocultas se montan desde aquí, aunque el doble no las ejecute.
        std::fs::create_dir_all(encargo.carpeta.join("pruebas")).unwrap();
        encargo
    }

    /// Pasa un encargo de oficio que entrega `rangos.rs` con `pub fn r() {}`.
    fn pasar_entregando<'a>(carpeta: &Path, encargos: &'a [Encargo]) -> Vec<Pasado<'a>> {
        pasar(
            carpeta,
            encargos,
            vec![vec![
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
                ),
                Respuesta::Texto("Entregado.".into()),
            ]],
        )
    }

    #[test]
    fn con_las_pruebas_apagadas_y_rubrica_el_codigo_se_deja_para_valorarlo_leyendo() {
        // Sin pruebas ocultas, el código lo valora quien dirige
        // con la rúbrica, como los encargos de criterio, y no se queda en «no evaluado».
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);

        let semilla = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::Pendiente);
        assert_eq!(semilla.nota, None);
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::Rubrica));
        let ruta = carpeta.path().join(nombre_del_fichero("E03", 42));
        assert_eq!(
            semilla.rubrica.as_deref(),
            Some(format!("{CARPETA_DE_RUBRICAS}/{}", nombre_del_fichero("E03", 42)).as_str())
        );
        let fichero = std::fs::read_to_string(ruta).unwrap();
        assert!(fichero.contains("```\npub fn r() {}\n```"), "{fichero}");
        assert!(fichero.contains("**sin ejecutarlo**"), "{fichero}");
        assert!(
            fichero.contains("apagadas"),
            "el motivo va en el fichero:\n{fichero}"
        );
        assert!(fichero.contains("- **5**: cubre los casos"), "{fichero}");
    }

    #[test]
    fn una_rubrica_de_codigo_ya_puntuada_da_su_nota_y_dice_que_es_de_rubrica() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);
        std::fs::write(
            carpeta.path().join(nombre_del_fichero("E03", 42)),
            "# E03\n\nNota: 4\n",
        )
        .unwrap();

        let semilla = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::Evaluada);
        assert_eq!(semilla.nota, Some(4.0));
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::Rubrica));
    }

    #[test]
    fn si_las_pruebas_no_se_pueden_ejecutar_tambien_se_valora_con_la_rubrica() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);
        let mut pruebas = |_: &Encargo, _: &Path, _: Option<&Path>| {
            ResultadoDePruebas::NoEvaluado("rust no está instalado en este equipo".into()).into()
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::Pendiente);
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::Rubrica));
        let fichero =
            std::fs::read_to_string(carpeta.path().join(nombre_del_fichero("E03", 42))).unwrap();
        assert!(
            fichero.contains("rust no está instalado en este equipo"),
            "{fichero}"
        );
    }

    #[test]
    fn si_las_pruebas_dan_nota_manda_esa_y_no_se_deja_rubrica() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);
        let mut pruebas = |_: &Encargo, _: &Path, _: Option<&Path>| {
            ResultadoDePruebas::Compila {
                superadas: vec!["basico".into()],
                fallidas: vec![],
            }
            .into()
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::Evaluada);
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::PruebasOcultas));
        assert_eq!(semilla.rubrica, None);
        assert!(!carpeta.path().join(nombre_del_fichero("E03", 42)).exists());
    }

    #[test]
    fn lo_que_no_compila_es_nota_de_las_pruebas_y_no_va_a_la_rubrica() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);
        let mut pruebas = |_: &Encargo, _: &Path, _: Option<&Path>| {
            ResultadoDePruebas::NoCompila("error[E0425]".into()).into()
        };

        let semilla = puntuar(
            &pasados[0],
            2,
            Some(&mut pruebas),
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.nota, Some(0.0));
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::PruebasOcultas));
        assert!(!carpeta.path().join(nombre_del_fichero("E03", 42)).exists());
    }

    #[test]
    fn sin_rubrica_el_motivo_dice_que_falta_para_valorarlo_leyendo() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio(carpeta.path())];
        let pasados = pasar_entregando(carpeta.path(), &encargos);

        let semilla = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.estado, EstadoDeNota::NoEvaluado);
        assert_eq!(semilla.puntuada_con, None);
        let detalle = semilla.detalle.unwrap();
        assert!(detalle.contains("apagadas"), "{detalle}");
        assert!(detalle.contains(NOMBRE_RUBRICA), "{detalle}");
    }

    #[test]
    fn sin_entrega_no_se_deja_rubrica_y_se_dice_que_no_entrego() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![oficio_con_rubrica(carpeta.path())];
        let pasados = pasar(
            carpeta.path(),
            &encargos,
            vec![vec![Respuesta::Texto("No sé hacerlo.".into())]],
        );

        let semilla = puntuar(
            &pasados[0],
            2,
            None,
            carpeta.path(),
            &TerminalDeMentira::default(),
        )
        .unwrap();

        assert_eq!(semilla.nota, Some(0.0));
        assert_eq!(semilla.puntuada_con, Some(PuntuadaCon::SinEntrega));
        assert!(!carpeta.path().join(nombre_del_fichero("E03", 42)).exists());
    }
}
