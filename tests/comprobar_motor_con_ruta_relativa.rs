//! `--comprobar-motor` con el motor y el modelo escritos desde la carpeta de quien lanza la orden:
//! el motor se pregunta desde su propia carpeta, y una ruta relativa tiene que seguir apuntando al
//! mismo sitio.
//!
//! Va sola en su fichero: crea un guion y lo ejecuta, y ninguna otra prueba de este proceso lanza
//! nada mientras tanto (en Linux, un fichero que otro proceso tiene abierto para escribir no se
//! puede ejecutar: «Text file busy»).

use std::path::Path;
use std::process::Command;

/// Lo que contesta `llama-server --version` en la b13368, y la compilación que se lee de ahí, que
/// sale en el enlace del aviso al autor.
const VERSION: &str = "version: 1.2.0-dev (build 13368, commit 7b923e60a)";
const COMPILACION: &str = "b13368";

/// El fichero del motor de mentira, con la extensión que Windows necesita para lanzar un guion.
const MOTOR: &str = if cfg!(windows) {
    "motor.cmd"
} else {
    "motor.sh"
};

/// Un motor de mentira que dice su compilación, acepta todas las opciones y no llega a arrancar.
fn escribir_el_motor(ruta: &Path) {
    #[cfg(windows)]
    let guion = format!(
        "@if \"%1\"==\"--version\" goto version\r\n\
         @echo %* | findstr /C:\"--help\" >nul && exit /b 0\r\n@exit /b 1\r\n\
         :version\r\n@echo {VERSION}\r\n@exit /b 0\r\n"
    );
    #[cfg(not(windows))]
    let guion = format!(
        "#!/bin/sh\nfor a in \"$@\"; do\n  case \"$a\" in\n    \
         --version) echo '{VERSION}'; exit 0 ;;\n    --help) exit 0 ;;\n  esac\ndone\nexit 1\n"
    );
    std::fs::write(ruta, guion).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn el_motor_se_encuentra_con_una_ruta_relativa_y_con_solo_su_nombre() {
    let carpeta = tempfile::tempdir().unwrap();
    let subcarpeta = carpeta.path().join("motor");
    std::fs::create_dir(&subcarpeta).unwrap();
    escribir_el_motor(&subcarpeta.join(MOTOR));
    escribir_el_motor(&carpeta.path().join(MOTOR));
    std::fs::write(carpeta.path().join("m.gguf"), b"no es un gguf").unwrap();

    for binario in [Path::new("motor").join(MOTOR), MOTOR.into()] {
        let salida = Command::new(env!("CARGO_BIN_EXE_programator"))
            .arg("--comprobar-motor")
            .arg(&binario)
            .arg("m.gguf")
            .current_dir(carpeta.path())
            .output()
            .unwrap();

        let texto = String::from_utf8_lossy(&salida.stdout);
        let errores = String::from_utf8_lossy(&salida.stderr);
        let opciones = texto
            .lines()
            .find(|linea| linea.starts_with("acepta las opciones"))
            .unwrap_or_default();
        assert!(
            opciones.ends_with("bien"),
            "{}: {texto}{errores}",
            binario.display()
        );
        assert!(
            texto.contains(COMPILACION),
            "{}: {texto}{errores}",
            binario.display()
        );
    }
}
