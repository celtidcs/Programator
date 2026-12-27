//! Los procesos del código aislado en Linux: un espacio de procesos propio, con su `/proc`, un
//! espacio IPC propio, un tope de memoria de cada proceso y, donde el sistema lo delega, los topes
//! de todos juntos en un grupo de control.
//!
//! **Por qué un espacio de procesos.** Sin él, el código del modelo comparte con la sesión de quien
//! usa Programator los números de proceso y el usuario: ve en `/proc` la línea de órdenes de todos
//! los procesos del equipo (con lo que lleven, como un secreto pasado por argumentos) y, con un
//! núcleo anterior al 6.12, les puede mandar señales: Landlock solo las corta desde la versión 6
//! de su ABI («Restrict a sandboxed process from sending a signal to another process outside the
//! domain», landlock(7), <https://man7.org/linux/man-pages/man7/landlock.7.html>). Un `kill -9 -1`
//! mataría la sesión entera. En un espacio de procesos propio, con un `/proc` montado para él, no
//! hay procesos de fuera que ver ni a los que mandar nada, con cualquier versión de Landlock.
//!
//! **Por qué un espacio IPC.** «IPC namespaces isolate certain IPC resources, namely, System V IPC
//! objects (see sysvipc(7)) and (since Linux 2.6.30) POSIX message queues (see mq_overview(7))»
//! (ipc_namespaces(7), <https://man7.org/linux/man-pages/man7/ipc_namespaces.7.html>). Sin él, el
//! código del modelo lee y escribe la memoria compartida de System V de los programas del usuario
//! (como las imágenes MIT-SHM de X11, con el contenido de sus ventanas) y borra sus segmentos,
//! colas y semáforos: Landlock no media en ellos, porque no pasan por rutas, y con el usuario
//! mapeado al mismo, los permisos `0600` no lo impiden (medido en una máquina Linux de pruebas,
//! 17/12/2026).
//!
//! **Quién los crea.** El envoltorio: el de fábrica con `unshare --pid --fork --mount-proc --ipc` y
//! bwrap con `--unshare-pid --unshare-ipc --proc /proc`, que pone su marca. El ayudante **no se
//! fía**: antes de lanzar la orden comprueba que su espacio de procesos y su espacio IPC no son los
//! de Programator, y que el `/proc` que ve es el de su espacio. Si no, la lanza igualmente y
//! Programator avisa de lo que falta; con `exigir_aislamiento_completo = true`, no la lanza.
//!
//! **Los topes.** El ayudante se pone antes del `exec` un tope de memoria de cada proceso, que
//! heredan la orden y todo lo que lance: `RLIMIT_DATA`, «This limit affects calls to brk(2),
//! sbrk(2), and (since Linux 4.7) mmap(2)» (getrlimit(2),
//! <https://man7.org/linux/man-pages/man2/getrlimit.2.html>). No `RLIMIT_AS`, que cuenta también el
//! espacio que un programa solo reserva sin usarlo, como hacen los entornos de .NET y de
//! JavaScript, y los haría fallar al arrancar.
//!
//! Los topes de todos los procesos juntos, como los del Job de Windows, los pone un grupo de
//! control (cgroup v2) donde el sistema lo delega al usuario: Programator lanza la orden en un
//! `scope` de systemd con `TasksMax` y `MemoryMax` (`banco::comprobacion::local`), y el ayudante
//! comprueba que su grupo lleva de verdad esos topes ([`TopesDelGrupo`]). Donde no hay delegación,
//! no hay tope de memoria del conjunto, y Programator lo avisa al empezar.
//!
//! **Las tareas sin grupo de control.** Sin grupo, el ayudante se pone `RLIMIT_NPROC`, «a limit on
//! the number of extant process (or, more precisely on Linux, threads) for the real user ID of the
//! calling process» (la misma página), con la misma cuota que tendría el grupo ([`CuotaDelCodigo`]):
//! sin ningún tope, el código llegó a 788 procesos con `ulimit -u 831`, y fuera fallaron los 300
//! que se lanzaron mientras (máquina Linux de pruebas, 17/12/2026). Lo que cuenta ese tope depende
//! del espacio de usuarios: puesto dentro de uno propio, como el que crean `unshare
//! --map-root-user` y bwrap, solo cuenta las tareas de dentro (con `ulimit -u 300` dentro y 200
//! procesos del usuario fuera, dentro se lanzaron 298); en el espacio de usuarios de Programator,
//! las de todo tu usuario (94; medido en la máquina Linux de pruebas, 18/12/2026). Por eso el valor es la parte del código en el primer caso y lo que
//! tu usuario ya tenía en marcha más esa parte en el segundo ([`tope_de_procesos`]). Con grupo no
//! se pone: el grupo ya lo limita, y su `pids.max` solo cuenta lo de dentro.

