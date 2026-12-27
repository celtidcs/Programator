//! El cerrojo de una carpeta: un solo proceso a la vez trabaja en ella.
//!
//! Es el cerrojo exclusivo del sistema ([`std::fs::File::try_lock`]). En Linux se toma sobre la
//! propia carpeta (`flock`); en Windows, que no bloquea carpetas, sobre un fichero suyo
//! (`LockFileEx`), abierto sin permitir que otro lo borre o lo renombre mientras está abierto. Así,
//! borrar un fichero de la carpeta con el cerrojo tomado no deja tomarlo a otro: si el cerrojo fuera
//! de un fichero que se puede borrar, el siguiente crearía otro y tomaría el suyo. Lo único que lo
//! salta es borrar o renombrar la carpeta entera.
//!
//! El cerrojo es del proceso: lo suelta el sistema al cerrarse, también si el proceso muere sin
//! terminar (Ctrl+C en Windows, que sale sin `Drop`, o una señal que no se puede atender). En
//! Windows, el fichero puede quedar en el disco: no marca nada por existir.
//! Documentación: <https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock>.
//!
//! Lo usan el banco ([`crate::banco::cerrojo`]) y la puesta al día del motor
//! ([`crate::motor::puesta_al_dia`]), cada uno con su carpeta, su fichero y sus textos.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::error::Error;

/// Con quién comparte Windows el fichero del cerrojo mientras está abierto: leer y escribir, pero
/// no borrarlo ni renombrarlo (sin `FILE_SHARE_DELETE`). Otro proceso lo abre igual y no consigue el
/// cerrojo; nadie lo puede quitar de debajo. Documentación:
/// <https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew>.
#[cfg(windows)]
const COMPARTIR_SIN_BORRAR: u32 = windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ
    | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE;

/// Lo que se reintenta un cerrojo ocupado antes de darlo por ocupado. En Linux, un proceso
/// hijo lanzado por otro hilo justo cuando se suelta el cerrojo hereda el fichero hasta que ejecuta
/// su programa, y el cerrojo sigue tomado ese rato: medido el 20/12/2026 en una máquina Linux de
/// pruebas, con 14 de 50 pasadas de las pruebas en 64 hilos que fallaban por eso, y no más de unos
/// milisegundos cada vez. Quien lo tiene de verdad, una tanda del banco o una descarga, lo tiene
/// minutos u horas. Es un margen fijo, no un ajuste: por eso no está en el TOML.
const ESPERA_POR_UN_CERROJO_HEREDADO: Duration = Duration::from_secs(1);
/// Entre dos intentos de tomarlo.
pub(crate) const PAUSA_ENTRE_INTENTOS: Duration = Duration::from_millis(20);

/// Por qué no se consiguió un cerrojo.
#[derive(Debug)]
pub enum FalloDelCerrojo {
    /// Lo tiene otro. `bloqueado` es lo que está bloqueado ([`lo_que_se_bloquea`]).
    Ocupado { bloqueado: PathBuf },
    /// No se pudo abrir o bloquear: sin permiso, o un sistema de ficheros sin cerrojos.
    NoSePudo(Error),
}

/// El cerrojo de una carpeta, tomado. Se suelta al soltar el valor o al morir el proceso.
#[derive(Debug)]
pub struct CerrojoDeCarpeta {
    /// Mientras el fichero sigue abierto, el cerrojo sigue tomado.
    _fichero: File,
}

