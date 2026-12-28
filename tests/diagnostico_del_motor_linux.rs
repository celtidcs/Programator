//! Lo que dice `--diagnostico` en Linux de un motor que no se puede lanzar.
//!
//! Va sola en su fichero: copia el ejecutable, porque Programator lee el `programator.toml` que tiene
//! al lado, y lo lanza. Ninguna otra prueba de este proceso lanza nada mientras tanto (un fichero que
//! otro proceso tiene abierto para escribir no se puede ejecutar: «Text file busy»).

#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// El byte bajo de `e_machine` y el valor de `EM_S390`, un procesador que no es el de ningún equipo
/// de pruebas (<https://man7.org/linux/man-pages/man5/elf.5.html>).
const SITIO_DEL_PROCESADOR: usize = 18;
const EM_S390: u8 = 22;

#[test]
fn el_diagnostico_dice_que_el_motor_no_se_puede_lanzar() {
    let raiz = tempfile::tempdir().unwrap();
    let carpeta = raiz.path();
    let programa = carpeta.join("programator");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    // Sin consultar la red: la prueba solo mira el motor.
    std::fs::write(
        carpeta.join("programator.toml"),
        "[motor]\nbinario = \"llama-server\"\nmodelo = \"m.gguf\"\n\
         [actualizaciones]\ncomprobar = false\nmotor = \"nunca\"\n",
    )
    .unwrap();
    let motor = carpeta.join("llama-server");
    let mut de_otro_procesador = std::fs::read(&programa).unwrap();
    de_otro_procesador[SITIO_DEL_PROCESADOR] = EM_S390;

    for (contenido, se_lanza) in [
        (Vec::new(), false),
        (b"b100".to_vec(), false),
        (de_otro_procesador, false),
        (b"#!/bin/sh\nexit 0\n".to_vec(), true),
        // Contesta mal, pero se lanza.
        (b"#!/bin/sh\nexit 1\n".to_vec(), true),
        // El código con que termina el cargador si falta una biblioteca.
        (b"#!/bin/sh\nexit 127\n".to_vec(), false),
    ] {
        std::fs::write(&motor, contenido).unwrap();
        std::fs::set_permissions(&motor, std::fs::Permissions::from_mode(0o755)).unwrap();
        let salida = Command::new(&programa)
            .arg("--diagnostico")
            .current_dir(carpeta)
            .output()
            .unwrap();
        let texto = format!(
            "{}{}",
            String::from_utf8_lossy(&salida.stdout),
            String::from_utf8_lossy(&salida.stderr)
        );
        assert!(salida.status.success(), "{texto}");
        // Uno que no se puede lanzar no se cuenta como instalado sin CUDA.
        assert_eq!(texto.contains("NO SE PUEDE LANZAR"), !se_lanza, "{texto}");
        assert_eq!(texto.contains("SIN CUDA"), se_lanza, "{texto}");
    }
}