use super::FalloDelAislamiento;

/// Los bytes de un MiB, para los topes que la configuración da en MiB.
const BYTES_POR_MIB: u64 = 1024 * 1024;

/// El enlace que nombra el espacio de procesos de un proceso (`proc(5)`, `/proc/pid/ns/pid`).
#[cfg(target_os = "linux")]
const ESPACIO_DE_PROCESOS_PROPIO: &str = "/proc/self/ns/pid";

/// El enlace que nombra el espacio IPC de un proceso (`proc(5)`, `/proc/pid/ns/ipc`).
#[cfg(target_os = "linux")]
const ESPACIO_IPC_PROPIO: &str = "/proc/self/ns/ipc";

/// El enlace que nombra el espacio de usuarios de un proceso (`proc(5)`, `/proc/pid/ns/user`).
#[cfg(target_os = "linux")]
const ESPACIO_DE_USUARIOS_PROPIO: &str = "/proc/self/ns/user";

/// El enlace de `/proc` que apunta al propio proceso, con su número tal como lo ve el espacio de
/// procesos al que pertenece ese `/proc` (`proc(5)`, `/proc/self`).
#[cfg(target_os = "linux")]
const ESTE_PROCESO_EN_PROC: &str = "/proc/self";

/// El fichero con el grupo de control del propio proceso (`proc(5)`, `/proc/pid/cgroup`).
#[cfg(target_os = "linux")]
const GRUPO_DE_CONTROL_PROPIO: &str = "/proc/self/cgroup";

/// Dónde monta el sistema la jerarquía de cgroup v2: las rutas de [`GRUPO_DE_CONTROL_PROPIO`]
/// cuelgan de aquí. cgroups(7) (<https://man7.org/linux/man-pages/man7/cgroups.7.html>) da
/// `/sys/fs/cgroup` como sitio habitual («The usual place for such mounts is under a tmpfs(5)
/// filesystem mounted at /sys/fs/cgroup.»); que systemd monta ahí la de v2 se midió en la máquina
/// Linux de pruebas (17/12/2026). Donde no esté, el tope no se lee y falta el grupo.
#[cfg(target_os = "linux")]
const RAIZ_DE_LOS_GRUPOS: &str = "/sys/fs/cgroup";

/// El fichero del tope de tareas de un grupo, y el de su tope de memoria (la documentación de
/// cgroup v2 del núcleo, <https://docs.kernel.org/admin-guide/cgroup-v2.html>, «pids.max» y
/// «memory.max»).
#[cfg(target_os = "linux")]
const TOPE_DE_TAREAS_DEL_GRUPO: &str = "pids.max";
#[cfg(target_os = "linux")]
const TOPE_DE_MEMORIA_DEL_GRUPO: &str = "memory.max";

/// El prefijo de la línea de cgroup v2 en `/proc/self/cgroup`: en el número de jerarquía, «For the
/// cgroups version 2 hierarchy, this field contains the value 0.», y en la lista de controladores,
/// «For the cgroups version 2 hierarchy, this field is empty.» (cgroups(7)).
const PREFIJO_DE_CGROUP_V2: &str = "0::";

/// Los espacios de nombres de Programator de los que la orden tiene que estar fuera: el número de
/// inodo de `/proc/self/ns/pid` y el de `/proc/self/ns/ipc`, o `None` si no se supo. Sin ellos no
/// se puede comprobar nada y esos espacios cuentan como que faltan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EspaciosDeFuera {
    /// El espacio de procesos.
    pub procesos: Option<u64>,
    /// El espacio IPC.
    pub ipc: Option<u64>,
}

