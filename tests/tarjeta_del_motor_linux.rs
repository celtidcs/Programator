//! Lo que dicen `--diagnostico` y `--comprobar-motor` en Linux de un motor con CUDA que no ve ninguna
//! tarjeta.
//!
//! Va sola en su fichero: escribe guiones y los lanza, y ninguna otra prueba de este proceso lanza nada
//! mientras tanto (un fichero que otro proceso tiene abierto para escribir no se puede ejecutar: «Text
//! file busy»).

#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// Con una biblioteca de CUDA al lado y un motor que dice que no ve ninguna tarjeta, lo dicen el
/// diagnóstico, con y sin tarjeta en el equipo, y la comprobación, solo si la hay. La tarjeta la da un
/// `nvidia-smi` de mentira que va antes en el PATH.
#[test]
fn el_motor_que_no_ve_ninguna_tarjeta_se_dice() {
    let raiz = tempfile::tempdir().unwrap();
    let carpeta = raiz.path();
    let programa = carpeta.join("programator");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    std::fs::write(
        carpeta.join("programator.toml"),
        "[motor]\nbinario = \"motor.sh\"\nmodelo = \"m.gguf\"\n\
         [actualizaciones]\ncomprobar = false\nmotor = \"nunca\"\n",
    )
    .unwrap();
    std::fs::write(carpeta.join("libggml-cuda.so"), b"").unwrap();
    std::fs::write(carpeta.join("m.gguf"), b"no es un gguf").unwrap();
    let guion = |nombre: &str, contenido: &str| {
        let ruta = carpeta.join(nombre);
        std::fs::write(&ruta, contenido).unwrap();
        std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let camino = format!(
        "{}:{}",
        carpeta.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let lo_que_dice = |argumentos: &[&str]| {
        let salida = Command::new(&programa)
            .args(argumentos)
            .current_dir(carpeta)
            .env("PATH", &camino)
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&salida.stdout),
            String::from_utf8_lossy(&salida.stderr)
        )
    };
    for (con_nvidia, dispositivo, no_la_ve) in [
        (true, "(none)", true),
        (false, "(none)", true),
        (true, "CUDA0: NVIDIA T400 (4096 MiB, 4000 MiB free)", false),
    ] {
        guion(
            "motor.sh",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n\
                 --version) echo 'version: 0.4.1-dev (build 10993, commit 583926e3a)' ;;\n\
                 --list-devices) echo 'Available devices:'; echo '  {dispositivo}' ;;\n\
                 *--help*) ;;\n*) exit 1 ;;\nesac\n"
            ),
        );
        guion(
            "nvidia-smi",
            if con_nvidia {
                "#!/bin/sh\necho 'Tesla T4, 16384, 16000'\n"
            } else {
                "#!/bin/sh\nexit 9\n"
            },
        );
        let texto = lo_que_dice(&["--diagnostico"]);
        assert_eq!(texto.contains("no ve ninguna tarjeta"), no_la_ve, "{texto}");
        assert_eq!(
            texto.contains("Puede que"),
            no_la_ve && con_nvidia,
            "{texto}"
        );
        let texto = lo_que_dice(&["--comprobar-motor", "motor.sh", "m.gguf"]);
        assert_eq!(
            texto.contains("no ve ninguna tarjeta"),
            no_la_ve && con_nvidia,
            "{texto}"
        );
    }

    // Con la biblioteca de CUDA cortada dice su versión, y muere con SIGBUS al cargarla.
    guion(
        "motor.sh",
        "#!/bin/sh\n\
         [ \"$1\" = --version ] || kill -BUS $$\n\
         echo 'version: 0.4.1-dev (build 10993, commit 583926e3a)'\n",
    );
    let texto = lo_que_dice(&["--diagnostico"]);
    assert!(texto.contains("NO SE PUEDE LANZAR"), "{texto}");
    assert!(texto.contains("falta alguna de las bibliotecas"), "{texto}");
}
