//! Cortar una orden con todo lo que ella lanzó.
//!
//! Matar a un proceso no mata a sus hijos: un `cmd /C` con un `ping` dentro, o un `sh -c` con un
//! `sleep`, dejan al nieto vivo si solo se mata al primero. Aquí se mata el árbol entero, también
//! lo que la orden deje en marcha al terminar por su cuenta.
//!
//! - **Windows.** La orden nace suspendida, se mete en un Job sin topes y se reanuda: así nada de lo
//!   que lance nace fuera. Cortar es terminar el Job
//!   (<https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects>). Las llamadas a
//!   Windows viven en `aislamiento_windows`.
//! - **Linux.** La orden nace en su propio grupo de procesos (`CommandExt::process_group(0)`,
//!   <https://doc.rust-lang.org/std/os/unix/process/trait.CommandExt.html>), que heredan todos sus
//!   descendientes por `fork` y `exec` (credentials(7),
//!   <https://man7.org/linux/man-pages/man7/credentials.7.html>), también los que quedan huérfanos
//!   mientras ella sigue viva. Cortar es, primero, parar con `SIGSTOP` al hijo y a los descendientes
//!   que cuelgan de él en `/proc/<pid>/stat`
//!   (<https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html>), nivel a nivel, hasta que una
//!   vuelta ya no encuentra ninguno; después, `SIGKILL` a todo el grupo (`killpg(3)`,
//!   <https://man7.org/linux/man-pages/man3/killpg.3.html>) y a los parados, que pueden haberse ido
//!   del grupo con `setsid`. Las señales van por `nix::sys::signal`
//!   (<https://docs.rs/nix/0.31.3/nix/sys/signal/index.html>).
//! - **Otros sistemas.** Solo se mata al hijo.
//!
//! **Sin reutilizar un pid.** En Linux nunca se manda una señal a un hijo ya recogido: su pid puede
//! ser ya de otro. Se mira si terminó sin recogerlo (`waitid` con `WNOWAIT`,
//! <https://man7.org/linux/man-pages/man2/waitid.2.html>), y mientras siga sin recoger su pid es
//! suyo y ningún proceso nuevo puede llevar el número de su grupo (fork(2),
//! <https://man7.org/linux/man-pages/man2/fork.2.html>: el pid de un hijo nuevo «does not match the
//! ID of any existing process group»). En el recorrido, cada proceso se para solo cuando su padre ya
//! está parado: un padre parado no recoge a nadie, así que el pid que se leyó sigue siendo el suyo.
//!
//! **Por qué un grupo y no un *subreaper*.** `PR_SET_CHILD_SUBREAPER`
//! (<https://man7.org/linux/man-pages/man2/PR_SET_CHILD_SUBREAPER.2const.html>) es un atributo de
//! todo Programator: con varias órdenes y el motor a la vez, un huérfano que se cuelga de él no dice
//! de cuál de ellas viene, y Programator tendría que recoger a esos huérfanos con `wait`, que la
//! biblioteca estándar solo hace por pid: un `wait` a cualquiera robaría el estado a los `Child` de
//! otros hilos. El grupo es de cada orden y no deja nada que recoger.
//!
//! **El Ctrl+C de la terminal** va solo al grupo de primer plano (setpgid(2),
//! <https://man7.org/linux/man-pages/man2/setpgid.2.html>), y la orden ya no está en él. Por eso
//! Programator se lo reenvía (`interrupcion`): en cuanto existe un grupo, instala su manejador de
//! Ctrl+C, que manda `SIGINT` a los grupos vivos antes de salir.
//!
//! **El vigía (Linux).** El grupo solo no basta: un descendiente que se va del grupo (`setsid`) y
//! además queda huérfano pasa a colgar de `init`, y si Programator muere nadie corta la orden.
//! Por eso cada orden acotada va con su vigía (`vigia`), que se hace cargo de los huérfanos de su
//! orden y la mata entera cuando termina o cuando Programator desaparece.
//!
//! **Límite.** En Linux, lo que se lanzó con el Ctrl+C reenviado sigue la suerte que le dé esa
//! señal, como antes con la terminal; al salir Programator, el vigía mata lo que quede.

