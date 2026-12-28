//! De los resultados de una tanda a una entrada del registro, y cómo entra en él.
//!
//! Puro: no lee ni escribe nada. Las cifras salen de los mismos cálculos que el informe de la
//! tanda (`calcular_clases`, `nota_de_familia` y las velocidades), así que el registro y el
//! informe no pueden contar cosas distintas.

use crate::banco::ficha::Familia;
use crate::banco::resultados::{
    calcular_clases, nota_de_familia, resumir_encargos, velocidad_de_generacion,
    velocidad_de_lectura, PuntuadaCon, ResultadoDeEncargo, ResultadosDeTanda, TandaIncompleta,
};

use super::encargos_evaluados::{encargos_evaluados, es_de_codigo};
use super::modelo::{CodigoPuntuadoCon, EntradaDeModelo, NotaDeClase, NotasDeFamilia, Registro};
use crate::motor::mensajes::reparto_para_comparar;
use crate::motor::partes::modelo_de_lo_medido;

/// Por qué una tanda no se puede anotar. Una entrada incompleta contaría cosas que no se midieron.
#[derive(Debug, Clone, PartialEq)]
pub enum MotivoParaNoAnotar {
    /// Faltan pasadas de las que se pidieron: sus medias no se comparan con las de otro modelo.
    Incompleta(TandaIncompleta),
    /// Es de antes de la 1.8.0 y su banco no se puede leer: no hay con qué saber si está entera.
    NoSeSabeSiEstaEntera,
    /// Quedan rúbricas sin nota (de criterio, o de código valorado leyéndolo): la media de su
    /// familia saldría de menos encargos.
    QuedanRubricas(usize),
    /// Sin la tarjeta no se sabe a qué máquina se refieren las cifras.
    FaltaLaTarjeta,
    /// Sin el contexto y la caché no se sabe con qué configuración se midió.
    FaltanLosAjustesDelMotor,
    /// La tanda es de antes de la 1.8.0 y midió un trozo de un modelo partido, tomándolo por el
    /// modelo entero. Lleva el nombre con que lo guardó.
    MidioUnTrozo(String),
}

/// Lo que pasó al anotar.
#[derive(Debug, Clone, PartialEq)]
pub enum Anotacion {
    Nueva,
    /// Ya había una entrada del mismo modelo en la misma tarjeta, y se ha sustituido.
    Sustituye(Vec<Cambio>),
}

