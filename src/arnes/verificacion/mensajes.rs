//! Por qué no se pudo verificar una propuesta, tal como se cuenta. `verificacion` decide; aquí solo
//! se redacta.

use std::fmt::Display;
use std::time::Duration;

/// El comprobador de esa extensión está en la configuración, pero sin orden.
pub(super) fn comprobador_vacio(extension: &str) -> String {
    format!("el comprobador de «.{extension}» está configurado vacío")
}

/// El comprobador no se pudo lanzar.
pub(super) fn no_se_lanzo(programa: &str, causa: &dyn Display) -> String {
    format!("no se pudo lanzar «{programa}»: {causa}")
}

/// Por qué no se muestra la salida de un rechazo: podría traer un fichero de fuera del proyecto o
/// el valor de una variable de entorno.
pub(super) fn salida_retenida(motivo: super::fugas::Retencion) -> String {
    let porque = match motivo {
        super::fugas::Retencion::IncluyeFicheros => {
            "la propuesta usa include!, include_str! o include_bytes!, que meten otro fichero en \
             la compilación"
        }
        super::fugas::Retencion::LeeVariablesDeEntorno => {
            "la propuesta usa env! u option_env!, que meten una variable de entorno en la \
             compilación"
        }
        super::fugas::Retencion::CitaFicherosDeFuera => {
            "cita un fichero de fuera de la carpeta de trabajo, o una ruta de red o de dispositivo"
        }
    };
    format!(
        "no se muestra lo que dijo el comprobador: {porque}, y su salida podría traer su \
         contenido. Corrige la propuesta sin leer ficheros ni variables de fuera"
    )
}

/// El comprobador pasó del tiempo máximo y se cortó.
pub(super) fn cortado(programa: &str, tope: Duration) -> String {
    format!(
        "«{programa}» seguía trabajando tras {} segundos y se ha cortado",
        tope.as_secs()
    )
}

/// No se pudo esperar a que el comprobador terminara.
pub(super) fn sin_esperar(programa: &str, causa: &dyn Display) -> String {
    format!("no se pudo esperar a «{programa}»: {causa}")
}

/// La salida del comprobador no se pudo leer.
pub(super) fn salida_ilegible(programa: &str, causa: &dyn Display) -> String {
    format!("no se pudo leer la salida de «{programa}»: {causa}")
}

/// El comprobador rechazó sin escribir nada por ninguna de sus dos salidas.
pub(super) fn termino_sin_decir_nada(estado: &dyn Display) -> String {
    format!("terminó con {estado} y sin decir nada")
}
