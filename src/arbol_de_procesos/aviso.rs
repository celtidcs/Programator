//! El aviso de que una orden no se lanzó, por un fichero que la orden no puede escribir.
//!
//! En Linux, Programator lanza cada orden a través del vigía y del lanzador ligado, que son el
//! propio Programator (ver los módulos hermanos). Si uno de ellos no la lanza, tiene que decírselo
//! a Programator sin confundirse con una orden que terminó mal. Lo escribe en un fichero que
//! Programator crea para cada orden, y Programator solo da la orden por no lanzada si ese fichero
//! dice algo. Ni el código de salida ni la salida de errores cuentan: esos los puede fabricar
//! cualquier programa, también el código del modelo.
//!
//! **La carpeta de cada aviso** es nueva, en el temporal del sistema: la crea `tempfile` con un
//! nombre al azar y de una sola vez (si ya existe una con ese nombre, la creación falla y prueba
//! otro), con permisos solo para el usuario de Programator ([`PERMISOS_DE_LA_CARPETA`]). Después
//! se comprueba que es una carpeta y no un enlace, y que es del usuario efectivo de Programator.
//! Así otro usuario del equipo no puede adelantarse a crearla, porque no sabe cómo se llamará, ni
//! poner nada dentro. El fichero del aviso se abre siempre sin seguir enlaces.
//!
//! El código del modelo aislado no lo puede escribir: Landlock solo le deja escribir en su carpeta
//! y en sus cachés, y la carpeta temporal del sistema la tapa una vacía.
//!
//! **Limpieza.** La carpeta se borra al soltar el aviso y también, con las de las órdenes en
//! marcha, cuando Programator sale por Ctrl+C o por una señal de terminar
//! ([`borrar_las_de_las_ordenes_en_marcha`], que llama el manejador antes de salir). Contra
//! `kill -9` no hay manejador: las carpetas que deja un Programator muerto así las borra el
//! siguiente la primera vez que crea un aviso, si son de su mismo usuario y el proceso que las
//! creó ya no existe (su pid va en el nombre).
//!
//! Fuera de Linux no hay vigía ni lanzador ligado, y tampoco aviso: una orden que no se lanza lo
//! dice el propio `spawn`.

// Fuera de Linux solo se compila lo que usan las pruebas y el lector del aviso.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

/// Los permisos de la carpeta de cada aviso: solo el usuario de Programator lee, escribe y entra.
const PERMISOS_DE_LA_CARPETA: u32 = 0o700;

/// El prefijo de las carpetas de los avisos en el temporal del sistema. Detrás va el pid de
/// Programator y un guion, y después lo que pone `tempfile` al azar: el pid es lo que mira la
/// limpieza de las que dejó un Programator muerto.
const PREFIJO_DE_LA_CARPETA: &str = "programator-avisos-";

/// Lo que separa el pid de la parte al azar en el nombre de la carpeta.
const SEPARADOR_DEL_PID: char = '-';

/// El nombre del fichero del aviso dentro de su carpeta.
const NOMBRE_DEL_FICHERO: &str = "motivo";

/// Las carpetas de los avisos que siguen vivos en este proceso: las que hay que borrar si
/// Programator sale por una señal.
static EN_MARCHA: CarpetasEnMarcha = CarpetasEnMarcha::vacia();

/// Que la limpieza de las carpetas de Programator muertos se haga una sola vez por proceso.
static LIMPIEZA_DE_LAS_HUERFANAS: Once = Once::new();

/// El fichero donde el vigía o el lanzador ligado dicen por qué no lanzaron una orden, en su
/// carpeta. Al soltarlo se borran los dos.
#[derive(Debug)]
pub struct Aviso {
    carpeta: PathBuf,
    ruta: PathBuf,
    apuntada_en: &'static CarpetasEnMarcha,
}

impl Aviso {
    /// Un aviso nuevo, con su fichero vacío, en una carpeta nueva del temporal del sistema. La
    /// primera vez en este proceso borra antes las carpetas de avisos que dejaron otros
    /// Programator ya muertos, de este mismo usuario.
    pub fn nuevo() -> Result<Self, String> {
        let temporal = std::env::temp_dir();
        LIMPIEZA_DE_LAS_HUERFANAS.call_once(|| borrar_las_huerfanas(&temporal, sigue_vivo));
        Self::nuevo_en(&temporal, &EN_MARCHA)
    }

