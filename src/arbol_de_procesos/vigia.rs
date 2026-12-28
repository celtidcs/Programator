//! El vigía de cada orden en Linux: `programator --vigilar-orden <pid> --aviso <fichero> -- <orden>`.
//!
//! **Qué resuelve.** Cada orden va en su propio grupo de procesos (ver el módulo padre), y eso deja
//! dos huecos:
//!
//! - Si Programator muere (se cierra la terminal, `kill`, `kill -9`), nadie corta la orden: sigue
//!   viva y sin tiempo máximo. Con el código del modelo dentro (un comprobador, una orden de
//!   `preparar:`, una prueba del banco) no puede quedarse suelta.
//! - Un descendiente que se sale del grupo con `setsid` y se queda sin padre pasa a colgar de
//!   `init`: ni el grupo ni el recorrido desde la orden lo encuentran.
//!
//! **Cómo.** En Linux, Programator no lanza la orden: lanza otra vez su propio ejecutable como
//! vigía, con la orden detrás. El vigía:
//!
//! 1. se declara *subreaper* (`PR_SET_CHILD_SUBREAPER`, por `nix::sys::prctl`): un descendiente
//!    que se queda sin padre «will be reparented to the nearest still living ancestor subreaper»
//!    (<https://man7.org/linux/man-pages/man2/PR_SET_CHILD_SUBREAPER.2const.html>), así que todo lo
//!    que la orden lance sigue colgando de él, también con `setsid`;
//! 2. bloquea las señales que va a leer y lanza la orden a través del lanzador ligado
//!    (`super::ligado`), que la liga al vigía y le vacía la máscara de señales antes de ser ella.
//!    La orden hereda su grupo, sus salidas y su carpeta;
//! 3. espera a que la orden termine, a que Programator desaparezca o a que le pidan terminar
//!    (`SIGTERM`, `SIGHUP`). Que Programator desapareció lo ve en `getppid()`, que tras morir el
//!    padre da «the ID of the process to which this process has been reparented»
//!    (<https://man7.org/linux/man-pages/man2/getppid.2.html>);
//! 4. para y mata a todos sus descendientes con el mismo recorrido que el corte, recoge a todos y
//!    sale con el código de la orden.
//!
//! Si no lanza la orden, ni él ni el lanzador ligado, lo escriben en el aviso (`super::aviso`): es
//! lo único que Programator mira para darla por no lanzada.
//!
//! El atributo de *subreaper* es del vigía, no de Programator: cada orden tiene el suyo y lo que se
//! le cuelgue es de esa orden. Por eso esta vez sí sirve (antes se descartó por ser un atributo de
//! todo Programator). El vigía es el único que recoge a sus hijos, así que puede usar `waitpid` a
//! cualquiera sin robarle el estado a nadie.
//!
//! El Ctrl+C reenviado al grupo le llega también al vigía; lo tiene bloqueado y no hace nada con
//! él: la orden lo recibe y decide.
//!
//! Fuera de Linux no hay vigía: en Windows el Job ya cubre el árbol.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::aviso::Aviso;

/// El Programator que hace de vigía de las órdenes, si se ha pedido. Sin él, las órdenes se lanzan
/// directamente, como en las pruebas de la biblioteca, que no corren dentro de Programator.
static EJECUTABLE_DEL_VIGIA: OnceLock<PathBuf> = OnceLock::new();

/// El código con que sale el vigía si no pudo lanzar la orden: 125, el que usan `env` y
/// `docker run` para «falló el que lanza, no lo lanzado», como el ayudante de Windows. Programator
/// no lo mira: cualquier orden puede salir con 125. Lo que dice que no se lanzó es el aviso
/// ([`super::aviso`]).
pub const CODIGO_SIN_LANZAR: i32 = 125;

/// La base de los códigos de salida de una orden que murió por una señal: 128 + el número de la
/// señal, la convención de las shells, que es como lo leen los guiones.
const BASE_DEL_CODIGO_POR_SENAL: i32 = 128;

