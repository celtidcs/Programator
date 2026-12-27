//! El lanzador ligado de Linux (el del motor) lanza un programa cuya ruta no es UTF-8 tal cual: en
//! Linux una ruta son bytes, y cambiarla por texto la estropearía (con U+FFFD) y el programa no se
//! encontraría.
//!
//! Va sola en su fichero: crea un guion y lo ejecuta, y ninguna otra prueba de este proceso lanza
//! nada mientras tanto (en Linux, un fichero que otro proceso tiene abierto para escribir no se
//! puede ejecutar: «Text file busy»).

#![cfg(target_os = "linux")]

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

/// Lo que escribe el programa si llega a correr.
const CORRIO: &str = "EL_PROGRAMA_CORRIO";

/// Un nombre de carpeta que no es UTF-8: `0xFF` no aparece nunca en UTF-8.
const NOMBRE_NO_UTF8: &[u8] = b"motor-\xff-x";

#[test]
fn el_lanzador_ligado_lanza_un_programa_con_una_ruta_que_no_es_utf8() {
    let base = tempfile::tempdir().unwrap();
    let carpeta = base.path().join(OsStr::from_bytes(NOMBRE_NO_UTF8));
    std::fs::create_dir(&carpeta).unwrap();
    let programa = carpeta.join("motor");
    std::fs::write(&programa, format!("#!/bin/sh\necho {CORRIO}\n")).unwrap();
    std::fs::set_permissions(&programa, std::fs::Permissions::from_mode(0o755)).unwrap();
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );

    let salida = programator::arbol_de_procesos::orden_ligada(programa.as_os_str())
        .output()
        .unwrap();

    let texto = String::from_utf8_lossy(&salida.stdout);
    assert!(
        salida.status.success() && texto.contains(CORRIO),
        "{:?}: {texto} {}",
        salida.status,
        String::from_utf8_lossy(&salida.stderr)
    );
}
