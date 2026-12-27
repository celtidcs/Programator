//! Borrar en Unix un árbol de carpetas tan hondo como sea, sin seguir enlaces y devolviendo los
//! permisos que le quitara su dueño.
//!
//! `std::fs::remove_dir_all` guarda abierta una carpeta por nivel: con más niveles que
//! descriptores puede abrir el proceso (1024 de fábrica, `ulimit -n`), falla con «Too many open
//! files», y el árbol se queda en el proyecto del usuario (2100 niveles, medido el 19/12/2026 en
//! una máquina Linux de pruebas). Por rutas tampoco se llega: pasan de los 4096 caracteres
//! que admite el sistema.
//!
//! Aquí se baja con `openat` de carpeta en carpeta, cerrando la de arriba, y se sube por `..`,
//! comprobando por su dispositivo y su inodo que es la misma de la que se bajó: como mucho hay
//! tres carpetas abiertas a la vez, sea cual sea la hondura. Cada carpeta se abre con `O_NOFOLLOW`
//! y sus permisos se devuelven con `fchmodat` y `AT_SYMLINK_NOFOLLOW`, así que nunca se entra en
//! lo que hay al otro lado de un enlace ni se le cambian los permisos: un enlace se borra como un
//! fichero. Lo que se recuerda de cada nivel es su nombre, en memoria.

use std::ffi::{OsStr, OsString};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use nix::dir::{Dir, Type};
use nix::fcntl::{openat, AtFlags, OFlag, AT_FDCWD};
use nix::sys::stat::{fchmodat, fstat, fstatat, FchmodatFlags, FileStat, Mode, SFlag};
use nix::unistd::{unlinkat, UnlinkatFlags};

/// Cómo se abre cada carpeta: solo para leer, sin seguir un enlace en su lugar y sin que la herede
/// un programa lanzado después.
fn al_abrir_una_carpeta() -> OFlag {
    OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC
}

/// La carpeta de arriba, tal como la nombra el sistema en cada carpeta.
const LA_DE_ARRIBA: &str = "..";

/// Borra `carpeta` con todo lo que tenga, sea cual sea su hondura. Si `carpeta` es un enlace, se
/// borra el enlace.
pub fn borrar_arbol(carpeta: &Path) -> std::io::Result<()> {
    let datos = std::fs::symlink_metadata(carpeta)?;
    if !datos.is_dir() {
        return std::fs::remove_file(carpeta);
    }
    let nombre = carpeta
        .file_name()
        .ok_or_else(|| std::io::Error::other(mensaje_sin_nombre(carpeta)))?;
    let padre = match carpeta.parent() {
        Some(padre) if !padre.as_os_str().is_empty() => padre,
        _ => Path::new("."),
    };
    let padre = openat(AT_FDCWD, padre, al_abrir_una_carpeta(), Mode::empty())?;
    vaciar_y_quitar(padre, nombre)
}

/// Un nivel por el que se bajó: el nombre de la carpeta en la de arriba, y el dispositivo y el
/// inodo de la de arriba, para reconocerla al subir.
struct Nivel {
    nombre: OsString,
    dispositivo: u64,
    inodo: u64,
}

/// Vacía y quita la carpeta `nombre` de `padre`.
fn vaciar_y_quitar(padre: OwnedFd, nombre: &OsStr) -> std::io::Result<()> {
    let mut pila = vec![nivel(&padre, nombre)?];
    let mut actual = abrir_dando_permisos(&padre, nombre)?;
    drop(padre);
    loop {
        if let Some(hija) = quitar_lo_que_no_es_carpeta(&actual)? {
            let abajo = abrir_dando_permisos(&actual, &hija)?;
            pila.push(nivel(&actual, &hija)?);
            actual = abajo;
            continue;
        }
        let Some(vacia) = pila.pop() else {
            return Ok(());
        };
        let arriba = openat(&actual, LA_DE_ARRIBA, al_abrir_una_carpeta(), Mode::empty())?;
        let datos = fstat(&arriba)?;
        if dispositivo_e_inodo(&datos) != (vacia.dispositivo, vacia.inodo) {
            return Err(std::io::Error::other(mensaje_el_arbol_cambio()));
        }
        drop(actual);
        unlinkat(&arriba, vacia.nombre.as_os_str(), UnlinkatFlags::RemoveDir)?;
        if pila.is_empty() {
            return Ok(());
        }
        actual = arriba;
    }
}

