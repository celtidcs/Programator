//! Lo que dicen `--comprobar-motor` y `--banco` del modelo que se les pide antes de lanzar ningún
//! motor: que hay otro con el mismo nombre y se usa ese, y que su fichero está cortado.
//!
//! Va sola en su fichero: copia el ejecutable y lo lanza, y ninguna otra prueba de este proceso lanza
//! nada mientras tanto (en Linux, un fichero que otro proceso tiene abierto para escribir no se puede
//! ejecutar: «Text file busy»).

use std::path::Path;
use std::process::{Command, Output};

/// Una parte que no manda, porque el fichero entero se llama igual.
const PARTE: &str = "m-00001-of-00002.gguf";
/// El principio de un GGUF de la versión 3, cortado ahí.
const GGUF_CORTADO: &[u8] = b"GGUF\x03\x00\x00\x00";

/// Lanza `programa` en `carpeta` y devuelve su salida y lo que escribió en la de errores.
fn lanzar(programa: &Path, carpeta: &Path, argumentos: &[&str]) -> (Output, String) {
    let salida = Command::new(programa)
        .args(argumentos)
        .current_dir(carpeta)
        .output()
        .unwrap();
    let errores = String::from_utf8_lossy(&salida.stderr).into_owned();
    (salida, errores)
}

#[test]
fn se_avisa_del_otro_modelo_y_del_fichero_cortado_sin_lanzar_el_motor() {
    let raiz = tempfile::tempdir().unwrap();
    let carpeta = raiz.path();
    let programa = carpeta.join(format!("programator{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    std::fs::write(
        carpeta.join("programator.toml"),
        format!("[motor]\nmodelo = \"{PARTE}\"\n"),
    )
    .unwrap();
    std::fs::write(carpeta.join("m.gguf"), GGUF_CORTADO).unwrap();
    std::fs::write(carpeta.join(PARTE), GGUF_CORTADO).unwrap();

    let (salida, errores) = lanzar(
        &programa,
        carpeta,
        &["--comprobar-motor", "no-hay-motor", PARTE],
    );
    assert!(errores.contains("se usa «m.gguf»"), "{errores}");
    assert!(
        errores.contains("m.gguf» no está entero"),
        "sin decir qué fichero está cortado: {errores}"
    );
    assert_eq!(salida.status.code(), Some(1), "{errores}");
    // Ni tabla de la comprobación ni enlace para avisar al autor.
    assert!(salida.stdout.is_empty(), "{salida:?}");

    let (salida, errores) = lanzar(&programa, carpeta, &["--banco", "no-hay-banco"]);
    assert!(errores.contains("se usa «m.gguf»"), "{errores}");
    assert_eq!(salida.status.code(), Some(1), "{errores}");
}
