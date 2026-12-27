//! Las carpetas tapadas: `/run`, `/var/run`, `/tmp`, `/var/tmp` y `/dev/shm` (las de fábrica),
//! cubiertas para el código aislado por un sistema de ficheros vacío y propio.
//!
//! **Por qué.** Hasta la versión 9 de su ABI, Landlock no deja impedir que el código se conecte a
//! los sockets UNIX con nombre de fuera: «Starting with the Landlock ABI version 9, it is possible
//! to restrict connections to pathname UNIX domain sockets»
//! (<https://docs.kernel.org/userspace-api/landlock.html>), y la 9 llegó con Linux 7.1 (tabla
//! VERSIONS de landlock(7), <https://man7.org/linux/man-pages/man7/landlock.7.html>). Los servicios
//! del equipo los ponen casi siempre en esas carpetas: el bus de sesión y Wayland en
//! `/run/user/<uid>`, Docker en `/run/docker.sock` (`/var/run` es un enlace a `/run` en las
//! distribuciones actuales) y las pantallas X en `/tmp/.X11-unix`; y `/var/tmp` y `/dev/shm`,
//! como `/tmp`, dejan a cualquier programa escribir y dejar el suyo. Tapadas, el código no los
//! ve.
//!
//! **Cómo.** En un espacio de montaje propio del código aislado, que no toca el del equipo, cada
//! carpeta tapada lleva encima un `tmpfs` vacío. Lo que el código necesita y vive dentro de una
//! de ellas (su carpeta de trabajo, la de cachés o una regla de Landlock, por ejemplo si la tanda
//! está en `/tmp`) se vuelve a montar en su sitio, y solo eso. Lo monta:
//!
//! - el ayudante, con el envoltorio de fábrica (`unshare --user --map-root-user ... --pid --fork
//!   --mount-proc`), que le da un espacio de nombres de usuario propio con permiso para montar; o
//! - `bwrap`, si su envoltorio lleva [`MARCADOR_TAPAS_DE_BWRAP`], porque en Ubuntu 24.04 y
//!   posteriores AppArmor no deja montar a lo que corre dentro de bwrap (medido en Ubuntu 26.04,
//!   17/12/2026: `mount: /tmp: permission denied` también con `--cap-add CAP_SYS_ADMIN`).
//!
//! **Escribir en ellas.** Una carpeta tapada es un `tmpfs` propio del espacio de montaje, que solo
//! ve el código: el código puede escribir en ella, como hace `multiprocessing` de Python en
//! `/dev/shm`, y nada de lo que escribe llega al equipo. Se le da escritura con Landlock solo si
//! de verdad está tapada (la tapó el ayudante, o el dispositivo que se ve dentro ya no es el de
//! fuera) y si no lleva dentro nada conservado solo para leer, porque Landlock da los permisos
//! por la ruta, también a través de los montajes, y eso pasaría a poder escribirse.
//!
//! El código no puede destaparlas: «Threads sandboxed with filesystem restrictions cannot modify
//! filesystem topology, whether via mount(2) or pivot_root(2)» (la página de Landlock), y Landlock
//! se aplica después de montar.

use super::TapadaPorElEnvoltorio;
use std::path::{Path, PathBuf};

/// Lo que se escribe en el envoltorio, donde van las opciones de bwrap que aíslan la orden.
/// Programator lo cambia en cada orden por las de [`opciones_de_bwrap`]: el espacio de procesos
/// propio, lo que se escribe, `--tmpfs` y `--bind`.
pub const MARCADOR_TAPAS_DE_BWRAP: &str = "{tapar_con_bwrap}";

/// Un paso del montaje, en el orden en que se hace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Montaje {
    /// Un `tmpfs` vacío encima de la carpeta.
    Tapar(PathBuf),
    /// La ruta de fuera, vuelta a montar en su sitio dentro de una tapada.
    Conservar(PathBuf),
}

