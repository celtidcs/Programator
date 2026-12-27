//! Los topes del código del modelo aislado en Linux para todos sus procesos juntos, de verdad: la
//! memoria (`memoria_maxima_mib`) y las tareas (`hilos_maximos`) del conjunto, en un grupo de
//! control de systemd, donde el sistema lo delega al usuario.
//!
//! Con un tope de memoria de cada proceso, cuatro procesos de 200 MiB cabían con un tope de 256 MiB;
//! y un tope de hilos con `RLIMIT_NPROC` puesto fuera del espacio de usuarios del código contaba en
//! el de tu usuario y hacía fallar tus programas. Donde no hay delegación (sin el gestor de usuario
//! de systemd), el de memoria del conjunto no se pone y se avisa; el de tareas lo pone el ayudante
//! con `RLIMIT_NPROC` dentro del espacio de usuarios del código, donde solo cuentan sus tareas.
//!
//! Se prueba con los dos envoltorios que usa Programator en Linux, cada uno solo donde el sistema
//! lo deja usar.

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
const TOPE: Duration = Duration::from_secs(90);

/// Lo que escribe la orden al terminar: si falta, no llegó a correr entera.
const FIN: &str = "FIN_DE_LA_ORDEN";

/// Lo que escribe cada proceso que llegó a tener su memoria.
const MEMORIA_CONSEGUIDA: &str = "MEM_OK";
/// Lo que escribe la orden al empezar: sin ello, que no cupieran no probaría nada, porque la orden
/// podría no haberse lanzado.
const EMPEZADA: &str = "ORDEN_EMPEZADA";

/// El tope de memoria de estas pruebas, en MiB: caben uno o dos procesos de [`MIB_POR_PROCESO`],
/// no cuatro.
const MEMORIA_DE_LA_PRUEBA_MIB: u64 = 256;

/// Lo que ocupa cada proceso de la prueba de memoria, en MiB: menos que el tope, que con un tope
/// de cada proceso lo dejaría pasar.
const MIB_POR_PROCESO: u64 = 200;

/// Cuántos procesos de [`MIB_POR_PROCESO`] lanza la prueba de memoria.
const PROCESOS_DE_MEMORIA: usize = 4;

/// El tope de tareas de la prueba de tareas, y cuántas intenta lanzar: el doble.
const TAREAS_DE_LA_PRUEBA: u64 = 30;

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

/// Los envoltorios que se pueden usar aquí: el de fábrica y el de bwrap con su marca.
fn envoltorios_disponibles() -> Vec<Vec<String>> {
    let mut disponibles = Vec::new();
    if funciona(&["unshare", "--user", "--map-root-user", "--net", "--"]) {
        disponibles.push(ComprobacionLocal::default().envoltorio);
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
    if funciona(&bwrap) {
        let mut envoltorio: Vec<String> = bwrap[..7].iter().map(|a| a.to_string()).collect();
        envoltorio.extend([MARCADOR_TAPAS_DE_BWRAP.to_string(), "--".to_string()]);
        disponibles.push(envoltorio);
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

/// Si este sistema delega al usuario un grupo de control con topes de memoria y de tareas: lo que
/// hace falta para que haya topes del conjunto.
fn hay_grupo_de_control() -> bool {
    funciona(&[
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        "--expand-environment=no",
        "--property=TasksMax=5",
        "--property=MemoryMax=64M",
        "--",
    ])
}

fn config_con(envoltorio: Vec<String>) -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio,
        // Cambio de contrato de la 1.7.0: estas pruebas esperan que no se lance si falta
        // una capa, lo que ahora solo pasa exigiendo el aislamiento completo.
        exigir_aislamiento_completo: true,
        memoria_maxima_mib: MEMORIA_DE_LA_PRUEBA_MIB,
        hilos_maximos: TAREAS_DE_LA_PRUEBA,
        ..ComprobacionLocal::default()
    }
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

/// La salida y los errores de una orden, terminada o no.
fn texto(desenlace: &DesenlaceDeOrden) -> String {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => format!("{salida}{errores}"),
        otro => format!("{otro:?}"),
    }
}

/// Dentro del grupo de control, la orden llega tal cual: systemd-run no cambia sus `$` (sin
/// `--expand-environment=no`, cambiaría `$X` por el valor de X en su entorno, aquí vacío).
#[test]
fn la_orden_llega_al_grupo_con_sus_dolares_tal_cual() {
    if !nucleo_con_landlock() || !hay_grupo_de_control() {
        eprintln!("sin Landlock o sin grupo de control: no se prueba");
        return;
    }
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let guion = format!("X=dentro; echo \"valor=$X ${{X}}\"; echo {FIN}");

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let visto = texto(&desenlace);
        assert!(
            visto.contains("valor=dentro dentro"),
            "{envoltorio:?}: {visto}"
        );
    }
}