impl EspaciosDeFuera {
    /// Los del proceso que llama, o `None` en cada uno que no se pudo leer (y fuera de Linux).
    pub fn de_este_proceso() -> Self {
        Self {
            procesos: espacio_de_procesos_propio(),
            ipc: espacio_ipc_propio(),
        }
    }
}

/// Los topes que lleva el grupo de control en que Programator lanza la orden, para que el ayudante
/// compruebe que de verdad está en él.
///
/// Invariante: los dos son mayores que cero (la configuración rechaza un `0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopesDelGrupo {
    /// Las tareas (hilos) de todos los procesos juntos: `hilos_maximos`.
    pub tareas: u64,
    /// La memoria de todos los procesos juntos, en MiB: `memoria_maxima_mib`.
    pub memoria_mib: u64,
}

impl TopesDelGrupo {
    /// Lo que se espera leer en el grupo: las tareas y la memoria en bytes, sin desbordar.
    fn esperados(&self) -> TopesVistos {
        TopesVistos {
            tareas: Some(self.tareas),
            memoria: Some(self.memoria_mib.saturating_mul(BYTES_POR_MIB)),
        }
    }
}

/// La cuota de tareas del código cuando no va en un grupo de control: la parte de la cuota de tu
/// usuario que se le deja (la misma que sería el `TasksMax` del grupo), lo que tu usuario tenía en
/// marcha al empezar y el espacio de usuarios de Programator, para saber qué cuenta el tope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CuotaDelCodigo {
    /// Las tareas que se dejan al código.
    pub tareas_del_codigo: u64,
    /// Las tareas que tu usuario tenía en marcha al empezar.
    pub tareas_en_uso: u64,
    /// El número de inodo de `/proc/self/ns/user` de Programator, o `None` si no se supo.
    pub espacio_de_usuarios_de_fuera: Option<u64>,
}

/// El `RLIMIT_NPROC` que se pone el ayudante con `cuota` si su espacio de usuarios es `propio`: si es
/// otro que el de Programator, el tope solo cuenta lo de dentro, y vale la parte del código; si es
/// el mismo, cuenta todo tu usuario, y vale lo que ya tenía en marcha más esa parte. Sin saber uno
/// de los dos, no se sabe qué contaría, y no se pone.
pub fn tope_de_procesos(
    cuota: &CuotaDelCodigo,
    propio: Option<u64>,
) -> Result<u64, FalloDelAislamiento> {
    match (cuota.espacio_de_usuarios_de_fuera, propio) {
        (Some(fuera), Some(propio)) if fuera != propio => Ok(cuota.tareas_del_codigo),
        (Some(_), Some(_)) => Ok(cuota.tareas_en_uso.saturating_add(cuota.tareas_del_codigo)),
        _ => Err(FalloDelAislamiento::SinEspacioDeUsuarios),
    }
}

/// Lo que el ayudante comprueba y limita en los procesos de la orden.
///
/// Invariante: el tope de memoria, si está, es mayor que cero (lo rechaza la configuración). Con
/// `grupo`, la orden tiene que estar en un grupo de control con esos topes; sin él, no se
/// comprueba ningún grupo. Con `cuota`, el ayudante se pone el tope de tareas de
/// [`tope_de_procesos`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReglasDeProcesos {
    espacios_de_fuera: EspaciosDeFuera,
    memoria_maxima_mib: Option<u64>,
    grupo: Option<TopesDelGrupo>,
    cuota: Option<CuotaDelCodigo>,
    /// Lo más que puede ocupar cada fichero que escriba la orden, en MiB: el tope de disco.
    fichero_maximo_mib: Option<u64>,
}

impl ReglasDeProcesos {
    /// Las reglas de una orden lanzada desde un proceso con los espacios `espacios_de_fuera`, con
    /// ese tope de memoria de cada proceso y, si va en un grupo de control, con sus topes.
    pub fn nuevas(
        espacios_de_fuera: EspaciosDeFuera,
        memoria_maxima_mib: Option<u64>,
        grupo: Option<TopesDelGrupo>,
    ) -> Self {
        Self {
            espacios_de_fuera,
            memoria_maxima_mib,
            grupo,
            cuota: None,
            fichero_maximo_mib: None,
        }
    }