/// Los pasos que tapan `tapadas` y dejan ver `necesarias`, todas ya canónicas: primero cada
/// tapada, sin repetir y sin las que caen dentro de otra; después, de las necesarias, las que caen
/// dentro de una tapada, sin las que ya van dentro de otra conservada. Una necesaria que es una
/// tapada o la contiene, como `/`, no se conserva: destaparía todo.
pub fn plan_de_tapas(tapadas: &[PathBuf], necesarias: &[PathBuf]) -> Vec<Montaje> {
    let tapadas = sin_las_de_dentro(tapadas);
    let dentro_de_una_tapada: Vec<PathBuf> = necesarias
        .iter()
        .filter(|ruta| tapadas.iter().any(|tapada| cuelga_de(ruta, tapada)))
        .cloned()
        .collect();
    tapadas
        .into_iter()
        .map(Montaje::Tapar)
        .chain(
            sin_las_de_dentro(&dentro_de_una_tapada)
                .into_iter()
                .map(Montaje::Conservar),
        )
        .collect()
}

/// Si `ruta` está dentro de `carpeta`, sin ser ella.
fn cuelga_de(ruta: &Path, carpeta: &Path) -> bool {
    ruta != carpeta && ruta.starts_with(carpeta)
}

/// Las rutas sin repetir y sin las que están dentro de otra de la lista, en orden.
fn sin_las_de_dentro(rutas: &[PathBuf]) -> Vec<PathBuf> {
    let mut ordenadas = rutas.to_vec();
    ordenadas.sort();
    ordenadas.dedup();
    let mut quedan: Vec<PathBuf> = Vec::new();
    for ruta in ordenadas {
        if !quedan.iter().any(|fuera| cuelga_de(&ruta, fuera)) {
            quedan.push(ruta);
        }
    }
    quedan
}

/// Lo que la marca de bwrap pone siempre, antes de tapar: un espacio de procesos propio, con su
/// `/proc`, de solo lectura como lo demás («--unshare-pid: Create a new pid namespace», «--proc
/// DEST: Mount procfs on DEST», «--remount-ro DEST: Remount the path DEST as readonly», bwrap(1),
/// <https://manpages.ubuntu.com/manpages/noble/man1/bwrap.1.html>). Así, quien escribe el
/// envoltorio no lo puede olvidar; y el ayudante comprueba igualmente que lo tiene (`procesos`,
/// `solo_lectura`).
///
/// Y un espacio IPC propio (`--unshare-ipc`, «Create a new ipc namespace», la misma página), que el
/// ayudante también comprueba (`procesos`): sin él, el código alcanza la memoria compartida, las
/// colas y los semáforos de System V de los programas del usuario.
pub const OPCIONES_DE_PROCESOS_DE_BWRAP: [&str; 6] = [
    "--unshare-pid",
    "--unshare-ipc",
    "--proc",
    "/proc",
    "--remount-ro",
    "/proc",
];

/// Las opciones de bwrap que pone la marca para `plan`, con la raíz ya montada de solo lectura por
/// el envoltorio (`--ro-bind / /`) y `escritura` las rutas canónicas que el código puede escribir,
/// en este orden, porque bwrap las hace en orden:
///
/// 1. [`OPCIONES_DE_PROCESOS_DE_BWRAP`];
/// 2. `--bind` de cada ruta de `escritura` que no cae dentro de una tapada, de lectura y escritura
///    («--bind SRC DEST: Bind mount the host path SRC on DEST»), antes de tapar: si una contuviera
///    una tapada, montada después la destaparía;
/// 3. `--tmpfs` por cada tapada, precedida de `--size` si hay `tamano` («It sets the size in bytes
///    for the next tmpfs»);
/// 4. por cada conservada, `--bind` si cae dentro de `escritura` y `--ro-bind` si no, a la misma
///    ruta.
pub fn opciones_de_bwrap(
    plan: &[Montaje],
    tamano: Option<u64>,
    escritura: &[PathBuf],
) -> Vec<String> {
    let enlazar = |opcion: &str, ruta: &Path| vec![opcion.to_string(), texto(ruta), texto(ruta)];
    let tapadas = las_carpetas_tapadas(plan);
    let procesos = OPCIONES_DE_PROCESOS_DE_BWRAP.iter().map(|o| o.to_string());
    let de_escritura = escritura
        .iter()
        .filter(|ruta| !tapadas.iter().any(|tapada| ruta.starts_with(tapada)))
        .flat_map(|ruta| enlazar("--bind", ruta));
    let montajes = plan.iter().flat_map(|paso| match paso {
        Montaje::Tapar(carpeta) => {
            let mut opciones: Vec<String> = tamano
                .map(|bytes| vec!["--size".to_string(), bytes.to_string()])
                .unwrap_or_default();
            opciones.extend(["--tmpfs".to_string(), texto(carpeta)]);
            opciones
        }
        Montaje::Conservar(ruta) if escritura.iter().any(|fuera| ruta.starts_with(fuera)) => {
            enlazar("--bind", ruta)
        }
        Montaje::Conservar(ruta) => enlazar("--ro-bind", ruta),
    });
    procesos.chain(de_escritura).chain(montajes).collect()
}

