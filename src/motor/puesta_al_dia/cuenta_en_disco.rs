//! Una cuenta de veces de una compilación, en un fichero TOML de la carpeta de las herramientas:
//! cuántas seguidas no arrancó ([`super::sin_arrancar`]) y cuántas perdió su `llama-server`
//! ([`super::sin_ejecutable`]). La escribe Programator, nunca el modelo.

use std::path::Path;

use serde::Deserialize;

use crate::error::Resultado;
use crate::ficheros;
use crate::motor::compilacion::NumeroDeCompilacion;

#[derive(Debug, Deserialize)]
struct CuentaCruda {
    compilacion: String,
    veces: u32,
}

/// La cuenta que dice `texto`; `None` si no se entiende, que es como no tener ninguna: a lo sumo
/// se vuelve a empezar a contar.
pub(super) fn leer_texto(texto: &str) -> Option<(NumeroDeCompilacion, u32)> {
    let cruda = toml::from_str::<CuentaCruda>(texto).ok()?;
    Some((
        NumeroDeCompilacion::desde_texto(&cruda.compilacion)?,
        cruda.veces,
    ))
}

/// El texto del fichero, con `explicacion`, sus líneas de comentario, delante.
pub(super) fn componer(explicacion: &str, compilacion: NumeroDeCompilacion, veces: u32) -> String {
    format!("{explicacion}compilacion = \"{compilacion}\"\nveces = {veces}\n")
}

/// La cuenta guardada en `ruta`; `None` si no hay fichero o no se entiende.
pub(super) fn leer(ruta: &Path) -> Option<(NumeroDeCompilacion, u32)> {
    std::fs::read_to_string(ruta)
        .ok()
        .and_then(|texto| leer_texto(&texto))
}

/// Deja `texto` en `ruta`, de una vez, o borra el fichero si es `None`.
///
/// Errores: los de escribir o borrar el fichero, con su ruta; si no se pudo escribir, sigue el que
/// había.
pub(super) fn guardar(ruta: &Path, texto: Option<String>) -> Resultado<()> {
    match texto {
        Some(texto) => ficheros::escribir_de_una_vez(ruta, &texto),
        None => ficheros::borrar_fichero_si_existe(ruta),
    }
}
