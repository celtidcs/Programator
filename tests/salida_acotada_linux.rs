//! Barrera: lo que escribe una orden no hace crecer la memoria de Programator.
//!
//! Antes, cada salida de una orden se leía entera en memoria: el código del modelo, con su tope de
//! memoria, hacía crecer la de Programator escribiendo sin parar (el pico subió a 4 GB en 4 s,
//! medido el 19/12/2026 en una máquina Linux de pruebas). Ahora se guardan solo los últimos
//! `salida_maxima_mib` y lo de antes se descarta y se dice.
//!
//! Va en su propio binario de pruebas, con una sola prueba: el pico de memoria (`VmHWM`) es del
//! proceso entero, y otra prueba a la vez lo movería.

#![cfg(target_os = "linux")]

use std::path::Path;
use std::time::Duration;

use programator::orden_acotada::{
    ejecutar_con_tope_entorno_y_contencion, DesenlaceDeOrden, EntornoDeLaOrden, TodoElArbol,
};

/// Lo que escribe la orden: 1 GiB.
const ESCRITO: &str = "1073741824";
/// Lo que se guarda de cada salida en la prueba: 1 MiB.
const TOPE: usize = 1024 * 1024;
/// Lo más que puede subir el pico de memoria de este proceso mientras corre la orden: 64 MiB, el
/// tope dos veces y mucho margen para los hilos; leída entera, la salida subiría 1 GiB.
const SUBIDA_MAXIMA_KB: u64 = 64 * 1024;

/// El pico de memoria residente de este proceso, en kB (`VmHWM`, proc(5)).
fn pico_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|linea| linea.strip_prefix("VmHWM:"))
        .and_then(|resto| resto.split_whitespace().next())
        .and_then(|kb| kb.parse().ok())
        .unwrap()
}

#[test]
fn una_salida_enorme_no_sube_la_memoria_de_programator() {
    let carpeta = tempfile::tempdir().unwrap();
    let antes = pico_kb();

    let desenlace = ejecutar_con_tope_entorno_y_contencion(
        "sh",
        &[
            "-c".to_string(),
            format!("head -c {ESCRITO} /dev/zero | tr '\\0' x"),
        ],
        Path::new(carpeta.path()),
        Duration::from_secs(120),
        EntornoDeLaOrden::EncimaDelHeredado(&[]),
        &mut TodoElArbol::default(),
        TOPE,
    );

    let despues = pico_kb();
    println!("PICO_ANTES_KB={antes} PICO_DESPUES_KB={despues}");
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
        despues.saturating_sub(antes) < SUBIDA_MAXIMA_KB,
        "el pico subió de {antes} kB a {despues} kB"
    );
}
