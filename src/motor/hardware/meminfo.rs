//! La RAM del sistema en Linux, leída de `/proc/meminfo`.
//!
//! Fuentes: `proc_meminfo(5)` (https://man7.org/linux/man-pages/man5/proc_meminfo.5.html): cada
//! línea es un nombre, dos puntos, el valor y una unidad opcional; `MemTotal` es la RAM usable y
//! `MemAvailable`, «an estimate of how much memory is available for starting new applications,
//! without swapping», desde Linux 3.14. La unidad `kB` son 1024 bytes: el núcleo la escribe con
//! `show_val_kb`, que pasa de páginas a kB con `num << (PAGE_SHIFT - 10)`
//! (https://github.com/torvalds/linux/blob/master/fs/proc/meminfo.c).

use super::Ram;

/// Dónde publica el núcleo la memoria del sistema.
#[cfg(target_os = "linux")]
const RUTA_DE_MEMINFO: &str = "/proc/meminfo";
/// Bytes de un `kB` de `/proc/meminfo`.
const BYTES_POR_KB: u64 = 1024;
const CLAVE_TOTAL: &str = "MemTotal";
const CLAVE_DISPONIBLE: &str = "MemAvailable";
const UNIDAD: &str = "kB";

/// La RAM del sistema, o `None` si no se puede leer.
#[cfg(target_os = "linux")]
pub fn describir_ram() -> Option<Ram> {
    interpretar(&std::fs::read_to_string(RUTA_DE_MEMINFO).ok()?)
}

/// La RAM que dice un texto con el formato de `/proc/meminfo`. `None` si falta `MemTotal` o
/// `MemAvailable` (un núcleo anterior al 3.14), o si alguna no se entiende.
pub fn interpretar(texto: &str) -> Option<Ram> {
    let total = valor(texto, CLAVE_TOTAL)?;
    let disponible = valor(texto, CLAVE_DISPONIBLE)?;
    (total > 0 && disponible <= total).then_some(Ram { total, disponible })
}

/// El valor en bytes de la línea `clave`, que tiene que venir en `kB`.
fn valor(texto: &str, clave: &str) -> Option<u64> {
    let resto = texto.lines().find_map(|linea| {
        let (nombre, resto) = linea.split_once(':')?;
        (nombre.trim() == clave).then_some(resto)
    })?;
    let mut partes = resto.split_whitespace();
    let numero: u64 = partes.next()?.parse().ok()?;
    (partes.next()? == UNIDAD && partes.next().is_none())
        .then(|| numero.checked_mul(BYTES_POR_KB))
        .flatten()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const EJEMPLO: &str = "MemTotal:       16303088 kB\n\
                           MemFree:         1203456 kB\n\
                           MemAvailable:    9876543 kB\n\
                           Buffers:          123456 kB\n";

    #[test]
    fn a1_un_meminfo_de_ejemplo_da_la_ram_exacta() {
        assert_eq!(
            interpretar(EJEMPLO),
            Some(Ram {
                total: 16_303_088 * 1024,
                disponible: 9_876_543 * 1024,
            })
        );
    }

    #[test]
    fn a1_sin_memavailable_no_se_sabe() {
        assert_eq!(
            interpretar("MemTotal:       16303088 kB\nMemFree:  1 kB\n"),
            None
        );
    }

    #[test]
    fn a1_un_meminfo_mal_formado_no_se_sabe() {
        assert_eq!(interpretar(""), None);
        assert_eq!(
            interpretar("MemTotal: mucho kB\nMemAvailable: 1 kB\n"),
            None
        );
        assert_eq!(interpretar("MemTotal: 10 MB\nMemAvailable: 1 kB\n"), None);
        assert_eq!(interpretar("MemTotal: 10 kB\nMemAvailable: 20 kB\n"), None);
        assert_eq!(interpretar("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
    }

    #[test]
    fn a1_una_clave_que_empieza_igual_no_se_confunde() {
        let texto = "MemTotalX: 5 kB\nMemTotal: 10 kB\nMemAvailable: 4 kB\n";
        assert_eq!(
            interpretar(texto),
            Some(Ram {
                total: 10 * 1024,
                disponible: 4 * 1024,
            })
        );
    }
}
