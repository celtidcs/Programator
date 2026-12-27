//! Los procesos y los recursos del código del modelo aislado en Linux, de verdad: corre en un
//! espacio de procesos propio, con su `/proc`, así que no ve los procesos de fuera (ni su línea de
//! órdenes) ni les puede mandar señales; y tiene topes de memoria, de procesos y del tamaño de las
//! carpetas tapadas, como el Job de Windows.
//!
//! Se prueba con los dos envoltorios que usa Programator en Linux, cada uno solo donde el sistema
//! lo deja usar: el de fábrica (`unshare`), que Ubuntu 24.04 y posteriores no dejan usar a los
//! usuarios normales, y `bwrap` con su marca, tal como venía en el ejemplo de la configuración
//! antes de llevar `--unshare-pid`: la marca tiene que bastar. Un envoltorio que no da un espacio
//! de procesos propio no lanza la orden.

#![cfg(target_os = "linux")]

use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::comprobacion::local::{entornos, prefijo_de_aislamiento};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);

/// Lo que dice el ayudante cuando no lanza la orden.
const NO_LA_LANZO: &str = "no pudo aislar la orden, y no la lanzó";

/// Lo que escribe la orden al terminar: si falta, no llegó a correr.
const FIN: &str = "FIN_DE_LA_ORDEN";

/// La opción oculta del vigía de cada orden, que corre fuera del aislamiento: si el código ve su
/// línea de órdenes, ve los procesos de fuera.
const OPCION_DEL_VIGIA: &str = "--vigilar-orden";

/// Los bytes de un MiB.
const BYTES_POR_MIB: u64 = 1024 * 1024;

/// El `unshare` de fábrica de antes, sin espacio de procesos propio.
const UNSHARE_SIN_ESPACIO_DE_PROCESOS: [&str; 9] = [
    "unshare",
    "--user",
    "--map-root-user",
    "--net",
    "--",
    "sh",
    "-c",
    r#"ip link set lo up && ip route add default dev lo && exec "$@""#,
    "envoltorio",
];

/// El envoltorio con bwrap como en el ejemplo de la configuración: el espacio de procesos lo pone
/// la marca.
fn envoltorio_bwrap() -> Vec<String> {
    [
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        MARCADOR_TAPAS_DE_BWRAP,
        "--",
    ]
    .map(String::from)
    .to_vec()
}

/// Si `orden` funciona aquí con `true` detrás.
fn funciona(orden: &[&str]) -> bool {
    Command::new(orden[0])
        .args(&orden[1..])
        .arg("true")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success())
}

/// Si el sistema deja a los usuarios normales usar `unshare` como el envoltorio de fábrica.
fn unshare_funciona() -> bool {
    funciona(&["unshare", "--user", "--map-root-user", "--net", "--"])
}

/// Los envoltorios que se pueden usar aquí: el de fábrica y el de bwrap con su marca.
fn envoltorios_disponibles() -> Vec<Vec<String>> {
    let mut disponibles = Vec::new();
    if unshare_funciona() {
        disponibles.push(ComprobacionLocal::default().envoltorio);
    }
    if funciona(&[
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--",
    ]) {
        disponibles.push(envoltorio_bwrap());
    }
    disponibles
}

/// Si el núcleo trae Landlock activo en la versión que pide Programator (la 3, Linux 6.2).
fn nucleo_con_landlock() -> bool {
    let modulos = std::fs::read_to_string("/sys/kernel/security/lsm").unwrap_or_default();
    let version = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let mut partes = version
        .trim()
        .split(['.', '-'])
        .map(|parte| parte.parse::<u32>().unwrap_or(0));
    let actual = (partes.next().unwrap_or(0), partes.next().unwrap_or(0));
    modulos.split(',').any(|modulo| modulo.trim() == "landlock") && actual >= (6, 2)
}

/// Lanza `guion` con `sh -c`, aislado como las órdenes del banco con `config`, y con el entorno que
/// compone el banco.
fn lanzar(
    config: &ComprobacionLocal,
    guion: &str,
    trabajo: &Path,
    cache: &Path,
) -> DesenlaceDeOrden {
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let mut lanzador = LanzadorLocal::para(config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let mut argumentos = prefijo_de_aislamiento(config, &lanzador, cache, &sistema)
        .unwrap()
        .para(trabajo);
    argumentos.extend(["sh".to_string(), "-c".to_string(), guion.to_string()]);
    let entorno = entornos(config, cache, 9, &sistema).del_codigo;
    lanzador.lanzar(&argumentos, trabajo, &entorno, TOPE)
}

fn config_con(envoltorio: Vec<String>) -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio,
        // Cambio de contrato de la 1.7.0: estas pruebas esperan que no se lance si falta
        // una capa, lo que ahora solo pasa exigiendo el aislamiento completo.
        exigir_aislamiento_completo: true,
        ..ComprobacionLocal::default()
    }
}

