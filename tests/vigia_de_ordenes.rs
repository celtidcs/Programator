//! El vigía de las órdenes en Linux (`arbol_de_procesos::vigia`), con el ejecutable de verdad.
//!
//! Las pruebas de la biblioteca no corren dentro de Programator y lanzan las órdenes sin vigía;
//! estas lo piden con el `programator` que compila cargo, como hace `main`.

#![cfg(target_os = "linux")]

use programator::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// Lo que viven los procesos de prueba si nadie los mata: mucho más que cualquier espera de aquí.
const VIDA_S: u32 = 300;

/// Lo que se espera, como mucho, a que muera lo que tiene que morir.
const PLAZO_PARA_MORIR: Duration = Duration::from_secs(10);

fn con_vigia() {
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );
}

fn sh(guion: &str, fichero: &Path) -> Vec<String> {
    vec![
        "sh".into(),
        "-c".into(),
        guion.into(),
        fichero.display().to_string(),
    ]
}

fn ejecutar(orden: &[String], directorio: &Path, tope: Duration) -> DesenlaceDeOrden {
    con_vigia();
    ejecutar_con_tope(&orden[0], &orden[1..], directorio, tope)
}

fn pids_anotados(fichero: &Path) -> Vec<u32> {
    std::fs::read_to_string(fichero)
        .unwrap_or_default()
        .lines()
        .filter_map(|linea| linea.trim().parse().ok())
        .collect()
}

fn esperar_anotados(fichero: &Path, cuantos: usize) -> Vec<u32> {
    let limite = Instant::now() + PLAZO_PARA_MORIR;
    while pids_anotados(fichero).len() < cuantos && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(50));
    }
    pids_anotados(fichero)
}

/// Si el proceso existe y no es un zombi.
fn vive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let estado = stat[stat.rfind(')').map_or(0, |i| i + 1)..]
        .split_whitespace()
        .next()
        .unwrap_or("");
    estado != "Z"
}