/// Desde ahora, en Linux, cada orden acotada se lanza con `ejecutable` de vigía. Lo llama `main`
/// al arrancar, con el propio Programator. Solo vale la primera llamada.
pub fn vigilar_las_ordenes_con(ejecutable: PathBuf) {
    let _ = EJECUTABLE_DEL_VIGIA.set(ejecutable);
}

/// El propio Programator, si se pidió vigilar las órdenes con él: el vigía y el lanzador ligado
/// (`super::ligado`) se lanzan con él.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn ejecutable_propio() -> Option<&'static PathBuf> {
    EJECUTABLE_DEL_VIGIA.get()
}

/// Una orden por lanzar y, si va a través del vigía, el aviso donde este dirá si no la lanzó.
pub struct OrdenNueva {
    pub orden: Command,
    pub aviso: Option<Aviso>,
}

/// La orden que lanza `programa`: en Linux, a través del vigía si se pidió
/// ([`vigilar_las_ordenes_con`]), con su aviso; si no, el programa tal cual. Los argumentos de la
/// orden se añaden después, como a cualquier `Command`. El error es que no se pudo preparar el
/// aviso: la orden no se lanza.
///
/// Antes quita los cuadros de error de Windows, que dejarían colgado el lanzamiento
/// (`plataforma::cuadros_de_error`).
pub fn orden_nueva(programa: &str) -> Result<OrdenNueva, String> {
    crate::plataforma::cuadros_de_error::quitar();
    #[cfg(target_os = "linux")]
    if let Some(vigia) = EJECUTABLE_DEL_VIGIA.get() {
        let aviso = Aviso::nuevo()?;
        let mut orden = Command::new(vigia);
        orden.args(crate::argumentos::orden_del_vigia(
            std::process::id(),
            aviso.ruta(),
            programa,
        ));
        return Ok(OrdenNueva {
            orden,
            aviso: Some(aviso),
        });
    }
    Ok(OrdenNueva {
        orden: Command::new(programa),
        aviso: None,
    })
}

/// Lo que escribe el vigía o el lanzador ligado en su salida de errores cuando no lanzó la orden,
/// para quien lea esa salida. Programator no lo mira: lo que cuenta es el aviso.
pub fn mensaje_sin_lanzar(motivo: &str) -> String {
    format!("Programator no lanzó la orden: {motivo}")
}

/// El vigía se lanzó sin orden detrás.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn mensaje_sin_orden() -> String {
    "no hay orden que vigilar".to_string()
}

/// Fuera de Linux no hay vigía.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn mensaje_solo_en_linux() -> String {
    "--vigilar-orden solo existe en Linux".to_string()
}

/// El vigía no pudo prepararse (`que` dice qué paso falló).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_preparar(que: &str, causa: &dyn std::fmt::Display) -> String {
    format!("el vigía no pudo {que}: {causa}")
}

/// El vigía no sabe dónde está el propio Programator para lanzar la orden ligada a él.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_ejecutable_propio() -> String {
    "el vigía no sabe dónde está Programator para lanzar la orden".to_string()
}

/// Programator ya no estaba cuando el vigía iba a lanzar la orden.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_programator() -> String {
    "Programator ya había terminado".to_string()
}

/// Cómo dejó de esperar el vigía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinDeLaVigilancia {
    /// La orden terminó con este código.
    Termino(i32),
    /// La orden murió por la señal con este número.
    MurioPorSenal(i32),
    /// Programator desapareció.
    SinProgramator,
    /// Al vigía le pidieron terminar con la señal con este número.
    Senal(i32),
}

/// El código con que sale el vigía según cómo terminó la vigilancia.
pub fn codigo_de_salida(fin: FinDeLaVigilancia) -> i32 {
    match fin {
        FinDeLaVigilancia::Termino(codigo) => codigo,
        FinDeLaVigilancia::MurioPorSenal(senal) | FinDeLaVigilancia::Senal(senal) => {
            BASE_DEL_CODIGO_POR_SENAL + senal
        }
        // Nadie lo va a leer: quien lo lanzó ya no está.
        FinDeLaVigilancia::SinProgramator => CODIGO_SIN_LANZAR,
    }
}