    /// Un aviso nuevo en una carpeta nueva dentro de `temporal`, apuntada en `en_marcha` mientras
    /// viva.
    fn nuevo_en(temporal: &Path, en_marcha: &'static CarpetasEnMarcha) -> Result<Self, String> {
        let carpeta = crear_la_carpeta(temporal, |datos| {
            comprobar_la_carpeta(datos, usuario_efectivo())
        })
        .map_err(|causa| mensaje_sin_carpeta(temporal, &causa))?;
        en_marcha.apuntar(&carpeta);
        let aviso = Self {
            ruta: carpeta.join(NOMBRE_DEL_FICHERO),
            carpeta,
            apuntada_en: en_marcha,
        };
        sin_seguir_enlaces()
            .write(true)
            .create_new(true)
            .open(&aviso.ruta)
            .map_err(|causa| mensaje_sin_fichero(&aviso.ruta, &causa))?;
        Ok(aviso)
    }

    /// La ruta del fichero del aviso, que se le pasa al vigía.
    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// El motivo por el que no se lanzó la orden, si el vigía o el lanzador ligado lo escribieron.
    pub fn motivo(&self) -> Option<String> {
        leer_el_motivo(&self.ruta)
    }
}

impl Drop for Aviso {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.ruta);
        let _ = std::fs::remove_dir(&self.carpeta);
        self.apuntada_en.quitar(&self.carpeta);
    }
}

/// Escribe en `ruta` por qué no se lanzó la orden, sin seguir un enlace y sin crear el fichero si
/// no está. Lo usan el vigía y el lanzador ligado; si no pueden, la orden queda como una que
/// terminó con error, que es lo prudente.
pub fn avisar(ruta: &Path, motivo: &str) {
    if let Ok(mut fichero) = sin_seguir_enlaces().write(true).truncate(true).open(ruta) {
        let _ = fichero.write_all(motivo.as_bytes());
    }
}

/// Borra las carpetas de los avisos que siguen vivos en este proceso. La llama el manejador de
/// Ctrl+C y de las señales de terminar justo antes de salir, porque `std::process::exit` no suelta
/// los avisos: «no destructors on the current stack or any other thread's stack will be run»
/// (<https://doc.rust-lang.org/std/process/fn.exit.html>).
pub fn borrar_las_de_las_ordenes_en_marcha() {
    EN_MARCHA.borrar_todas();
}

/// Lo que dice el fichero `ruta`, sin los blancos del final, si existe, no es un enlace y dice
/// algo.
fn leer_el_motivo(ruta: &Path) -> Option<String> {
    let mut texto = String::new();
    sin_seguir_enlaces()
        .read(true)
        .open(ruta)
        .ok()?
        .read_to_string(&mut texto)
        .ok()?;
    let motivo = texto.trim_end();
    (!motivo.is_empty()).then(|| motivo.to_string())
}

/// Las opciones para abrir el fichero de un aviso sin seguir un enlace: en Linux, `O_NOFOLLOW`,
/// con el que abrir un enlace simbólico falla (open(2),
/// <https://man7.org/linux/man-pages/man2/open.2.html>: «If the trailing component (i.e., basename)
/// of pathname is a symbolic link, then the open fails, with the error ELOOP»); en Windows,
/// `FILE_FLAG_OPEN_REPARSE_POINT`, con el que se abre el punto de reanálisis y no aquello a lo que
/// apunta (CreateFileW,
/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>).
fn sin_seguir_enlaces() -> std::fs::OpenOptions {
    let mut opciones = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opciones
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    opciones
}

/// Crea en `temporal` una carpeta nueva para un aviso, con un nombre al azar y solo para este
/// usuario, y comprueba con `comprobar` (sin seguir enlaces) que lo que quedó se puede usar; si
/// no, la quita y da el error.
fn crear_la_carpeta(
    temporal: &Path,
    comprobar: impl Fn(&std::fs::Metadata) -> std::io::Result<()>,
) -> std::io::Result<PathBuf> {
    let prefijo = format!(
        "{PREFIJO_DE_LA_CARPETA}{}{SEPARADOR_DEL_PID}",
        std::process::id()
    );
    let mut creador = tempfile::Builder::new();
    creador.prefix(&prefijo);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Sin esto, tempfile la crea con los permisos por defecto, menos la máscara del usuario.
        creador.permissions(std::fs::Permissions::from_mode(PERMISOS_DE_LA_CARPETA));
    }
    let carpeta = creador.tempdir_in(temporal)?.keep();
    let comprobada = std::fs::symlink_metadata(&carpeta).and_then(|datos| comprobar(&datos));
    if let Err(causa) = comprobada {
        // Solo se va si es una carpeta vacía: nunca se sigue un enlace.
        let _ = std::fs::remove_dir(&carpeta);
        return Err(causa);
    }
    Ok(carpeta)
}

