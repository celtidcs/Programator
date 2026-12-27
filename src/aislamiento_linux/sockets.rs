//! El filtro de sockets del código aislado en Linux, con seccomp.
//!
//! **Por qué.** Landlock no corta la conexión a un socket UNIX con nombre hasta su ABI 9 (Linux
//! 7.1), y sin espacio de montaje (con `kernel.apparmor_restrict_unprivileged_userns = 1`, el de
//! fábrica de Ubuntu, los usuarios normales no pueden crearlo) no se pueden tapar `/run` ni `/tmp`.
//! Así, el código del modelo llegaba al bus de tu sesión y le pedía a systemd de usuario
//! (`systemd-run --user`) que lanzara por él un programa fuera de todo aislamiento, que leía y
//! escribía tus ficheros (medido en una máquina de pruebas con Ubuntu 26.04.1 y Linux 7.0,
//! 18/12/2026). Lo mismo valdría para el socket de Docker o el del llavero del escritorio,
//! y para cualquier socket que haya en tu carpeta personal.
//!
//! **Qué niega.** Antes del `exec`, el ayudante carga un filtro seccomp que la orden hereda y no
//! puede quitar: «If fork(2) or clone(2) is allowed by the filter, any child processes will be
//! constrained to the same system call filters as the parent» y «If execve(2) is allowed, the
//! existing filters will be preserved across a call to execve(2).» (seccomp(2),
//! <https://man7.org/linux/man-pages/man2/seccomp.2.html>). El filtro niega con `EPERM`:
//!
//! - `socket(AF_UNIX, …)`: sin un socket UNIX propio, la orden no puede conectarse a ninguno con
//!   nombre ni abstracto. El primer argumento es un entero, que seccomp sí puede mirar (no puede
//!   mirar la ruta de `connect`, que es un puntero).
//! - `socketpair` de datagramas: un socket de datagramas puede mandar a cualquier dirección o
//!   conectarse a una: «Some protocol sockets (e.g., datagram sockets in the UNIX and Internet
//!   domains) may use connect() multiple times to change their association.» (connect(2),
//!   <https://man7.org/linux/man-pages/man2/connect.2.html>). Los pares de
//!   flujo (`SOCK_STREAM`) y de paquetes en secuencia se dejan: nacen conectados el uno al otro y
//!   no pueden conectarse a nada de fuera («EISCONN», connect(2)). Son lo que usan las tuberías
//!   de Python (`multiprocessing.Pipe`) y de Node (libuv).
//! - `io_uring_setup`: sus operaciones (también crear y conectar sockets) no pasan por seccomp.
//!   La llamada da `EPERM` (medido); no se midió ningún programa que dependa de io_uring.
//!
//! En x86_64 también se niegan las mismas llamadas por la ABI x32, que tienen el mismo número con
//! el bit `__X32_SYSCALL_BIT`: un núcleo con x32 dejaría si no esa otra puerta. Un programa de
//! otra arquitectura (por ejemplo, uno de 32 bits en x86_64) muere al hacer su primera llamada: el
//! filtro comprueba la arquitectura y, si no es la suya, mata el proceso
//! (`build_arch_validation_sequence` de seccompiler 0.5.0, `SECCOMP_RET_KILL_PROCESS`). Lo dice
//! `docs/defectos-conocidos.md`.
//!
//! **Lo que rompe** cuando niega los sockets UNIX (medido en una máquina de pruebas con Ubuntu
//! 26.04.1, Linux 7.0 y Python 3.14.4, 18/12/2026): el `multiprocessing.Pool`, el `ProcessPoolExecutor` y el `Manager`
//! de Python, que desde la 3.14 arrancan por defecto un servidor de procesos («forkserver») que
//! escucha en un socket UNIX. `multiprocessing.Pipe`, `Lock`, cargo (también con varios trabajos y
//! su jobserver), rustc, gcc, make y git funcionan igual. Por eso, si todas las carpetas de los
//! sockets que hay en el equipo ([`CARPETAS_DE_LOS_SOCKETS`]) quedaron bajo una carpeta tapada de
//! verdad, de fábrica se dejan crear sockets UNIX ([`LoQueSeNiega::SoloIoUring`], clave
//! `permitir_sockets_unix_con_tapas`): con ellas tapadas, el código solo alcanza los sockets de su
//! carpeta y los que algún programa deje fuera de las tapadas, como en tu carpeta personal; la
//! clave a `false` los niega también entonces. Sin tapas, nunca: es la puerta del bus de sesión. Que
//! los montajes no fallaran no basta: una lista propia de `carpetas_tapadas` sin `/run` monta bien
//! y deja el bus a la vista (medido con bwrap: el código salía por él), así que una carpeta de los sockets sin tapar
//! cuenta como sin tapas ([`sin_tapar`]), con su aviso
//! ([`crate::aislamiento::Carencia::SocketsSinTapar`]).
//!
//! **El suelo.** Si el filtro no se puede cargar y además faltan las tapas, la orden no se lanza
//! nunca, también de fábrica ([`veredicto`]): el modelo podría escribir tus ficheros, y eso no se
//! cambia por ninguna clave. Con las tapas, falta una capa y se avisa
//! ([`crate::aislamiento::Carencia::SinFiltroDeSockets`]).
//!
//! Las llamadas al núcleo las hace `seccompiler::apply_filter`, una función segura del crate que
//! pone antes `PR_SET_NO_NEW_PRIVS` («In order to use the SECCOMP_SET_MODE_FILTER operation,
//! either the calling thread must have the CAP_SYS_ADMIN capability in its user namespace, or the
//! thread must already have the no_new_privs bit set», seccomp(2)): aquí no hay `unsafe`.