    /// Las mismas, con lo más que puede ocupar cada fichero que escriba la orden, en MiB. Es el
    /// tope de disco: un fichero que la orden borra y mantiene abierto ya no está en ninguna
    /// carpeta y no cuenta al medirlas, pero no pasa de este tope (`RLIMIT_FSIZE`, setrlimit(2):
    /// «the maximum size in bytes of files that the process may create»).
    pub fn con_fichero_maximo_mib(self, fichero_maximo_mib: Option<u64>) -> Self {
        Self {
            fichero_maximo_mib,
            ..self
        }
    }

    /// Lo más que puede ocupar cada fichero que escriba la orden, en MiB.
    pub fn fichero_maximo_mib(&self) -> Option<u64> {
        self.fichero_maximo_mib
    }

    /// Las mismas, con la cuota de tareas que el ayudante se pone sin grupo de control.
    pub fn con_cuota(self, cuota: Option<CuotaDelCodigo>) -> Self {
        Self { cuota, ..self }
    }

    /// La cuota de tareas que se pone el ayudante, si va sin grupo de control.
    pub fn cuota(&self) -> Option<CuotaDelCodigo> {
        self.cuota
    }

    /// Los espacios de Programator, de los que la orden tiene que estar fuera.
    pub fn espacios_de_fuera(&self) -> EspaciosDeFuera {
        self.espacios_de_fuera
    }

    /// El tope de memoria de cada proceso, en MiB.
    pub fn memoria_maxima_mib(&self) -> Option<u64> {
        self.memoria_maxima_mib
    }

    /// Los topes del grupo de control en que va la orden, si va en uno.
    pub fn grupo(&self) -> Option<TopesDelGrupo> {
        self.grupo
    }

    /// El tope de memoria en bytes, sin desbordar.
    pub fn memoria_maxima_en_bytes(&self) -> Option<u64> {
        self.memoria_maxima_mib
            .map(|mib| mib.saturating_mul(BYTES_POR_MIB))
    }
}

/// Los topes que se leen en el grupo de control propio: `None` en cada uno que no tiene tope
/// («max») o no se pudo leer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopesVistos {
    pub tareas: Option<u64>,
    pub memoria: Option<u64>,
}

/// Lo que ve el ayudante de sus procesos, ya sin tocar el sistema, para poder decidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoQueVe {
    /// Su espacio de procesos, o `None` si no lo pudo leer.
    pub espacio_propio: Option<u64>,
    /// Su espacio IPC, o `None` si no lo pudo leer.
    pub espacio_ipc_propio: Option<u64>,
    /// Su número según el `/proc` que ve (`/proc/self`), o `None` si no lo pudo leer.
    pub numero_en_proc: Option<u32>,
    /// Su número en su espacio de procesos (`getpid`).
    pub numero_propio: u32,
    /// Los topes de su grupo de control, o `None` si no se miraron (no se pedían) o no se pudo
    /// saber cuál es su grupo.
    pub grupo: Option<TopesVistos>,
}

/// Si la orden queda aislada en sus procesos: su espacio de procesos no es el de Programator, el
/// `/proc` que ve la numera como ella se ve (si fuera el del equipo, la numeraría con su número de
/// fuera), su espacio IPC no es el de Programator y, si se pidió un grupo de control, está en uno
/// con esos topes.
pub fn veredicto(reglas: &ReglasDeProcesos, visto: LoQueVe) -> Result<(), FalloDelAislamiento> {
    match lo_que_falta(reglas, visto).into_iter().next() {
        Some(fallo) => Err(fallo),
        None => Ok(()),
    }
}

