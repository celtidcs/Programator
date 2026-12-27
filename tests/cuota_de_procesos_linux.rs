//! El código del modelo aislado en Linux no deja a tu usuario sin procesos: sus tareas cuentan en
//! la cuota de tu usuario (`RLIMIT_NPROC`), así que su tope de tareas no pasa de la mitad de lo que
//! esa cuota tiene libre al empezar: el del grupo de control o, sin grupo, el que se pone el
//! ayudante.
//!
//! Medido con `ulimit -u 628` y `hilos_maximos = 300`, con grupo: el código ocupaba 280 procesos y
//! fuera fallaban 141 de 450. Sin grupo, con `ulimit -u 831`: el código llegaba a 788 y fuera
//! fallaban los 300. Aquí la cuota se baja en este mismo proceso, que va solo en su fichero de
//! pruebas para no bajársela a las demás, y las dos pruebas van una tras otra.
//!
//! Hace falta Landlock y, para la primera, un grupo de control delegado al usuario (systemd); si no
//! los hay, la prueba lo dice y no exige nada.

#![cfg(target_os = "linux")]

use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::comprobacion::local::{entornos, prefijo_de_aislamiento};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// Las dos pruebas cambian la cuota de este proceso y llenan la mitad: van una tras otra.
static UNA_A_LA_VEZ: Mutex<()> = Mutex::new(());

/// Lo que se espera, como mucho, a que termine la orden.
const TOPE: Duration = Duration::from_secs(120);
/// Lo libre que se deja en la cuota de esta prueba: lo que el código podría llenar entero si su
/// tope fuera `hilos_maximos`.
const LIBRE_EN_LA_PRUEBA: u64 = 600;
/// El `hilos_maximos` de la prueba: tanto como lo libre, como el caso medido, donde el tope de
/// dentro casi llenaba la cuota.
const HILOS_DE_LA_PRUEBA: u64 = 600;
/// Los procesos que intenta lanzar el código: casi todo lo libre.
const PROCESOS_DENTRO: u64 = 580;
/// Los que se lanzan fuera mientras tanto: menos de la mitad de lo libre, que es lo que el código
/// debe dejar.
const PROCESOS_FUERA: usize = 250;
/// Lo que espera el lado de fuera a que el código haya lanzado los suyos.
const ESPERA_ANTES_DE_FUERA: Duration = Duration::from_secs(8);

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

/// Un envoltorio que se puede usar aquí: el de fábrica o, donde el sistema no deja a `unshare`
/// crear un espacio de usuarios (AppArmor con `apparmor_restrict_unprivileged_userns`), el de bwrap
/// con su marca.
fn envoltorio_disponible() -> Option<Vec<String>> {
    if funciona(&["unshare", "--user", "--map-root-user", "--net", "--"]) {
        return Some(ComprobacionLocal::default().envoltorio);
    }
    let bwrap = [
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--",
    ];
    funciona(&bwrap).then(|| {
        let mut envoltorio: Vec<String> = bwrap[..7].iter().map(|a| a.to_string()).collect();
        envoltorio.extend([MARCADOR_TAPAS_DE_BWRAP.to_string(), "--".to_string()]);
        envoltorio
    })
}

fn nucleo_con_landlock() -> bool {
    let modulos = std::fs::read_to_string("/sys/kernel/security/lsm").unwrap_or_default();
    modulos.split(',').any(|modulo| modulo.trim() == "landlock")
}

fn hay_grupo_de_control() -> bool {
    funciona(&[
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        "--expand-environment=no",
        "--property=TasksMax=5",
        "--",
    ])
}

/// Las tareas de los procesos de este usuario real, sumando el `Threads:` de cada
/// `/proc/<pid>/status` (proc_pid_status(5)).
fn tareas_de_mi_usuario() -> u64 {
    let real = |estado: &str| -> Option<u32> {
        estado
            .lines()
            .find_map(|linea| linea.strip_prefix("Uid:"))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let propio = real(&std::fs::read_to_string("/proc/self/status").unwrap()).unwrap();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entrada| std::fs::read_to_string(entrada.path().join("status")).ok())
        .filter(|estado| real(estado) == Some(propio))
        .filter_map(|estado| {
            estado
                .lines()
                .find_map(|linea| linea.strip_prefix("Threads:"))?
                .trim()
                .parse::<u64>()
                .ok()
        })
        .sum()
}