/// Las carpetas que tapa `plan`.
fn las_carpetas_tapadas(plan: &[Montaje]) -> Vec<&Path> {
    plan.iter()
        .filter_map(|paso| match paso {
            Montaje::Tapar(carpeta) => Some(carpeta.as_path()),
            Montaje::Conservar(_) => None,
        })
        .collect()
}

/// Las opciones de montaje del `tmpfs` que tapa: sus permisos y, si hay `tamano`, su tamaño
/// máximo (opción `size=bytes`: «Specify an upper limit on the size of the filesystem.», tmpfs(5),
/// <https://man7.org/linux/man-pages/man5/tmpfs.5.html>).
pub fn opciones_del_vacio(tamano: Option<u64>) -> String {
    match tamano {
        Some(bytes) => format!("{PERMISOS_DEL_VACIO},size={bytes}"),
        None => PERMISOS_DEL_VACIO.to_string(),
    }
}

/// Los permisos del `tmpfs` que tapa: el dueño es el del espacio de nombres; los demás solo entran
/// a lo conservado.
const PERMISOS_DEL_VACIO: &str = "mode=0755";

fn texto(ruta: &Path) -> String {
    ruta.display().to_string()
}

/// El plan de las `reglas` con las rutas del disco: las tapadas y las de lectura y escritura,
/// cada una canónica, como la ve el núcleo (`/var/run` es `/run` donde es un enlace). Las que no
/// existen se saltan: no hay nada que tapar ni que conservar.
pub fn plan_del_disco(reglas: &super::ReglasDeFicheros) -> Vec<Montaje> {
    let canonicas = |rutas: &[PathBuf]| -> Vec<PathBuf> {
        rutas
            .iter()
            .filter_map(|ruta| std::fs::canonicalize(ruta).ok())
            .collect()
    };
    let necesarias: Vec<PathBuf> = reglas
        .lectura()
        .iter()
        .chain(reglas.escritura())
        .cloned()
        .collect();
    plan_de_tapas(&canonicas(reglas.tapadas()), &canonicas(&necesarias))
}

/// Las carpetas que tapa `plan`. Solo en Unix: fuera no se tapa nada.
#[cfg(unix)]
fn las_tapadas(plan: &[Montaje]) -> Vec<PathBuf> {
    plan.iter()
        .filter_map(|paso| match paso {
            Montaje::Tapar(carpeta) => Some(carpeta.clone()),
            Montaje::Conservar(_) => None,
        })
        .collect()
}

/// Si la carpeta que el envoltorio tenía que tapar lo está: dentro se ve otro dispositivo que
/// fuera, el del `tmpfs` que la cubre. Si dentro no se ve, no lo está.
pub fn la_tapo_el_envoltorio(
    tapada: &TapadaPorElEnvoltorio,
    dispositivo_de_dentro: Option<u64>,
) -> bool {
    dispositivo_de_dentro.is_some_and(|dentro| dentro != tapada.dispositivo_de_fuera)
}