/// Todo lo que falta para que la orden quede aislada en sus procesos, en el orden en que lo mira
/// [`veredicto`]; vacío si queda aislada. Que el `/proc` sea el suyo solo se mira si está en otro
/// espacio de procesos: en el de Programator, ese `/proc` ya es el suyo.
pub fn lo_que_falta(reglas: &ReglasDeProcesos, visto: LoQueVe) -> Vec<FalloDelAislamiento> {
    let mut falta = Vec::new();
    if !es_otro(reglas.espacios_de_fuera.procesos, visto.espacio_propio) {
        falta.push(FalloDelAislamiento::SinEspacioDeProcesos);
    } else if visto.numero_en_proc != Some(visto.numero_propio) {
        falta.push(FalloDelAislamiento::ProcDeFuera);
    }
    if !es_otro(reglas.espacios_de_fuera.ipc, visto.espacio_ipc_propio) {
        falta.push(FalloDelAislamiento::SinEspacioIpc);
    }
    if let Some(pedidos) = reglas.grupo {
        if visto.grupo != Some(pedidos.esperados()) {
            falta.push(FalloDelAislamiento::SinGrupoDeControl {
                tareas: pedidos.tareas,
                memoria_mib: pedidos.memoria_mib,
            });
        }
    }
    falta
}

/// Si el espacio `propio` se conoce y no es el de `fuera`, que también se conoce.
fn es_otro(fuera: Option<u64>, propio: Option<u64>) -> bool {
    matches!((fuera, propio), (Some(fuera), Some(propio)) if fuera != propio)
}

/// La ruta del grupo de control de cgroup v2 en el texto de `/proc/self/cgroup`, o `None` si no
/// tiene la línea de cgroup v2.
pub fn ruta_del_grupo(texto: &str) -> Option<&str> {
    texto
        .lines()
        .find_map(|linea| linea.strip_prefix(PREFIJO_DE_CGROUP_V2))
        .map(str::trim)
}

/// El valor de un tope de cgroup v2 («max» es sin tope), o `None` si no tiene tope o no es un
/// número.
pub fn tope_leido(texto: &str) -> Option<u64> {
    texto.trim().parse().ok()
}

/// El espacio de procesos del proceso que llama, o `None` si no se pudo leer o fuera de Linux.
pub fn espacio_de_procesos_propio() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        inodo_del_espacio(ESPACIO_DE_PROCESOS_PROPIO)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// El espacio IPC del proceso que llama, o `None` si no se pudo leer o fuera de Linux.
pub fn espacio_ipc_propio() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        inodo_del_espacio(ESPACIO_IPC_PROPIO)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// El espacio de usuarios del proceso que llama, o `None` si no se pudo leer o fuera de Linux.
pub fn espacio_de_usuarios_propio() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        inodo_del_espacio(ESPACIO_DE_USUARIOS_PROPIO)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// El número de inodo del espacio de nombres al que apunta `enlace` (`/proc/self/ns/...`).
#[cfg(target_os = "linux")]
fn inodo_del_espacio(enlace: &str) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(enlace).ok().map(|datos| datos.ino())
}

/// Los topes del grupo de control propio, leídos en su carpeta de [`RAIZ_DE_LOS_GRUPOS`].
#[cfg(target_os = "linux")]
fn topes_del_grupo_propio() -> Option<TopesVistos> {
    let propio = std::fs::read_to_string(GRUPO_DE_CONTROL_PROPIO).ok()?;
    let carpeta = std::path::Path::new(RAIZ_DE_LOS_GRUPOS)
        .join(ruta_del_grupo(&propio)?.trim_start_matches('/'));
    let leer = |fichero: &str| {
        std::fs::read_to_string(carpeta.join(fichero))
            .ok()
            .and_then(|texto| tope_leido(&texto))
    };
    Some(TopesVistos {
        tareas: leer(TOPE_DE_TAREAS_DEL_GRUPO),
        memoria: leer(TOPE_DE_MEMORIA_DEL_GRUPO),
    })
}

/// Lo que ve de sus procesos el que llama. El grupo de control solo se mira si se pide.
#[cfg(target_os = "linux")]
fn lo_que_ve(reglas: &ReglasDeProcesos) -> LoQueVe {
    let numero_en_proc = std::fs::read_link(ESTE_PROCESO_EN_PROC)
        .ok()
        .and_then(|enlace| enlace.to_str()?.parse().ok());
    LoQueVe {
        espacio_propio: espacio_de_procesos_propio(),
        espacio_ipc_propio: espacio_ipc_propio(),
        numero_en_proc,
        numero_propio: std::process::id(),
        grupo: reglas.grupo.and_then(|_| topes_del_grupo_propio()),
    }
}