/// Lanza `n` procesos `sleep` fuera, sin aislar, y dice cuántos no se pudieron lanzar.
fn fallidos_fuera(n: usize) -> usize {
    let mut hijos = Vec::new();
    let mut fallidos = 0;
    for _ in 0..n {
        match Command::new("sleep").arg("3").spawn() {
            Ok(hijo) => hijos.push(hijo),
            Err(_) => fallidos += 1,
        }
    }
    for mut hijo in hijos {
        let _ = hijo.kill();
        let _ = hijo.wait();
    }
    fallidos
}

/// Lanza tantos `sleep` largos como diga su argumento, dice cuántos se lanzaron y espera.
const LANZAR_TAREAS: &str = r#"
import subprocess, sys
hijos = []
for _ in range(int(sys.argv[1])):
    try:
        hijos.append(subprocess.Popen(["sleep", "15"]))
    except OSError:
        pass
print("LANZADOS=%d" % len(hijos), flush=True)
for hijo in hijos:
    hijo.wait()
"#;

#[test]
fn el_codigo_no_agota_los_procesos_de_tu_usuario() {
    let _turno = UNA_A_LA_VEZ
        .lock()
        .unwrap_or_else(|envenenado| envenenado.into_inner());
    let envoltorio = envoltorio_disponible();
    if !nucleo_con_landlock() || !hay_grupo_de_control() || envoltorio.is_none() {
        eprintln!("sin Landlock, sin grupo de control delegado o sin envoltorio: no se prueba");
        return;
    }
    probar_con(ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        hilos_maximos: HILOS_DE_LA_PRUEBA,
        envoltorio: envoltorio.unwrap(),
        ..ComprobacionLocal::default()
    });
}

/// Lo mismo sin grupo de control (`grupo_de_control = []`, como donde el sistema no lo delega): el
/// tope de tareas lo pone el ayudante.
#[test]
fn sin_grupo_de_control_el_codigo_tampoco_agota_los_procesos_de_tu_usuario() {
    let _turno = UNA_A_LA_VEZ
        .lock()
        .unwrap_or_else(|envenenado| envenenado.into_inner());
    let envoltorio = envoltorio_disponible();
    if !nucleo_con_landlock() || envoltorio.is_none() {
        eprintln!("sin Landlock o sin envoltorio: no se prueba");
        return;
    }
    probar_con(ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        hilos_maximos: HILOS_DE_LA_PRUEBA,
        envoltorio: envoltorio.unwrap(),
        grupo_de_control: Vec::new(),
        ..ComprobacionLocal::default()
    });
}

/// Baja la cuota de este proceso a lo que usa más [`LIBRE_EN_LA_PRUEBA`] (sin pasar del tope duro
/// que dejó la otra prueba, que no se puede volver a subir), lanza el código con `config`
/// intentando [`PROCESOS_DENTRO`] y, mientras, [`PROCESOS_FUERA`] fuera: ninguno de los de fuera
/// puede fallar.
fn probar_con(config: ComprobacionLocal) {
    use nix::sys::resource::{getrlimit, setrlimit, Resource};
    let (_, duro) = getrlimit(Resource::RLIMIT_NPROC).unwrap();
    let tope = (tareas_de_mi_usuario() + LIBRE_EN_LA_PRUEBA).min(duro);
    setrlimit(Resource::RLIMIT_NPROC, tope, tope).unwrap();
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(trabajo.path().join("lanzar.py"), LANZAR_TAREAS).unwrap();
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let mut lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let mut argumentos = prefijo_de_aislamiento(&config, &lanzador, cache.path(), &sistema)
        .unwrap()
        .para(trabajo.path());
    argumentos.extend([
        "python3".to_string(),
        "lanzar.py".to_string(),
        PROCESOS_DENTRO.to_string(),
    ]);
    let entorno = entornos(&config, cache.path(), 9, &sistema).del_codigo;

    let fuera = std::thread::spawn(|| {
        std::thread::sleep(ESPERA_ANTES_DE_FUERA);
        fallidos_fuera(PROCESOS_FUERA)
    });
    let desenlace = lanzador.lanzar(&argumentos, trabajo.path(), &entorno, TOPE);
    let fallidos = fuera.join().unwrap();

    let visto = match &desenlace {
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => format!("{salida}{errores}"),
        otro => format!("{otro:?}"),
    };
    eprintln!("cuota {tope}; dentro: {visto}; fuera fallaron {fallidos} de {PROCESOS_FUERA}");
    assert!(
        visto.contains("LANZADOS="),
        "la orden no llegó a lanzar: {visto}"
    );
    assert_eq!(fallidos, 0, "dentro: {visto}");
}