impl CerrojoDeCarpeta {
    /// Toma el cerrojo de `carpeta`. `fichero` es el nombre del que se bloquea en Windows, que se
    /// crea si no está; en los demás sistemas no se usa ni se crea.
    ///
    /// Errores: los de [`FalloDelCerrojo`]. Uno ocupado se reintenta antes durante
    /// [`ESPERA_POR_UN_CERROJO_HEREDADO`].
    pub fn tomar(carpeta: &Path, fichero: &str) -> Result<Self, FalloDelCerrojo> {
        let ruta = lo_que_se_bloquea(carpeta, fichero);
        let abierto = abrir_lo_que_se_bloquea(&ruta)
            .map_err(|causa| FalloDelCerrojo::NoSePudo(error_al_bloquear(ruta.clone(), causa)))?;
        let limite = Instant::now() + ESPERA_POR_UN_CERROJO_HEREDADO;
        loop {
            match abierto.try_lock() {
                Ok(()) => return Ok(Self { _fichero: abierto }),
                Err(TryLockError::WouldBlock) if Instant::now() < limite => {
                    std::thread::sleep(PAUSA_ENTRE_INTENTOS);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(FalloDelCerrojo::Ocupado { bloqueado: ruta })
                }
                Err(TryLockError::Error(causa)) => {
                    return Err(FalloDelCerrojo::NoSePudo(error_al_bloquear(ruta, causa)))
                }
            }
        }
    }
}

/// Lo que se bloquea para `carpeta`: ella misma en Linux y en los demás sistemas que lo permiten,
/// su `fichero` en Windows.
pub fn lo_que_se_bloquea(carpeta: &Path, fichero: &str) -> PathBuf {
    if cfg!(windows) {
        carpeta.join(fichero)
    } else {
        carpeta.to_path_buf()
    }
}

/// El error de no poder abrir o bloquear `ruta`: en Windows es el fichero del cerrojo, que se crea
/// si no está, y es de escritura; en los demás, la carpeta, que solo se abre para leer.
fn error_al_bloquear(ruta: PathBuf, causa: std::io::Error) -> Error {
    if cfg!(windows) {
        Error::Escritura { ruta, causa }
    } else {
        Error::Lectura { ruta, causa }
    }
}

/// Abre la carpeta para bloquearla.
#[cfg(not(windows))]
fn abrir_lo_que_se_bloquea(ruta: &Path) -> std::io::Result<File> {
    File::open(ruta)
}

/// Abre o crea el fichero del cerrojo, sin dejar que se borre mientras está abierto.
#[cfg(windows)]
fn abrir_lo_que_se_bloquea(ruta: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(COMPARTIR_SIN_BORRAR)
        .open(ruta)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const FICHERO: &str = ".cerrojo-de-prueba";

    /// Con el cerrojo tomado, otro está ocupado y dice lo que se bloquea; al soltarlo, se toma. El
    /// de otra carpeta no estorba.
    #[test]
    fn uno_a_la_vez_por_carpeta() {
        let carpeta = tempfile::tempdir().unwrap();
        let otra = tempfile::tempdir().unwrap();
        let primero = CerrojoDeCarpeta::tomar(carpeta.path(), FICHERO).unwrap();
        assert!(CerrojoDeCarpeta::tomar(otra.path(), FICHERO).is_ok());
        let fallo = CerrojoDeCarpeta::tomar(carpeta.path(), FICHERO).unwrap_err();
        assert!(
            matches!(&fallo, FalloDelCerrojo::Ocupado { bloqueado }
                if *bloqueado == lo_que_se_bloquea(carpeta.path(), FICHERO)),
            "{fallo:?}"
        );
        drop(primero);
        assert!(CerrojoDeCarpeta::tomar(carpeta.path(), FICHERO).is_ok());
    }

    /// Lo que no se puede abrir no está ocupado: es otro fallo, con la ruta.
    #[test]
    fn lo_que_no_se_puede_abrir_no_esta_ocupado() {
        let carpeta = tempfile::tempdir().unwrap();
        let no_esta = carpeta.path().join("no-esta");
        let fallo = CerrojoDeCarpeta::tomar(&no_esta, FICHERO).unwrap_err();
        let FalloDelCerrojo::NoSePudo(causa) = &fallo else {
            panic!("{fallo:?}");
        };
        assert!(causa.to_string().contains("no-esta"), "{causa}");
    }
}
