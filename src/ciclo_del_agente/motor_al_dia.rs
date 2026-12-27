//! La adopción de la compilación del motor descargada, al arrancar y antes de lanzar el motor:
//! así el motor nunca cambia con la sesión en marcha. Lo que se adopta, cómo y la vuelta atrás
//! están en `motor::puesta_al_dia::adopcion`; aquí solo se cuenta en la consola.

use crate::VERSION;
use programator::arranque;
use programator::config::Config;
use programator::error::Error;
use programator::motor::aviso_al_autor::del_equipo;
use programator::motor::compilacion::VersionDeProgramator;
use programator::motor::puesta_al_dia::adopcion::{
    adoptar_si_toca, comprobar_con_la_configuracion, Adopcion,
};
use programator::motor::puesta_al_dia::mensajes;

/// Adopta la compilación descargada si toca y lo cuenta. Un fallo no impide arrancar: se dice por
/// qué y cómo queda el motor.
pub(super) fn adoptar_la_descargada(config: &Config) -> Option<Adopcion> {
    let programator = VersionDeProgramator::desde_texto(VERSION)?;
    let resultado = adoptar_si_toca(
        config,
        programator,
        del_equipo::tarjeta_del_equipo().as_deref(),
        &mut |binario| comprobar_con_la_configuracion(config, binario),
        &mut |linea| eprintln!("{}", arranque::bloque(&linea)),
    );
    match resultado {
        Ok(adopcion) => {
            if let Some(adopcion) = &adopcion {
                eprintln!("{}", arranque::bloque(&adopcion.mensaje()));
            }
            adopcion
        }
        Err(fallo) => {
            let texto = match &fallo {
                Error::MotorAMedias(causa) => mensajes::cambio_a_medias(causa),
                _ => mensajes::adopcion_fallida(&fallo),
            };
            eprintln!("{}", arranque::bloque(&texto));
            None
        }
    }
}