/// Hace de vigía de `orden`, hija de Programator (`padre`), y devuelve el código con que salir, o
/// el motivo por el que no la lanzó. El lanzador ligado dice en `aviso` si no la lanzó él. Ver el
/// módulo.
#[cfg(target_os = "linux")]
pub fn vigilar(padre: u32, aviso: Option<&Path>, orden: &[String]) -> Result<i32, String> {
    en_linux::vigilar(padre, aviso, orden)
}

/// Fuera de Linux no hay vigía: Programator no lo lanza nunca.
#[cfg(not(target_os = "linux"))]
pub fn vigilar(_padre: u32, _aviso: Option<&Path>, _orden: &[String]) -> Result<i32, String> {
    Err(mensaje_solo_en_linux())
}

#[cfg(target_os = "linux")]
mod en_linux {
    use super::{
        ejecutable_propio, mensaje_sin_ejecutable_propio, mensaje_sin_orden, mensaje_sin_preparar,
        mensaje_sin_programator, FinDeLaVigilancia,
    };
    use nix::errno::Errno;
    use nix::sys::prctl;
    use nix::sys::signal::{SigSet, Signal};
    use nix::sys::signalfd::{SfdFlags, SignalFd};
    use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
    use nix::unistd::{getppid, Pid};
    use std::time::Duration;

    /// Cada cuánto mira el vigía si la orden terminó, si Programator sigue y si le pidieron
    /// terminar. Lo mismo que el latido con que Programator espera a sus órdenes
    /// (`orden_acotada`): una orden no sobrevive a Programator más de esto.
    const LATIDO_DEL_VIGIA: Duration = Duration::from_millis(50);

    /// Las señales que el vigía bloquea: el Ctrl+C reenviado (no hace nada con él) y las de
    /// terminar (`SIGTERM`, `SIGHUP`), que lee por un `signalfd` para matar antes a la orden.
    /// «the set of signals to be received via the file descriptor should be blocked»
    /// (<https://man7.org/linux/man-pages/man2/signalfd.2.html>). Se bloquean antes de lanzar la
    /// orden, para que ninguna mate al vigía sin limpiar. La máscara se hereda: «A child created
    /// via fork(2) inherits a copy of its parent's signal mask; the signal mask is preserved across
    /// execve(2)» (<https://man7.org/linux/man-pages/man7/signal.7.html>), y la biblioteca
    /// estándar no la vacía (medido: la orden salía con `SIGHUP`, `SIGINT` y `SIGTERM`
    /// bloqueadas). Por eso la orden va a través del lanzador ligado, que la vacía antes de ser
    /// ella: hacerlo en el hijo directamente pediría `pre_exec`, que es `unsafe`.
    const SENALES_DEL_VIGIA: [Signal; 3] = [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP];

    pub(super) fn vigilar(
        padre: u32,
        aviso: Option<&std::path::Path>,
        orden: &[String],
    ) -> Result<i32, String> {
        let Some((programa, argumentos)) = orden.split_first() else {
            return Err(mensaje_sin_orden());
        };
        prctl::set_child_subreaper(true)
            .map_err(|causa| mensaje_sin_preparar("hacerse cargo de los huérfanos", &causa))?;
        let propio = ejecutable_propio().ok_or_else(mensaje_sin_ejecutable_propio)?;
        let avisos = leer_las_senales()?;
        if !sigue_programator(padre) {
            return Err(mensaje_sin_programator());
        }
        let hijo = std::process::Command::new(propio)
            .args(crate::argumentos::orden_ligada(
                std::process::id(),
                aviso,
                std::ffi::OsStr::new(programa),
            ))
            .args(argumentos)
            .spawn()
            .map_err(|causa| causa.to_string())?;
        let fin = esperar(hijo.id(), padre, &avisos);
        crate::arbol_de_procesos::matar_mis_descendientes();
        recoger_a_todos();
        Ok(super::codigo_de_salida(fin))
    }