/// Comprueba que el que llama está en un espacio de procesos propio con su `/proc`, en un espacio
/// IPC propio y, si se pide, en su grupo de control, y se pone el tope de memoria de cada proceso y
/// el de tareas, que heredará la orden. Va antes de Landlock, que no deja leer `/proc` libremente.
///
/// Con `exigencia` completa, lo primero que falta niega, y si falta algo de los espacios ni se
/// ponen los topes. Si no, devuelve todo lo que falta, y pone los topes que pueda.
#[cfg(target_os = "linux")]
pub fn aislar(
    reglas: &ReglasDeProcesos,
    exigencia: crate::aislamiento::Exigencia,
) -> Result<Vec<FalloDelAislamiento>, FalloDelAislamiento> {
    let mut falta = super::tolerados(exigencia, lo_que_falta(reglas, lo_que_ve(reglas)))?;
    falta.extend(super::tolerados(exigencia, con_topes::poner(reglas))?);
    Ok(falta)
}

#[cfg(target_os = "linux")]
mod con_topes {
    use super::{
        espacio_de_usuarios_propio, tope_de_procesos, FalloDelAislamiento, ReglasDeProcesos,
    };
    use nix::sys::resource::{getrlimit, setrlimit, Resource};

    /// Pone los topes que pida `reglas` y devuelve los que no pudo poner; uno que falla no impide
    /// los demás.
    pub(super) fn poner(reglas: &ReglasDeProcesos) -> Vec<FalloDelAislamiento> {
        let memoria = reglas
            .memoria_maxima_en_bytes()
            .map(|bytes| poner_uno(Resource::RLIMIT_DATA, bytes));
        let tareas = reglas.cuota().map(|cuota| {
            tope_de_procesos(&cuota, espacio_de_usuarios_propio())
                .and_then(|tope| poner_uno(Resource::RLIMIT_NPROC, tope))
        });
        let ficheros = reglas.fichero_maximo_mib().map(|mib| {
            poner_uno(
                Resource::RLIMIT_FSIZE,
                mib.saturating_mul(crate::unidades::BYTES_POR_MIB),
            )
        });
        [memoria, tareas, ficheros]
            .into_iter()
            .flatten()
            .filter_map(Result::err)
            .collect()
    }