/// De `tapadas`, todas canónicas y de verdad tapadas, las que el código puede escribir: las que no
/// llevan dentro nada de `lectura` que no esté también bajo `escritura`. Con la escritura de la
/// tapada, lo que se conserva dentro solo para leer pasaría a escribirse.
pub fn tapadas_que_se_escriben(
    tapadas: &[PathBuf],
    lectura: &[PathBuf],
    escritura: &[PathBuf],
) -> Vec<PathBuf> {
    let solo_para_leer = |ruta: &&PathBuf| !escritura.iter().any(|fuera| ruta.starts_with(fuera));
    tapadas
        .iter()
        .filter(|tapada| {
            !lectura
                .iter()
                .filter(solo_para_leer)
                .any(|ruta| cuelga_de(ruta, tapada))
        })
        .cloned()
        .collect()
}

/// Lo de [`tapadas_que_se_escriben`] con las rutas de `reglas` canónicas, como las ve el núcleo.
pub fn escritura_en_las_tapadas(
    tapadas: &[PathBuf],
    reglas: &super::ReglasDeFicheros,
) -> Vec<PathBuf> {
    let canonicas = |rutas: &[PathBuf]| -> Vec<PathBuf> {
        rutas
            .iter()
            .filter_map(|ruta| std::fs::canonicalize(ruta).ok())
            .collect()
    };
    tapadas_que_se_escriben(
        tapadas,
        &canonicas(reglas.lectura()),
        &canonicas(reglas.escritura()),
    )
}

/// Las carpetas que tapará el envoltorio con las `reglas`, canónicas y con su dispositivo de
/// fuera, para que el ayudante compruebe dentro que de verdad las tapó.
#[cfg(unix)]
pub fn tapadas_por_el_envoltorio(reglas: &super::ReglasDeFicheros) -> Vec<TapadaPorElEnvoltorio> {
    use std::os::unix::fs::MetadataExt;
    las_tapadas(&plan_del_disco(reglas))
        .into_iter()
        .filter_map(|carpeta| {
            let dispositivo_de_fuera = std::fs::metadata(&carpeta).ok()?.dev();
            Some(TapadaPorElEnvoltorio {
                carpeta,
                dispositivo_de_fuera,
            })
        })
        .collect()
}

/// Fuera de Unix no se tapa nada.
#[cfg(not(unix))]
pub fn tapadas_por_el_envoltorio(_: &super::ReglasDeFicheros) -> Vec<TapadaPorElEnvoltorio> {
    Vec::new()
}

/// Prepara los montajes del código aislado y comprueba que quedan como deben. Sin envoltorio que
/// los haga (el de fábrica), en un espacio de montaje nuevo del proceso que llama: deja todo de
/// solo lectura (`solo_lectura`), tapa las carpetas de `reglas` con lo que necesita vuelto a
/// montar, abre a escritura lo que se puede escribir y vuelve a entrar en `carpeta`, la de
/// trabajo. Con bwrap, que ya lo hizo, comprueba que las carpetas que tenía que tapar lo están.
/// En los dos casos comprueba después que lo que no se puede escribir es de solo lectura. No toca
/// el espacio de montaje del equipo. Devuelve las carpetas que de verdad quedan tapadas, todas
/// canónicas.
///
/// Si no se pudo montar, el error; si se montó pero algo no quedó de solo lectura, las tapadas y,
/// aparte, ese fallo ([`Tapado`]), para que quien llama decida si lanza la orden igualmente.
#[cfg(target_os = "linux")]
pub fn tapar(
    reglas: &super::ReglasDeFicheros,
    carpeta: &Path,
) -> Result<Tapado, super::FalloDelAislamiento> {
    let tapadas = montar(reglas, carpeta)?;
    let escribibles = super::solo_lectura::Escribibles::del_disco(reglas.escritura(), &tapadas);
    Ok(Tapado {
        sin_solo_lectura: super::solo_lectura::comprobar(&escribibles).err(),
        sockets_a_la_vista: super::sockets::sin_tapar(&super::sockets::las_que_hay(), &tapadas),
        tapadas,
    })
}

/// Lo que quedó al tapar: las carpetas que de verdad quedan tapadas, canónicas; si algo de lo
/// que la orden no puede escribir no quedó de solo lectura, por qué; y las carpetas de los sockets
/// del equipo que siguen a la vista porque ninguna tapada las cubre
/// (`sockets::CARPETAS_DE_LOS_SOCKETS`, con una lista propia de `carpetas_tapadas`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tapado {
    pub tapadas: Vec<PathBuf>,
    pub sin_solo_lectura: Option<super::FalloDelAislamiento>,
    pub sockets_a_la_vista: Vec<PathBuf>,
}

