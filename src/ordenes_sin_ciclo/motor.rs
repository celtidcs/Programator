//! `--comprobar-motor <binario> <modelo>`: lanza ese `llama-server` con ese modelo, con las mismas
//! opciones que el ciclo y dos conversaciones en paralelo, escribe la tabla de la comprobación y
//! termina con su código de salida.

use crate::{ruta_de_la_configuracion, CODIGO_DE_FALLO};
use programator::config::Config;
use programator::error::{Error, Resultado};
use programator::motor::aviso_al_autor::del_equipo;
use programator::motor::clave::ClaveDelMotor;
use programator::motor::comprobacion::{self, sondas::SondasDelMotor};
use programator::motor::puesta_al_dia::{self, adopcion};
use programator::motor::{hardware, mensajes, proceso};
use std::path::Path;

/// Comprueba el motor y sale con el código de la comprobación.
pub(super) fn comprobar(binario: &Path, modelo: &Path) -> ! {
    match comprobar_el_motor(binario, modelo) {
        Ok(codigo) => std::process::exit(codigo),
        Err(fallo) => {
            eprintln!("{}", mensajes::comprobacion_sin_empezar(&fallo));
            std::process::exit(CODIGO_DE_FALLO);
        }
    }
}

fn comprobar_el_motor(binario: &Path, modelo: &Path) -> Resultado<i32> {
    let mut config = configuracion(modelo)?;
    config.motor.paralelo = comprobacion::CONVERSACIONES_DE_LA_COMPROBACION;
    let gpu = hardware::describir_gpu();
    if let Some(motivo) =
        comprobacion::por_que_no_se_puede_empezar(&config.motor, modelo, gpu.as_ref())
    {
        return Err(Error::ConfiguracionDelMotor(motivo));
    }
    let clave = ClaveDelMotor::nueva(&config.motor.clave)?;
    proceso::registrar_cierre_ordenado()?;
    let comprobado = {
        // Las sondas se sueltan antes de salir, y con ellas el motor que lanzaron:
        // `process::exit` no suelta nada.
        let mut sondas = SondasDelMotor::nuevas(&config.motor, binario, modelo, clave);
        comprobacion::comprobar(&mut sondas, config.motor.contexto, config.motor.paralelo)
    };
    print!("{}", comprobado.tabla());
    if let Some((_, causa)) = comprobado.fallo() {
        let enlace = del_equipo::enlace_del_equipo(
            &config.actualizaciones.repositorio,
            Some(binario),
            del_equipo::tarjeta_del_equipo().as_deref(),
            causa,
            Some(&comprobado),
        );
        if let Some(enlace) = enlace {
            println!("{}", mensajes::enlace_del_aviso_al_autor(&enlace));
        }
    }
    Ok(comprobado.codigo_de_salida())
}

/// `--motor-anterior`: vuelve a la compilación anterior del motor y sale. El motor es el de la
/// configuración junto al ejecutable, o el de fábrica si no hay.
pub(super) fn volver_al_anterior() -> ! {
    let vuelta = configuracion_sin_modelo().and_then(|config| {
        adopcion::volver_al_anterior(&config, &mut |aviso| eprintln!("{aviso}"))
    });
    match vuelta {
        Ok(vuelta) => {
            println!("{}", vuelta.mensaje());
            std::process::exit(0);
        }
        Err(fallo) => {
            let texto = match &fallo {
                Error::MotorAMedias(causa) => puesta_al_dia::mensajes::cambio_a_medias(causa),
                _ => puesta_al_dia::mensajes::vuelta_fallida(&fallo),
            };
            eprintln!("{texto}");
            std::process::exit(CODIGO_DE_FALLO);
        }
    }
}

/// La configuración del ciclo si hay `programator.toml` junto al ejecutable, y la de fábrica si
/// no, siempre con `modelo`: en un equipo sin configurar, como el de la comprobación diaria,
/// también se comprueba.
fn configuracion(modelo: &Path) -> Resultado<Config> {
    Ok(configuracion_sin_modelo()?.con_modelo(Some(&modelo.to_string_lossy())))
}

/// La configuración junto al ejecutable, o la de fábrica si no hay.
fn configuracion_sin_modelo() -> Resultado<Config> {
    let ruta = ruta_de_la_configuracion();
    if ruta.exists() {
        Config::cargar(&ruta)
    } else {
        Config::interpretar(CONFIGURACION_DE_FABRICA, &ruta)
    }
}

/// Un TOML con solo la clave que no tiene valor por defecto: todo lo demás, de fábrica. El modelo
/// se cambia luego por el que se comprueba.
const CONFIGURACION_DE_FABRICA: &str = "[motor]\nmodelo = \"modelo.gguf\"\n";
