//! El Ctrl+C de la terminal y las señales de terminar, para Programator y para las órdenes que van
//! en su propio grupo.
//!
//! Hay un solo manejador por proceso, y lo comparten dos usos:
//!
//! - En Linux, las órdenes y el motor van en su propio grupo de procesos (`arbol_de_procesos`), y el
//!   Ctrl+C de la terminal solo llega al grupo de primer plano (setpgid(2),
//!   <https://man7.org/linux/man-pages/man2/setpgid.2.html>: «that signal is sent to the foreground
//!   process group»). El manejador les reenvía `SIGINT`, la misma señal que les habría mandado la
//!   terminal. Se instala en cuanto existe el primer grupo, también en las órdenes de Programator
//!   que no tienen cierre ordenado.
//! - El cierre ordenado del motor (`motor::proceso::cierre`) le entrega lo que hay que hacer antes
//!   de salir, con [`al_interrumpir`], y recibe qué llegó ([`Interrupcion`]) para anotarlo.
//!
//! Tras las dos cosas, Programator sale con el código de la señal que llegó.
//!
//! **En Linux** atiende `SIGINT` (Ctrl+C), `SIGTERM` (`kill`) y `SIGHUP` (se cerró la terminal), y
//! sabe cuál llegó: un hilo las recibe con el iterador de `signal-hook`, «Get an infinite iterator
//! over arriving signals»
//! (<https://docs.rs/signal-hook/0.4.6/signal_hook/iterator/struct.SignalsInfo.html>). Contra
//! `kill -9` no hay manejador posible; las órdenes las cubre entonces su vigía (`vigia`) y el motor
//! el lanzador ligado (`ligado`).
//!
//! **En Windows** el manejador de la consola de `ctrlc` (<https://docs.rs/ctrlc/3.5.2/ctrlc/>)
//! atiende Ctrl+C, Ctrl+Break y el cierre de la consola sin decir cuál fue, y así se cuenta.
//!
//! **Por qué estos crates y no `sigaction` o `SetConsoleCtrlHandler` a mano:** las dos son llamadas
//! que solo se pueden hacer con `unsafe`, y los crates las hacen por dentro, con una interfaz
//! segura.

use std::sync::OnceLock;

/// Lo que llegó para interrumpir a Programator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupcion {
    /// `SIGINT`: Ctrl+C en la terminal.
    CtrlC,
    /// `SIGTERM`: un `kill`, o el sistema que se apaga.
    SenalDeTerminar,
    /// `SIGHUP`: se cerró la terminal.
    CierreDeLaTerminal,
    /// En Windows, un aviso de la consola: Ctrl+C, Ctrl+Break o su cierre, que el manejador no
    /// distingue.
    AvisoDeLaConsola,
}

/// La base de los códigos de salida por una señal: 128 + su número, la convención de las shells
/// para «terminado por esta señal», que es como lo leen los guiones que lanzan Programator.
const BASE_DEL_CODIGO_POR_SENAL: i32 = 128;

/// El número de `SIGINT` en todos los sistemas: el código de un aviso de la consola de Windows es
/// el de Ctrl+C, 130, como hasta ahora.
#[cfg(any(test, not(target_os = "linux")))]
const NUMERO_DE_SIGINT: i32 = 2;

impl Interrupcion {
    /// El código con que sale Programator tras ella: 128 + el número de la señal.
    pub fn codigo_de_salida(self) -> i32 {
        BASE_DEL_CODIGO_POR_SENAL + self.numero_de_la_senal()
    }