pub mod aviso;
mod interrupcion;
pub mod ligado;
pub mod vigia;

pub use interrupcion::{al_interrumpir, Interrupcion};
pub use ligado::orden_ligada;
pub use vigia::{orden_nueva, vigilar_las_ordenes_con, OrdenNueva};

use std::process::{Child, Command, ExitStatus};

use crate::error::Resultado;

/// Qué pasa con el árbol cuando se suelta su [`Arbol`] sin haberlo cortado. Solo cambia algo en
/// Windows, donde el árbol vive en un Job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlSoltar {
    /// Sigue como esté. Para las órdenes acotadas, que matan lo que quede al terminar o al cortar
    /// y no necesitan más.
    Dejarlo,
    /// Muere entero, también si Programator termina de golpe. Para el motor, que no tiene por qué
    /// sobrevivir a Programator.
    Matarlo,
}

/// El árbol de procesos de un hijo, para cortarlo entero. En Linux es su grupo, apuntado para que
/// le llegue el Ctrl+C; se desapunta al cortarlo o al soltarlo.
pub struct Arbol {
    #[cfg(windows)]
    trabajo: crate::aislamiento_windows::Trabajo,
    #[cfg(target_os = "linux")]
    grupo: u32,
}

/// Prepara la orden antes de lanzarla: en Windows nace suspendida, y hay que pasar el hijo a
/// [`tras_lanzar`] para que arranque; en Linux nace en su propio grupo de procesos.
pub fn preparar(orden: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        orden.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        orden.process_group(GRUPO_PROPIO);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = orden;
}

/// El grupo que pide [`preparar`]: con 0, el del propio pid del hijo, que pasa a ser su líder
/// (setpgid(2): «If pgid is zero, then the PGID of the process specified by pid is made the same as
/// its process ID»).
#[cfg(target_os = "linux")]
const GRUPO_PROPIO: i32 = 0;

/// Recién lanzado `hijo` con una orden pasada por [`preparar`], le pone el árbol y lo deja correr.
/// Si falla, el hijo sigue sin arrancar (Windows) o sin apuntar (Linux): quien lo lanzó lo mata.
pub fn tras_lanzar(hijo: &Child, al_soltar: AlSoltar) -> Resultado<Arbol> {
    #[cfg(windows)]
    {
        use crate::aislamiento_windows::{reanudar_proceso_suspendido, AlSoltarElTrabajo, Trabajo};
        let trabajo = Trabajo::sin_topes(match al_soltar {
            AlSoltar::Dejarlo => AlSoltarElTrabajo::Dejarlo,
            AlSoltar::Matarlo => AlSoltarElTrabajo::Matarlo,
        })?;
        trabajo.meter(hijo)?;
        reanudar_proceso_suspendido(hijo.id())?;
        Ok(Arbol { trabajo })
    }
    #[cfg(target_os = "linux")]
    {
        let _ = al_soltar;
        interrupcion::asegurar_el_manejador().map_err(|causa| {
            crate::error::Error::Aislamiento(interrupcion::mensaje_sin_reenvio(&causa))
        })?;
        interrupcion::apuntar(hijo.id());
        Ok(Arbol { grupo: hijo.id() })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (hijo, al_soltar);
        Ok(Arbol {})
    }
}

impl std::fmt::Debug for Arbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Arbol")
    }
}

impl Arbol {
    /// Mata a `hijo` y a todo lo que lanzó. No lo espera. `hijo` es el de este árbol y nadie lo ha
    /// recogido todavía (ni `wait` ni un `try_wait` que lo viera terminado): su pid sigue siendo
    /// suyo.
    pub fn cortar(&self, hijo: &mut Child) {
        #[cfg(windows)]
        self.trabajo.cortar();
        #[cfg(target_os = "linux")]
        en_linux::matar_el_arbol(self.grupo);
        let _ = hijo.kill();
    }

    /// Mata lo que quede del árbol de un hijo que ya terminó y que todavía no se ha recogido: lo
    /// que dejó en marcha sigue en su grupo (Linux) o en su Job (Windows).
    pub fn matar_lo_que_queda(&self) {
        #[cfg(windows)]
        self.trabajo.cortar();
        #[cfg(target_os = "linux")]
        en_linux::matar_el_grupo(self.grupo);
    }
}

