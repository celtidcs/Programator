//! Todo el sistema de ficheros que ve el código aislado, de solo lectura, salvo lo que puede
//! escribir: su carpeta de trabajo, la de cachés y temporales, las de `escritura_del_codigo` y las
//! carpetas tapadas.
//!
//! **Por qué.** Landlock no corta los cambios de permisos, de dueño, de fechas ni de atributos
//! extendidos: «It is currently not possible to restrict some file-related actions accessible
//! through these system call families: chdir(2), stat(2), flock(2), chmod(2), chown(2),
//! setxattr(2), utime(2), fcntl(2), ioctl(2)» (landlock(7), CAVEATS,
//! <https://man7.org/linux/man-pages/man7/landlock.7.html>). Sin más, el código del modelo podía
//! dejar `~/.ssh/id_ed25519` legible para todos o cambiar la fecha de cualquier fichero tuyo
//! (medido en la máquina Linux de pruebas, 17/12/2026). Un montaje de solo lectura los corta
//! todos: `EROFS`, «The named file resides on a read-only filesystem.» (chmod(2),
//! <https://man7.org/linux/man-pages/man2/chmod.2.html>), y lo mismo `utimensat(2)`, `chown(2)` y
//! `setxattr(2)`.
//!
//! **Quién lo hace.** Con el envoltorio de fábrica, el ayudante, en su espacio de montaje propio:
//! vuelve a montar cada montaje de solo lectura y después, encima de cada ruta que se puede
//! escribir, la misma ruta otra vez, de lectura y escritura. Con bwrap, bwrap: `--ro-bind / /` en
//! el envoltorio y la marca, que vuelve a montar de escritura solo lo que se puede escribir. En los
//! dos casos el ayudante **comprueba** después, montaje por montaje, que todo lo que ve y no se
//! puede escribir es de solo lectura; si no, no lanza la orden.
//!
//! Lo que no es un fichero normal, una carpeta o un enlace, como `/dev/null`, se sigue abriendo
//! para escribir en un montaje de solo lectura: el núcleo solo lo niega a esos tres
//! (`EROFS`, «path refers to a file on a read-only filesystem and write access was requested.»,
//! open(2), <https://man7.org/linux/man-pages/man2/open.2.html>, habla de ficheros; medido con
//! `/dev/null` en la máquina Linux de pruebas).

use std::path::{Path, PathBuf};

/// Donde el núcleo cuenta los montajes que ve el proceso (proc_pid_mountinfo(5),
/// <https://man7.org/linux/man-pages/man5/proc_pid_mountinfo.5.html>).
#[cfg(target_os = "linux")]
pub const MONTAJES_PROPIOS: &str = "/proc/self/mountinfo";

/// La columna de `mountinfo` con el punto de montaje: «(5) mount point: the pathname of the mount
/// point relative to the process's root directory», contando desde 1.
#[cfg(unix)]
const COLUMNA_DEL_PUNTO_DE_MONTAJE: usize = 5;

/// Los puntos de montaje que lista `mountinfo`, en su orden (primero los padres), con los escapes
/// en octal del núcleo (`\040` es un espacio) deshechos. Una línea sin esa columna se salta.
#[cfg(unix)]
pub fn puntos_de_montaje(mountinfo: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    mountinfo
        .split(|byte| *byte == b'\n')
        .filter_map(|linea| {
            linea
                .split(|byte| *byte == b' ')
                .nth(COLUMNA_DEL_PUNTO_DE_MONTAJE - 1)
        })
        .filter(|punto| !punto.is_empty())
        .map(|punto| PathBuf::from(std::ffi::OsString::from_vec(sin_escapes(punto))))
        .collect()
}

/// Lo que va tras la barra invertida en un escape del núcleo: tres cifras en octal.
#[cfg(unix)]
const CIFRAS_DE_UN_ESCAPE: usize = 3;
/// La base de esas cifras.
#[cfg(unix)]
const BASE_OCTAL: u32 = 8;

