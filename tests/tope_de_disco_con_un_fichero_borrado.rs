//! Barrera: un fichero que se borra y se mantiene abierto cuenta para el tope de disco.
//!
//! Ya no está en ninguna carpeta, así que al medirlas no cuenta, pero sigue ocupando el disco:
//! 200 MiB así pasaban con un tope de 10 (medido el 19/12/2026 en una máquina Linux de pruebas).
//! Ahora se mide también lo que el disco tiene libre de menos desde que empezó la orden. Lo
//! escribe la propia prueba, en lugar de una orden, para medir igual en los dos sistemas.
//!
//! Va en su propio binario de pruebas, con una sola prueba: lo libre del disco es de todo el
//! equipo, y otras pruebas a la vez, que crean y borran ficheros, lo moverían.

use std::io::Write;
use std::process::Command;

use programator::banco::comprobacion::tope_de_disco::{ConTopeDeDisco, TopeDeDisco};
use programator::orden_acotada::{Contencion, TodoElArbol};

/// Lo que se escribe en el fichero borrado: 200 MiB.
const ESCRITO_MIB: usize = 200;
/// El tope de disco: 10 MiB.
const TOPE_MIB: u64 = 10;
/// Los bytes de un MiB.
const BYTES_POR_MIB: usize = 1024 * 1024;

#[test]
fn un_fichero_borrado_y_abierto_cuenta_para_el_tope() {
    let carpeta = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let tope = TopeDeDisco::de_mib(vec![carpeta.path().to_path_buf()], TOPE_MIB);
    let mut dentro = TodoElArbol::default();
    let mut contencion = ConTopeDeDisco::nueva(&mut dentro, Some(&tope));
    contencion.antes_de_lanzar(&mut Command::new("cualquiera"));
    let ruta = carpeta.path().join("borrado");
    let mut fichero = std::fs::File::create(&ruta).unwrap();
    std::fs::remove_file(&ruta).unwrap();
    let trozo = vec![1u8; BYTES_POR_MIB];
    for _ in 0..ESCRITO_MIB {
        fichero.write_all(&trozo).unwrap();
    }
    fichero.sync_all().unwrap();

    contencion.mientras_espera();

    let motivo = contencion.motivo_para_cortar();
    // Donde el sistema aún enseña el fichero borrado, cuenta por lo ocupado; donde ya no está,
    // solo por lo que bajó el libre del disco.
    let sigue_a_la_vista = std::fs::read_dir(carpeta.path()).unwrap().next().is_some();
    let esperado = if sigue_a_la_vista {
        "disco_maximo_mib"
    } else {
        "menos libres"
    };
    assert!(
        motivo
            .as_deref()
            .is_some_and(|motivo| motivo.contains(esperado)),
        "{motivo:?} (a la vista: {sigue_a_la_vista})"
    );
    drop(fichero);
}
