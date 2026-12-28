//! El aviso de versión nueva al arrancar: la consulta a GitHub sale en un hilo de trabajo antes
//! del informe y su resultado se cuenta después, sin impedir nunca que Programator arranque. El
//! mismo hilo hace luego la puesta al día del motor (`motor::puesta_al_dia::segundo_plano`), que
//! cuenta su línea justo detrás.

use crate::VERSION;
use programator::arranque;
use programator::aviso_de_version::{self, PreferenciasDeVersion, ResultadoDeVersion};
use programator::config::Config;
use programator::motor::compilacion::NumeroDeCompilacion;
use programator::motor::puesta_al_dia::segundo_plano;
use std::fmt::Display;
use std::sync::mpsc::Receiver;

/// Lo que llegará del hilo: el resultado de la versión y la línea del motor.
pub(super) struct AvisosDelArranque {
    version: Option<Receiver<ResultadoDeVersion>>,
    motor: Option<Receiver<String>>,
}

/// Escribe en la consola, como aviso aparte, lo que llega del hilo.
fn registro_de_la_consola() -> aviso_de_version::Registro {
    std::sync::Arc::new(|texto: &dyn Display| {
        eprintln!("{}", arranque::bloque(&texto.to_string()));
    })
}

/// Arranca, en un hilo de trabajo, la comprobación de si hay una versión más nueva en GitHub
/// (`aviso_de_version`) y, si `con_el_motor`, la puesta al día del motor. Va antes del informe
/// para que la consulta corra mientras se mide la máquina; su resultado lo cuenta
/// `contar_el_aviso_de_version`. La versión se comprueba también en `--diagnostico`, que es justo
/// para preguntar «¿esto cómo está hoy?»; el motor no, porque podría descargar. `compilacion` es la que
/// dijo el motor.
pub(super) fn arrancar_el_aviso_de_version(
    config: &Config,
    con_el_motor: bool,
    compilacion: Option<NumeroDeCompilacion>,
) -> AvisosDelArranque {
    let registro: aviso_de_version::Registro = std::sync::Arc::new(|fallo: &dyn Display| {
        eprintln!(
            "{}",
            arranque::bloque(&aviso_de_version::mensaje_no_comprobado(fallo))
        );
    });
    let (trabajo, motor) = match con_el_motor
        .then(|| segundo_plano::encargo_con_la_compilacion(config, VERSION, compilacion))
        .flatten()
    {
        Some(encargo) => {
            let (trabajo, motor) = segundo_plano::trabajo(encargo, registro_de_la_consola());
            (Some(trabajo), Some(motor))
        }
        None => (None, None),
    };
    let version = aviso_de_version::arrancar(
        &PreferenciasDeVersion::desde_la_configuracion(&config.actualizaciones),
        VERSION,
        aviso_de_version::consulta_real,
        registro,
        trabajo,
    );
    AvisosDelArranque { version, motor }
}

/// Cuenta en la consola lo que llegó de la comprobación de versión y la línea del motor. Nunca
/// puede impedir que Programator arranque: cada una espera como mucho `[actualizaciones]
/// tiempo_espera_segundos` desde que salió su consulta, y un fallo solo dice que no se pudo
/// comprobar.
pub(super) fn contar_el_aviso_de_version(avisos: AvisosDelArranque) {
    if let Some(resultado) = avisos.version.and_then(|canal| canal.recv().ok()) {
        match &resultado {
            ResultadoDeVersion::NoComprobado(causa) => eprintln!(
                "{}",
                arranque::bloque(&aviso_de_version::mensaje_no_comprobado(causa))
            ),
            otro => {
                if let Some(texto) = aviso_de_version::mensaje(VERSION, otro) {
                    eprintln!("{}", arranque::bloque(&texto));
                }
            }
        }
    }
    if let Some(linea) = avisos.motor.and_then(|canal| canal.recv().ok()) {
        eprintln!("{}", arranque::bloque(&linea));
    }
}