/// `texto` con cada `\ooo` cambiado por su byte. Lo que no es un escape así queda tal cual.
#[cfg(unix)]
fn sin_escapes(texto: &[u8]) -> Vec<u8> {
    let mut salida = Vec::with_capacity(texto.len());
    let mut indice = 0;
    while indice < texto.len() {
        let escape = texto
            .get(indice + 1..indice + 1 + CIFRAS_DE_UN_ESCAPE)
            .filter(|_| texto[indice] == b'\\')
            .and_then(|cifras| std::str::from_utf8(cifras).ok())
            .and_then(|cifras| u8::from_str_radix(cifras, BASE_OCTAL).ok());
        match escape {
            Some(byte) => {
                salida.push(byte);
                indice += 1 + CIFRAS_DE_UN_ESCAPE;
            }
            None => {
                salida.push(texto[indice]);
                indice += 1;
            }
        }
    }
    salida
}

/// La carpeta de los dispositivos, que puede quedar de escritura: no guarda ficheros tuyos, sino
/// los dispositivos del sistema, que son del administrador y no cambian de permisos ni de fechas
/// sin serlo, y su memoria compartida va tapada. bwrap, al montar de solo lectura, quita además
/// los dispositivos (de `--dev-bind SRC DEST`: «Bind mount the host path SRC on DEST, allowing
/// device access», bwrap(1), <https://manpages.ubuntu.com/manpages/noble/man1/bwrap.1.html>), y sin
/// ellos no se abre ni `/dev/null`: con bwrap, la carpeta va aparte, con `--dev /dev` («Mount new
/// devtmpfs on DEST»), una propia con solo los dispositivos básicos.
pub const DISPOSITIVOS: &str = "/dev";

/// Lo que puede quedar de escritura, todo canónico.
///
/// Invariante: bajo cada ruta de `escritura` todo puede ser de escritura; de las `tapadas`, solo
/// su propio montaje, el `tmpfs` vacío: lo que se conserva dentro para leer tiene que ser de solo
/// lectura.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Escribibles {
    /// Las rutas que el código puede escribir.
    pub escritura: Vec<PathBuf>,
    /// Las carpetas tapadas.
    pub tapadas: Vec<PathBuf>,
}

impl Escribibles {
    /// Las de `escritura` y `tapadas` que existen, canónicas, como las ve el núcleo.
    pub fn del_disco(escritura: &[PathBuf], tapadas: &[PathBuf]) -> Self {
        let canonicas = |rutas: &[PathBuf]| -> Vec<PathBuf> {
            rutas
                .iter()
                .filter_map(|ruta| std::fs::canonicalize(ruta).ok())
                .collect()
        };
        Self {
            escritura: canonicas(escritura),
            tapadas: canonicas(tapadas),
        }
    }

    /// Si el montaje de `punto` puede quedar de escritura: está bajo una ruta de escritura, es el
    /// de una carpeta tapada o está en [`DISPOSITIVOS`].
    pub fn admite(&self, punto: &Path) -> bool {
        self.escritura.iter().any(|ruta| punto.starts_with(ruta))
            || self.tapadas.iter().any(|tapada| tapada == punto)
            || punto.starts_with(DISPOSITIVOS)
    }
}

/// De `escritura` (canónicas), las que hay que volver a montar de lectura y escritura: las
/// carpetas y los ficheros. Un dispositivo, como `/dev/null`, se escribe igual en un montaje de
/// solo lectura.
pub fn las_que_se_montan(escritura: &[PathBuf]) -> Vec<PathBuf> {
    escritura
        .iter()
        .filter(|ruta| std::fs::metadata(ruta).is_ok_and(|datos| datos.is_dir() || datos.is_file()))
        .cloned()
        .collect()
}

/// De los montajes que se ven, `(punto, es de solo lectura)`, los que no lo son y deberían: los que
/// `escribibles` no admite. Un montaje del que no se supo nada (`None`) no se puede alcanzar.
pub fn de_escritura_sin_deber(
    montajes: &[(PathBuf, Option<bool>)],
    escribibles: &Escribibles,
) -> Vec<PathBuf> {
    montajes
        .iter()
        .filter(|(punto, solo_lectura)| *solo_lectura == Some(false) && !escribibles.admite(punto))
        .map(|(punto, _)| punto.clone())
        .collect()
}