impl From<Vec<PathBuf>> for Tapado {
    /// Esas carpetas tapadas, todo lo demás de solo lectura y ninguna de los sockets a la vista.
    fn from(tapadas: Vec<PathBuf>) -> Self {
        Self {
            tapadas,
            ..Self::default()
        }
    }
}

/// Lo de [`tapar`] sin la comprobación final.
#[cfg(target_os = "linux")]
fn montar(
    reglas: &super::ReglasDeFicheros,
    carpeta: &Path,
) -> Result<Vec<PathBuf>, super::FalloDelAislamiento> {
    use std::os::unix::fs::MetadataExt;
    let mut tapadas = Vec::new();
    for tapada in reglas.tapadas_por_el_envoltorio() {
        let dentro = std::fs::metadata(&tapada.carpeta)
            .ok()
            .map(|datos| datos.dev());
        if !la_tapo_el_envoltorio(tapada, dentro) {
            return Err(super::FalloDelAislamiento::NoLaTapoElEnvoltorio {
                carpeta: tapada.carpeta.clone(),
            });
        }
        tapadas.push(tapada.carpeta.clone());
    }
    if reglas.montajes_por_el_envoltorio() {
        return Ok(tapadas);
    }
    let plan = plan_del_disco(reglas);
    let escritura = super::solo_lectura::las_que_se_montan(
        &super::solo_lectura::Escribibles::del_disco(reglas.escritura(), &[]).escritura,
    );
    con_montajes::hacer(&plan, carpeta, reglas.tamano_de_las_tapadas(), &escritura)?;
    tapadas.extend(las_tapadas(&plan));
    Ok(tapadas)
}

#[cfg(target_os = "linux")]
mod con_montajes {
    use super::super::{solo_lectura, FalloDelAislamiento};
    use super::Montaje;
    use nix::fcntl::OFlag;
    use nix::mount::{mount, MsFlags};
    use nix::sched::{unshare, CloneFlags};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    /// El tipo del sistema de ficheros vacío que tapa, en memoria.
    const SISTEMA_VACIO: &str = "tmpfs";
    /// Donde el núcleo da acceso a lo que el proceso tiene abierto, por número.
    const DESCRIPTORES_PROPIOS: &str = "/proc/self/fd";

    /// Todo de solo lectura, las tapadas tapadas, lo conservado en su sitio y `escritura`
    /// (canónicas) de lectura y escritura, en ese orden: un montaje nuevo hereda si es de solo
    /// lectura del que copia, así que lo de escritura va al final.
    pub(super) fn hacer(
        plan: &[Montaje],
        carpeta: &Path,
        tamano: Option<u64>,
        escritura: &[std::path::PathBuf],
    ) -> Result<(), FalloDelAislamiento> {
        unshare(CloneFlags::CLONE_NEWNS)
            .map_err(|causa| FalloDelAislamiento::SinEspacioDeMontaje(causa.to_string()))?;
        // Que nada de lo que se monte aquí llegue al espacio del equipo, compartido o no.
        mount(
            None::<&str>,
            "/",
            None::<&str>,
            MsFlags::MS_REC | MsFlags::MS_PRIVATE,
            None::<&str>,
        )
        .map_err(|causa| FalloDelAislamiento::SinEspacioDeMontaje(causa.to_string()))?;
        // Lo que se conserva se abre antes de tapar, cuando todavía se ve.
        let abiertas = plan
            .iter()
            .filter_map(|paso| match paso {
                Montaje::Conservar(ruta) => Some(abrir(ruta).map(|abierta| (ruta, abierta))),
                Montaje::Tapar(_) => None,
            })
            .collect::<Result<Vec<_>, _>>()?;
        solo_lectura::con_montajes::de_solo_lectura(&solo_lectura::montajes_que_se_ven()?);
        for paso in plan {
            if let Montaje::Tapar(tapada) = paso {
                tapar_una(tapada, &super::opciones_del_vacio(tamano))?;
            }
        }
        for (ruta, abierta) in &abiertas {
            conservar(ruta, abierta)?;
        }
        solo_lectura::con_montajes::de_escritura(escritura)?;
        std::env::set_current_dir(carpeta).map_err(|causa| FalloDelAislamiento::NoSeConservo {
            ruta: carpeta.to_path_buf(),
            causa: causa.to_string(),
        })
    }

