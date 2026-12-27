//! En Linux, las carpetas de los avisos de las órdenes (`arbol_de_procesos::aviso`) no se quedan en
//! el temporal cuando Programator sale por Ctrl+C o por una señal de terminar con una orden en
//! marcha; y las que deja un `kill -9`, contra el que no hay manejador, las borra el siguiente
//! Programator al crear su primer aviso.
//!
//! Hace de Programator otro proceso de esta misma prueba (`hace_de_programator`, con la variable
//! [`VARIABLE_DEL_PAPEL`]): instala el manejador de las señales como la sesión, pide el vigía y
//! lanza una orden larga. Su temporal es una carpeta propia de la prueba, para no mirar las
//! carpetas de otros procesos.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// La variable que convierte a este proceso de prueba en el Programator de mentira.
const VARIABLE_DEL_PAPEL: &str = "PROGRAMATOR_PRUEBA_AVISOS_POR_SENAL";

/// Lo que vive la orden del Programator de mentira, si nadie la corta: mucho más que cualquier
/// espera de aquí.
const VIDA_S: u64 = 300;

/// Lo que se espera, como mucho, a que el Programator de mentira tenga su aviso o termine.
const PLAZO: Duration = Duration::from_secs(20);

/// El principio del nombre de las carpetas de los avisos, como lo pone Programator.
const PREFIJO_DE_LAS_CARPETAS: &str = "programator-avisos-";

/// El papel de Programator: solo hace algo cuando lo lanza la otra prueba.
#[test]
fn hace_de_programator() {
    if std::env::var_os(VARIABLE_DEL_PAPEL).is_none() {
        return;
    }
    programator::arbol_de_procesos::al_interrumpir(|_| {}).unwrap();
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );
    let _ = programator::orden_acotada::ejecutar_con_tope(
        "sleep",
        &[VIDA_S.to_string()],
        Path::new("/"),
        Duration::from_secs(2 * VIDA_S),
    );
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

/// Las carpetas de avisos que hay en `temporal`.
fn carpetas_de_avisos(temporal: &Path) -> Vec<PathBuf> {
    let mut carpetas: Vec<PathBuf> = std::fs::read_dir(temporal)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(PREFIJO_DE_LAS_CARPETAS)
        })
        .map(|e| e.path())
        .collect();
    carpetas.sort();
    carpetas
}

/// Lanza el Programator de mentira con `temporal` de temporal del sistema y espera a que tenga
/// una carpeta de aviso que no sea ninguna de `antes`.
fn lanzar_con_su_aviso(temporal: &Path, antes: &[PathBuf]) -> Child {
    let mut programator = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "hace_de_programator", "--test-threads", "1"])
        .env(VARIABLE_DEL_PAPEL, "1")
        .env("TMPDIR", temporal)
        .spawn()
        .unwrap();
    let con_aviso = esperar(|| {
        carpetas_de_avisos(temporal)
            .iter()
            .any(|c| !antes.contains(c))
    });
    if !con_aviso {
        let _ = programator.kill();
        let _ = programator.wait();
    }
    assert!(con_aviso, "el Programator de mentira no creó su aviso");
    programator
}

/// Le manda `senal` y espera a que termine.
fn interrumpir(programator: &mut Child, senal: &str) {
    let _ = Command::new("kill")
        .args([&format!("-{senal}"), &programator.id().to_string()])
        .status();
    let terminado = esperar(|| matches!(programator.try_wait(), Ok(Some(_))));
    if !terminado {
        let _ = programator.kill();
    }
    let _ = programator.wait();
    assert!(terminado, "con {senal}: no terminó");
}

#[test]
fn al_salir_por_una_senal_no_queda_la_carpeta_del_aviso() {
    for senal in ["TERM", "INT", "HUP"] {
        let temporal = tempfile::tempdir().unwrap();
        let mut programator = lanzar_con_su_aviso(temporal.path(), &[]);

        interrumpir(&mut programator, senal);

        assert_eq!(
            carpetas_de_avisos(temporal.path()),
            Vec::<PathBuf>::new(),
            "con {senal}"
        );
    }
}

#[test]
fn la_carpeta_que_deja_un_kill_9_la_borra_el_siguiente_programator() {
    let temporal = tempfile::tempdir().unwrap();
    let mut muerto = lanzar_con_su_aviso(temporal.path(), &[]);
    interrumpir(&mut muerto, "KILL");
    let restos = carpetas_de_avisos(temporal.path());
    assert_eq!(restos.len(), 1, "{restos:?}");

    let mut siguiente = lanzar_con_su_aviso(temporal.path(), &restos);
    let quedan = carpetas_de_avisos(temporal.path());
    interrumpir(&mut siguiente, "TERM");

    assert!(!quedan.contains(&restos[0]), "{quedan:?}");
    assert_eq!(quedan.len(), 1, "{quedan:?}");
}