#[cfg(target_os = "linux")]
impl Drop for Arbol {
    fn drop(&mut self) {
        interrupcion::quitar(self.grupo);
    }
}

/// Mata a `hijo` y, en Linux, a todo lo que lanzó. No lo espera. Sirve sin [`Arbol`]: en Linux el
/// grupo de un hijo preparado es su propio pid. Si `hijo` ya está recogido no se manda ninguna
/// señal a nadie más: su pid puede ser ya de otro proceso.
pub fn matar_con_lo_que_lanzo(hijo: &mut Child) {
    matar_con(hijo, |raiz| {
        #[cfg(target_os = "linux")]
        en_linux::matar_el_arbol(raiz);
        #[cfg(not(target_os = "linux"))]
        let _ = raiz;
    });
}

/// [`matar_con_lo_que_lanzo`] con la forma de matar el árbol aparte, para probar cuándo se usa.
/// `try_wait` dice `Ok(None)` solo si el hijo sigue sin recoger; si lo ve terminado, lo recoge y
/// su árbol ya no se toca.
fn matar_con(hijo: &mut Child, matar_el_arbol: impl FnOnce(u32)) {
    if matches!(hijo.try_wait(), Ok(None)) {
        matar_el_arbol(hijo.id());
    }
    let _ = hijo.kill();
}

/// Si `hijo` ya terminó, sin recogerlo. En Linux, mientras no se recoja, su pid y su grupo siguen
/// siendo suyos. `hijo` no se ha recogido antes por otro camino que este mismo `Child`.
pub fn termino_sin_recoger(hijo: &mut Child) -> std::io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        en_linux::termino_sin_recoger(hijo.id())
    }
    // Fuera de Linux no hace falta: en Windows el asa del proceso, que guarda `Child`, impide que
    // su identificador se reutilice, y el árbol es el Job.
    #[cfg(not(target_os = "linux"))]
    {
        hijo.try_wait().map(|estado| estado.is_some())
    }
}

/// Si `hijo` terminó, mata lo que quede de su grupo (Linux) y lo recoge; si sigue vivo, `None`.
/// Es la forma de recoger a un hijo preparado sin dejar vivo lo que lanzó. Un `hijo` ya recogido
/// por este mismo `Child` devuelve el estado que se guardó.
pub fn recoger_si_termino(hijo: &mut Child) -> std::io::Result<Option<ExitStatus>> {
    #[cfg(target_os = "linux")]
    {
        match en_linux::termino_sin_recoger(hijo.id()) {
            Ok(false) => return Ok(None),
            Ok(true) => en_linux::matar_el_grupo(hijo.id()),
            // Ya no es un hijo sin recoger: lo recogió este `Child`, que guarda su estado.
            Err(_) => {}
        }
    }
    hijo.try_wait()
}

/// Mata a todos los descendientes de este proceso. Es lo que hace el vigía al terminar su orden.
#[cfg(target_os = "linux")]
pub(crate) fn matar_mis_descendientes() {
    en_linux::matar_mis_descendientes();
}

/// `raiz` y sus descendientes, tal como están ahora mismo. Con el vigía, la orden es un hijo del
/// proceso lanzado: quien la vigila la busca aquí.
#[cfg(target_os = "linux")]
pub fn procesos_del_arbol(raiz: u32) -> Vec<u32> {
    en_linux::procesos_del_arbol(raiz)
}

/// Los descendientes de `raiz` según `padres`, pares de (proceso, padre). Sin `raiz`.
pub fn descendientes(raiz: u32, padres: &[(u32, u32)]) -> Vec<u32> {
    let mut encontrados = Vec::new();
    let mut pendientes = vec![raiz];
    while let Some(padre) = pendientes.pop() {
        for &(proceso, de) in padres {
            if de == padre && proceso != raiz && !encontrados.contains(&proceso) {
                encontrados.push(proceso);
                pendientes.push(proceso);
            }
        }
    }
    encontrados
}

