//! Que nadie cambie un fichero mientras se comprueba o, donde no se puede impedir, que se note.

use std::io;
use std::path::Path;

use super::identidad::Identidad;

/// En Windows, mientras existe, ningún programa puede abrir el fichero para escribir en él; leerlo,
/// cambiarle el nombre y borrarlo, sí. En los demás sistemas no impide nada: allí un cambio se nota
/// por la fecha del cambio, que ningún programa puede poner a su gusto.
///
/// En Windows cuenta también quien lo tenga proyectado en memoria para escribir, aunque ya haya cerrado
/// el fichero: el sistema no deja empezar a vigilarlo. En una unidad de red depende de que el servidor
/// respete lo mismo.
///
/// En Linux queda un caso que no se puede cerrar sin leer el fichero otra vez, y ni así del todo, porque
/// podría cambiar detrás de la lectura: un cambio en el instante que va de mirarlo por última vez a
/// ponerle el nombre nuevo, si además se le devuelve la fecha. Cambiarle el nombre también cambia la
/// fecha del cambio. Tampoco se nota un cambio dentro del mismo salto del reloj de los ficheros, de
/// unos milisegundos, en que se miró.
#[derive(Debug, Clone)]
pub(super) struct Vigilancia {
    #[cfg(windows)]
    fichero: std::sync::Arc<std::fs::File>,
}

impl Vigilancia {
    /// Falla si algún programa lo tiene abierto para escribir ([`lo_tiene_ocupado_otro`]).
    #[cfg(windows)]
    pub fn empezar(ruta: &Path) -> io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
        let fichero = std::fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(ruta)?;
        Ok(Self {
            fichero: std::sync::Arc::new(fichero),
        })
    }

    #[cfg(not(windows))]
    pub fn empezar(_ruta: &Path) -> io::Result<Self> {
        Ok(Self {})
    }

    /// La identidad que tiene ahora el fichero vigilado, se llame como se llame. En exFAT cambia al
    /// cambiarle el nombre.
    #[cfg(windows)]
    pub fn identidad(&self) -> Option<Identidad> {
        super::identidad::identidad_del_abierto(&self.fichero).ok()
    }

    #[cfg(not(windows))]
    pub fn identidad(&self) -> Option<Identidad> {
        None
    }
}

/// Falla si otro programa tiene abierto el fichero sin dejar que se borre ni se le cambie el nombre
/// ([`lo_tiene_ocupado_otro`]). Solo se da en Windows. No hace nada con el fichero.
#[cfg(windows)]
pub fn comprobar_que_se_deja_quitar(ruta: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let abierto = std::fs::File::options()
        .access_mode(DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(ruta);
    match abierto {
        Err(causa) if lo_tiene_ocupado_otro(&causa) => Err(causa),
        // Lo demás lo dirá quien lo quite.
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
pub fn comprobar_que_se_deja_quitar(_ruta: &Path) -> io::Result<()> {
    Ok(())
}

/// Si algo no se pudo hacer con un fichero porque otro programa lo tiene abierto y no lo permite.
#[cfg(windows)]
pub fn lo_tiene_ocupado_otro(causa: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    causa.raw_os_error() == i32::try_from(ERROR_SHARING_VIOLATION).ok()
}

#[cfg(not(windows))]
pub fn lo_tiene_ocupado_otro(_causa: &io::Error) -> bool {
    false
}

/// Manda al disco lo que quede por escribir de un fichero. En Linux, quien lo tiene proyectado en
/// memoria cambia la fecha del cambio al escribir en una página limpia, pero no al volver a escribir
/// en una que aún no ha llegado al disco. Después de esto están todas limpias. Si no se puede, sigue
/// sin notarse solo ese caso.
///
/// Ninguna prueba automática lo guarda: proyectar un fichero en memoria pide `unsafe`, y lo que se
/// quitaría al no llamarla solo se ve escribiendo así mientras se calcula una huella.
#[cfg(unix)]
pub fn mandar_al_disco(ruta: &Path) {
    if let Ok(fichero) = std::fs::File::open(ruta) {
        let _ = fichero.sync_all();
    }
}

#[cfg(not(unix))]
pub fn mandar_al_disco(_ruta: &Path) {}