use super::FalloDelAislamiento;
use std::path::PathBuf;

/// Qué le niega el filtro al código.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoQueSeNiega {
    /// Crear sockets UNIX, pares de datagramas e io_uring: sin tapas, o con la clave a `false`.
    SocketsUnixEIoUring,
    /// Solo io_uring: las carpetas de los sockets están tapadas y la configuración deja crear
    /// sockets UNIX (`permitir_sockets_unix_con_tapas`, de fábrica).
    SoloIoUring,
}

/// Lo que se niega con las carpetas de los sockets tapadas o no (`con_tapas`) y la clave
/// `permitir_sockets_unix_con_tapas` (`permitir_con_tapas`): los sockets UNIX solo se dejan con
/// las dos.
pub fn lo_que_se_niega(con_tapas: bool, permitir_con_tapas: bool) -> LoQueSeNiega {
    if con_tapas && permitir_con_tapas {
        LoQueSeNiega::SoloIoUring
    } else {
        LoQueSeNiega::SocketsUnixEIoUring
    }
}

/// Las carpetas donde dejan sus sockets UNIX los servicios del equipo, y que Landlock no corta
/// hasta su ABI 9: `/run` (el bus de sesión y Wayland en `/run/user/<uid>`, Docker en
/// `/run/docker.sock`), `/var/run`, que es un enlace a `/run` en las distribuciones actuales pero
/// una carpeta propia en otras, `/tmp` (las pantallas X en `/tmp/.X11-unix`), y `/var/tmp` y
/// `/dev/shm`, abiertas a escribir para todos como `/tmp`, donde cualquier programa puede dejar el
/// suyo. Y las dos de LXD, cuyo socket da tanto como ser administrador: «Local access to LXD
/// through the Unix socket always grants full access to LXD.» y «Therefore, you should only give
/// such access to users who you’d trust with root access to your system.»
/// (<https://canonical.com/lxd/docs/latest/explanation/security/>); el socket está en
/// `/var/snap/lxd/common/lxd/unix.socket` con el snap y en `/var/lib/lxd/unix.socket` sin él
/// («curl --unix-socket /var/lib/lxd/unix.socket lxd/1.0» y, «for snap users», «curl --unix-socket
/// /var/snap/lxd/common/lxd/unix.socket lxd/1.0», <https://canonical.com/lxd/docs/latest/debugging/>).
/// El código de un usuario del grupo `lxd` se conectaba a él con las otras cinco tapadas (medido
/// en una máquina de pruebas con Ubuntu 26.04.1 y el snap de LXD 6.10.3, 18/12/2026). Y la de
/// Incus, la bifurcación de LXD, por lo mismo: «Local access to Incus through the Unix socket
/// always grants full access to Incus.», «The root user and all members of the `incus-admin`
/// group can interact with the local daemon.» y «Therefore, you should only give such access to
/// users who you’d trust with root access to your system.»
/// (<https://linuxcontainers.org/incus/docs/main/explanation/security/>); su socket está en
/// `/var/lib/incus/unix.socket` («curl --unix-socket /var/lib/incus/unix.socket incus/1.0»,
/// <https://linuxcontainers.org/incus/docs/main/debugging/>). Su documentación no da otra ruta
/// para un snap (consultadas las dos páginas el 18/12/2026).
///
/// Son las que se tapan de fábrica (`carpetas_tapadas`), las que existan, y el suelo de los
/// sockets: solo si todas las que existen quedan tapadas se dejan crear sockets UNIX
/// ([`sin_tapar`]).
pub const CARPETAS_DE_LOS_SOCKETS: [&str; 8] = [
    "/run",
    "/var/run",
    "/tmp",
    "/var/tmp",
    "/dev/shm",
    "/var/snap/lxd/common/lxd",
    "/var/lib/lxd",
    "/var/lib/incus",
];

