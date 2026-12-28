//! Las órdenes de la revisión de modelos (`--revision-buscar`, `--modelos`, `--revision-proponer`,
//! `--retirar-modelo`, `--descargar-modelo`): cada una carga la configuración, hace lo suyo sin
//! arrancar el ciclo y cuenta cómo acabó. Un fallo termina el proceso con el código de fallo.

use crate::{ruta_de_la_configuracion, CODIGO_DE_FALLO};
use programator::config::Config;
use programator::error::{Error, Resultado};
use programator::revision;

/// `--revision-buscar`.
pub(super) fn buscar() {
    match buscar_en_la_revision() {
        Ok(hecha) => println!("{}", revision::mensajes::busqueda_hecha(&hecha)),
        Err(fallo) => salir_por_la_revision(&fallo),
    }
}

/// `--modelos`. Sin motor; pregunta a Hugging Face solo si la tabla guardada es vieja.
pub(super) fn modelos() {
    let hecha = Config::cargar(&ruta_de_la_configuracion())
        .and_then(|config| revision::ordenes::modelos(&config));
    match hecha {
        Ok(hecha) => println!("{}", revision::mensajes::tabla_hecha(&hecha)),
        Err(fallo) => salir_por_la_revision(&fallo),
    }
}

/// `--revision-proponer`.
pub(super) fn proponer() {
    match proponer_en_la_revision() {
        Ok(hecha) => println!("{}", revision::mensajes::propuesta_hecha(&hecha)),
        Err(fallo) => salir_por_la_revision(&fallo),
    }
}

/// `--retirar-modelo`.
pub(super) fn retirar(fichero: &str) {
    match retirar_un_modelo(fichero) {
        Ok(retirada) => println!("{}", revision::mensajes::retirada_hecha(&retirada)),
        Err(fallo) => {
            eprintln!("{}", revision::mensajes::fallo_de_la_retirada(&fallo));
            std::process::exit(CODIGO_DE_FALLO);
        }
    }
}

/// `--descargar-modelo`.
pub(super) fn descargar(repositorio: &str, fichero: &str) {
    match descargar_un_modelo(repositorio, fichero) {
        Ok(revision::traer::Traido::Descargado(hecho)) => {
            println!("{}", revision::mensajes::descarga_hecha(&hecho))
        }
        Ok(revision::traer::Traido::YaEstaba(ruta)) => {
            println!("{}", revision::mensajes::ya_estaba(&ruta))
        }
        Err(fallo) => salir_por_la_revision(&fallo),
    }
}

/// Sin motor. Mide la tarjeta, lee el registro, pregunta a Hugging Face y repone lo que falte.
fn buscar_en_la_revision() -> Resultado<revision::buscar::BusquedaHecha> {
    let config = Config::cargar(&ruta_de_la_configuracion())?;
    revision::ordenes::buscar(&config, &mut |aviso| {
        println!("{}", revision::mensajes::aviso_de_reposicion(&aviso))
    })
}

/// Sin motor ni red. De la tarjeta solo hace falta su nombre.
fn proponer_en_la_revision() -> Resultado<revision::proponer::PropuestaHecha> {
    revision::ordenes::proponer(&Config::cargar(&ruta_de_la_configuracion())?)
}

/// Sin motor, GPU ni red.
fn retirar_un_modelo(fichero: &str) -> Resultado<revision::retirada::Retirada> {
    let config = Config::cargar(&ruta_de_la_configuracion())?;
    revision::ordenes::retirar(&config, fichero, &mut |se_lee, bytes| {
        println!(
            "{}",
            revision::mensajes::va_a_leer_lo_que_se_retira(se_lee, bytes)
        )
    })
}

/// Sin GPU. Del TOML hace falta `[revision]` y, para saber qué carga el motor, `[motor] binario`.
/// Si el motor no carga el fichero, en una terminal se pregunta; si la entrada no es una
/// terminal, nadie puede contestar y no se baja.
fn descargar_un_modelo(repositorio: &str, fichero: &str) -> Resultado<revision::traer::Traido> {
    use std::io::IsTerminal;
    let config = Config::cargar(&ruta_de_la_configuracion())?;
    let quien = if std::io::stdin().is_terminal() {
        revision::traer::QuienDescarga::Persona(&preguntar_en_la_terminal)
    } else {
        revision::traer::QuienDescarga::Nadie
    };
    revision::ordenes::descargar(&config, repositorio, fichero, quien, &mut |aviso| {
        println!("{}", revision::mensajes::aviso_de_descarga(&aviso))
    })
}

/// Enseña `pregunta` y lee una línea de la entrada: la respuesta de la persona.
fn preguntar_en_la_terminal(pregunta: &str) -> Resultado<String> {
    use std::io::Write;
    print!("{pregunta} ");
    let sin_leer = |causa: std::io::Error| {
        Error::Revision(revision::mensajes::la_terminal_no_contesto(&causa))
    };
    std::io::stdout().flush().map_err(sin_leer)?;
    let mut respuesta = String::new();
    std::io::stdin()
        .read_line(&mut respuesta)
        .map_err(sin_leer)?;
    Ok(respuesta)
}

fn salir_por_la_revision(fallo: &Error) -> ! {
    eprintln!("{}", revision::mensajes::fallo(fallo));
    std::process::exit(CODIGO_DE_FALLO);
}