/// Comprueba que todo lo que ve el proceso que llama es de solo lectura, salvo lo que admite
/// `escribibles`. Si un montaje no lo es, dice cuál.
#[cfg(target_os = "linux")]
pub fn comprobar(escribibles: &Escribibles) -> Result<(), super::FalloDelAislamiento> {
    let montajes = montajes_que_se_ven()?
        .into_iter()
        .map(|punto| {
            let solo_lectura = nix::sys::statvfs::statvfs(&punto).ok().map(|datos| {
                datos
                    .flags()
                    .contains(nix::sys::statvfs::FsFlags::ST_RDONLY)
            });
            (punto, solo_lectura)
        })
        .collect::<Vec<_>>();
    match de_escritura_sin_deber(&montajes, escribibles)
        .into_iter()
        .next()
    {
        Some(punto) => Err(super::FalloDelAislamiento::SeEscribeFuera { punto }),
        None => Ok(()),
    }
}

/// Los puntos de montaje que lista el núcleo para el proceso que llama.
#[cfg(target_os = "linux")]
pub fn montajes_que_se_ven() -> Result<Vec<PathBuf>, super::FalloDelAislamiento> {
    std::fs::read(MONTAJES_PROPIOS)
        .map(|texto| puntos_de_montaje(&texto))
        .map_err(|causa| super::FalloDelAislamiento::SinSoloLectura {
            punto: PathBuf::from(MONTAJES_PROPIOS),
            causa: causa.to_string(),
        })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn rutas(textos: &[&str]) -> Vec<PathBuf> {
        textos.iter().map(PathBuf::from).collect()
    }

    /// Las líneas de `mountinfo` de la máquina Linux de pruebas, con un punto con espacio.
    #[cfg(unix)]
    #[test]
    fn los_puntos_de_montaje_se_leen_en_orden_y_sin_escapes() {
        let mountinfo = b"24 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n\
25 24 0:22 / /proc rw,nosuid,nodev,noexec,relatime shared:12 - proc proc rw\n\
90 24 0:50 / /home/u/con\\040espacio rw - tmpfs tmpfs rw\n\
91 24 0:51 / /a\\134b rw - tmpfs tmpfs rw\n\
\n";
        assert_eq!(
            puntos_de_montaje(mountinfo),
            rutas(&["/", "/proc", "/home/u/con espacio", "/a\\b"])
        );
    }

    #[cfg(unix)]
    #[test]
    fn un_escape_a_medias_queda_tal_cual() {
        assert_eq!(sin_escapes(b"a\\04"), b"a\\04".to_vec());
        assert_eq!(sin_escapes(b"a\\x40b"), b"a\\x40b".to_vec());
        assert_eq!(sin_escapes(b"\\040\\011"), b" \t".to_vec());
    }

    fn escribibles() -> Escribibles {
        Escribibles {
            escritura: rutas(&["/home/u/trabajo", "/tmp/cache"]),
            tapadas: rutas(&["/tmp"]),
        }
    }

    /// Se escribe bajo lo permitido y en ello mismo; un vecino con el mismo principio, no. De una
    /// tapada, solo su montaje: lo conservado dentro para leer, no.
    #[test]
    fn solo_puede_escribirse_lo_permitido_y_el_montaje_de_las_tapadas() {
        let escribibles = escribibles();
        assert!(escribibles.admite(Path::new("/tmp")));
        assert!(escribibles.admite(Path::new("/tmp/cache/x")));
        assert!(escribibles.admite(Path::new("/home/u/trabajo")));
        assert!(escribibles.admite(Path::new("/home/u/trabajo/x")));
        assert!(!escribibles.admite(Path::new("/tmp/herramienta")));
        assert!(!escribibles.admite(Path::new("/home/u")));
        assert!(!escribibles.admite(Path::new("/home/u/trabajox")));
        assert!(!escribibles.admite(Path::new("/tmpx")));
        assert!(!escribibles.admite(Path::new("/")));
        assert!(escribibles.admite(Path::new("/dev")));
        assert!(escribibles.admite(Path::new("/dev/pts")));
        assert!(!escribibles.admite(Path::new("/devx")));
    }

    /// Solo cuenta lo que es de escritura y no puede serlo; lo de solo lectura y lo que no se
    /// alcanza, no.
    #[test]
    fn solo_cuenta_lo_de_escritura_fuera_de_lo_permitido() {
        let montajes = vec![
            (PathBuf::from("/"), Some(true)),
            (PathBuf::from("/home"), Some(false)),
            (PathBuf::from("/tmp"), Some(false)),
            (PathBuf::from("/oculto"), None),
            (PathBuf::from("/proc"), Some(true)),
        ];
        assert_eq!(
            de_escritura_sin_deber(&montajes, &escribibles()),
            rutas(&["/home"])
        );
        let con_home = Escribibles {
            escritura: rutas(&["/home"]),
            ..escribibles()
        };
        assert!(de_escritura_sin_deber(&montajes, &con_home).is_empty());
    }
}