    /// Bloquea [`SENALES_DEL_VIGIA`] y las deja para leer por un `signalfd`.
    fn leer_las_senales() -> Result<SignalFd, String> {
        let senales: SigSet = SENALES_DEL_VIGIA.into_iter().collect();
        senales
            .thread_block()
            .map_err(|causa| mensaje_sin_preparar("bloquear las señales", &causa))?;
        SignalFd::with_flags(&senales, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
            .map_err(|causa| mensaje_sin_preparar("leer las señales", &causa))
    }

    /// Si el padre del vigía sigue siendo Programator.
    fn sigue_programator(padre: u32) -> bool {
        u32::try_from(getppid().as_raw()).is_ok_and(|actual| actual == padre)
    }

    /// Espera a que la orden termine, a que Programator desaparezca o a una señal de terminar.
    /// Recoge por el camino a los huérfanos que le caen al vigía y terminan.
    fn esperar(orden: u32, padre: u32, avisos: &SignalFd) -> FinDeLaVigilancia {
        loop {
            if let Some(fin) = recoger_terminados(orden) {
                return fin;
            }
            if !sigue_programator(padre) {
                return FinDeLaVigilancia::SinProgramator;
            }
            if let Some(senal) = senal_de_terminar(avisos) {
                return FinDeLaVigilancia::Senal(senal);
            }
            std::thread::sleep(LATIDO_DEL_VIGIA);
        }
    }

    /// Recoge, sin esperar, a todos los hijos que hayan terminado. Si entre ellos está la orden,
    /// cómo terminó.
    fn recoger_terminados(orden: u32) -> Option<FinDeLaVigilancia> {
        let mut fin = None;
        loop {
            match waitpid(None::<Pid>, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::Exited(pid, codigo)) if es(pid, orden) => {
                    fin = Some(FinDeLaVigilancia::Termino(codigo));
                }
                Ok(WaitStatus::Signaled(pid, senal, _)) if es(pid, orden) => {
                    fin = Some(FinDeLaVigilancia::MurioPorSenal(senal as i32));
                }
                Ok(WaitStatus::StillAlive) | Err(_) => return fin,
                Ok(_) => {}
            }
        }
    }

    fn es(pid: Pid, orden: u32) -> bool {
        u32::try_from(pid.as_raw()).is_ok_and(|pid| pid == orden)
    }

    /// La señal de terminar que llegó, si llegó alguna. El Ctrl+C se descarta.
    fn senal_de_terminar(avisos: &SignalFd) -> Option<i32> {
        while let Ok(Some(aviso)) = avisos.read_signal() {
            let numero = i32::try_from(aviso.ssi_signo).ok()?;
            if numero != Signal::SIGINT as i32 {
                return Some(numero);
            }
        }
        None
    }

    /// Recoge a todos los hijos que queden, ya muertos o a punto: hasta que no quede ninguno.
    fn recoger_a_todos() {
        loop {
            match waitpid(None::<Pid>, None) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(_) => return,
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_codigo_del_vigia_es_el_de_la_orden() {
        assert_eq!(codigo_de_salida(FinDeLaVigilancia::Termino(3)), 3);
        assert_eq!(codigo_de_salida(FinDeLaVigilancia::MurioPorSenal(9)), 137);
        assert_eq!(codigo_de_salida(FinDeLaVigilancia::Senal(15)), 143);
        assert_eq!(
            codigo_de_salida(FinDeLaVigilancia::SinProgramator),
            CODIGO_SIN_LANZAR
        );
    }

    /// Sin vigía pedido, la orden es el programa tal cual.
    #[test]
    fn sin_vigia_la_orden_es_el_programa() {
        if EJECUTABLE_DEL_VIGIA.get().is_some() {
            return;
        }
        let nueva = orden_nueva("rustc").unwrap();
        assert_eq!(nueva.orden.get_program(), "rustc");
        assert_eq!(nueva.orden.get_args().count(), 0);
        assert!(nueva.aviso.is_none());
    }
}