/// El nivel de `nombre`, que está en `arriba`.
fn nivel(arriba: &OwnedFd, nombre: &OsStr) -> std::io::Result<Nivel> {
    let (dispositivo, inodo) = dispositivo_e_inodo(&fstat(arriba)?);
    Ok(Nivel {
        nombre: nombre.to_os_string(),
        dispositivo,
        inodo,
    })
}

/// El dispositivo y el inodo de `datos`: lo que dice si dos carpetas son la misma.
fn dispositivo_e_inodo(datos: &FileStat) -> (u64, u64) {
    (datos.st_dev, datos.st_ino)
}

/// Devuelve al dueño leer, escribir y entrar en la carpeta `nombre` de `arriba`, sin seguir un
/// enlace, y la abre sin seguirlo. Si no se pueden devolver los permisos, lo dirá el abrir.
fn abrir_dando_permisos(arriba: &OwnedFd, nombre: &OsStr) -> std::io::Result<OwnedFd> {
    if let Ok(datos) = fstatat(arriba, nombre, AtFlags::AT_SYMLINK_NOFOLLOW) {
        let modo = Mode::from_bits_truncate(datos.st_mode) | Mode::S_IRWXU;
        // Si no se puede, el `openat` de después dice por qué.
        let _ = fchmodat(arriba, nombre, modo, FchmodatFlags::NoFollowSymlink);
    }
    Ok(openat(
        arriba,
        nombre,
        al_abrir_una_carpeta(),
        Mode::empty(),
    )?)
}

/// Borra de `carpeta` todo lo que no es una carpeta (ficheros, enlaces y lo demás) y da el nombre
/// de una de sus carpetas, si le queda alguna.
fn quitar_lo_que_no_es_carpeta(carpeta: &OwnedFd) -> std::io::Result<Option<OsString>> {
    // Una lectura nueva cada vez: un duplicado compartiría la posición de la anterior.
    let mut lista = Dir::openat(carpeta.as_fd(), ".", al_abrir_una_carpeta(), Mode::empty())?;
    let mut nombres = Vec::new();
    for entrada in lista.iter() {
        let entrada = entrada?;
        let nombre = OsStr::from_bytes(entrada.file_name().to_bytes()).to_os_string();
        if nombre != "." && nombre != LA_DE_ARRIBA {
            nombres.push((nombre, entrada.file_type()));
        }
    }
    drop(lista);
    let mut subcarpeta = None;
    for (nombre, tipo) in nombres {
        if es_carpeta(carpeta, &nombre, tipo)? {
            subcarpeta.get_or_insert(nombre);
        } else {
            unlinkat(carpeta, nombre.as_os_str(), UnlinkatFlags::NoRemoveDir)?;
        }
    }
    Ok(subcarpeta)
}

/// Si `nombre`, en `carpeta`, es una carpeta de verdad (un enlace a una no lo es). Si el sistema
/// no dio el tipo al listar, se mira sin seguir enlaces.
fn es_carpeta(carpeta: &OwnedFd, nombre: &OsStr, tipo: Option<Type>) -> std::io::Result<bool> {
    match tipo {
        Some(tipo) => Ok(tipo == Type::Directory),
        None => {
            let datos = fstatat(carpeta, nombre, AtFlags::AT_SYMLINK_NOFOLLOW)?;
            Ok(SFlag::from_bits_truncate(datos.st_mode) & SFlag::S_IFMT == SFlag::S_IFDIR)
        }
    }
}

/// La carpeta no tiene nombre (es `/` o acaba en `..`).
fn mensaje_sin_nombre(carpeta: &Path) -> String {
    format!(
        "«{}» no nombra una carpeta que se pueda borrar",
        carpeta.display()
    )
}