/// Qué cifra de una entrada cambió al sustituirla.
#[derive(Debug, Clone, PartialEq)]
pub struct Cambio {
    pub que: QueCambia,
    pub antes: Valor,
    pub despues: Valor,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueCambia {
    Tanda,
    CompilacionDelMotor,
    VersionDeProgramator,
    CapasEnGpu,
    Reparto,
    Contexto,
    Generando,
    Leyendo,
    Familia(Familia),
    Clase(crate::banco::resultados::FilaDeDesempeno),
}

/// Un valor de la entrada, para decir cómo estaba y cómo queda.
#[derive(Debug, Clone, PartialEq)]
pub enum Valor {
    Texto(String),
    /// `None` es «sin medir».
    Cifra(Option<f64>),
}

/// La entrada que sale de una tanda, o por qué no puede salir.
pub fn entrada_de_la_tanda(
    resultados: &ResultadosDeTanda,
    nombre_de_la_tanda: &str,
) -> Result<EntradaDeModelo, MotivoParaNoAnotar> {
    // Antes que las rúbricas: puntuarlas no la completaría.
    if let Some(incompleta) = resultados.incompleta() {
        return Err(MotivoParaNoAnotar::Incompleta(incompleta));
    }
    if !resultados.se_sabe_lo_pedido() {
        return Err(MotivoParaNoAnotar::NoSeSabeSiEstaEntera);
    }
    let pendientes = resultados.pendientes();
    if pendientes > 0 {
        return Err(MotivoParaNoAnotar::QuedanRubricas(pendientes));
    }
    let datos = &resultados.tanda;
    let nombre = modelo_de_lo_medido(&datos.modelo)
        .ok_or_else(|| MotivoParaNoAnotar::MidioUnTrozo(datos.modelo.clone()))?;
    let tarjeta = datos
        .tarjeta
        .clone()
        .ok_or(MotivoParaNoAnotar::FaltaLaTarjeta)?;
    let ajustes = datos
        .ajustes_del_motor
        .as_ref()
        .ok_or(MotivoParaNoAnotar::FaltanLosAjustesDelMotor)?;

    let encargos = &resultados.encargos;
    let semillas = || encargos.iter().flat_map(|e| e.semillas.iter());
    Ok(EntradaDeModelo {
        nombre,
        huella_sha256: datos.huella_sha256.clone(),
        tamano: datos.tamano,
        tarjeta,
        compilacion_motor: datos.compilacion_motor.clone(),
        version_programator: datos.version_programator.clone(),
        medido_el: datos.fecha.clone(),
        tanda: nombre_de_la_tanda.to_string(),
        semillas: datos.semillas.clone(),
        capas_en_gpu: datos.capas_en_gpu,
        reparto: datos.reparto.clone(),
        contexto: ajustes.contexto,
        cache_kv: ajustes.cache_kv.clone(),
        paralelo: Some(ajustes.paralelo),
        vram_ocupada_mib: datos.vram_medida_mib(),
        generando_tokens_por_segundo: velocidad_de_generacion(semillas()),
        leyendo_tokens_por_segundo: velocidad_de_lectura(semillas()),
        familias: notas_de_familia(encargos),
        retirado_el: None,
        motivo_de_retirada: None,
        codigo_puntuado_con: codigo_puntuado_con(encargos),
        // La tanda no sabe de dónde salió el fichero; lo pone quien lo sabe (la revisión).
        origen: None,
        encargos_evaluados: Some(encargos_evaluados(encargos)),
        tanda_cortada: false,
        clase: calcular_clases(encargos)
            .into_iter()
            .map(|c| NotaDeClase {
                clase: c.fila,
                nota: c.nota_media,
                inventados: c.inventados,
                tokens_por_segundo: c.tokens_por_segundo,
            })
            .collect(),
    })
}

/// La nota media de cada familia en una tanda.
pub(super) fn notas_de_familia(encargos: &[ResultadoDeEncargo]) -> NotasDeFamilia {
    let resumenes = resumir_encargos(encargos);
    NotasDeFamilia {
        oficio: nota_de_familia(&resumenes, Familia::Oficio),
        criterio: nota_de_familia(&resumenes, Familia::Criterio),
        uso: nota_de_familia(&resumenes, Familia::Uso),
    }
}

/// Cómo se puntuaron los encargos de código de la tanda, mirando las semillas que lo dicen. Las
/// que no lo dicen (no se evaluaron, o la tanda es de antes del 13/11/2026) no cuentan, y las que
/// no entregaron solo cuentan si no entregó ninguna; si no lo dice ninguna, no se sabe.
pub(super) fn codigo_puntuado_con(encargos: &[ResultadoDeEncargo]) -> Option<CodigoPuntuadoCon> {
    let formas: Vec<PuntuadaCon> = encargos
        .iter()
        .filter(|e| es_de_codigo(e.familia, e.clase))
        .flat_map(|e| e.semillas.iter())
        .filter_map(|s| s.puntuada_con)
        .collect();
    match (
        formas.contains(&PuntuadaCon::PruebasOcultas),
        formas.contains(&PuntuadaCon::Rubrica),
    ) {
        (true, true) => Some(CodigoPuntuadoCon::Mixto),
        (true, false) => Some(CodigoPuntuadoCon::PruebasOcultas),
        (false, true) => Some(CodigoPuntuadoCon::Rubrica),
        (false, false) if formas.contains(&PuntuadaCon::SinEntrega) => {
            Some(CodigoPuntuadoCon::SinEntregas)
        }
        (false, false) => None,
    }
}

/// Mete la entrada en el registro: sustituye la del mismo modelo en la misma tarjeta, o la añade.
/// Si la nueva no trae origen, se queda con el de la anterior: la clave lleva la huella, así que
/// es el mismo fichero, y volver a anotar una tanda no hace olvidar de dónde salió. Lo mismo con lo
/// que pesa.
pub fn anotar(registro: &mut Registro, mut entrada: EntradaDeModelo) -> Anotacion {
    match registro.modelo.iter_mut().find(|e| e.misma_clave(&entrada)) {
        Some(anterior) => {
            // Las cifras se comparan como se decide con ellas: las notas de un banco anterior
            // cuentan como sin medir, aunque el fichero las conserve.
            let cambios = cambios(
                &anterior.clone().sin_notas_de_un_banco_anterior(),
                &entrada.clone().sin_notas_de_un_banco_anterior(),
            );
            if entrada.origen.is_none() {
                entrada.origen = anterior.origen.take();
            }
            entrada.tamano = entrada.tamano.or(anterior.tamano);
            *anterior = entrada;
            Anotacion::Sustituye(cambios)
        }
        None => {
            registro.modelo.push(entrada);
            Anotacion::Nueva
        }
    }
}

/// La tanda de la entrada que el registro ya tiene de un modelo, y que se queda como estaba si la
/// nueva no se anota. `es_del_modelo` dice cuál es. La de un modelo retirado, o la de una tanda
/// cortada, sigue en el fichero, pero sus notas no cuentan: no se dice que las conserva.
pub fn tanda_que_se_conserva(
    registro: &Registro,
    es_del_modelo: impl Fn(&EntradaDeModelo) -> bool,
) -> Option<String> {
    registro
        .modelo
        .iter()
        .filter(|entrada| entrada.retirado_el.is_none() && !entrada.tanda_cortada)
        .find(|entrada| es_del_modelo(entrada))
        .map(|entrada| entrada.tanda.clone())
}

/// Las cifras que cambian de una entrada a otra del mismo modelo y la misma tarjeta.
fn cambios(antes: &EntradaDeModelo, despues: &EntradaDeModelo) -> Vec<Cambio> {
    let texto = |s: &str| Valor::Texto(s.to_string());
    let entera = |n: Option<u32>| Valor::Cifra(n.map(f64::from));
    let mut pares = vec![
        (QueCambia::Tanda, texto(&antes.tanda), texto(&despues.tanda)),
        (
            QueCambia::CompilacionDelMotor,
            texto(&antes.compilacion_motor),
            texto(&despues.compilacion_motor),
        ),
        (
            QueCambia::VersionDeProgramator,
            texto(&antes.version_programator),
            texto(&despues.version_programator),
        ),
        (
            QueCambia::CapasEnGpu,
            entera(antes.capas_en_gpu),
            entera(despues.capas_en_gpu),
        ),
        (
            QueCambia::Reparto,
            Valor::Texto(reparto_para_comparar(&antes.reparto_medido())),
            Valor::Texto(reparto_para_comparar(&despues.reparto_medido())),
        ),
        (
            QueCambia::Contexto,
            entera(Some(antes.contexto)),
            entera(Some(despues.contexto)),
        ),
        (
            QueCambia::Generando,
            Valor::Cifra(antes.generando_tokens_por_segundo),
            Valor::Cifra(despues.generando_tokens_por_segundo),
        ),
        (
            QueCambia::Leyendo,
            Valor::Cifra(antes.leyendo_tokens_por_segundo),
            Valor::Cifra(despues.leyendo_tokens_por_segundo),
        ),
    ];
    for (familia, en_antes, en_despues) in [
        (
            Familia::Oficio,
            antes.familias.oficio,
            despues.familias.oficio,
        ),
        (
            Familia::Criterio,
            antes.familias.criterio,
            despues.familias.criterio,
        ),
        (Familia::Uso, antes.familias.uso, despues.familias.uso),
    ] {
        pares.push((
            QueCambia::Familia(familia),
            Valor::Cifra(en_antes),
            Valor::Cifra(en_despues),
        ));
    }
    for nueva in &despues.clase {
        let vieja = antes
            .clase
            .iter()
            .find(|c| c.clase == nueva.clase)
            .and_then(|c| c.nota);
        pares.push((
            QueCambia::Clase(nueva.clase),
            Valor::Cifra(vieja),
            Valor::Cifra(nueva.nota),
        ));
    }
    pares
        .into_iter()
        .filter(|(_, a, d)| a != d)
        .map(|(que, antes, despues)| Cambio {
            que,
            antes,
            despues,
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::resultados::pruebas::tanda_de_ejemplo;
    use crate::banco::resultados::{AjustesDelMotor, EstadoDeNota, FilaDeDesempeno};
    use crate::motor::encaje::RepartoMedido;
    use crate::registro::modelo::Origen;

    const NOMBRE: &str = "2026-11-12-1219-devstral";

    /// La tanda de ejemplo, con todo lo que hace falta para anotarla.
    fn tanda_completa() -> ResultadosDeTanda {
        let mut resultados = tanda_de_ejemplo();
        for semilla in resultados
            .encargos
            .iter_mut()
            .flat_map(|e| e.semillas.iter_mut())
            .filter(|s| s.estado == EstadoDeNota::Pendiente)
        {
            semilla.estado = EstadoDeNota::Evaluada;
            semilla.nota = Some(4.0);
        }
        let pasadas = resultados.encargos.iter().map(|e| e.semillas.len()).sum();
        resultados.tanda.pasadas_pedidas = Some(pasadas);
        resultados.tanda.tarjeta = Some("NVIDIA de prueba".into());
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
        resultados
    }

    /// La tanda completa con las dos semillas de E03 (oficio) puntuadas como se diga.
    fn con_el_codigo_puntuado(
        primera: Option<PuntuadaCon>,
        segunda: Option<PuntuadaCon>,
    ) -> ResultadosDeTanda {
        let mut resultados = tanda_completa();
        let oficio = &mut resultados.encargos[0];
        assert_eq!(oficio.id, "E03");
        oficio.semillas[0].puntuada_con = primera;
        oficio.semillas[1].puntuada_con = segunda;
        resultados
    }

    #[test]
    fn la_entrada_dice_como_se_puntuo_el_codigo_de_la_tanda() {
        let casos = [
            (
                Some(PuntuadaCon::PruebasOcultas),
                None,
                Some(CodigoPuntuadoCon::PruebasOcultas),
            ),
            (
                Some(PuntuadaCon::Rubrica),
                Some(PuntuadaCon::Rubrica),
                Some(CodigoPuntuadoCon::Rubrica),
            ),
            (
                Some(PuntuadaCon::PruebasOcultas),
                Some(PuntuadaCon::Rubrica),
                Some(CodigoPuntuadoCon::Mixto),
            ),
            (None, None, None),
            (
                Some(PuntuadaCon::SinEntrega),
                Some(PuntuadaCon::SinEntrega),
                Some(CodigoPuntuadoCon::SinEntregas),
            ),
            (
                Some(PuntuadaCon::SinEntrega),
                Some(PuntuadaCon::PruebasOcultas),
                Some(CodigoPuntuadoCon::PruebasOcultas),
            ),
            (
                Some(PuntuadaCon::Rubrica),
                Some(PuntuadaCon::SinEntrega),
                Some(CodigoPuntuadoCon::Rubrica),
            ),
            (
                Some(PuntuadaCon::SinEntrega),
                None,
                Some(CodigoPuntuadoCon::SinEntregas),
            ),
        ];
        for (primera, segunda, esperada) in casos {
            let entrada =
                entrada_de_la_tanda(&con_el_codigo_puntuado(primera, segunda), NOMBRE).unwrap();
            assert_eq!(
                entrada.codigo_puntuado_con, esperada,
                "{primera:?} y {segunda:?}"
            );
        }
    }

    #[test]
    fn la_forma_de_un_encargo_que_no_es_de_codigo_no_cuenta() {
        let mut resultados = con_el_codigo_puntuado(Some(PuntuadaCon::PruebasOcultas), None);
        // E01, de criterio, no es de código: aunque una semilla trajera el dato, no cuenta.
        let criterio = &mut resultados.encargos[2];
        assert_eq!(criterio.id, "E01");
        criterio.semillas[0].puntuada_con = Some(PuntuadaCon::Rubrica);

        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();

        assert_eq!(
            entrada.codigo_puntuado_con,
            Some(CodigoPuntuadoCon::PruebasOcultas)
        );
    }

    /// Una carga que llenó la tarjeta no mide lo que pide el modelo: no se guarda, para que el
    /// encaje no la use como medida del banco.
    #[test]
    fn la_vram_de_una_carga_que_lleno_la_tarjeta_no_se_guarda() {
        let mut resultados = tanda_completa();
        resultados.tanda.vram_ocupada_mib = Some(13_393);
        resultados.tanda.vram_libre_antes_mib = Some(13_824);
        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert_eq!(entrada.vram_ocupada_mib, None);

        resultados.tanda.vram_libre_antes_mib = Some(20_000);
        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert_eq!(entrada.vram_ocupada_mib, Some(13_393));
    }

    /// El reparto pasa de la tanda a la entrada, y al sustituirla se dice si cambia. Una entrada de
    /// antes, que no lo guarda, cuenta como nada en la RAM.
    #[test]
    fn el_reparto_se_anota_y_se_dice_si_cambia() {
        let mut resultados = tanda_completa();
        let antigua = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert_eq!(antigua.reparto, None);
        resultados.tanda.reparto = Some(RepartoMedido::default());
        let sin_reparto = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert!(cambios(&antigua, &sin_reparto).is_empty());
        let en_la_ram = RepartoMedido {
            expertos_en_cpu: 12,
            cache_en_cpu: true,
            ..Default::default()
        };
        resultados.tanda.reparto = Some(en_la_ram.clone());
        let con_reparto = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert_eq!(con_reparto.reparto, Some(en_la_ram));
        assert_eq!(
            cambios(&antigua, &con_reparto),
            vec![Cambio {
                que: QueCambia::Reparto,
                antes: Valor::Texto("nada en la RAM".into()),
                despues: Valor::Texto(
                    "los expertos de las 12 primeras capas y la caché en la RAM".into()
                ),
            }]
        );
    }

    #[test]
    fn una_tanda_completa_da_su_entrada_con_las_cifras_del_informe() {
        let resultados = tanda_completa();

        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();

        assert_eq!(entrada.nombre, resultados.tanda.modelo);
        assert_eq!(entrada.tanda, NOMBRE);
        assert_eq!(entrada.tarjeta, "NVIDIA de prueba");
        assert_eq!(entrada.contexto, 32768);
        assert_eq!(entrada.familias.criterio, Some(4.0));
        assert_eq!(entrada.familias.uso, Some(4.5));
        let clases = calcular_clases(&resultados.encargos);
        assert_eq!(entrada.clase.len(), clases.len());
        for (nota, clase) in entrada.clase.iter().zip(&clases) {
            assert_eq!(nota.clase, clase.fila);
            assert_eq!(nota.nota, clase.nota_media);
        }
    }

    /// La entrada guarda con cuántas conversaciones en paralelo midió la tanda.
    #[test]
    fn la_entrada_guarda_las_conversaciones_en_paralelo_de_la_tanda() {
        let mut resultados = tanda_completa();
        if let Some(ajustes) = resultados.tanda.ajustes_del_motor.as_mut() {
            ajustes.paralelo = 3;
        }

        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();

        assert_eq!(entrada.paralelo, Some(3));
    }

    #[test]
    fn una_clase_que_no_se_midio_queda_sin_nota() {
        let entrada = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();

        let diagnostico = entrada
            .clase
            .iter()
            .find(|c| c.clase == FilaDeDesempeno::Diagnostico)
            .unwrap();

        assert_eq!(diagnostico.nota, None);
    }

    #[test]
    fn con_rubricas_por_puntuar_no_se_anota() {
        let mut resultados = tanda_completa();
        resultados.encargos[2].semillas[0].estado = EstadoDeNota::Pendiente;

        assert_eq!(
            entrada_de_la_tanda(&resultados, NOMBRE),
            Err(MotivoParaNoAnotar::QuedanRubricas(1))
        );
    }

    #[test]
    fn sin_tarjeta_no_se_anota() {
        let mut resultados = tanda_completa();
        resultados.tanda.tarjeta = None;

        assert_eq!(
            entrada_de_la_tanda(&resultados, NOMBRE),
            Err(MotivoParaNoAnotar::FaltaLaTarjeta)
        );
    }

    #[test]
    fn sin_ajustes_del_motor_no_se_anota() {
        let mut resultados = tanda_completa();
        resultados.tanda.ajustes_del_motor = None;

        assert_eq!(
            entrada_de_la_tanda(&resultados, NOMBRE),
            Err(MotivoParaNoAnotar::FaltanLosAjustesDelMotor)
        );
    }

    #[test]
    fn la_primera_vez_la_entrada_es_nueva() {
        let mut registro = Registro::default();
        let entrada = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();

        assert_eq!(anotar(&mut registro, entrada), Anotacion::Nueva);
        assert_eq!(registro.modelo.len(), 1);
    }

    #[test]
    fn el_mismo_modelo_en_la_misma_tarjeta_sustituye_y_dice_que_cambio() {
        let mut registro = Registro::default();
        let mut primera = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        // La tanda de ejemplo es de la 0.11.0; con un banco de ahora cuentan todas las notas.
        primera.version_programator = VERSION_DE_AHORA.into();
        let mut segunda = primera.clone();
        segunda.tanda = "otra-tanda".into();
        segunda.familias.uso = Some(3.0);
        anotar(&mut registro, primera);

        let anotacion = anotar(&mut registro, segunda);

        assert_eq!(
            anotacion,
            Anotacion::Sustituye(vec![
                Cambio {
                    que: QueCambia::Tanda,
                    antes: Valor::Texto(NOMBRE.into()),
                    despues: Valor::Texto("otra-tanda".into()),
                },
                Cambio {
                    que: QueCambia::Familia(Familia::Uso),
                    antes: Valor::Cifra(Some(4.5)),
                    despues: Valor::Cifra(Some(3.0)),
                },
            ])
        );
        assert_eq!(registro.modelo.len(), 1);
        assert_eq!(registro.modelo[0].tanda, "otra-tanda");
    }

    #[test]
    fn el_mismo_modelo_en_otra_tarjeta_es_otra_entrada() {
        let mut registro = Registro::default();
        let primera = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        let mut otra = primera.clone();
        otra.tarjeta = "otra tarjeta".into();
        anotar(&mut registro, primera);

        assert_eq!(anotar(&mut registro, otra), Anotacion::Nueva);
        assert_eq!(registro.modelo.len(), 2);
    }

    /// Una versión con el banco de ahora, que puntúa bien el fichero limpio.
    const VERSION_DE_AHORA: &str = "1.4.0";

    /// La entrada de la tanda de ejemplo, de la versión `version`, con `uso` en la familia uso y
    /// `limpio` en el fichero limpio.
    fn con_notas(version: &str, uso: f64, limpio: f64) -> EntradaDeModelo {
        let mut entrada = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        entrada.version_programator = version.into();
        entrada.familias.uso = Some(uso);
        entrada
            .clase
            .retain(|c| c.clase != FilaDeDesempeno::FicheroLimpio);
        entrada.clase.push(NotaDeClase {
            clase: FilaDeDesempeno::FicheroLimpio,
            nota: Some(limpio),
            inventados: 0,
            tokens_por_segundo: None,
        });
        entrada
    }

    /// Lo que dice `cambios` de la familia uso y del fichero limpio.
    fn de_uso_y_limpio(anotacion: &Anotacion) -> Vec<(QueCambia, Valor, Valor)> {
        let Anotacion::Sustituye(cambios) = anotacion else {
            panic!("no sustituye: {anotacion:?}");
        };
        cambios
            .iter()
            .filter(|c| {
                matches!(
                    c.que,
                    QueCambia::Familia(Familia::Uso)
                        | QueCambia::Clase(FilaDeDesempeno::FicheroLimpio)
                )
            })
            .map(|c| (c.que, c.antes.clone(), c.despues.clone()))
            .collect()
    }

    /// Volver a medir un modelo medido antes de la 1.4.0 dice «sin medir → X» en la familia uso y
    /// en el fichero limpio, como se decide con ellas, aunque el fichero conserve las de entonces.
    /// Y una tanda de entonces anotada sobre una de ahora no cuenta sus notas como medidas.
    #[test]
    fn los_cambios_cuentan_sin_medir_las_notas_de_un_banco_anterior() {
        let mut registro = Registro::default();
        anotar(&mut registro, con_notas("1.2.0", 2.8, 5.0));

        let anotacion = anotar(&mut registro, con_notas(VERSION_DE_AHORA, 3.5, 4.0));

        assert_eq!(
            de_uso_y_limpio(&anotacion),
            vec![
                (
                    QueCambia::Familia(Familia::Uso),
                    Valor::Cifra(None),
                    Valor::Cifra(Some(3.5))
                ),
                (
                    QueCambia::Clase(FilaDeDesempeno::FicheroLimpio),
                    Valor::Cifra(None),
                    Valor::Cifra(Some(4.0))
                ),
            ]
        );
        assert_eq!(registro.modelo[0].familias.uso, Some(3.5));

        let anotacion = anotar(&mut registro, con_notas("1.2.0", 2.8, 5.0));

        assert_eq!(
            de_uso_y_limpio(&anotacion),
            vec![
                (
                    QueCambia::Familia(Familia::Uso),
                    Valor::Cifra(Some(3.5)),
                    Valor::Cifra(None)
                ),
                (
                    QueCambia::Clase(FilaDeDesempeno::FicheroLimpio),
                    Valor::Cifra(Some(4.0)),
                    Valor::Cifra(None)
                ),
            ]
        );
        assert_eq!(
            registro.modelo[0].familias.uso,
            Some(2.8),
            "el fichero conserva la nota tal cual"
        );
    }

    /// Las tandas de antes de la 1.8.0 guardan el nombre del fichero que se cargó.
    #[test]
    fn una_tanda_de_una_parte_se_anota_solo_si_era_el_modelo_entero() {
        let mut resultados = tanda_completa();
        resultados.tanda.modelo = "m-00001-of-00001".into();
        let entrada = entrada_de_la_tanda(&resultados, NOMBRE).unwrap();
        assert_eq!(entrada.nombre, "m");
        resultados.tanda.modelo = "m-00001-of-00002".into();
        assert_eq!(
            entrada_de_la_tanda(&resultados, NOMBRE),
            Err(MotivoParaNoAnotar::MidioUnTrozo("m-00001-of-00002".into()))
        );
    }

    /// El peso de la tanda llega al registro, y volver a anotar una que no lo guarda no lo olvida.
    #[test]
    fn lo_que_pesa_el_modelo_se_anota_y_no_se_olvida() {
        let mut registro = Registro::default();
        let mut resultados = tanda_completa();
        for (de_la_tanda, queda) in [(Some(7), Some(7)), (None, Some(7)), (Some(8), Some(8))] {
            resultados.tanda.tamano = de_la_tanda;
            let entrada = entrada_de_la_tanda(&resultados, "t").unwrap();
            assert_eq!(entrada.tamano, de_la_tanda);
            anotar(&mut registro, entrada);
            assert_eq!(registro.modelo.len(), 1);
            assert_eq!(registro.modelo[0].tamano, queda);
        }
    }

    fn origen_de_ejemplo() -> Origen {
        Origen {
            repositorio: "unsloth/ejemplo-GGUF".into(),
            fichero: "ejemplo-Q4_K_M.gguf".into(),
            tamano: Some(1_000),
            partes: None,
        }
    }

    /// Anotar otra vez la misma tanda no pierde de dónde salió el modelo: la tanda no lo sabe.
    #[test]
    fn anotar_otra_vez_la_misma_tanda_conserva_el_origen() {
        let mut registro = Registro::default();
        let mut primera = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        primera.origen = Some(origen_de_ejemplo());
        anotar(&mut registro, primera);

        anotar(
            &mut registro,
            entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap(),
        );

        assert_eq!(registro.modelo[0].origen, Some(origen_de_ejemplo()));
    }

    /// Con otra huella es otro fichero, aunque se llame igual: entra como otra entrada y no hereda
    /// el origen del anterior.
    #[test]
    fn con_otra_huella_el_origen_anterior_no_se_hereda() {
        let mut registro = Registro::default();
        let mut primera = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        primera.origen = Some(origen_de_ejemplo());
        anotar(&mut registro, primera);
        let mut otra_huella = entrada_de_la_tanda(&tanda_completa(), NOMBRE).unwrap();
        otra_huella.huella_sha256 = "otra".into();

        assert_eq!(anotar(&mut registro, otra_huella), Anotacion::Nueva);

        assert_eq!(registro.modelo[0].origen, Some(origen_de_ejemplo()));
        assert_eq!(registro.modelo[1].origen, None);
    }
}