/// Lo que hace el ayudante con el envoltorio de fábrica, en su espacio de montaje propio.
#[cfg(target_os = "linux")]
pub(super) mod con_montajes {
    use super::super::FalloDelAislamiento;
    use nix::mount::{mount, MsFlags};
    use nix::sys::statvfs::{statvfs, FsFlags};
    use std::path::{Path, PathBuf};

    /// Vuelve a montar de solo lectura cada montaje de `puntos`. Es lo mejor que se puede: un
    /// punto que ya no se alcanza (tapado por otro montaje, o en una carpeta que no se puede
    /// cruzar) no se puede volver a montar, ni tampoco alcanzar; lo que quede de escritura y se
    /// alcance lo encuentra [`super::comprobar`], y entonces falta esa capa: la orden va con un
    /// aviso, o no se lanza si se exige el aislamiento completo.
    pub(in super::super) fn de_solo_lectura(puntos: &[PathBuf]) {
        for punto in puntos {
            let _ = volver_a_montar(punto, MsFlags::MS_RDONLY);
        }
    }

    /// Monta cada ruta de `escritura` (canónicas y existentes) encima de sí misma, con lo que
    /// lleve debajo, y la vuelve a montar de lectura y escritura.
    pub(in super::super) fn de_escritura(escritura: &[PathBuf]) -> Result<(), FalloDelAislamiento> {
        for ruta in escritura {
            let fallo = |causa: nix::Error| FalloDelAislamiento::NoSeConservo {
                ruta: ruta.clone(),
                causa: causa.to_string(),
            };
            mount(
                Some(ruta.as_path()),
                ruta,
                None::<&str>,
                MsFlags::MS_BIND | MsFlags::MS_REC,
                None::<&str>,
            )
            .map_err(fallo)?;
            volver_a_montar(ruta, MsFlags::empty()).map_err(fallo)?;
        }
        Ok(())
    }

    /// Vuelve a montar `punto` con `de_mas` y lo que ya tenía de `nosuid`, `nodev` y `noexec`: en
    /// un espacio de nombres de usuario, quitarlos lo niega el núcleo (`EPERM`, mount(2),
    /// <https://man7.org/linux/man-pages/man2/mount.2.html>: «An attempt was made to modify
    /// (MS_REMOUNT) the MS_RDONLY, MS_NOSUID, or MS_NOEXEC flag, or one of the "atime" flags
    /// (MS_NOATIME, MS_NODIRATIME, MS_RELATIME) of an existing mount, but the mount is locked; see
    /// mount_namespaces(7).»). Las de las fechas de acceso se quedan como estaban si no se dice
    /// nada.
    fn volver_a_montar(punto: &Path, de_mas: MsFlags) -> nix::Result<()> {
        let actuales = statvfs(punto)?.flags();
        let mut opciones = MsFlags::MS_BIND | MsFlags::MS_REMOUNT | de_mas;
        for (si, entonces) in [
            (FsFlags::ST_NOSUID, MsFlags::MS_NOSUID),
            (FsFlags::ST_NODEV, MsFlags::MS_NODEV),
            (FsFlags::ST_NOEXEC, MsFlags::MS_NOEXEC),
        ] {
            if actuales.contains(si) {
                opciones |= entonces;
            }
        }
        mount(None::<&str>, punto, None::<&str>, opciones, None::<&str>)
    }
}