/// Que `datos` (sin seguir enlaces) sean los de una carpeta de avisos que se puede usar: una
/// carpeta de verdad, del usuario `usuario` y, en Linux, solo para él.
#[cfg(unix)]
fn comprobar_la_carpeta(datos: &std::fs::Metadata, usuario: u32) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !datos.file_type().is_dir() {
        return Err(std::io::Error::other(mensaje_no_es_una_carpeta()));
    }
    if datos.uid() != usuario {
        return Err(std::io::Error::other(mensaje_de_otro_usuario(datos.uid())));
    }
    if datos.mode() & 0o777 != PERMISOS_DE_LA_CARPETA {
        return Err(std::io::Error::other(mensaje_con_otros_permisos(
            datos.mode(),
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn comprobar_la_carpeta(datos: &std::fs::Metadata, _usuario: u32) -> std::io::Result<()> {
    // Con los datos sin seguir enlaces, `is_dir` es falso en un enlace: «The result is mutually
    // exclusive to the results of is_file and is_symlink»
    // (https://doc.rust-lang.org/std/fs/struct.FileType.html#method.is_dir). Que una unión
    // tampoco cuenta como carpeta no lo dice esa página: lo mide la prueba
    // `un_fichero_o_una_union_no_son_carpeta_de_avisos`.
    if datos.file_type().is_dir() {
        Ok(())
    } else {
        Err(std::io::Error::other(mensaje_no_es_una_carpeta()))
    }
}

/// El usuario efectivo de este proceso, el que tiene que ser dueño de la carpeta.
#[cfg(unix)]
fn usuario_efectivo() -> u32 {
    nix::unistd::geteuid().as_raw()
}

/// Fuera de Linux no se mira el dueño: no hay avisos de verdad.
#[cfg(not(unix))]
fn usuario_efectivo() -> u32 {
    0
}

/// Si sigue vivo el proceso `pid`: `kill` con la señal 0 no manda nada y solo dice si existe
/// (kill(2), <https://man7.org/linux/man-pages/man2/kill.2.html>: «If sig is 0, then no signal is
/// sent, but existence and permission checks are still performed»). `EPERM` es que existe y es de
/// otro usuario. Ante la duda, vivo: así no se borra nada de un proceso en marcha.
#[cfg(unix)]
fn sigue_vivo(pid: u32) -> bool {
    use nix::errno::Errno;
    use nix::sys::signal::kill;
    use nix::unistd::Pid;
    let Ok(pid) = i32::try_from(pid) else {
        return true;
    };
    kill(Pid::from_raw(pid), None) != Err(Errno::ESRCH)
}

#[cfg(not(unix))]
fn sigue_vivo(_pid: u32) -> bool {
    true
}

/// Borra de `temporal` las carpetas de avisos de procesos que ya no existen (según `sigue_vivo`),
/// si son carpetas de verdad de este usuario y solo para él; las demás no se tocan. Las de este
/// proceso tampoco.
fn borrar_las_huerfanas(temporal: &Path, sigue_vivo: impl Fn(u32) -> bool) {
    let Ok(entradas) = std::fs::read_dir(temporal) else {
        return;
    };
    let usuario = usuario_efectivo();
    for entrada in entradas.flatten() {
        let Some(pid) = entrada.file_name().to_str().and_then(pid_de_la_carpeta) else {
            continue;
        };
        if pid == std::process::id() || sigue_vivo(pid) {
            continue;
        }
        let carpeta = entrada.path();
        let es_suya = std::fs::symlink_metadata(&carpeta)
            .and_then(|datos| comprobar_la_carpeta(&datos, usuario))
            .is_ok();
        if es_suya {
            // `remove_dir_all` no sigue los enlaces que haya dentro.
            let _ = std::fs::remove_dir_all(&carpeta);
        }
    }
}

/// El pid de Programator en el nombre de una carpeta de avisos, o `None` si no es una. Vale el
/// nombre de ahora (`programator-avisos-<pid>-<al azar>`) y el de antes, sin la parte al azar.
fn pid_de_la_carpeta(nombre: &str) -> Option<u32> {
    let resto = nombre.strip_prefix(PREFIJO_DE_LA_CARPETA)?;
    resto.split(SEPARADOR_DEL_PID).next()?.parse().ok()
}

/// Las carpetas de los avisos vivos. La de Programator es [`EN_MARCHA`]; las pruebas usan una
/// propia, para no borrar las de las órdenes de otras pruebas.
#[derive(Debug)]
struct CarpetasEnMarcha(Mutex<BTreeSet<PathBuf>>);

impl CarpetasEnMarcha {
    const fn vacia() -> Self {
        Self(Mutex::new(BTreeSet::new()))
    }

    fn con<T>(&self, hacer: impl FnOnce(&mut BTreeSet<PathBuf>) -> T) -> T {
        let mut carpetas = self
            .0
            .lock()
            .unwrap_or_else(|envenenado| envenenado.into_inner());
        hacer(&mut carpetas)
    }

    fn apuntar(&self, carpeta: &Path) {
        self.con(|carpetas| carpetas.insert(carpeta.to_path_buf()));
    }

    fn quitar(&self, carpeta: &Path) {
        self.con(|carpetas| carpetas.remove(carpeta));
    }

    /// Borra cada carpeta apuntada, con su fichero. No las desapunta: el proceso va a salir.
    fn borrar_todas(&self) {
        let carpetas: Vec<PathBuf> = self.con(|carpetas| carpetas.iter().cloned().collect());
        for carpeta in carpetas {
            let _ = std::fs::remove_dir_all(&carpeta);
        }
    }
}

fn mensaje_sin_carpeta(temporal: &Path, causa: &std::io::Error) -> String {
    format!(
        "no se pudo preparar la carpeta del aviso de la orden en {}: {causa}",
        temporal.display()
    )
}

fn mensaje_sin_fichero(ruta: &Path, causa: &std::io::Error) -> String {
    format!(
        "no se pudo crear el fichero del aviso de la orden, {}: {causa}",
        ruta.display()
    )
}

fn mensaje_no_es_una_carpeta() -> String {
    "no es una carpeta, o es un enlace".to_string()
}

#[cfg(unix)]
fn mensaje_de_otro_usuario(dueno: u32) -> String {
    format!("es del usuario {dueno}, no del de Programator")
}

#[cfg(unix)]
fn mensaje_con_otros_permisos(modo: u32) -> String {
    format!(
        "tiene los permisos {:o}, y tienen que ser {PERMISOS_DE_LA_CARPETA:o}",
        modo & 0o777
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Vacío no hay motivo; con algo escrito, es el motivo, sin el salto final.
    #[test]
    fn solo_hay_motivo_si_el_fichero_dice_algo() {
        let aviso = Aviso::nuevo().unwrap();
        assert!(aviso.ruta().is_file());
        assert_eq!(aviso.motivo(), None);
        avisar(aviso.ruta(), "");
        assert_eq!(aviso.motivo(), None);
        avisar(aviso.ruta(), "No such file or directory (os error 2)\n");
        assert_eq!(
            aviso.motivo(),
            Some("No such file or directory (os error 2)".to_string())
        );
        avisar(aviso.ruta(), "corto");
        assert_eq!(aviso.motivo(), Some("corto".to_string()));
    }

    /// Cada aviso tiene su fichero en su carpeta, y al soltarlo se borran los dos.
    #[test]
    fn cada_aviso_tiene_su_carpeta_y_se_borra_al_soltarlo() {
        let uno = Aviso::nuevo().unwrap();
        let otro = Aviso::nuevo().unwrap();
        assert_ne!(uno.ruta().parent(), otro.ruta().parent());
        avisar(uno.ruta(), "x");
        let carpeta = uno.ruta().parent().unwrap().to_path_buf();
        drop(uno);
        assert!(!carpeta.exists());
        assert!(otro.ruta().is_file());
    }

    /// La carpeta de cada aviso solo la puede usar este usuario, y su nombre lleva el pid.
    #[cfg(unix)]
    #[test]
    fn la_carpeta_de_un_aviso_es_solo_de_este_usuario() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let aviso = Aviso::nuevo().unwrap();
        let carpeta = aviso.ruta().parent().unwrap().to_path_buf();
        let datos = std::fs::metadata(&carpeta).unwrap();
        assert_eq!(datos.permissions().mode() & 0o777, PERMISOS_DE_LA_CARPETA);
        assert_eq!(datos.uid(), nix::unistd::geteuid().as_raw());
        let nombre = carpeta.file_name().unwrap().to_str().unwrap();
        assert_eq!(pid_de_la_carpeta(nombre), Some(std::process::id()));
    }

    /// Una carpeta que otro haya dejado donde iba la de antes, con el nombre que se podía
    /// adivinar (`programator-avisos-<pid>`), no impide crear el aviso: cada uno tiene la suya,
    /// con un nombre al azar.
    #[test]
    fn la_carpeta_de_nombre_adivinable_tomada_de_antemano_no_impide_el_aviso() {
        let tomada =
            std::env::temp_dir().join(format!("{PREFIJO_DE_LA_CARPETA}{}", std::process::id()));
        std::fs::write(&tomada, "de otro").unwrap();

        let aviso = Aviso::nuevo();

        let _ = std::fs::remove_file(&tomada);
        let aviso = aviso.unwrap();
        assert!(aviso.ruta().is_file());
        assert!(!aviso.ruta().starts_with(&tomada));
    }

    /// Si el fichero del aviso es un enlace a un fichero ajeno, ni se lee lo que hay detrás como
    /// motivo ni se escribe en él.
    #[cfg(unix)]
    #[test]
    fn un_enlace_en_lugar_del_fichero_del_aviso_no_se_sigue() {
        let otra = tempfile::tempdir().unwrap();
        let ajeno = otra.path().join("secreto");
        std::fs::write(&ajeno, "SECRETO").unwrap();
        let aviso = Aviso::nuevo().unwrap();
        std::fs::remove_file(aviso.ruta()).unwrap();
        std::os::unix::fs::symlink(&ajeno, aviso.ruta()).unwrap();

        assert_eq!(aviso.motivo(), None);
        avisar(aviso.ruta(), "escrito por el vigía");
        assert_eq!(std::fs::read_to_string(&ajeno).unwrap(), "SECRETO");
    }

    /// Una carpeta de otro usuario, con otros permisos, o un enlace a una carpeta, no valen.
    #[cfg(unix)]
    #[test]
    fn solo_vale_una_carpeta_de_verdad_del_usuario_y_solo_para_el() {
        use std::os::unix::fs::PermissionsExt;

        let yo = usuario_efectivo();
        let base = tempfile::tempdir().unwrap();
        let carpeta = base.path().join("c");
        std::fs::create_dir(&carpeta).unwrap();
        std::fs::set_permissions(&carpeta, std::fs::Permissions::from_mode(0o700)).unwrap();
        let datos = std::fs::symlink_metadata(&carpeta).unwrap();
        assert!(comprobar_la_carpeta(&datos, yo).is_ok());
        assert!(comprobar_la_carpeta(&datos, yo.wrapping_add(1)).is_err());

        std::fs::set_permissions(&carpeta, std::fs::Permissions::from_mode(0o755)).unwrap();
        let datos = std::fs::symlink_metadata(&carpeta).unwrap();
        assert!(comprobar_la_carpeta(&datos, yo).is_err());

        std::fs::set_permissions(&carpeta, std::fs::Permissions::from_mode(0o700)).unwrap();
        let enlace = base.path().join("e");
        std::os::unix::fs::symlink(&carpeta, &enlace).unwrap();
        let datos = std::fs::symlink_metadata(&enlace).unwrap();
        assert!(comprobar_la_carpeta(&datos, yo).is_err());
    }

    /// Si lo creado no pasa la comprobación, no se usa: da el error y la carpeta se quita.
    #[test]
    fn una_carpeta_que_no_pasa_la_comprobacion_se_quita_y_da_error() {
        let temporal = tempfile::tempdir().unwrap();

        let creada = crear_la_carpeta(temporal.path(), |_| Err(std::io::Error::other("no vale")));

        assert_eq!(creada.unwrap_err().to_string(), "no vale");
        assert_eq!(std::fs::read_dir(temporal.path()).unwrap().count(), 0);
        let buena = crear_la_carpeta(temporal.path(), |_| Ok(())).unwrap();
        assert!(buena.is_dir());
    }

    /// Un fichero, aunque sea del usuario y solo para él, no es una carpeta de avisos; en Windows,
    /// una unión a una carpeta tampoco.
    #[test]
    fn un_fichero_o_una_union_no_son_carpeta_de_avisos() {
        let base = tempfile::tempdir().unwrap();
        let fichero = base.path().join("f");
        std::fs::write(&fichero, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fichero, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let datos = std::fs::symlink_metadata(&fichero).unwrap();
        assert!(comprobar_la_carpeta(&datos, usuario_efectivo()).is_err());

        #[cfg(windows)]
        {
            let carpeta = base.path().join("c");
            std::fs::create_dir(&carpeta).unwrap();
            let datos = std::fs::symlink_metadata(&carpeta).unwrap();
            assert!(comprobar_la_carpeta(&datos, usuario_efectivo()).is_ok());
            let union = base.path().join("u");
            let hecho = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(&union)
                .arg(&carpeta)
                .output()
                .unwrap();
            assert!(hecho.status.success(), "{hecho:?}");
            let datos = std::fs::symlink_metadata(&union).unwrap();
            assert!(comprobar_la_carpeta(&datos, usuario_efectivo()).is_err());
        }
    }

    /// Al salir por una señal se borran las carpetas de los avisos vivos.
    #[test]
    fn las_carpetas_de_los_avisos_vivos_se_borran_todas_de_una_vez() {
        static PROPIAS: CarpetasEnMarcha = CarpetasEnMarcha::vacia();
        let temporal = tempfile::tempdir().unwrap();
        let uno = Aviso::nuevo_en(temporal.path(), &PROPIAS).unwrap();
        let otro = Aviso::nuevo_en(temporal.path(), &PROPIAS).unwrap();
        avisar(uno.ruta(), "x");

        PROPIAS.borrar_todas();

        assert_eq!(std::fs::read_dir(temporal.path()).unwrap().count(), 0);
        drop((uno, otro));
        assert!(PROPIAS.con(|carpetas| carpetas.is_empty()));
    }

    /// Las carpetas de avisos de procesos muertos se borran; las de procesos vivos, las de este,
    /// los enlaces y lo que no es una carpeta de avisos, no.
    #[cfg(unix)]
    #[test]
    fn se_borran_las_carpetas_de_avisos_de_los_procesos_muertos() {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        let temporal = tempfile::tempdir().unwrap();
        let t = temporal.path();
        let carpeta = |nombre: &str| {
            let ruta = t.join(nombre);
            std::fs::DirBuilder::new()
                .mode(PERMISOS_DE_LA_CARPETA)
                .create(&ruta)
                .unwrap();
            std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write(ruta.join(NOMBRE_DEL_FICHERO), "").unwrap();
            ruta
        };
        let muerta = carpeta("programator-avisos-111-abc");
        let de_antes = carpeta("programator-avisos-333");
        let viva = carpeta("programator-avisos-222-def");
        let propia = carpeta(&format!("programator-avisos-{}-ghi", std::process::id()));
        let otra_cosa = carpeta("otra-cosa-111");
        let ajena = tempfile::tempdir().unwrap();
        std::fs::write(ajena.path().join("dentro"), "mio").unwrap();
        let enlace = t.join("programator-avisos-444-jkl");
        std::os::unix::fs::symlink(ajena.path(), &enlace).unwrap();

        borrar_las_huerfanas(t, |pid| pid == 222);

        assert!(!muerta.exists());
        assert!(!de_antes.exists());
        assert!(viva.is_dir());
        assert!(propia.is_dir());
        assert!(otra_cosa.is_dir());
        assert!(std::fs::symlink_metadata(&enlace).is_ok());
        assert_eq!(
            std::fs::read_to_string(ajena.path().join("dentro")).unwrap(),
            "mio"
        );
    }

    /// El pid sale del nombre de ahora y del de antes; lo demás no es una carpeta de avisos.
    #[test]
    fn el_pid_sale_del_nombre_de_la_carpeta() {
        assert_eq!(pid_de_la_carpeta("programator-avisos-42-x1Y2z3"), Some(42));
        assert_eq!(pid_de_la_carpeta("programator-avisos-42"), Some(42));
        assert_eq!(pid_de_la_carpeta("programator-avisos-"), None);
        assert_eq!(pid_de_la_carpeta("programator-avisos-abc"), None);
        assert_eq!(pid_de_la_carpeta("otra-42"), None);
    }

    /// Este proceso sigue vivo; uno que ya terminó y se recogió, no.
    #[cfg(unix)]
    #[test]
    fn sigue_vivo_distingue_un_proceso_vivo_de_uno_terminado() {
        assert!(sigue_vivo(std::process::id()));
        let mut hijo = std::process::Command::new("true").spawn().unwrap();
        let pid = hijo.id();
        hijo.wait().unwrap();
        assert!(!sigue_vivo(pid));
    }
}
