//! Lo que dice el arranque de las cifras que hasta la 1.7.1 se midieron con una sola parte de un modelo
//! partido.
//!
//! Va sola en su fichero: copia el ejecutable y lo lanza, y ninguna otra prueba de este proceso lanza
//! nada mientras tanto (en Linux, un fichero que otro proceso tiene abierto para escribir no se puede
//! ejecutar: «Text file busy»).

use std::process::Command;

/// La entrada del registro de un modelo, con lo mínimo que tiene que llevar.
fn entrada(nombre: &str, version: &str) -> String {
    format!(
        "[[modelo]]\nnombre = \"{nombre}\"\nhuella_sha256 = \"{nombre}\"\ntarjeta = \"T\"\n\
         compilacion_motor = \"b10993\"\nversion_programator = \"{version}\"\n\
         medido_el = \"2026-11-12 12:19\"\ntanda = \"t\"\nsemillas = [42]\ncontexto = 32768\n\
         cache_kv = \"q8_0\"\n\n[modelo.familias]\noficio = 1.8\n\n[[modelo.clase]]\n\
         clase = \"diagnostico\"\ninventados = 0\n\n"
    )
}

#[test]
fn el_arranque_avisa_de_los_trozos_hasta_que_se_mide_el_modelo_entero() {
    let raiz = tempfile::tempdir().unwrap();
    let carpeta = raiz.path();
    let programa = carpeta.join(format!("programator{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    // Sin consultar la red: la prueba solo mira el registro.
    std::fs::write(
        carpeta.join("programator.toml"),
        "[motor]\nmodelo = \"m.gguf\"\n[agente]\nregistro_de_modelos = \"registro.toml\"\n\
         [actualizaciones]\ncomprobar = false\nmotor = \"nunca\"\n",
    )
    .unwrap();
    let registro = [
        entrada("medido-00001-of-00002", "1.7.1"),
        entrada("medido", "1.8.0"),
        entrada("pendiente-00001-of-00002", "1.7.1"),
    ];
    std::fs::write(carpeta.join("registro.toml"), registro.concat()).unwrap();

    let salida = Command::new(&programa)
        .arg("--diagnostico")
        .current_dir(carpeta)
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&salida.stdout);
    let errores = String::from_utf8_lossy(&salida.stderr);
    assert!(salida.status.success(), "{texto}\n{errores}");
    assert!(
        texto.contains("pendiente-00001-of-00002: el registro de modelos guarda las cifras"),
        "{texto}\n{errores}"
    );
    assert!(!texto.contains("medido-00001-of-00002"), "{texto}");
}