    /// Pone `valor` de tope blando y duro, sin pasar del duro que ya hay: un proceso sin
    /// privilegios no puede subirlo, y el que ya hay es más estricto.
    fn poner_uno(recurso: Resource, valor: u64) -> Result<(), FalloDelAislamiento> {
        let sin_poner = |causa: nix::Error| FalloDelAislamiento::SinTopes(causa.to_string());
        let (_, duro) = getrlimit(recurso).map_err(sin_poner)?;
        let tope = valor.min(duro);
        setrlimit(recurso, tope, tope).map_err(sin_poner)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const TOPES: TopesDelGrupo = TopesDelGrupo {
        tareas: 16,
        memoria_mib: 8,
    };

    fn reglas(procesos: Option<u64>, ipc: Option<u64>) -> ReglasDeProcesos {
        ReglasDeProcesos::nuevas(EspaciosDeFuera { procesos, ipc }, Some(8), None)
    }

    fn visto(propio: Option<u64>, ipc: Option<u64>, en_proc: Option<u32>) -> LoQueVe {
        LoQueVe {
            espacio_propio: propio,
            espacio_ipc_propio: ipc,
            numero_en_proc: en_proc,
            numero_propio: 2,
            grupo: None,
        }
    }

    /// En otro espacio de procesos y con su `/proc`, queda aislada; en el de Programator, sin
    /// saber cuál es uno de los dos, o con el `/proc` de fuera, no.
    #[test]
    fn solo_queda_aislada_en_otro_espacio_con_su_proc() {
        let ipc = (Some(10), Some(20));
        assert_eq!(
            veredicto(&reglas(Some(1), ipc.0), visto(Some(7), ipc.1, Some(2))),
            Ok(())
        );
        assert_eq!(
            veredicto(&reglas(Some(7), ipc.0), visto(Some(7), ipc.1, Some(2))),
            Err(FalloDelAislamiento::SinEspacioDeProcesos)
        );
        assert_eq!(
            veredicto(&reglas(None, ipc.0), visto(Some(7), ipc.1, Some(2))),
            Err(FalloDelAislamiento::SinEspacioDeProcesos)
        );
        assert_eq!(
            veredicto(&reglas(Some(1), ipc.0), visto(None, ipc.1, Some(2))),
            Err(FalloDelAislamiento::SinEspacioDeProcesos)
        );
        assert_eq!(
            veredicto(&reglas(Some(1), ipc.0), visto(Some(7), ipc.1, Some(4321))),
            Err(FalloDelAislamiento::ProcDeFuera)
        );
        assert_eq!(
            veredicto(&reglas(Some(1), ipc.0), visto(Some(7), ipc.1, None)),
            Err(FalloDelAislamiento::ProcDeFuera)
        );
    }

    /// Sin envoltorio, en los espacios de Programator y sin el grupo pedido, falta todo a la vez, y
    /// se dice todo, no solo lo primero; el `/proc` solo se mira en otro espacio de procesos.
    #[test]
    fn lo_que_falta_lo_dice_todo() {
        let con_grupo = ReglasDeProcesos::nuevas(
            EspaciosDeFuera {
                procesos: Some(7),
                ipc: Some(20),
            },
            None,
            Some(TOPES),
        );
        assert_eq!(
            lo_que_falta(&con_grupo, visto(Some(7), Some(20), Some(2))),
            vec![
                FalloDelAislamiento::SinEspacioDeProcesos,
                FalloDelAislamiento::SinEspacioIpc,
                FalloDelAislamiento::SinGrupoDeControl {
                    tareas: 16,
                    memoria_mib: 8
                },
            ]
        );
        assert_eq!(
            lo_que_falta(
                &reglas(Some(1), Some(10)),
                visto(Some(7), Some(20), Some(9))
            ),
            vec![FalloDelAislamiento::ProcDeFuera]
        );
        // En el espacio de procesos de Programator, el `/proc` es el de fuera por fuerza: no se
        // cuenta dos veces.
        assert_eq!(
            lo_que_falta(
                &reglas(Some(7), Some(10)),
                visto(Some(7), Some(20), Some(9))
            ),
            vec![FalloDelAislamiento::SinEspacioDeProcesos]
        );
        assert!(lo_que_falta(
            &reglas(Some(1), Some(10)),
            visto(Some(7), Some(20), Some(2))
        )
        .is_empty());
    }

    /// En el espacio IPC de Programator, o sin saber cuál es uno de los dos, no queda aislada.
    #[test]
    fn solo_queda_aislada_en_otro_espacio_ipc() {
        for (fuera, propio) in [(Some(10), Some(10)), (None, Some(10)), (Some(10), None)] {
            assert_eq!(
                veredicto(&reglas(Some(1), fuera), visto(Some(7), propio, Some(2))),
                Err(FalloDelAislamiento::SinEspacioIpc),
                "{fuera:?} {propio:?}"
            );
        }
    }

    /// Si se pide un grupo de control, la orden solo queda aislada en uno con esos dos topes.
    #[test]
    fn con_grupo_pedido_solo_queda_aislada_con_sus_topes() {
        let con_grupo = ReglasDeProcesos::nuevas(
            EspaciosDeFuera {
                procesos: Some(1),
                ipc: Some(10),
            },
            None,
            Some(TOPES),
        );
        let con = |grupo| LoQueVe {
            grupo,
            ..visto(Some(7), Some(20), Some(2))
        };
        let bien = TopesVistos {
            tareas: Some(16),
            memoria: Some(8 * 1024 * 1024),
        };
        assert_eq!(veredicto(&con_grupo, con(Some(bien))), Ok(()));
        let fallo = Err(FalloDelAislamiento::SinGrupoDeControl {
            tareas: 16,
            memoria_mib: 8,
        });
        for mal in [
            None,
            Some(TopesVistos {
                tareas: None,
                ..bien
            }),
            Some(TopesVistos {
                memoria: None,
                ..bien
            }),
            Some(TopesVistos {
                tareas: Some(17),
                ..bien
            }),
            Some(TopesVistos {
                memoria: Some(1),
                ..bien
            }),
        ] {
            assert_eq!(veredicto(&con_grupo, con(mal)), fallo, "{mal:?}");
        }
        // Sin pedirlo, el grupo no se mira.
        assert_eq!(veredicto(&reglas(Some(1), Some(10)), con(None)), Ok(()));
    }

    #[test]
    fn la_ruta_del_grupo_es_la_de_cgroup_v2() {
        assert_eq!(
            ruta_del_grupo("0::/user.slice/user-1000.slice/run-p1.scope\n"),
            Some("/user.slice/user-1000.slice/run-p1.scope")
        );
        assert_eq!(ruta_del_grupo("12:pids:/algo\n0::/v2\n"), Some("/v2"));
        assert_eq!(ruta_del_grupo("12:pids:/algo\n"), None);
    }

    #[test]
    fn un_tope_max_es_sin_tope() {
        assert_eq!(tope_leido("20\n"), Some(20));
        assert_eq!(tope_leido("max\n"), None);
        assert_eq!(tope_leido(""), None);
    }

    #[test]
    fn la_memoria_se_pasa_a_bytes_sin_desbordar() {
        assert_eq!(
            reglas(None, None).memoria_maxima_en_bytes(),
            Some(8 * 1024 * 1024)
        );
        assert_eq!(
            ReglasDeProcesos::nuevas(EspaciosDeFuera::default(), Some(u64::MAX), None)
                .memoria_maxima_en_bytes(),
            Some(u64::MAX)
        );
        assert_eq!(ReglasDeProcesos::default().memoria_maxima_en_bytes(), None);
        let enorme = TopesDelGrupo {
            tareas: 1,
            memoria_mib: u64::MAX,
        };
        assert_eq!(enorme.esperados().memoria, Some(u64::MAX));
    }

    /// En otro espacio de usuarios, el tope de procesos es la parte del código; en el mismo, lo que
    /// ya estaba en marcha más esa parte; sin saber uno de los dos, es un fallo de esa capa.
    #[test]
    fn el_tope_de_procesos_depende_del_espacio_de_usuarios() {
        let cuota = CuotaDelCodigo {
            tareas_del_codigo: 300,
            tareas_en_uso: 31,
            espacio_de_usuarios_de_fuera: Some(5),
        };
        assert_eq!(tope_de_procesos(&cuota, Some(6)), Ok(300));
        assert_eq!(tope_de_procesos(&cuota, Some(5)), Ok(331));
        assert_eq!(
            tope_de_procesos(&cuota, None),
            Err(FalloDelAislamiento::SinEspacioDeUsuarios)
        );
        let sin_fuera = CuotaDelCodigo {
            espacio_de_usuarios_de_fuera: None,
            ..cuota
        };
        assert_eq!(
            tope_de_procesos(&sin_fuera, Some(6)),
            Err(FalloDelAislamiento::SinEspacioDeUsuarios)
        );
        let enorme = CuotaDelCodigo {
            tareas_en_uso: u64::MAX,
            ..cuota
        };
        assert_eq!(tope_de_procesos(&enorme, Some(5)), Ok(u64::MAX));
    }

    #[test]
    fn la_cuota_solo_va_si_se_pone() {
        let cuota = CuotaDelCodigo {
            tareas_del_codigo: 1,
            tareas_en_uso: 2,
            espacio_de_usuarios_de_fuera: Some(3),
        };
        assert_eq!(ReglasDeProcesos::default().cuota(), None);
        assert_eq!(
            ReglasDeProcesos::default().con_cuota(Some(cuota)).cuota(),
            Some(cuota)
        );
    }

    /// Fuera de un espacio propio, como el proceso de las pruebas, los propios se leen.
    #[cfg(target_os = "linux")]
    #[test]
    fn los_espacios_propios_se_leen() {
        let propios = EspaciosDeFuera::de_este_proceso();
        assert!(propios.procesos.is_some());
        assert!(propios.ipc.is_some());
        assert_ne!(propios.procesos, propios.ipc);
        assert!(espacio_de_usuarios_propio().is_some());
        assert_ne!(espacio_de_usuarios_propio(), propios.ipc);
    }
}