/// Al subir, la carpeta de arriba ya no era la de la que se bajó: alguien movió el árbol mientras
/// se borraba, y se para para no borrar nada de otro sitio.
fn mensaje_el_arbol_cambio() -> String {
    "el árbol cambió de sitio mientras se borraba: se para para no borrar nada de fuera".to_string()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Crea en `raiz` una cadena de `niveles` carpetas `a`, sin usar rutas largas, y al fondo una
    /// carpeta `z` con un fichero; si `cerrar_el_fondo`, deja `z` sin ningún permiso.
    fn arbol_hondo(raiz: &Path, niveles: usize, cerrar_el_fondo: bool) {
        use nix::sys::stat::mkdirat;
        let mut actual = openat(AT_FDCWD, raiz, al_abrir_una_carpeta(), Mode::empty()).unwrap();
        for _ in 0..niveles {
            mkdirat(&actual, "a", Mode::S_IRWXU).unwrap();
            actual = openat(&actual, "a", al_abrir_una_carpeta(), Mode::empty()).unwrap();
        }
        mkdirat(&actual, "z", Mode::S_IRWXU).unwrap();
        let z = openat(&actual, "z", al_abrir_una_carpeta(), Mode::empty()).unwrap();
        drop(
            openat(
                &z,
                "f",
                OFlag::O_CREAT | OFlag::O_WRONLY | OFlag::O_CLOEXEC,
                Mode::S_IRUSR | Mode::S_IWUSR,
            )
            .unwrap(),
        );
        if cerrar_el_fondo {
            fchmodat(&actual, "z", Mode::empty(), FchmodatFlags::NoFollowSymlink).unwrap();
        }
    }

    /// Un árbol de 2100 niveles, más que los descriptores de fábrica y más largo que una ruta, se
    /// borra entero por [`crate::ficheros::borrar_si_existe`], también con una carpeta sin permisos
    /// al fondo; la biblioteca estándar no puede, y gasta en el intento todos los descriptores del
    /// proceso.
    #[test]
    fn un_arbol_de_2100_niveles_se_borra_entero() {
        for cerrar_el_fondo in [false, true] {
            let base = tempfile::tempdir().unwrap();
            let carpeta = base.path().join("preparacion");
            std::fs::create_dir(&carpeta).unwrap();
            arbol_hondo(&carpeta, 2100, cerrar_el_fondo);

            crate::ficheros::borrar_si_existe(&carpeta).unwrap();

            assert!(!carpeta.exists(), "cerrar_el_fondo={cerrar_el_fondo}");
            assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0);
        }
    }

    /// Un enlace de dentro hacia una carpeta de fuera se borra como enlace: la de fuera queda con
    /// su contenido y sus permisos. Un enlace en el lugar de la carpeta se borra él solo.
    #[test]
    fn no_sigue_los_enlaces_ni_les_cambia_los_permisos() {
        let base = tempfile::tempdir().unwrap();
        let fuera = base.path().join("fuera");
        std::fs::create_dir(&fuera).unwrap();
        std::fs::write(fuera.join("suyo"), "DE FUERA").unwrap();
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o500)).unwrap();
        let carpeta = base.path().join("preparacion");
        std::fs::create_dir_all(carpeta.join("d")).unwrap();
        std::os::unix::fs::symlink(&fuera, carpeta.join("d").join("enlace")).unwrap();
        let enlace_suelto = base.path().join("suelto");
        std::os::unix::fs::symlink(&fuera, &enlace_suelto).unwrap();

        borrar_arbol(&carpeta).unwrap();
        borrar_arbol(&enlace_suelto).unwrap();

        assert!(!carpeta.exists());
        assert!(std::fs::symlink_metadata(&enlace_suelto).is_err());
        assert_eq!(
            std::fs::read_to_string(fuera.join("suyo")).unwrap(),
            "DE FUERA"
        );
        assert_eq!(
            std::fs::metadata(&fuera).unwrap().permissions().mode() & 0o777,
            0o500
        );
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// Si entre listar una carpeta y bajar a ella el código del modelo la cambia por un enlace a
    /// otra de fuera, no se baja por él ni se le cambian los permisos a la de fuera: abrirla falla.
    #[test]
    fn no_baja_por_un_enlace_puesto_en_lugar_de_una_carpeta() {
        let base = tempfile::tempdir().unwrap();
        let fuera = base.path().join("fuera");
        std::fs::create_dir(&fuera).unwrap();
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o500)).unwrap();
        let dentro = base.path().join("dentro");
        std::fs::create_dir(&dentro).unwrap();
        std::os::unix::fs::symlink(&fuera, dentro.join("cambiada")).unwrap();
        let arriba = openat(AT_FDCWD, &dentro, al_abrir_una_carpeta(), Mode::empty()).unwrap();

        let abierta = abrir_dando_permisos(&arriba, OsStr::new("cambiada"));

        assert!(abierta.is_err(), "bajó por el enlace");
        assert_eq!(
            std::fs::metadata(&fuera).unwrap().permissions().mode() & 0o777,
            0o500
        );
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