/// Los descendientes de `raiz` que toca parar en esta vuelta: los que no están parados y cuyo
/// padre sí lo está. Un padre parado no recoge a sus hijos, así que el pid que se leyó de ellos
/// sigue siendo suyo hasta la señal.
pub fn por_parar(raiz: u32, parados: &[u32], padres: &[(u32, u32)]) -> Vec<u32> {
    descendientes(raiz, padres)
        .into_iter()
        .filter(|proceso| !parados.contains(proceso))
        .filter(|proceso| {
            padres
                .iter()
                .any(|&(hijo, padre)| hijo == *proceso && parados.contains(&padre))
        })
        .collect()
}

/// El padre que dice una línea de `/proc/<pid>/stat`: el cuarto campo, contado desde el paréntesis
/// que cierra el nombre del programa, que puede llevar espacios y paréntesis.
pub fn padre_en_stat(linea: &str) -> Option<u32> {
    let tras_el_nombre = &linea[linea.rfind(')')? + 1..];
    tras_el_nombre.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "linux")]
mod en_linux {
    use super::{interrupcion, padre_en_stat, por_parar};
    use nix::sys::signal::{kill, killpg, Signal};
    use nix::sys::wait::{waitid, Id, WaitPidFlag, WaitStatus};
    use nix::unistd::Pid;
    use std::path::Path;

    /// La carpeta del sistema con un directorio por proceso.
    const CARPETA_DE_PROCESOS: &str = "/proc";

    /// Mata el árbol de `raiz`, un hijo sin recoger que es líder de su grupo: para a sus
    /// descendientes nivel a nivel, mata el grupo entero y después a los parados, que pueden haber
    /// salido del grupo. Termina: un proceso parado no lanza a nadie, así que cada vuelta que sigue
    /// ha parado al menos uno más, y no hay procesos sin fin. La raíz la mata el grupo o, si no es
    /// líder de ninguno, quien llamó, con `Child::kill`.
    pub(super) fn matar_el_arbol(raiz: u32) {
        senal(raiz, Signal::SIGSTOP);
        let parados = parar_lo_que_cuelga_de(raiz);
        matar_el_grupo(raiz);
        for proceso in parados {
            senal(proceso, Signal::SIGKILL);
        }
    }

    /// Mata a todos los descendientes del propio proceso: el vigía, al terminar su orden. No hace
    /// falta pararse a sí mismo: mientras recorre no recoge a nadie, así que es como un padre
    /// parado.
    pub(super) fn matar_mis_descendientes() {
        for proceso in parar_lo_que_cuelga_de(std::process::id()) {
            senal(proceso, Signal::SIGKILL);
        }
    }

    /// Para con `SIGSTOP`, nivel a nivel, a los descendientes de `raiz`, que no recoge a nadie
    /// mientras tanto (está parada o es quien recorre), hasta que una vuelta ya no encuentra
    /// ninguno. Devuelve los parados, sin `raiz`.
    fn parar_lo_que_cuelga_de(raiz: u32) -> Vec<u32> {
        let mut parados = vec![raiz];
        loop {
            let nuevos = por_parar(raiz, &parados, &padres_de_todos());
            if nuevos.is_empty() {
                break;
            }
            for proceso in nuevos {
                senal(proceso, Signal::SIGSTOP);
                parados.push(proceso);
            }
        }
        parados.retain(|proceso| *proceso != raiz);
        parados
    }

    /// `raiz` y sus descendientes, tal como están ahora mismo.
    pub(super) fn procesos_del_arbol(raiz: u32) -> Vec<u32> {
        let mut procesos = vec![raiz];
        procesos.extend(super::descendientes(raiz, &padres_de_todos()));
        procesos
    }

    /// Mata con `SIGKILL` el grupo `grupo`, el de un hijo sin recoger (vivo o terminado), y deja de
    /// reenviarle el Ctrl+C. Si no hay grupo con ese número (el hijo no lo creó), no pasa nada: un
    /// número de grupo solo lo puede crear el proceso con ese pid.
    pub(super) fn matar_el_grupo(grupo: u32) {
        if let Ok(numero) = i32::try_from(grupo) {
            let _ = killpg(Pid::from_raw(numero), Signal::SIGKILL);
        }
        interrupcion::quitar(grupo);
    }