/// La salida de una orden que corrió hasta el final.
fn salida_entera(desenlace: &DesenlaceDeOrden) -> String {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } if salida.contains(FIN) => format!("{salida}{errores}"),
        otro => panic!("la orden no corrió entera: {otro:?}"),
    }
}

/// Un proceso de fuera, del mismo usuario, que vive mientras dure la prueba.
struct DeFuera(std::process::Child);

impl DeFuera {
    fn lanzar() -> Self {
        Self(Command::new("sleep").arg("300").spawn().unwrap())
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn sigue_vivo(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for DeFuera {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Con cada envoltorio que se puede usar aquí, el código no ve en `/proc` un proceso de fuera ni la
/// línea de órdenes del vigía, y no le alcanza una señal: el proceso sigue vivo. Con Landlock en
/// la versión 6 o posterior, la señal ya la cortaba su ámbito; el espacio de procesos la corta con
/// cualquier versión.
#[test]
fn el_codigo_aislado_no_ve_ni_alcanza_los_procesos_de_fuera() {
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut de_fuera = DeFuera::lanzar();
        let guion = format!(
            // Las marcas van partidas en el guion, que también sale en la línea de órdenes que se
            // lee: así solo aparecen enteras si la orden las escribe.
            "if [ -e /proc/{pid} ]; then echo VE_EL_\"\"PROCESO; fi; \
             if kill -TERM {pid} 2>/dev/null; then echo LO_\"\"ALCANZA; fi; \
             cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' ' '; echo; echo {FIN}",
            pid = de_fuera.pid()
        );

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        std::thread::sleep(Duration::from_millis(200));
        assert!(de_fuera.sigue_vivo(), "{envoltorio:?}: {desenlace:?}");
        if !nucleo_con_landlock() {
            assert!(
                format!("{desenlace:?}").contains(NO_LA_LANZO),
                "{desenlace:?}"
            );
            continue;
        }
        let texto = salida_entera(&desenlace);
        assert!(texto.contains(FIN), "{envoltorio:?}: no corrió: {texto}");
        assert!(!texto.contains("VE_EL_PROCESO"), "{envoltorio:?}: {texto}");
        assert!(!texto.contains("LO_ALCANZA"), "{envoltorio:?}: {texto}");
        assert!(!texto.contains(OPCION_DEL_VIGIA), "{envoltorio:?}: {texto}");
    }
}

/// Un envoltorio que no da al código un espacio de procesos propio, o que se lo da sin su `/proc`,
/// no lanza la orden, y se dice por qué. Solo donde se puede usar `unshare`.
#[test]
fn sin_espacio_de_procesos_propio_con_su_proc_la_orden_no_se_lanza() {
    if !unshare_funciona() {
        eprintln!("este sistema no deja usar unshare a los usuarios normales: no se prueba");
        return;
    }
    let sin_espacio: Vec<String> = UNSHARE_SIN_ESPACIO_DE_PROCESOS.map(String::from).to_vec();
    let mut sin_su_proc = sin_espacio.clone();
    sin_su_proc.splice(4..4, ["--pid".to_string(), "--fork".to_string()]);
    for envoltorio in [sin_espacio, sin_su_proc] {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &format!("echo x > marca; echo {FIN}"),
            trabajo.path(),
            cache.path(),
        );

        assert!(
            !trabajo.path().join("marca").exists(),
            "{envoltorio:?}: {desenlace:?}"
        );
        let DesenlaceDeOrden::Terminada {
            exito: false,
            errores,
            ..
        } = &desenlace
        else {
            panic!("{envoltorio:?}: {desenlace:?}");
        };
        assert!(errores.contains(NO_LA_LANZO), "{errores}");
        assert!(errores.contains("procesos"), "{errores}");
    }
}

/// El valor de un límite de `/proc/self/limits` («Max data size», «Max processes»), o `None` si es
/// «unlimited» o no está.
fn limite(limites: &str, nombre: &str) -> Option<u64> {
    let linea = limites.lines().find(|linea| linea.starts_with(nombre))?;
    linea[nombre.len()..]
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// El tamaño en bytes del sistema de ficheros de `carpeta` según `df`, desde la salida de
/// `df -B1 --output=size`.
fn tamano_de_df(salida: &str) -> Option<u64> {
    salida
        .lines()
        .filter_map(|linea| linea.trim().parse().ok())
        .next()
}

/// El código aislado tiene un tope de memoria por proceso (el de `memoria_maxima_mib`), y las
/// carpetas tapadas tienen un tamaño máximo menor que las de fuera: lo que escribe ahí no puede
/// comerse la memoria del equipo. Con grupo de control, como aquí, el tope de procesos no es
/// `RLIMIT_NPROC`: queda el de fuera, y el del conjunto va en el grupo
/// (`tests/topes_del_conjunto_linux.rs`, que prueba también el caso sin grupo).
#[test]
fn el_codigo_aislado_tiene_topes_de_memoria_procesos_y_tapadas() {
    let fuera = std::fs::read_to_string("/proc/self/limits").unwrap();
    let procesos_fuera = limite(&fuera, "Max processes").unwrap_or(u64::MAX);
    let shm_fuera = Command::new("df")
        .args(["-B1", "--output=size", "/dev/shm"])
        .output()
        .map(|salida| tamano_de_df(&String::from_utf8_lossy(&salida.stdout)))
        .ok()
        .flatten()
        .unwrap();
    for envoltorio in envoltorios_disponibles() {
        let config = config_con(envoltorio.clone());
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let guion = format!(
            "cat /proc/self/limits; echo TAPADA; df -B1 --output=size /dev/shm; echo {FIN}"
        );

        let desenlace = lanzar(&config, &guion, trabajo.path(), cache.path());

        if !nucleo_con_landlock() {
            assert!(
                format!("{desenlace:?}").contains(NO_LA_LANZO),
                "{desenlace:?}"
            );
            continue;
        }
        let texto = salida_entera(&desenlace);
        let (limites, tapada) = texto.split_once("TAPADA").unwrap();
        assert_eq!(
            limite(limites, "Max data size"),
            Some(config.memoria_maxima_mib * BYTES_POR_MIB),
            "{envoltorio:?}: {limites}"
        );
        assert_eq!(
            limite(limites, "Max processes").unwrap_or(u64::MAX),
            procesos_fuera,
            "{envoltorio:?}: {limites}"
        );
        assert_eq!(
            limite(limites, "Max file size"),
            Some(config.disco_maximo_mib * BYTES_POR_MIB),
            "{envoltorio:?}: {limites}"
        );
        let shm_dentro = tamano_de_df(tapada).unwrap();
        assert!(
            shm_dentro < shm_fuera,
            "{envoltorio:?}: {shm_dentro} y fuera {shm_fuera}"
        );
    }
}

/// Lo que intenta escribir el código en un fichero que borra y mantiene abierto: 200 MiB.
const ESCRITO_EN_EL_BORRADO_MIB: u64 = 200;
/// El tope de disco de esa prueba: 10 MiB.
const TOPE_DE_DISCO_MIB: u64 = 10;

/// Un fichero que el código borra y mantiene abierto ya no está en ninguna carpeta y no cuenta al
/// medirlas, pero no pasa del tope de disco: el ayudante pone ese tope a cada fichero
/// (`RLIMIT_FSIZE`), y la escritura de 200 MiB se corta a los 10.
#[test]
fn un_fichero_borrado_y_abierto_no_pasa_del_tope_de_disco() {
    if !nucleo_con_landlock() {
        eprintln!("sin Landlock: el código no se lanza con el aislamiento completo");
        return;
    }
    for envoltorio in envoltorios_disponibles() {
        let config = ComprobacionLocal {
            disco_maximo_mib: TOPE_DE_DISCO_MIB,
            ..config_con(envoltorio.clone())
        };
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let bytes = ESCRITO_EN_EL_BORRADO_MIB * BYTES_POR_MIB;
        let guion = format!(
            "exec 3>borrado; rm borrado; head -c {bytes} /dev/zero >&3; echo ESTADO=$?; \
             echo ESCRITO=$(stat -L -c %s /proc/self/fd/3); echo {FIN}"
        );

        let texto = salida_entera(&lanzar(&config, &guion, trabajo.path(), cache.path()));

        let escrito: u64 = texto
            .lines()
            .find_map(|linea| linea.strip_prefix("ESCRITO="))
            .and_then(|valor| valor.trim().parse().ok())
            .unwrap_or_else(|| panic!("{envoltorio:?}: {texto}"));
        assert!(!texto.contains("ESTADO=0"), "{envoltorio:?}: {texto}");
        assert!(
            escrito <= TOPE_DE_DISCO_MIB * BYTES_POR_MIB,
            "{envoltorio:?}: {escrito} bytes"
        );
    }
}
