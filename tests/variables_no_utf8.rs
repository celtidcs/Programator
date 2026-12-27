//! Una variable de entorno que no es texto (UTF-8) en el entorno de quien usa Programator no lo
//! hace abortar al leer las del sistema, con las que se componen el entorno del código aislado y
//! las carpetas vigiladas (`orden_acotada::variables_del_sistema`): la salta.
//!
//! `std::env::vars` «will panic if any key or value in the
//! environment is not valid unicode» (<https://doc.rust-lang.org/std/env/fn.vars.html>), y un
//! `preparar:` o la fase de comprobar del banco abortaban el ciclo. Para no ensuciar el entorno de
//! las demás pruebas, que corren a la vez en hilos, la lectura se hace en otro proceso: este mismo
//! binario de pruebas, lanzado solo con la prueba interior y la variable puesta.

#![cfg(unix)]

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

/// La variable que no es texto, y la que dice a la prueba interior que lea.
const VARIABLE_NO_UTF8: &str = "PROGRAMATOR_PRUEBA_NO_UTF8";

/// Su valor: un byte que no puede empezar ningún carácter de UTF-8.
const VALOR_NO_UTF8: &[u8] = b"\xff\xfe";

/// Lo que escribe la prueba interior si leyó las variables sin abortar.
const LEIDAS: &str = "VARIABLES_LEIDAS";

/// Lee las variables del sistema solo si la lanzó [`una_variable_que_no_es_texto_no_hace_abortar`]
/// (si no, no hace nada), y dice si la que no es texto quedó fuera.
#[test]
fn interior_lee_las_variables_del_sistema() {
    if std::env::var_os(VARIABLE_NO_UTF8).is_none() {
        return;
    }
    let variables = programator::orden_acotada::variables_del_sistema();
    assert!(!variables.contains_key(VARIABLE_NO_UTF8));
    assert!(variables.contains_key("PATH"));
    println!("{LEIDAS}");
}

#[test]
fn una_variable_que_no_es_texto_no_hace_abortar() {
    let salida = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "interior_lee_las_variables_del_sistema",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(VARIABLE_NO_UTF8, OsStr::from_bytes(VALOR_NO_UTF8))
        .output()
        .unwrap();

    let texto = format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
    assert!(salida.status.success(), "{texto}");
    assert!(texto.contains(LEIDAS), "{texto}");
}