/// Los de `pids` que siguen vivos tras `PLAZO_PARA_MORIR`; los mata, para no dejar nada.
fn vivos_al_final(pids: &[u32]) -> Vec<u32> {
    let limite = Instant::now() + PLAZO_PARA_MORIR;
    loop {
        let vivos: Vec<u32> = pids.iter().copied().filter(|p| vive(*p)).collect();
        if vivos.is_empty() || Instant::now() >= limite {
            for pid in &vivos {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
            return vivos;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Lo que se salía del grupo con `setsid` y se quedaba sin padre sobrevivía a la orden y le
/// retenía la salida hasta el tiempo máximo. Con el vigía, muere al terminar la orden, que vuelve
/// enseguida con su salida.
#[test]
fn un_huerfano_que_sale_del_grupo_muere_al_terminar_la_orden() {
    let carpeta = tempfile::tempdir().unwrap();
    let fichero = carpeta.path().join("fuera.pid");
    let orden = sh(
        &format!(
            "setsid sleep {VIDA_S} & echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0\"; echo hecho"
        ),
        &fichero,
    );
    let tope = Duration::from_secs(20);
    let inicio = Instant::now();

    let desenlace = ejecutar(&orden, carpeta.path(), tope);
    let tardo = inicio.elapsed();
    let vivos = vivos_al_final(&esperar_anotados(&fichero, 1));

    match &desenlace {
        DesenlaceDeOrden::Terminada { exito, salida, .. } => {
            assert!(exito, "{desenlace:?}");
            assert!(salida.contains("hecho"), "{desenlace:?}");
        }
        otro => panic!("{otro:?}"),
    }
    assert!(tardo < Duration::from_secs(10), "tardó {tardo:?}");
    assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el de fuera");
    assert!(vivos.is_empty(), "sigue vivo {vivos:?}");
}

/// Al cortar por tiempo una orden, muere también el que se salió del grupo con `setsid` y quedó
/// huérfano mientras la orden seguía viva.
#[test]
fn al_cortar_la_orden_muere_tambien_el_huerfano_que_salio_del_grupo() {
    let carpeta = tempfile::tempdir().unwrap();
    let fichero = carpeta.path().join("fuera.pid");
    let orden = sh(
        &format!(
            "( setsid sleep {VIDA_S} & echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0\" ); sleep {VIDA_S}"
        ),
        &fichero,
    );

    let desenlace = ejecutar(&orden, carpeta.path(), Duration::from_secs(3));
    let vivos = vivos_al_final(&esperar_anotados(&fichero, 1));

    assert_eq!(desenlace, DesenlaceDeOrden::Agotada);
    assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el de fuera");
    assert!(vivos.is_empty(), "sigue vivo {vivos:?}");
}

/// La orden sale con su código y su salida, a través del vigía.
#[test]
fn la_orden_vigilada_devuelve_su_codigo_y_su_salida() {
    let carpeta = tempfile::tempdir().unwrap();
    let orden = sh("echo hola; echo mal >&2; exit 3", Path::new("x"));

    let desenlace = ejecutar(&orden, carpeta.path(), Duration::from_secs(20));

    match desenlace {
        DesenlaceDeOrden::Terminada {
            exito,
            codigo,
            salida,
            errores,
            ..
        } => {
            assert!(!exito);
            assert_eq!(codigo, Some(3));
            assert_eq!(salida.trim(), "hola");
            assert_eq!(errores.trim(), "mal");
        }
        otro => panic!("{otro:?}"),
    }
}

/// El vigía bloquea el Ctrl+C y las señales de terminar, pero la orden no las hereda bloqueadas:
/// el Ctrl+C que Programator reenvía a su grupo le sigue llegando. Se mira su máscara en
/// `/proc/self/status` (proc_pid_status(5), «SigBlk») desde la propia orden, que `sh` sustituye
/// con `exec`: mirar la de `sh` mientras espera a un hijo no vale, porque `dash` bloquea entonces
/// casi todas las señales.
#[test]
fn la_orden_no_hereda_las_senales_bloqueadas_del_vigia() {
    let carpeta = tempfile::tempdir().unwrap();
    let orden = sh("exec grep SigBlk /proc/self/status", Path::new("x"));

    let desenlace = ejecutar(&orden, carpeta.path(), Duration::from_secs(20));

    match desenlace {
        DesenlaceDeOrden::Terminada { salida, .. } => {
            let mascara = salida.split_whitespace().nth(1).unwrap_or("");
            assert!(
                !mascara.is_empty() && mascara.chars().all(|c| c == '0'),
                "{salida}"
            );
        }
        otro => panic!("{otro:?}"),
    }
}

/// Un programa que no existe sigue siendo «no se lanzó», aunque lo intente el vigía.
#[test]
fn un_programa_que_no_existe_no_se_lanzo() {
    let carpeta = tempfile::tempdir().unwrap();
    let orden = vec!["no-existe-este-programa-jamas".to_string()];

    let desenlace = ejecutar(&orden, carpeta.path(), Duration::from_secs(20));

    assert!(
        matches!(desenlace, DesenlaceDeOrden::NoSeLanzo(_)),
        "{desenlace:?}"
    );
}

/// Si Programator muere con la orden en marcha, por la señal que sea (la terminal que se cierra
/// manda `SIGHUP`; `kill`, `SIGTERM`; `kill -9`, `SIGKILL`), el vigía mata la orden entera, también
/// lo que se salió del grupo. Aquí hace de Programator una shell que lanza al vigía con su pid.
#[test]
fn la_orden_no_sobrevive_a_programator_muera_como_muera() {
    for senal in ["HUP", "TERM", "KILL"] {
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("pids");
        let orden = format!(
            "sleep {VIDA_S} & echo $! >> '{f}'; ( setsid sleep {VIDA_S} & echo $! >> '{f}' ); \
             echo $$ >> '{f}'; wait",
            f = fichero.display()
        );
        let mut programator = Command::new("sh")
            .args([
                "-c",
                "\"$0\" --vigilar-orden $$ -- sh -c \"$1\"; exit 0",
                env!("CARGO_BIN_EXE_programator"),
                &orden,
            ])
            .spawn()
            .unwrap();
        let pids = esperar_anotados(&fichero, 3);

        let _ = Command::new("kill")
            .args([&format!("-{senal}"), &programator.id().to_string()])
            .status();
        let _ = programator.wait();
        let vivos = vivos_al_final(&pids);

        assert_eq!(pids.len(), 3, "con {senal}: no se anotó el árbol");
        assert!(vivos.is_empty(), "con {senal} sigue vivo {vivos:?}");
    }
}

/// Una señal de terminar que le llega al vigía en cuanto lanza la orden no lo mata sin limpiar: el
/// vigía la tiene bloqueada desde antes de lanzarla, y la orden muere con él, también lo que se
/// salió de su grupo con `setsid`. Antes había un instante, entre lanzar la orden y bloquearlas,
/// en que la orden se quedaba suelta; ese instante solo se ve alargándolo a mano en una copia del
/// código (el registro está en el informe de la tarea), y aquí queda la prueba de que el vigía
/// sigue respondiendo a la señal. Lo que se salió del grupo es lo que lo distingue: la orden
/// muere igual si el vigía muere por la señal sin limpiar (el lanzador ligado la mata con él),
/// pero lo de fuera de su grupo solo lo mata el vigía.
#[test]
fn una_senal_al_vigia_recien_lanzada_la_orden_no_la_deja_suelta() {
    for senal in ["HUP", "TERM"] {
        let carpeta = tempfile::tempdir().unwrap();
        let (del_vigia, de_la_orden) = (carpeta.path().join("vigia"), carpeta.path().join("orden"));
        let orden = format!(
            "echo $$ >> '{f}'; setsid sh -c 'echo $$ >> \"$0\"; exec sleep {VIDA_S}' '{f}' & \
             exec sleep {VIDA_S}",
            f = de_la_orden.display()
        );
        let mut programator = Command::new("sh")
            .args([
                "-c",
                "\"$0\" --vigilar-orden $$ -- sh -c \"$1\" & echo $! >> \"$2\"; wait; exit 0",
                env!("CARGO_BIN_EXE_programator"),
                &orden,
            ])
            .arg(&del_vigia)
            .spawn()
            .unwrap();
        let mut pids = esperar_anotados(&del_vigia, 1);
        pids.extend(esperar_anotados(&de_la_orden, 2));

        if let Some(vigia) = pids.first() {
            let _ = Command::new("kill")
                .args([&format!("-{senal}"), &vigia.to_string()])
                .status();
        }
        let _ = programator.wait();
        let vivos = vivos_al_final(&pids);

        assert_eq!(
            pids.len(),
            3,
            "con {senal}: no se anotaron el vigía, la orden y lo que se salió del grupo"
        );
        assert!(vivos.is_empty(), "con {senal} sigue vivo {vivos:?}");
    }
}