    #[cfg(target_os = "linux")]
    fn numero_de_la_senal(self) -> i32 {
        use nix::sys::signal::Signal;
        match self {
            Self::CtrlC | Self::AvisoDeLaConsola => Signal::SIGINT as i32,
            Self::SenalDeTerminar => Signal::SIGTERM as i32,
            Self::CierreDeLaTerminal => Signal::SIGHUP as i32,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn numero_de_la_senal(self) -> i32 {
        NUMERO_DE_SIGINT
    }

    /// La interrupción que es la señal con este número. Solo llegan las tres que se piden; otra
    /// cualquiera se toma por Ctrl+C.
    #[cfg(target_os = "linux")]
    fn de_la_senal(numero: i32) -> Self {
        use nix::sys::signal::Signal;
        match Signal::try_from(numero) {
            Ok(Signal::SIGTERM) => Self::SenalDeTerminar,
            Ok(Signal::SIGHUP) => Self::CierreDeLaTerminal,
            _ => Self::CtrlC,
        }
    }
}

/// Lo que hay que hacer antes de salir, si alguien lo entregó.
static ACCION: OnceLock<fn(Interrupcion)> = OnceLock::new();

/// Si el manejador quedó instalado, o por qué no. Se intenta una sola vez.
static MANEJADOR: OnceLock<Result<(), String>> = OnceLock::new();

/// Entrega lo que hay que hacer al recibir Ctrl+C o una señal de terminar, antes de salir, y deja
/// el manejador instalado. Solo se entrega una vez por proceso: una segunda llamada falla, y es la
/// señal de que algo en el arranque de Programator lo está entregando dos veces. `Err` trae el
/// motivo, para el texto de quien llama.
pub fn al_interrumpir(accion: fn(Interrupcion)) -> Result<(), String> {
    if ACCION.set(accion).is_err() {
        return Err(mensaje_accion_repetida());
    }
    asegurar_el_manejador()
}

/// Instala el manejador si nadie lo ha hecho todavía. Devuelve lo que dio el intento, que es único.
pub(super) fn asegurar_el_manejador() -> Result<(), String> {
    MANEJADOR.get_or_init(instalar).clone()
}

/// En Linux: un hilo que espera la primera de las tres señales y la atiende.
#[cfg(target_os = "linux")]
fn instalar() -> Result<(), String> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let mut senales = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGHUP])
        .map_err(|causa| causa.to_string())?;
    std::thread::Builder::new()
        .name(NOMBRE_DEL_HILO.to_string())
        .spawn(move || {
            if let Some(numero) = senales.forever().next() {
                al_llegar(Interrupcion::de_la_senal(numero));
            }
        })
        .map(|_| ())
        .map_err(|causa| causa.to_string())
}

/// El nombre del hilo que espera las señales en Linux, para reconocerlo en un volcado.
#[cfg(target_os = "linux")]
const NOMBRE_DEL_HILO: &str = "senales";

/// Fuera de Linux: el manejador de la consola de `ctrlc`.
#[cfg(not(target_os = "linux"))]
fn instalar() -> Result<(), String> {
    ctrlc::set_handler(|| al_llegar(Interrupcion::AvisoDeLaConsola))
        .map_err(|causa| causa.to_string())
}

/// Lo que hace el manejador: reenvía la interrupción, hace lo entregado, borra las carpetas de
/// los avisos de las órdenes en marcha (`super::aviso`), que `exit` no suelta, y sale.
fn al_llegar(interrupcion: Interrupcion) {
    #[cfg(target_os = "linux")]
    GRUPOS.reenviar();
    if let Some(accion) = ACCION.get() {
        accion(interrupcion);
    }
    #[cfg(target_os = "linux")]
    super::aviso::borrar_las_de_las_ordenes_en_marcha();
    // El manejador sustituye al del sistema, que por defecto sí termina el proceso; sin esta
    // llamada, Ctrl+C dejaría de cerrar Programator y solo correría esta limpieza.
    std::process::exit(interrupcion.codigo_de_salida());
}

/// La acción del cierre ya se había entregado.
fn mensaje_accion_repetida() -> String {
    "ya había un cierre ordenado entregado".to_string()
}

/// El Ctrl+C no se puede reenviar a la orden porque el manejador no se instaló.
#[cfg(target_os = "linux")]
pub(super) fn mensaje_sin_reenvio(causa: &str) -> String {
    format!(
        "no se pudo instalar el manejador de Ctrl+C, que se lo reenvía a la orden en su grupo: \
         {causa}"
    )
}

/// Los grupos de procesos vivos a los que se reenvía el Ctrl+C. La de Programator es [`GRUPOS`];
/// las pruebas usan una propia, para no mandar señales a los grupos de otras pruebas.
#[cfg(target_os = "linux")]
pub(super) struct RanuraDeGrupos(std::sync::Mutex<std::collections::BTreeSet<u32>>);

#[cfg(target_os = "linux")]
impl RanuraDeGrupos {
    pub(super) const fn vacia() -> Self {
        Self(std::sync::Mutex::new(std::collections::BTreeSet::new()))
    }

    fn con<T>(&self, hacer: impl FnOnce(&mut std::collections::BTreeSet<u32>) -> T) -> T {
        let mut grupos = self
            .0
            .lock()
            .unwrap_or_else(|envenenado| envenenado.into_inner());
        hacer(&mut grupos)
    }

    pub(super) fn apuntar(&self, grupo: u32) {
        self.con(|grupos| grupos.insert(grupo));
    }

    pub(super) fn quitar(&self, grupo: u32) {
        self.con(|grupos| grupos.remove(&grupo));
    }

    /// Manda `SIGINT` a cada grupo apuntado (`killpg(3)`,
    /// <https://man7.org/linux/man-pages/man3/killpg.3.html>). Un grupo apuntado es el de un hijo
    /// que nadie ha recogido todavía: se desapunta antes de recogerlo.
    pub(super) fn reenviar(&self) {
        use nix::sys::signal::{killpg, Signal};
        use nix::unistd::Pid;
        let grupos: Vec<u32> = self.con(|grupos| grupos.iter().copied().collect());
        for grupo in grupos {
            if let Ok(numero) = i32::try_from(grupo) {
                let _ = killpg(Pid::from_raw(numero), Signal::SIGINT);
            }
        }
    }
}

