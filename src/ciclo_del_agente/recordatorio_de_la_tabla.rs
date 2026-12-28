//! El recordatorio periódico de la tabla de modelos, entre pasadas del ciclo: lo que decide
//! `revision::recordatorio`, con el disco, el reloj, la tarjeta y el canal de verdad.

use programator::arnes::espacio;
use programator::arranque;
use programator::config::Config;
use programator::revision::mensajes::{self, LaGuardada};
use programator::revision::recordatorio::{
    avisar_en_el_canal, estado_con, guardar, que_toca, QueToca, NOMBRE_DEL_ESTADO,
};
use programator::revision::{ordenes, tabla};
use std::path::Path;

use super::ninguno_cabe::identidades_que_ordenan;

/// Lo que el ciclo recuerda entre vueltas: el último estado que guardó, por si el fichero no se
/// puede escribir. Sin él, un disco que no deja guardar haría avisar en cada vuelta.
#[derive(Default)]
pub(super) struct Recordatorio {
    en_memoria: Option<String>,
}

impl Recordatorio {
    /// Avisa si toca y guarda la hora. Un fallo al guardar se dice y no para el ciclo.
    pub(super) fn recordar_si_toca(&mut self, carpeta: &Path, config: &Config) {
        let ruta =
            espacio::carpeta_del_agente(carpeta, &config.agente.nombre).join(NOMBRE_DEL_ESTADO);
        // Lo de memoria manda: si el fichero se quedó viejo porque no se pudo reescribir, no se
        // vuelve a avisar en cada vuelta.
        let guardado = self
            .en_memoria
            .clone()
            .or_else(|| std::fs::read_to_string(&ruta).ok());
        let ahora = programator::calendario::ahora();
        match que_toca(
            guardado.as_deref(),
            ahora,
            config.revision.recordar_la_tabla,
        ) {
            QueToca::Nada => return,
            QueToca::EmpezarAContar => {}
            QueToca::Avisar => avisar(carpeta, config),
        }
        let estado = estado_con(ahora);
        self.en_memoria = Some(estado.clone());
        if let Err(fallo) = guardar(&ruta, &estado) {
            eprintln!("{}", mensajes::recordatorio_sin_guardar(&fallo));
        }
    }
}

/// El aviso en la terminal y, a quien ordena revisiones, en el canal.
fn avisar(carpeta: &Path, config: &Config) {
    let guardada = tabla::la_guardada(&config.resolver(&config.revision.carpeta)).map(|lista| {
        let equipo = ordenes::equipo(config, programator::motor::hardware::Memorias::medir());
        LaGuardada {
            caben_enteros: tabla::cuantos_caben_enteros(&lista, &equipo),
            hecha_el: lista.hecha_el,
        }
    });
    let cuerpo = mensajes::cuerpo_del_recordatorio(&config.agente.nombre, guardada.as_ref());
    let canal = avisar_en_el_canal(
        carpeta,
        &config.agente.nombre,
        &identidades_que_ordenan(config),
        &cuerpo,
    );
    println!(
        "{}",
        arranque::bloque(&mensajes::recordatorio_en_la_terminal(&cuerpo, &canal))
    );
}