/// De `existentes`, las carpetas de los sockets que hay en el equipo, las que no quedan dentro de
/// ninguna de `tapadas`, las que de verdad quedaron tapadas. Las dos, canónicas. Tapar una
/// carpeta de dentro (`/run/user`) no tapa la de fuera (`/run/docker.sock` seguiría a la vista).
pub fn sin_tapar(existentes: &[PathBuf], tapadas: &[PathBuf]) -> Vec<PathBuf> {
    existentes
        .iter()
        .filter(|carpeta| !tapadas.iter().any(|tapada| carpeta.starts_with(tapada)))
        .cloned()
        .collect()
}

/// Las de [`CARPETAS_DE_LOS_SOCKETS`] que existen aquí, canónicas y sin repetir: `/var/run` suele
/// ser la misma que `/run`.
pub fn las_que_hay() -> Vec<PathBuf> {
    let mut hay = Vec::new();
    for carpeta in CARPETAS_DE_LOS_SOCKETS {
        if let Ok(canonica) = std::fs::canonicalize(carpeta) {
            if !hay.contains(&canonica) {
                hay.push(canonica);
            }
        }
    }
    hay
}

/// Lo que se hace según si el filtro se cargó (`cargado`) y si las carpetas de los sockets están
/// tapadas (`con_tapas`): si se cargó, nada falta; si no, con tapas falta una capa
/// ([`FalloDelAislamiento::SinFiltroDeSockets`], que se tolera de fábrica), y sin ellas la orden
/// no se lanza nunca ([`FalloDelAislamiento::SinFiltroNiTapas`], que no es de una capa).
pub fn veredicto(cargado: Result<(), String>, con_tapas: bool) -> Result<(), FalloDelAislamiento> {
    match cargado {
        Ok(()) => Ok(()),
        Err(causa) if con_tapas => Err(FalloDelAislamiento::SinFiltroDeSockets(causa)),
        Err(causa) => Err(FalloDelAislamiento::SinFiltroNiTapas(causa)),
    }
}

/// Carga el filtro en el proceso que llama, que lo heredará todo lo que lance, y dice si quedó.
/// No se puede deshacer.
#[cfg(target_os = "linux")]
pub fn aplicar(niega: LoQueSeNiega, con_tapas: bool) -> Result<(), FalloDelAislamiento> {
    veredicto(con_seccomp::cargar(niega), con_tapas)
}

#[cfg(target_os = "linux")]
pub(crate) mod con_seccomp {
    use super::LoQueSeNiega;
    use nix::libc;
    use seccompiler::{
        apply_filter, BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition,
        SeccompFilter, SeccompRule, TargetArch,
    };
    use std::collections::BTreeMap;

    /// La máscara del tipo en el segundo argumento de `socketpair`, que lleva además
    /// `SOCK_NONBLOCK` y `SOCK_CLOEXEC`: `SOCK_TYPE_MASK`, «#define SOCK_TYPE_MASK 0xf»
    /// (`include/linux/net.h` del núcleo).
    const MASCARA_DEL_TIPO: u64 = 0xf;
    /// El bit que marca una llamada de la ABI x32 en x86_64: «#define __X32_SYSCALL_BIT
    /// 0x40000000» (`arch/x86/include/uapi/asm/unistd.h` del núcleo).
    #[cfg(target_arch = "x86_64")]
    const BIT_DE_X32: i64 = 0x4000_0000;

