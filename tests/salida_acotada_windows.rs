//! Barrera en Windows: lo que escribe una orden no hace crecer la memoria de Programator.
//!
//! Es la misma barrera que `salida_acotada_linux.rs`: cada salida de una orden se leía entera en
//! memoria, y el código del modelo, con su tope de memoria, hacía crecer la de Programator
//! escribiendo sin parar. Ahora se guardan solo los últimos `salida_maxima_mib` y lo de antes se
//! descarta y se dice. Escribe con PowerShell, que viene con Windows, y el pico de memoria de este
//! proceso (`PeakWorkingSet64` de Get-Process) también se pregunta a PowerShell, para no llamar a
//! la API de Windows desde la prueba.
//!
//! Va en su propio binario de pruebas, con una sola prueba: el pico de memoria es del proceso
//! entero, y otra prueba a la vez lo movería.

#![cfg(windows)]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use programator::orden_acotada::{
    ejecutar_con_tope_entorno_y_contencion, DesenlaceDeOrden, EntornoDeLaOrden, TodoElArbol,
};

/// Lo que escribe la orden: 512 trozos de 1 MiB, 512 MiB.
const TROZOS_DE_UN_MIB: u32 = 512;
/// Lo que se guarda de cada salida en la prueba: 1 MiB.
const TOPE: usize = 1024 * 1024;
/// Lo más que puede subir el pico de memoria de este proceso mientras corre la orden: 64 MiB, el
/// tope dos veces y mucho margen para los hilos; leída entera, la salida subiría 512 MiB.
const SUBIDA_MAXIMA: u64 = 64 * 1024 * 1024;

/// El pico de memoria de este proceso, en bytes, según Get-Process.
fn pico() -> u64 {
    let salida = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id()),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&salida.stdout)
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn una_salida_enorme_no_sube_la_memoria_de_programator() {
    let carpeta = tempfile::tempdir().unwrap();
    let antes = pico();
    let guion = format!(
        "$t = 'x' * 1048576; $o = [Console]::OpenStandardOutput(); \
         $b = [Text.Encoding]::ASCII.GetBytes($t); \
         for ($i = 0; $i -lt {TROZOS_DE_UN_MIB}; $i++) {{ $o.Write($b, 0, $b.Length) }}; $o.Flush()"
    );

    let desenlace = ejecutar_con_tope_entorno_y_contencion(
        "powershell",
        &["-NoProfile".to_string(), "-Command".to_string(), guion],
        Path::new(carpeta.path()),
        Duration::from_secs(300),
        EntornoDeLaOrden::EncimaDelHeredado(&[]),
        &mut TodoElArbol::default(),
        TOPE,
    );

    let despues = pico();
    println!("PICO_ANTES={antes} PICO_DESPUES={despues}");
    match desenlace {
        DesenlaceDeOrden::Terminada { exito, salida, .. } => {
            assert!(exito);
            assert!(
                salida.starts_with("[Programator:"),
                "{}",
                salida.chars().take(200).collect::<String>()
            );
            assert!(salida.len() < TOPE + 1024, "{}", salida.len());
            assert!(salida.ends_with("xxxx"));
        }
        otro => panic!("{otro:?}"),
    }
    assert!(
        despues.saturating_sub(antes) < SUBIDA_MAXIMA,
        "el pico subió de {antes} a {despues} bytes"
    );
}
