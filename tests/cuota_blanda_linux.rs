//! La cuota de procesos que reparte Programator en Linux es el tope blando de `RLIMIT_NPROC`, el
//! que aplica el núcleo, y no el duro: «The soft limit is the value that the kernel enforces for
//! the corresponding resource. The hard limit acts as a ceiling for the soft limit» (getrlimit(2),
//! <https://man7.org/linux/man-pages/man2/getrlimit.2.html>). Con el duro, el código del modelo se
//! quedaría con la mitad de una cuota que tu usuario no tiene, y dejaría sin procesos a tus
//! programas.
//!
//! Va sola en su fichero de pruebas: baja el tope blando de este proceso un momento, y no debe
//! cruzarse con las demás.

#![cfg(target_os = "linux")]

use nix::sys::resource::{getrlimit, setrlimit, Resource, RLIM_INFINITY};
use programator::banco::comprobacion::cuota_de_procesos::medir;

/// Cuánto por debajo del duro se pone el blando: lo bastante para distinguirlos, y sin acercarse
/// a lo que usan las pruebas.
const DISTANCIA_AL_DURO: u64 = 1000;

/// Un blando cualquiera, por encima de lo que usan las pruebas, si el duro es infinito.
const BLANDO_SI_EL_DURO_ES_INFINITO: u64 = 1_000_000;

#[test]
fn la_cuota_medida_es_el_tope_blando_y_no_el_duro() {
    let (blando_de_antes, duro) = getrlimit(Resource::RLIMIT_NPROC).unwrap();
    let blando = if duro == RLIM_INFINITY {
        BLANDO_SI_EL_DURO_ES_INFINITO
    } else {
        duro - DISTANCIA_AL_DURO
    };
    setrlimit(Resource::RLIMIT_NPROC, blando, duro).unwrap();

    let medida = medir();

    setrlimit(Resource::RLIMIT_NPROC, blando_de_antes, duro).unwrap();
    let cuota = medida.unwrap();
    assert_eq!(cuota.tope, Some(blando), "duro {duro}: {cuota:?}");
}
