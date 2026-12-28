//! Abrir en el disco la carpeta de una tanda nueva, que nunca es la de otra: dos tandas del mismo
//! modelo que empiezan en el mismo minuto llevan el mismo nombre.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::datos_de_la_tanda::carpeta_de_la_tanda;
use super::CARPETA_DE_RESULTADOS;
use crate::calendario::FechaHoraLocal;
use crate::error::{Error, Resultado};
use crate::ficheros::crear_carpeta;

/// El número que se añade al nombre de la segunda tanda de un minuto; la primera no lleva ninguno.
const NUMERO_DE_LA_SEGUNDA: usize = 2;

/// Crea la carpeta de una tanda nueva y la devuelve. Si el nombre ya está cogido, le añade un número.
/// Es el sistema quien dice si está cogido, al crearla: mirarlo antes dejaría un hueco en el que otra
/// podría quedársela.
pub(super) fn abrir_la_carpeta_de_la_tanda(
    carpeta_banco: &Path,
    ahora: &FechaHoraLocal,
    nombre_modelo: &str,
) -> Resultado<PathBuf> {
    crear_carpeta(&carpeta_banco.join(CARPETA_DE_RESULTADOS))?;
    let mut carpeta = carpeta_de_la_tanda(carpeta_banco, ahora, nombre_modelo);
    let mut numero = NUMERO_DE_LA_SEGUNDA;
    loop {
        match std::fs::create_dir(&carpeta) {
            Ok(()) => return Ok(carpeta),
            Err(causa) if causa.kind() == ErrorKind::AlreadyExists => {
                carpeta =
                    carpeta_de_la_tanda(carpeta_banco, ahora, &format!("{nombre_modelo}-{numero}"));
                numero += 1;
            }
            Err(causa) => {
                return Err(Error::Escritura {
                    ruta: carpeta,
                    causa,
                })
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn un_minuto() -> FechaHoraLocal {
        crate::calendario::en_la_zona_del_sistema(
            crate::calendario::dia(2026, 12, 28).at(15, 54, 0, 0),
        )
    }

    /// La segunda no toca lo que guardó la primera.
    #[test]
    fn dos_tandas_del_mismo_modelo_en_el_mismo_minuto_no_comparten_carpeta() {
        let banco = tempfile::tempdir().unwrap();
        let abrir = || abrir_la_carpeta_de_la_tanda(banco.path(), &un_minuto(), "Qwen").unwrap();
        let primera = abrir();
        std::fs::write(primera.join("pasadas.toml"), "de la primera").unwrap();
        let otras = [abrir(), abrir()];

        let resultados = banco.path().join(CARPETA_DE_RESULTADOS);
        assert_eq!(primera, resultados.join("2026-12-28-1554-Qwen"));
        assert_eq!(
            otras,
            ["2026-12-28-1554-Qwen-2", "2026-12-28-1554-Qwen-3"].map(|n| resultados.join(n))
        );
        assert_eq!(
            std::fs::read_to_string(primera.join("pasadas.toml")).unwrap(),
            "de la primera"
        );
        for otra in otras {
            assert_eq!(std::fs::read_dir(otra).unwrap().count(), 0);
        }
    }

    /// Todas a la vez: el sistema da cada nombre a una sola.
    #[test]
    fn las_que_empiezan_a_la_vez_tienen_cada_una_la_suya() {
        const A_LA_VEZ: usize = 16;
        let banco = tempfile::tempdir().unwrap();
        let salida = std::sync::Barrier::new(A_LA_VEZ);
        let abiertas: std::collections::HashSet<PathBuf> = std::thread::scope(|hilos| {
            let lanzadas: Vec<_> = (0..A_LA_VEZ)
                .map(|_| {
                    hilos.spawn(|| {
                        salida.wait();
                        abrir_la_carpeta_de_la_tanda(banco.path(), &un_minuto(), "Qwen").unwrap()
                    })
                })
                .collect();
            lanzadas
                .into_iter()
                .map(|hilo| hilo.join().unwrap())
                .collect()
        });
        assert_eq!(abiertas.len(), A_LA_VEZ);
    }

    /// Un fallo que no es el del nombre cogido se dice, con la ruta, y no se sigue probando.
    #[test]
    fn si_no_se_puede_crear_se_dice_la_ruta() {
        let banco = tempfile::tempdir().unwrap();
        std::fs::write(banco.path().join(CARPETA_DE_RESULTADOS), "un fichero").unwrap();
        let fallo = abrir_la_carpeta_de_la_tanda(banco.path(), &un_minuto(), "Qwen")
            .unwrap_err()
            .to_string();
        assert!(fallo.contains(CARPETA_DE_RESULTADOS), "{fallo}");
    }
}