    /// Si el hijo `proceso` terminó, sin recogerlo (`WNOWAIT`). `Err` si ya no es un hijo sin
    /// recoger.
    pub(super) fn termino_sin_recoger(proceso: u32) -> std::io::Result<bool> {
        let numero = i32::try_from(proceso).map_err(std::io::Error::other)?;
        let opciones = WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT;
        match waitid(Id::Pid(Pid::from_raw(numero)), opciones) {
            Ok(WaitStatus::StillAlive) => Ok(false),
            Ok(_) => Ok(true),
            Err(errno) => Err(std::io::Error::from(errno)),
        }
    }

    /// Pares de (proceso, padre) de todos los procesos que se pueden leer ahora mismo. Un proceso
    /// que termina mientras se lee no está.
    fn padres_de_todos() -> Vec<(u32, u32)> {
        let Ok(entradas) = std::fs::read_dir(CARPETA_DE_PROCESOS) else {
            return Vec::new();
        };
        entradas
            .flatten()
            .filter_map(|entrada| entrada.file_name().to_str()?.parse::<u32>().ok())
            .filter_map(|proceso| {
                let ruta = Path::new(CARPETA_DE_PROCESOS)
                    .join(proceso.to_string())
                    .join("stat");
                let linea = std::fs::read_to_string(ruta).ok()?;
                Some((proceso, padre_en_stat(&linea)?))
            })
            .collect()
    }

    /// Manda `senal` a `proceso`. Si ya no existe, no importa.
    fn senal(proceso: u32, senal: Signal) {
        if let Ok(numero) = i32::try_from(proceso) {
            let _ = kill(Pid::from_raw(numero), senal);
        }
    }
}