#[cfg(target_os = "linux")]
static GRUPOS: RanuraDeGrupos = RanuraDeGrupos::vacia();

/// Apunta el grupo `grupo` para reenviarle el Ctrl+C.
#[cfg(target_os = "linux")]
pub(super) fn apuntar(grupo: u32) {
    GRUPOS.apuntar(grupo);
}

/// Deja de reenviarle el Ctrl+C al grupo `grupo`.
#[cfg(target_os = "linux")]
pub(super) fn quitar(grupo: u32) {
    GRUPOS.quitar(grupo);
}

/// Si el grupo `grupo` está apuntado para reenviarle el Ctrl+C. Solo lo miran las pruebas.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn apuntado(grupo: u32) -> bool {
    GRUPOS.con(|grupos| grupos.contains(&grupo))
}

#[cfg(test)]
mod pruebas_comunes {
    use super::*;

    /// Cada interrupción sale con 128 + su señal, como la cuentan las shells.
    #[test]
    fn el_codigo_de_salida_es_el_de_la_senal() {
        assert_eq!(Interrupcion::CtrlC.codigo_de_salida(), 130);
        assert_eq!(Interrupcion::AvisoDeLaConsola.codigo_de_salida(), 130);
        assert_eq!(
            Interrupcion::CtrlC.codigo_de_salida(),
            BASE_DEL_CODIGO_POR_SENAL + NUMERO_DE_SIGINT
        );
        #[cfg(target_os = "linux")]
        {
            assert_eq!(Interrupcion::SenalDeTerminar.codigo_de_salida(), 143);
            assert_eq!(Interrupcion::CierreDeLaTerminal.codigo_de_salida(), 129);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod pruebas {
    use super::*;

    /// Cada señal es su interrupción, y la que no se pide se toma por Ctrl+C.
    #[test]
    fn cada_senal_es_su_interrupcion() {
        assert_eq!(
            Interrupcion::de_la_senal(Signal::SIGINT as i32),
            Interrupcion::CtrlC
        );
        assert_eq!(
            Interrupcion::de_la_senal(Signal::SIGTERM as i32),
            Interrupcion::SenalDeTerminar
        );
        assert_eq!(
            Interrupcion::de_la_senal(Signal::SIGHUP as i32),
            Interrupcion::CierreDeLaTerminal
        );
        assert_eq!(
            Interrupcion::de_la_senal(Signal::SIGUSR1 as i32),
            Interrupcion::CtrlC
        );
    }
    use nix::sys::signal::Signal;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::Command;

    /// El reenvío manda `SIGINT` a los grupos apuntados, y a los desapuntados no.
    ///
    /// Los `sleep` tienen que morir por `SIGINT`, y una disposición «ignorada» se hereda: si la
    /// prueba corre con `SIGINT` ignorada (lanzada con `&` desde un guion), la heredarían y no
    /// morirían. Antes de lanzarlos, la prueba atiende ella misma `SIGINT`, como Programator, que
    /// instala su manejador antes de lanzar nada; así nacen con la de por defecto: «During an
    /// execve(2), the dispositions of handled signals are reset to the default; the dispositions
    /// of ignored signals are left unchanged» (signal(7),
    /// <https://man7.org/linux/man-pages/man7/signal.7.html>). La atiende con una bandera que nada
    /// mira (`signal_hook::flag::register`), que no hace nada si llega.
    #[test]
    fn el_ctrl_c_se_reenvia_a_los_grupos_apuntados_y_a_los_demas_no() {
        let llego = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        signal_hook::flag::register(signal_hook::consts::SIGINT, llego).unwrap();
        let lanzar = || {
            Command::new("sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .unwrap()
        };
        let mut apuntado = lanzar();
        let mut quitado = lanzar();
        let ranura = RanuraDeGrupos::vacia();
        ranura.apuntar(apuntado.id());
        ranura.apuntar(quitado.id());
        ranura.quitar(quitado.id());

        ranura.reenviar();

        let limite = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let estado = loop {
            match apuntado.try_wait().unwrap() {
                Some(estado) => break Some(estado),
                None if std::time::Instant::now() >= limite => break None,
                None => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        };
        let sigue = matches!(quitado.try_wait(), Ok(None));
        for hijo in [&mut apuntado, &mut quitado] {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }
        let senal = estado.and_then(|estado| estado.signal());
        assert_eq!(senal, Some(Signal::SIGINT as i32), "{estado:?}");
        assert!(sigue, "el grupo desapuntado también recibió la señal");
    }
}
