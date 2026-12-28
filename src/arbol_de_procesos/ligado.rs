//! El lanzador ligado de Linux: `programator --lanzar-ligado <pid> [--aviso <fichero>] -- <orden>`.
//! Si no lanza la orden, lo escribe en el aviso, si lo hay (`super::aviso`).
//!
//! **Qué resuelve.** Un proceso que Programator lanza sigue vivo si Programator muere sin poder
//! hacer nada, con `kill -9`: así sobrevivía el motor, con el modelo cargado en la tarjeta. Y el
//! vigía de cada orden (`vigia`) tenía un instante, entre lanzar la orden y bloquear sus señales, en
//! que una `SIGTERM` lo mataba sin limpiar, porque bloquearlas antes las habría dejado bloqueadas
//! también en la orden.
//!
//! **Cómo.** En vez de lanzar el programa, se lanza otra vez el propio Programator con la orden
//! detrás. Antes de sustituirse por ella con `exec`, este lanzador:
//!
//! 1. pide al núcleo que le mande `SIGKILL` si muere su padre (`PR_SET_PDEATHSIG`, por
//!    `nix::sys::prctl`). La señal se queda tras el `exec`: «This value is preserved across
//!    execve(2)» salvo para los programas con set-user-ID o capacidades
//!    (<https://man7.org/linux/man-pages/man2/PR_SET_PDEATHSIG.2const.html>);
//! 2. mira que su padre siga siendo el que lo lanzó: si ya había muerto, la señal no llegaría
//!    nunca, y no lanza nada;
//! 3. vacía su máscara de señales, que la orden heredaría tal cual: «the signal mask is preserved
//!    across execve(2)» (<https://man7.org/linux/man-pages/man7/signal.7.html>). Así, quien lo lanza
//!    puede tener las señales bloqueadas desde antes de lanzarlo, sin pasárselas a la orden;
//! 4. se sustituye por la orden (`CommandExt::exec`), que conserva su pid, su grupo, su entorno y
//!    sus salidas.
//!
//! Todo con interfaces seguras: ni `pre_exec` ni `unsafe`.
//!
//! **El padre es un hilo.** «the "parent" in this case is considered to be the thread that created
//! this process» (la misma página): el proceso que lanza con [`orden_ligada`] tiene que hacerlo
//! desde un hilo que viva lo que tenga que vivir lo lanzado. Programator lanza el motor desde el
//! hilo principal, y el vigía no tiene otro.
//!
//! Fuera de Linux no hay lanzador ligado: en Windows el Job ya mata el árbol con Programator.

use std::ffi::{OsStr, OsString};
use std::process::Command;

/// La orden que lanza `programa` ligada a este proceso: en Linux, a través de Programator con
/// `--lanzar-ligado`, si se sabe dónde está ([`super::vigilar_las_ordenes_con`]); si no, el
/// programa tal cual, como en las pruebas de la biblioteca. Los argumentos del programa se añaden
/// después, como a cualquier `Command`. La ruta del programa va tal cual, sin pasar a texto: en
/// Linux puede no ser UTF-8.
///
/// Antes quita los cuadros de error de Windows, que dejarían colgado el lanzamiento
/// (`plataforma::cuadros_de_error`).
pub fn orden_ligada(programa: &OsStr) -> Command {
    crate::plataforma::cuadros_de_error::quitar();
    #[cfg(target_os = "linux")]
    if let Some(propio) = super::vigia::ejecutable_propio() {
        let mut orden = Command::new(propio);
        orden.args(crate::argumentos::orden_ligada(
            std::process::id(),
            None,
            programa,
        ));
        return orden;
    }
    Command::new(programa)
}

/// Su padre ya no era el que lo lanzó.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_padre() -> String {
    "quien lo lanzó ya había terminado".to_string()
}

/// No pudo prepararse (`que` dice qué paso falló).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_preparar(que: &str, causa: &dyn std::fmt::Display) -> String {
    format!("el lanzador ligado no pudo {que}: {causa}")
}

/// Fuera de Linux no hay lanzador ligado.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn mensaje_solo_en_linux() -> String {
    "--lanzar-ligado solo existe en Linux".to_string()
}

/// Hace de lanzador ligado de `orden`, hija del proceso con pid `padre`. Solo vuelve si no la lanzó,
/// con el motivo. Ver el módulo.
#[cfg(target_os = "linux")]
pub fn lanzar_ligado(padre: u32, orden: &[OsString]) -> String {
    use nix::sys::prctl;
    use nix::sys::signal::{SigSet, Signal};
    use nix::unistd::getppid;
    use std::os::unix::process::CommandExt;

    let Some((programa, argumentos)) = orden.split_first() else {
        return super::vigia::mensaje_sin_orden();
    };
    if let Err(causa) = prctl::set_pdeathsig(Signal::SIGKILL) {
        return mensaje_sin_preparar("ligarse a su padre", &causa);
    }
    if u32::try_from(getppid().as_raw()).ok() != Some(padre) {
        return mensaje_sin_padre();
    }
    if let Err(causa) = SigSet::empty().thread_set_mask() {
        return mensaje_sin_preparar("desbloquear las señales", &causa);
    }
    Command::new(programa).args(argumentos).exec().to_string()
}

/// Fuera de Linux no hay lanzador ligado: Programator no lo lanza nunca.
#[cfg(not(target_os = "linux"))]
pub fn lanzar_ligado(_padre: u32, _orden: &[OsString]) -> String {
    mensaje_solo_en_linux()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Sin el ejecutable propio pedido, como en las pruebas de la biblioteca, la orden es el
    /// programa tal cual.
    #[test]
    fn sin_ejecutable_propio_la_orden_es_el_programa() {
        #[cfg(target_os = "linux")]
        if super::super::vigia::ejecutable_propio().is_some() {
            return;
        }
        let orden = orden_ligada(OsStr::new("llama-server"));
        assert_eq!(orden.get_program(), "llama-server");
        assert_eq!(orden.get_args().count(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sin_orden_o_con_otro_padre_no_se_lanza_nada() {
        assert_eq!(
            lanzar_ligado(1, &[]),
            super::super::vigia::mensaje_sin_orden()
        );
        // El padre de las pruebas nunca es el pid 0. La orden es `false`: si se lanzara, este
        // proceso de pruebas se convertiría en ella y acabaría con error.
        assert_eq!(
            lanzar_ligado(0, &[OsString::from("false")]),
            mensaje_sin_padre()
        );
    }
}
