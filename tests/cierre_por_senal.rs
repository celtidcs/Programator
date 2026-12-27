//! En Linux, el registro de la sesión dice qué cerró a Programator: Ctrl+C (`SIGINT`), una señal de
//! terminar (`SIGTERM`) o el cierre de la terminal (`SIGHUP`), y Programator sale con el código de
//! esa señal.
//!
//! Hace de Programator otro proceso de esta misma prueba (`hace_de_programator`, con la variable
//! [`VARIABLE_DEL_PAPEL`]): entrega el registro al cierre ordenado como la sesión, instala el
//! manejador y espera. Esta prueba le manda la señal y lee el registro.

#![cfg(target_os = "linux")]

use programator::motor::proceso::{anotar_el_cierre_en, registrar_cierre_ordenado};
use programator::registro_tecnico::RegistroEnFichero;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// La variable que convierte a este proceso de prueba en el Programator de mentira; su valor es la
/// carpeta donde deja el registro y la marca de que ya escucha.
const VARIABLE_DEL_PAPEL: &str = "PROGRAMATOR_PRUEBA_CIERRE_POR_SENAL";

/// Lo que espera el Programator de mentira, si nadie lo interrumpe.
const VIDA: Duration = Duration::from_secs(300);

/// Lo que se espera, como mucho, a que el Programator de mentira esté listo o termine.
const PLAZO: Duration = Duration::from_secs(20);

/// El papel de Programator: solo hace algo cuando lo lanza la otra prueba.
#[test]
fn hace_de_programator() {
    let Some(carpeta) = std::env::var_os(VARIABLE_DEL_PAPEL).map(PathBuf::from) else {
        return;
    };
    let registro = RegistroEnFichero::abrir(&carpeta, &carpeta.join("sesion.log")).unwrap();
    anotar_el_cierre_en(Arc::new(registro));
    registrar_cierre_ordenado().unwrap();
    std::fs::write(carpeta.join("listo"), "").unwrap();
    std::thread::sleep(VIDA);
}

fn esperar(mut hasta: impl FnMut() -> bool) -> bool {
    let limite = Instant::now() + PLAZO;
    while !hasta() {
        if Instant::now() > limite {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Lanza el Programator de mentira, le manda `senal` y devuelve su código de salida y su registro.
fn interrumpir_con(senal: &str, carpeta: &Path) -> (Option<i32>, String) {
    let mut programator = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "hace_de_programator", "--test-threads", "1"])
        .env(VARIABLE_DEL_PAPEL, carpeta)
        .spawn()
        .unwrap();
    let listo = esperar(|| carpeta.join("listo").exists());
    let _ = Command::new("kill")
        .args([&format!("-{senal}"), &programator.id().to_string()])
        .status();
    let terminado = esperar(|| matches!(programator.try_wait(), Ok(Some(_))));
    if !terminado {
        let _ = programator.kill();
    }
    let estado = programator.wait().unwrap();
    assert!(
        listo,
        "con {senal}: el Programator de mentira no llegó a escuchar"
    );
    assert!(terminado, "con {senal}: no terminó");
    let codigo = estado.code().or(estado.signal().map(|s| -s));
    let registro = std::fs::read_to_string(carpeta.join("sesion.log")).unwrap_or_default();
    (codigo, registro)
}

#[test]
fn el_registro_dice_la_senal_que_llego_y_sale_con_su_codigo() {
    if std::env::var_os(VARIABLE_DEL_PAPEL).is_some() {
        return;
    }
    for (senal, texto, codigo) in [
        ("INT", "sesión terminada: por Ctrl+C", 130),
        (
            "TERM",
            "sesión terminada: por una señal de terminar (SIGTERM)",
            143,
        ),
        (
            "HUP",
            "sesión terminada: por el cierre de la terminal (SIGHUP)",
            129,
        ),
    ] {
        let carpeta = tempfile::tempdir().unwrap();

        let (salida, registro) = interrumpir_con(senal, carpeta.path());

        assert!(registro.contains(texto), "con {senal}: {registro}");
        assert_eq!(salida, Some(codigo), "con {senal}: {registro}");
    }
}