    /// Las reglas del filtro: cada llamada negada con las condiciones de sus argumentos (vacías,
    /// siempre).
    pub(crate) fn reglas(niega: LoQueSeNiega) -> Result<BTreeMap<i64, Vec<SeccompRule>>, String> {
        let condicion = |indice, operador, valor: libc::c_int| {
            SeccompCondition::new(
                indice,
                SeccompCmpArgLen::Dword,
                operador,
                u64::from(valor.cast_unsigned()),
            )
            .and_then(|condicion| SeccompRule::new(vec![condicion]))
            .map_err(|fallo| fallo.to_string())
        };
        let mut reglas = BTreeMap::new();
        reglas.insert(libc::SYS_io_uring_setup, Vec::new());
        if niega == LoQueSeNiega::SocketsUnixEIoUring {
            reglas.insert(
                libc::SYS_socket,
                vec![condicion(0, SeccompCmpOp::Eq, libc::AF_UNIX)?],
            );
            reglas.insert(
                libc::SYS_socketpair,
                vec![condicion(
                    1,
                    SeccompCmpOp::MaskedEq(MASCARA_DEL_TIPO),
                    libc::SOCK_DGRAM,
                )?],
            );
        }
        #[cfg(target_arch = "x86_64")]
        {
            let de_x32: Vec<_> = reglas
                .iter()
                .map(|(llamada, condiciones)| (llamada | BIT_DE_X32, condiciones.clone()))
                .collect();
            reglas.extend(de_x32);
        }
        Ok(reglas)
    }