    /// Abre `ruta` solo para nombrarla (`O_PATH`): sin leerla, así que vale también para un
    /// fichero sin permiso de lectura o una tubería, que con una apertura normal esperaría.
    fn abrir(ruta: &Path) -> Result<File, FalloDelAislamiento> {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(OFlag::O_PATH.bits())
            .open(ruta)
            .map_err(|causa| FalloDelAislamiento::NoSeConservo {
                ruta: ruta.to_path_buf(),
                causa: causa.to_string(),
            })
    }

    fn tapar_una(tapada: &Path, opciones: &str) -> Result<(), FalloDelAislamiento> {
        mount(
            Some(SISTEMA_VACIO),
            tapada,
            Some(SISTEMA_VACIO),
            MsFlags::MS_NOSUID | MsFlags::MS_NODEV,
            Some(opciones),
        )
        .map_err(|causa| FalloDelAislamiento::NoSeTapo {
            carpeta: tapada.to_path_buf(),
            causa: causa.to_string(),
        })
    }

    /// Crea en la tapada el sitio de `ruta` y monta encima lo que había fuera, abierto en
    /// `abierta`.
    fn conservar(ruta: &Path, abierta: &File) -> Result<(), FalloDelAislamiento> {
        let fallo = |causa: &dyn std::fmt::Display| FalloDelAislamiento::NoSeConservo {
            ruta: ruta.to_path_buf(),
            causa: causa.to_string(),
        };
        let es_carpeta = abierta.metadata().map_err(|c| fallo(&c))?.is_dir();
        if es_carpeta {
            std::fs::create_dir_all(ruta).map_err(|c| fallo(&c))?;
        } else {
            if let Some(padre) = ruta.parent() {
                std::fs::create_dir_all(padre).map_err(|c| fallo(&c))?;
            }
            File::create(ruta).map_err(|c| fallo(&c))?;
        }
        let origen = format!("{DESCRIPTORES_PROPIOS}/{}", abierta.as_raw_fd());
        mount(
            Some(origen.as_str()),
            ruta,
            None::<&str>,
            MsFlags::MS_BIND | MsFlags::MS_REC,
            None::<&str>,
        )
        .map_err(|c| fallo(&c))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn rutas(textos: &[&str]) -> Vec<PathBuf> {
        textos.iter().map(PathBuf::from).collect()
    }

    /// Se tapa cada carpeta una vez, sin las que caen dentro de otra.
    #[test]
    fn cada_tapada_va_una_vez_y_sin_las_de_dentro() {
        let plan = plan_de_tapas(&rutas(&["/tmp", "/run", "/run", "/run/user"]), &[]);
        assert_eq!(
            plan,
            vec![Montaje::Tapar("/run".into()), Montaje::Tapar("/tmp".into())]
        );
    }

    /// Lo necesario que cae dentro de una tapada se conserva, sin lo que ya va dentro de otra
    /// conservada; lo de fuera, la tapada misma y lo que la contiene, no.
    #[test]
    fn se_conserva_solo_lo_necesario_de_dentro_de_las_tapadas() {
        let plan = plan_de_tapas(
            &rutas(&["/run", "/tmp"]),
            &rutas(&[
                "/usr",
                "/tmp/tanda/trabajo",
                "/tmp/tanda",
                "/tmp",
                "/",
                "/run/x",
                "/tmpx/y",
            ]),
        );
        assert_eq!(
            plan,
            vec![
                Montaje::Tapar("/run".into()),
                Montaje::Tapar("/tmp".into()),
                Montaje::Conservar("/run/x".into()),
                Montaje::Conservar("/tmp/tanda".into()),
            ]
        );
    }

    /// Las opciones de bwrap tapan primero y después conservan cada ruta en su sitio.
    #[test]
    fn las_opciones_de_bwrap_tapan_y_conservan() {
        let plan = vec![
            Montaje::Tapar("/tmp".into()),
            Montaje::Conservar("/tmp/a b".into()),
        ];
        assert_eq!(
            opciones_de_bwrap(&plan, None, &[PathBuf::from("/tmp/a b")]),
            [
                "--unshare-pid",
                "--unshare-ipc",
                "--proc",
                "/proc",
                "--remount-ro",
                "/proc",
                "--tmpfs",
                "/tmp",
                "--bind",
                "/tmp/a b",
                "/tmp/a b"
            ]
        );
    }

    /// Lo que se escribe y no cae en una tapada se monta de escritura antes de tapar; lo
    /// conservado solo para leer, de solo lectura.
    #[test]
    fn las_opciones_de_bwrap_abren_a_escritura_solo_lo_que_se_escribe() {
        let plan = vec![
            Montaje::Tapar("/tmp".into()),
            Montaje::Conservar("/tmp/herramienta".into()),
            Montaje::Conservar("/tmp/cache".into()),
        ];
        let escritura = [
            PathBuf::from("/home/u/trabajo"),
            PathBuf::from("/tmp/cache"),
        ];
        assert_eq!(
            opciones_de_bwrap(&plan, None, &escritura)[OPCIONES_DE_PROCESOS_DE_BWRAP.len()..],
            [
                "--bind",
                "/home/u/trabajo",
                "/home/u/trabajo",
                "--tmpfs",
                "/tmp",
                "--ro-bind",
                "/tmp/herramienta",
                "/tmp/herramienta",
                "--bind",
                "/tmp/cache",
                "/tmp/cache"
            ]
        );
    }

    /// La marca pone siempre los espacios de procesos e IPC propios, con su `/proc`, también sin
    /// nada que tapar, y con un tamaño, cada tapada lo lleva delante.
    #[test]
    fn las_opciones_de_bwrap_dan_un_espacio_de_procesos_y_el_tamano_de_cada_tapada() {
        assert_eq!(
            opciones_de_bwrap(&[], Some(4096), &[]),
            OPCIONES_DE_PROCESOS_DE_BWRAP
        );
        let plan = vec![Montaje::Tapar("/run".into()), Montaje::Tapar("/tmp".into())];
        assert_eq!(
            opciones_de_bwrap(&plan, Some(4096), &[])[OPCIONES_DE_PROCESOS_DE_BWRAP.len()..],
            ["--size", "4096", "--tmpfs", "/run", "--size", "4096", "--tmpfs", "/tmp"]
        );
    }

    #[test]
    fn el_vacio_lleva_su_tamano_si_lo_hay() {
        assert_eq!(opciones_del_vacio(None), "mode=0755");
        assert_eq!(opciones_del_vacio(Some(512)), "mode=0755,size=512");
    }

    /// Una tapada que es un enlace, como `/var/run` hacia `/run`, se tapa donde apunta, que es lo
    /// que ve el núcleo, y una sola vez aunque se nombre por los dos caminos.
    #[cfg(unix)]
    #[test]
    fn la_tapada_que_es_un_enlace_se_tapa_donde_apunta() {
        let raiz = tempfile::tempdir().unwrap();
        let de_verdad = raiz.path().join("run");
        std::fs::create_dir(&de_verdad).unwrap();
        let enlace = raiz.path().join("var-run");
        std::os::unix::fs::symlink(&de_verdad, &enlace).unwrap();
        let reglas = super::super::ReglasDeFicheros::default()
            .con_tapadas(vec![enlace.clone(), de_verdad.clone()]);

        let plan = plan_del_disco(&reglas);

        assert_eq!(
            plan,
            vec![Montaje::Tapar(std::fs::canonicalize(&de_verdad).unwrap())]
        );
    }

    /// Se escribe en cada tapada salvo en la que lleva dentro algo solo para leer; lo de leer que
    /// está también bajo escritura, o fuera de las tapadas, no cuenta.
    #[test]
    fn se_escribe_en_las_tapadas_sin_nada_de_solo_leer_dentro() {
        let escribibles = tapadas_que_se_escriben(
            &rutas(&["/run", "/tmp", "/dev/shm", "/var/tmp"]),
            &rutas(&["/usr", "/tmp/herramienta", "/var/tmp/trabajo/x", "/run"]),
            &rutas(&["/var/tmp/trabajo"]),
        );
        assert_eq!(escribibles, rutas(&["/run", "/dev/shm", "/var/tmp"]));
    }

    /// La carpeta que tenía que tapar el envoltorio lo está si dentro se ve otro dispositivo; si se
    /// ve el mismo, o no se ve, no.
    #[test]
    fn tapada_por_el_envoltorio_es_la_que_cambia_de_dispositivo() {
        let tapada = TapadaPorElEnvoltorio {
            carpeta: "/tmp".into(),
            dispositivo_de_fuera: 7,
        };
        assert!(la_tapo_el_envoltorio(&tapada, Some(8)));
        assert!(!la_tapo_el_envoltorio(&tapada, Some(7)));
        assert!(!la_tapo_el_envoltorio(&tapada, None));
    }

    /// Para el envoltorio, las tapadas que existen, canónicas y con su dispositivo de fuera.
    #[cfg(unix)]
    #[test]
    fn las_tapadas_por_el_envoltorio_llevan_su_dispositivo() {
        use std::os::unix::fs::MetadataExt;
        let tapada = tempfile::tempdir().unwrap();
        let reglas = super::super::ReglasDeFicheros::default()
            .con_tapadas(vec![tapada.path().into(), tapada.path().join("no-existe")]);

        let canonica = std::fs::canonicalize(tapada.path()).unwrap();
        assert_eq!(
            tapadas_por_el_envoltorio(&reglas),
            vec![TapadaPorElEnvoltorio {
                dispositivo_de_fuera: std::fs::metadata(&canonica).unwrap().dev(),
                carpeta: canonica,
            }]
        );
    }

    /// Del disco: la tapada que no existe se salta, y las rutas salen canónicas.
    #[test]
    fn el_plan_del_disco_salta_lo_que_no_existe() {
        let tapada = tempfile::tempdir().unwrap();
        let dentro = tapada.path().join("trabajo");
        std::fs::create_dir(&dentro).unwrap();
        let reglas = super::super::ReglasDeFicheros::nuevas(vec![], vec![dentro.clone()])
            .con_tapadas(vec![tapada.path().into(), tapada.path().join("no-existe")]);

        let plan = plan_del_disco(&reglas);

        let canonica = std::fs::canonicalize(tapada.path()).unwrap();
        assert_eq!(
            plan,
            vec![
                Montaje::Tapar(canonica.clone()),
                Montaje::Conservar(canonica.join("trabajo")),
            ]
        );
    }

    /// Los ficheros de los antepasados no se conservan dentro de una tapada ni le quitan la
    /// escritura: si la tapa los cubre, la orden no los ve, y tampoco nada que los haga buscar.
    #[test]
    fn los_ficheros_de_los_antepasados_no_se_conservan_en_las_tapadas() {
        let tapada = tempfile::tempdir().unwrap();
        let copia = tapada.path().join("copia");
        std::fs::create_dir(&copia).unwrap();
        let manifiesto = tapada.path().join("Cargo.toml");
        std::fs::write(&manifiesto, "").unwrap();
        let reglas = super::super::ReglasDeFicheros::nuevas(vec![], vec![copia.clone()])
            .con_tapadas(vec![tapada.path().into()])
            .con_ficheros_de_los_antepasados(vec![manifiesto]);

        let canonica = std::fs::canonicalize(tapada.path()).unwrap();
        assert_eq!(
            plan_del_disco(&reglas),
            vec![
                Montaje::Tapar(canonica.clone()),
                Montaje::Conservar(canonica.join("copia")),
            ]
        );
        assert_eq!(
            escritura_en_las_tapadas(std::slice::from_ref(&canonica), &reglas),
            vec![canonica]
        );
    }
}