#[cfg(test)]
pub(crate) mod pruebas_del_arbol;

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_descendientes_son_hijos_nietos_y_no_los_demas() {
        let padres = [
            (10, 1),
            (11, 10),
            (12, 11),
            (13, 10),
            (20, 1),
            (21, 20),
            (10, 10),
        ];
        let mut encontrados = descendientes(10, &padres);
        encontrados.sort_unstable();
        assert_eq!(encontrados, [11, 12, 13]);
        assert!(descendientes(12, &padres).is_empty());
    }

    /// Solo se para a quien tiene ya parado a su padre: un nieto cuyo padre sigue corriendo
    /// espera a la vuelta siguiente, porque su padre podría recogerlo y su pid pasar a otro.
    #[test]
    fn solo_se_para_a_quien_tiene_parado_a_su_padre() {
        let padres = [(10, 1), (11, 10), (12, 11), (13, 10), (14, 13), (20, 1)];
        let mut primera = por_parar(10, &[10], &padres);
        primera.sort_unstable();
        assert_eq!(primera, [11, 13]);
        let mut segunda = por_parar(10, &[10, 11, 13], &padres);
        segunda.sort_unstable();
        assert_eq!(segunda, [12, 14]);
        assert!(por_parar(10, &[10, 11, 12, 13, 14], &padres).is_empty());
    }

    #[test]
    fn el_padre_se_lee_tras_el_nombre_aunque_lleve_espacios_y_parentesis() {
        assert_eq!(padre_en_stat("42 (sleep) S 7 42 7 0 -1"), Some(7));
        assert_eq!(padre_en_stat("42 (a (b) c) R 9 1 1"), Some(9));
        assert_eq!(padre_en_stat("42 sin nombre"), None);
        assert_eq!(padre_en_stat("42 (x) S"), None);
    }

    /// Un hijo ya recogido no hace recorrer su árbol: su pid puede ser ya de otro proceso. Uno
    /// vivo, sí.
    #[test]
    fn el_arbol_de_un_hijo_ya_recogido_no_se_toca() {
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("x", 0);
        let mut recogido = Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        recogido.wait().unwrap();
        let mut recorridos = Vec::new();
        matar_con(&mut recogido, |raiz| recorridos.push(raiz));
        assert!(recorridos.is_empty(), "{recorridos:?}");

        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut vivo = Command::new(&lento[0]).args(&lento[1..]).spawn().unwrap();
        matar_con(&mut vivo, |raiz| recorridos.push(raiz));
        let _ = vivo.wait();
        assert_eq!(recorridos, [vivo.id()]);
    }

    /// Un hijo lanzado con su árbol queda apuntado para reenviarle el Ctrl+C mientras viva su
    /// árbol, y al soltar el árbol se desapunta aunque nadie haya matado su grupo: si no, el Ctrl+C
    /// iría después a un grupo cuyo número puede ser ya de otro.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_hijo_queda_apuntado_para_el_ctrl_c_mientras_vive_su_arbol() {
        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut orden = Command::new(&lento[0]);
        orden.args(&lento[1..]);
        preparar(&mut orden);
        let mut hijo = orden.spawn().unwrap();
        let arbol = tras_lanzar(&hijo, AlSoltar::Dejarlo).unwrap();
        let apuntado_vivo = interrupcion::apuntado(hijo.id());

        drop(arbol);
        let apuntado_tras_soltar = interrupcion::apuntado(hijo.id());
        let _ = hijo.kill();
        let _ = hijo.wait();

        assert!(apuntado_vivo, "el hijo no quedó apuntado");
        assert!(!apuntado_tras_soltar, "sigue apuntado tras soltar su árbol");
    }

    /// Un hijo que terminó se ve terminado sin recogerlo, y se recoge después con su estado.
    #[test]
    fn un_hijo_que_termino_se_ve_sin_recogerlo_y_se_recoge_despues() {
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("x", 3);
        let mut hijo = Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let limite = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !termino_sin_recoger(&mut hijo).unwrap() {
            assert!(std::time::Instant::now() < limite, "no terminó");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(termino_sin_recoger(&mut hijo).unwrap(), "se ve dos veces");
        let estado = recoger_si_termino(&mut hijo).unwrap();
        assert_eq!(estado.and_then(|e| e.code()), Some(3));
        // Ya recogido, devuelve lo que guardó.
        assert_eq!(recoger_si_termino(&mut hijo).unwrap(), estado);
    }

    #[test]
    fn un_hijo_vivo_no_se_ve_terminado_ni_se_recoge() {
        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut hijo = Command::new(&lento[0]).args(&lento[1..]).spawn().unwrap();
        let terminado = termino_sin_recoger(&mut hijo).unwrap();
        let recogido = recoger_si_termino(&mut hijo).unwrap();
        let _ = hijo.kill();
        let _ = hijo.wait();
        assert!(!terminado);
        assert_eq!(recogido, None);
    }

    /// En Windows la orden preparada nace parada: no hace nada, ni lanzar a nadie fuera del Job,
    /// hasta `tras_lanzar`, y entonces corre.
    #[cfg(windows)]
    #[test]
    fn una_orden_preparada_no_corre_hasta_tras_lanzar() {
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("hecho");
        let mut orden = Command::new("powershell");
        orden.args([
            "-NoProfile",
            "-Command",
            &format!("New-Item -ItemType File -Path '{}'", fichero.display()),
        ]);
        orden.stdout(std::process::Stdio::null());
        preparar(&mut orden);
        let mut hijo = orden.spawn().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(1_500));
        let antes = fichero.exists();
        let arbol = tras_lanzar(&hijo, AlSoltar::Dejarlo);
        if arbol.is_err() || antes {
            let _ = hijo.kill();
        }
        let estado = hijo.wait().unwrap();

        assert!(!antes, "corrió antes de tras_lanzar");
        assert!(arbol.is_ok(), "{:?}", arbol.err());
        assert!(estado.success(), "{estado}");
        assert!(fichero.exists());
    }

    /// En Linux la orden preparada es líder de su propio grupo.
    #[cfg(target_os = "linux")]
    #[test]
    fn en_linux_una_orden_preparada_va_en_su_propio_grupo() {
        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut orden = Command::new(&lento[0]);
        orden.args(&lento[1..]);
        preparar(&mut orden);
        let mut hijo = orden.spawn().unwrap();
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", hijo.id())).unwrap();
        let _ = hijo.kill();
        let _ = hijo.wait();
        let grupo: u32 = stat[stat.rfind(')').unwrap() + 1..]
            .split_whitespace()
            .nth(2)
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(grupo, hijo.id());
    }
}