    /// Compila el filtro para la arquitectura de este ejecutable y lo carga; si no, por qué.
    pub(super) fn cargar(niega: LoQueSeNiega) -> Result<(), String> {
        let arquitectura =
            TargetArch::try_from(std::env::consts::ARCH).map_err(|fallo| fallo.to_string())?;
        let negar = SeccompAction::Errno(libc::EPERM.cast_unsigned());
        let filtro = SeccompFilter::new(reglas(niega)?, SeccompAction::Allow, negar, arquitectura)
            .map_err(|fallo| fallo.to_string())?;
        let programa: BpfProgram = filtro
            .try_into()
            .map_err(|fallo: seccompiler::BackendError| fallo.to_string())?;
        apply_filter(&programa).map_err(|fallo| fallo.to_string())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Los sockets UNIX solo se dejan con las carpetas tapadas y la clave; si no, se niegan.
    #[test]
    fn los_sockets_unix_solo_se_dejan_con_tapas_y_la_clave() {
        assert_eq!(lo_que_se_niega(true, true), LoQueSeNiega::SoloIoUring);
        for (con_tapas, permitir) in [(false, true), (true, false), (false, false)] {
            assert_eq!(
                lo_que_se_niega(con_tapas, permitir),
                LoQueSeNiega::SocketsUnixEIoUring,
                "{con_tapas} {permitir}"
            );
        }
    }

    /// Una carpeta de los sockets queda tapada si está dentro de una tapada; una tapada de dentro
    /// no tapa la de fuera, y sin tapadas no queda ninguna tapada.
    #[test]
    fn las_carpetas_de_los_sockets_sin_tapar_son_las_que_no_cuelgan_de_una_tapada() {
        let rutas = |lista: &[&str]| -> Vec<PathBuf> { lista.iter().map(PathBuf::from).collect() };
        let hay = rutas(&["/run", "/tmp", "/var/tmp", "/dev/shm"]);
        assert_eq!(sin_tapar(&hay, &hay), Vec::<PathBuf>::new());
        assert_eq!(sin_tapar(&hay, &[]), hay);
        assert_eq!(
            sin_tapar(&hay, &rutas(&["/tmp", "/var/tmp", "/dev/shm", "/run/user"])),
            rutas(&["/run"])
        );
        assert_eq!(
            sin_tapar(&hay, &rutas(&["/", "/home/u/.ssh"])),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            sin_tapar(&rutas(&["/tmp"]), &rutas(&["/tmpx"])),
            rutas(&["/tmp"])
        );
    }

    /// Las carpetas de los sockets que hay aquí son canónicas y no se repiten.
    #[cfg(unix)]
    #[test]
    fn las_que_hay_son_canonicas_y_sin_repetir() {
        let hay = las_que_hay();
        for carpeta in &hay {
            assert_eq!(std::fs::canonicalize(carpeta).ok().as_ref(), Some(carpeta));
        }
        let mut sin_repetir = hay.clone();
        sin_repetir.sort();
        sin_repetir.dedup();
        assert_eq!(sin_repetir.len(), hay.len());
    }

    /// Sin filtro, con tapas falta una capa; sin tapas, la orden no se lanza nunca.
    #[test]
    fn sin_filtro_ni_tapas_no_hay_capa_que_tolerar() {
        assert_eq!(veredicto(Ok(()), false), Ok(()));
        assert_eq!(veredicto(Ok(()), true), Ok(()));
        let con_tapas = veredicto(Err("mal".into()), true).unwrap_err();
        assert_eq!(
            con_tapas.carencia(),
            Some(crate::aislamiento::Carencia::SinFiltroDeSockets)
        );
        let sin_tapas = veredicto(Err("mal".into()), false).unwrap_err();
        assert_eq!(
            sin_tapas,
            FalloDelAislamiento::SinFiltroNiTapas("mal".into())
        );
        assert_eq!(sin_tapas.carencia(), None);
        assert!(crate::aislamiento_linux::tolerados(
            crate::aislamiento::Exigencia::LoQueSePueda,
            vec![sin_tapas]
        )
        .is_err());
    }

    /// Las llamadas negadas: de fábrica, `socket`, `socketpair` e `io_uring_setup`; con la clave y
    /// las tapas, solo `io_uring_setup`. En x86_64, también por la ABI x32.
    #[cfg(target_os = "linux")]
    #[test]
    fn las_reglas_niegan_lo_que_dicen() {
        use nix::libc;
        let todas = con_seccomp::reglas(LoQueSeNiega::SocketsUnixEIoUring).unwrap();
        let solo = con_seccomp::reglas(LoQueSeNiega::SoloIoUring).unwrap();
        for llamada in [
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_io_uring_setup,
        ] {
            assert!(todas.contains_key(&llamada), "{llamada}");
        }
        assert!(todas[&libc::SYS_io_uring_setup].is_empty());
        assert_eq!(todas[&libc::SYS_socket].len(), 1);
        assert!(solo.contains_key(&libc::SYS_io_uring_setup));
        assert!(!solo.contains_key(&libc::SYS_socket));
        assert!(!solo.contains_key(&libc::SYS_socketpair));
        #[cfg(target_arch = "x86_64")]
        {
            assert_eq!(todas.len(), 6);
            assert!(todas.contains_key(&(libc::SYS_socket | 0x4000_0000)));
            assert_eq!(solo.len(), 2);
        }
    }

    /// El filtro de verdad, cargado en un hilo propio (seccomp y `no_new_privs` son de cada hilo,
    /// y el resto de las pruebas no lo ven): niega crear un socket UNIX y un par de datagramas, y
    /// deja un par de flujo y un socket de red.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_filtro_de_verdad_niega_los_sockets_unix_y_deja_los_pares_de_flujo() {
        let hilo = std::thread::spawn(|| {
            con_seccomp::cargar(LoQueSeNiega::SocketsUnixEIoUring)?;
            let unix = std::os::unix::net::UnixDatagram::unbound().map(|_| ());
            let par_de_datagramas = std::os::unix::net::UnixDatagram::pair().map(|_| ());
            let par_de_flujo = std::os::unix::net::UnixStream::pair().map(|_| ());
            let red = std::net::UdpSocket::bind("127.0.0.1:0").map(|_| ());
            Ok::<_, String>((unix, par_de_datagramas, par_de_flujo, red))
        });
        let (unix, par_de_datagramas, par_de_flujo, red) = hilo.join().unwrap().unwrap();
        let permiso = std::io::ErrorKind::PermissionDenied;
        assert_eq!(unix.unwrap_err().kind(), permiso);
        assert_eq!(par_de_datagramas.unwrap_err().kind(), permiso);
        assert!(par_de_flujo.is_ok(), "{par_de_flujo:?}");
        assert!(red.is_ok(), "{red:?}");
    }

    /// Con la clave y las tapas, el filtro deja crear sockets UNIX.
    #[cfg(target_os = "linux")]
    #[test]
    fn con_la_clave_y_las_tapas_el_filtro_deja_los_sockets_unix() {
        let hilo = std::thread::spawn(|| {
            con_seccomp::cargar(LoQueSeNiega::SoloIoUring)?;
            Ok::<_, String>(std::os::unix::net::UnixDatagram::pair().map(|_| ()))
        });
        assert!(hilo.join().unwrap().unwrap().is_ok());
    }
}