/// Con un tope de memoria de 256 MiB, cuatro procesos de 200 MiB no caben juntos: el tope es del
/// conjunto, no de cada uno.
#[test]
fn la_memoria_tiene_un_tope_para_todos_los_procesos_juntos() {
    if !nucleo_con_landlock() {
        eprintln!("sin Landlock no se lanza nada: no se prueba");
        return;
    }
    if !hay_grupo_de_control() {
        eprintln!("este sistema no delega grupos de control al usuario: no hay tope del conjunto");
        return;
    }
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // Cada proceso llena su memoria página a página, para que cuente de verdad, y espera a
        // que los demás la tengan también.
        let uno = format!(
            "python3 -c \"import time; b = bytearray({MIB_POR_PROCESO} * 1048576); \
             b[::4096] = b'x' * len(b[::4096]); time.sleep(3); print('{MEMORIA_CONSEGUIDA}')\""
        );
        let guion = format!(
            "echo {EMPEZADA}; for i in $(seq {PROCESOS_DE_MEMORIA}); do {uno} & done; wait; echo {FIN}"
        );

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let visto = texto(&desenlace);
        eprintln!("{envoltorio:?}: {visto}");
        assert!(
            visto.contains(EMPEZADA),
            "{envoltorio:?}: no se lanzó: {visto}"
        );
        let conseguidos = visto.matches(MEMORIA_CONSEGUIDA).count();
        assert!(
            conseguidos < PROCESOS_DE_MEMORIA,
            "{envoltorio:?}: los {conseguidos} cupieron: {visto}"
        );
    }
}

/// Con un tope de 30 tareas, de 60 procesos que intenta lanzar el código no llegan a correr todos.
/// Con grupo de control, dentro no hay otro tope de procesos por usuario (`RLIMIT_NPROC`): es el
/// mismo que el de este proceso. Sin grupo, el tope es ese `RLIMIT_NPROC`, que pone el ayudante
/// dentro del espacio de usuarios del código, y no pasa de las 30.
#[test]
fn las_tareas_tienen_un_tope_del_conjunto_y_no_uno_por_usuario() {
    if !nucleo_con_landlock() {
        eprintln!("sin Landlock no se lanza nada: no se prueba");
        return;
    }
    let fuera = std::fs::read_to_string("/proc/self/limits").unwrap();
    let procesos_fuera = linea_de(&fuera, "Max processes");
    let grupo = hay_grupo_de_control();
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(trabajo.path().join("lanzar.py"), LANZAR_TAREAS).unwrap();
        let guion = format!(
            "grep 'Max processes' /proc/self/limits; python3 lanzar.py {}; echo {FIN}",
            TAREAS_DE_LA_PRUEBA * 2
        );

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let visto = texto(&desenlace);
        eprintln!("{envoltorio:?}: {visto}");
        if grupo {
            assert_eq!(
                linea_de(&visto, "Max processes"),
                procesos_fuera,
                "{envoltorio:?}: {visto}"
            );
        } else {
            let blando: u64 = linea_de(&visto, "Max processes")
                .and_then(|linea| linea.split(' ').nth(2).and_then(|n| n.parse().ok()))
                .unwrap_or(u64::MAX);
            assert!(blando <= TAREAS_DE_LA_PRUEBA, "{envoltorio:?}: {visto}");
        }
        let lanzados: u64 = visto
            .split("LANZADOS=")
            .nth(1)
            .and_then(|resto| resto.split_whitespace().next())
            .and_then(|numero| numero.parse().ok())
            .unwrap_or(u64::MAX);
        assert!(
            lanzados < TAREAS_DE_LA_PRUEBA,
            "{envoltorio:?}: se lanzaron {lanzados}: {visto}"
        );
    }
}

/// Lanza tantos `sleep` como diga su argumento, sin parar si alguno no se puede lanzar, dice
/// cuántos se lanzaron y los corta.
const LANZAR_TAREAS: &str = r#"
import subprocess, sys
hijos = []
for _ in range(int(sys.argv[1])):
    try:
        hijos.append(subprocess.Popen(["sleep", "5"]))
    except OSError:
        pass
print("LANZADOS=%d" % len(hijos))
for hijo in hijos:
    hijo.kill()
    hijo.wait()
"#;

/// La línea de `/proc/self/limits` que empieza por `nombre`, sin espacios de más.
fn linea_de(limites: &str, nombre: &str) -> Option<String> {
    limites
        .lines()
        .find(|linea| linea.trim_start().starts_with(nombre))
        .map(|linea| linea.split_whitespace().collect::<Vec<_>>().join(" "))
}
