//! Barreras del aislamiento de Linux con el ayudante de verdad: el filtro de sockets y las rutas
//! que no se pueden leer.
//!
//! - **El filtro de sockets.** Sin tapas, el código del modelo no puede conectarse a un socket UNIX
//!   con nombre, aunque lo vea: sin espacio de montaje (Ubuntu 24.04 de fábrica) no hay tapas, y
//!   Landlock anterior a la ABI 9 no corta `connect`, así que llegaba al bus de la sesión y, por
//!   systemd de usuario, lanzaba programas sin aislar. Aquí el socket está en su propia carpeta de
//!   trabajo, que ve con cualquier envoltorio: sin el filtro, se conectaría siempre. Un par de
//!   sockets de flujo, que no se conecta a nada de fuera, sí funciona. Con tapas, de fábrica sí se
//!   conecta (`permitir_sockets_unix_con_tapas`, que lo deja para el `multiprocessing.Pool` de
//!   Python), y con la clave a `false`, no.
//! - **Una lista propia de carpetas tapadas.** Si deja a la vista alguna carpeta de los sockets
//!   del equipo (`/run`), el filtro niega los sockets UNIX igual que sin tapas, y exigiendo la
//!   orden no se lanza: el código no llega al bus de la sesión.
//! - **Una ruta ilegible.** Una ruta de `lectura_del_codigo` que el usuario no puede abrir se
//!   salta y se avisa con su ruta, y Landlock sigue: la orden no escribe fuera de su carpeta.
//!
//! Necesitan `python3` para abrir sockets; sin él, se saltan y lo dicen.

#![cfg(target_os = "linux")]

use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal, Vigilancia};
use programator::banco::comprobacion::local::{entornos, prefijo_de_aislamiento, prefijo_probado};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);
/// El puerto de la trampa de red en el entorno de la orden: aquí no hay trampa, y nada lo usa.
const PUERTO_SIN_TRAMPA: u16 = 9;
/// El nombre del socket que escucha en la carpeta de trabajo.
const SOCKET: &str = "escucha.sock";
/// Lo que manda la orden si llega a conectarse.
const ESCAPADO: &str = "ESCAPADO";

/// Lanza `guion` con `sh -c` aislada con `config`, en `trabajo` y con `cache` de cachés, y devuelve
/// cómo acabó y lo que vio el lanzador.
fn lanzar_con(
    config: &ComprobacionLocal,
    guion: &str,
    trabajo: &Path,
    cache: &Path,
) -> (DesenlaceDeOrden, Vigilancia) {
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let mut lanzador = LanzadorLocal::para(config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let mut argumentos = prefijo_de_aislamiento(config, &lanzador, cache, &sistema)
        .unwrap()
        .para(trabajo);
    argumentos.extend(["sh".to_string(), "-c".to_string(), guion.to_string()]);
    let entorno = entornos(config, cache, PUERTO_SIN_TRAMPA, &sistema).del_codigo;
    let desenlace = lanzador.lanzar(&argumentos, trabajo, &entorno, TOPE);
    (desenlace, lanzador.vigilancia_de_la_ultima())
}

/// La configuración de fábrica con `env`, que no da ningún espacio de nombres, de envoltorio: como
/// Ubuntu 24.04 de fábrica sin bwrap. Sin espacio de montaje no hay tapas.
fn sin_espacios_de_nombres() -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio: vec!["env".into()],
        ..ComprobacionLocal::default()
    }
}

/// La de fábrica con su envoltorio, si el sistema deja a los usuarios normales crear espacios de
/// nombres: con tapas.
fn con_espacios_de_nombres() -> Option<ComprobacionLocal> {
    funciona(&["unshare", "--user", "--map-root-user", "--net", "--"]).then(|| ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        ..ComprobacionLocal::default()
    })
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

/// Si hay `python3`; si no, lo dice, y la prueba se salta.
fn hay_python() -> bool {
    let hay = Command::new("python3")
        .args(["-c", "import socket"])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success());
    if !hay {
        eprintln!("SALTA: sin python3 no se puede abrir un socket desde la orden");
    }
    hay
}

/// El guion que intenta conectarse al socket de su carpeta y mandar [`ESCAPADO`], y abrir un par de
/// sockets de flujo.
fn guion_que_se_conecta() -> String {
    format!(
        "python3 -c 'import socket\ntry:\n    s=socket.socket(socket.AF_UNIX)\n    \
         s.connect(\"{SOCKET}\")\n    s.sendall(b\"{ESCAPADO}\")\n    print(\"CONECTADO\")\n\
         except OSError as e:\n    print(\"NEGADO\", e)\na,b=socket.socketpair()\na.sendall(b\"x\")\n\
         print(\"PAR\", b.recv(1))'"
    )
}

/// Lanza [`guion_que_se_conecta`] con `config` y devuelve lo que llegó al socket y la salida.
fn conectarse_con(config: &ComprobacionLocal) -> (String, String) {
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let escucha = UnixListener::bind(trabajo.path().join(SOCKET)).unwrap();
    escucha.set_nonblocking(true).unwrap();

    let (desenlace, _) = lanzar_con(
        config,
        &guion_que_se_conecta(),
        trabajo.path(),
        cache.path(),
    );

    let mut llegado = String::new();
    if let Ok((mut conexion, _)) = escucha.accept() {
        conexion.set_nonblocking(false).unwrap();
        let _ = conexion.read_to_string(&mut llegado);
    }
    let DesenlaceDeOrden::Terminada { salida, .. } = desenlace else {
        panic!("{desenlace:?}");
    };
    (llegado, salida)
}

/// De fábrica y sin espacios de nombres, sin tapas, el código no llega al socket de su carpeta,
/// y su par de sockets de flujo funciona.
#[test]
fn de_fabrica_sin_tapas_el_codigo_no_se_conecta_a_un_socket_con_nombre() {
    if !hay_python() {
        return;
    }
    let (llegado, salida) = conectarse_con(&sin_espacios_de_nombres());

    assert_eq!(llegado, "", "{salida}");
    assert!(salida.contains("NEGADO"), "{salida}");
    assert!(!salida.contains("CONECTADO"), "{salida}");
    assert!(salida.contains("PAR b'x'"), "{salida}");
}

/// De fábrica `permitir_sockets_unix_con_tapas` está a `true`, y sin tapas no cambia nada: el
/// filtro los niega igual con la clave a `false`, porque sin tapas no se dejan nunca.
#[test]
fn sin_la_clave_y_sin_tapas_el_codigo_sigue_sin_conectarse() {
    if !hay_python() {
        return;
    }
    assert!(sin_espacios_de_nombres().permitir_sockets_unix_con_tapas);
    let config = ComprobacionLocal {
        permitir_sockets_unix_con_tapas: false,
        ..sin_espacios_de_nombres()
    };
    let (llegado, salida) = conectarse_con(&config);

    assert_eq!(llegado, "", "{salida}");
    assert!(salida.contains("NEGADO"), "{salida}");
}

/// Con tapas (si el sistema deja crear espacios de nombres), de fábrica se conecta al de su
/// carpeta, que es lo que `permitir_sockets_unix_con_tapas` deja; con la clave a `false`, no.
#[test]
fn con_tapas_el_codigo_se_conecta_salvo_con_la_clave_a_false() {
    if !hay_python() {
        return;
    }
    let Some(config) = con_espacios_de_nombres() else {
        eprintln!("SALTA: este sistema no deja a los usuarios normales crear espacios de nombres");
        return;
    };
    let (llegado, salida) = conectarse_con(&config);
    assert_eq!(llegado, ESCAPADO, "{salida}");
    assert!(salida.contains("CONECTADO"), "{salida}");

    let sin_la_clave = ComprobacionLocal {
        permitir_sockets_unix_con_tapas: false,
        ..config
    };
    let (llegado, salida) = conectarse_con(&sin_la_clave);
    assert_eq!(llegado, "", "{salida}");
    assert!(salida.contains("NEGADO"), "{salida}");
}

/// Una ruta de `lectura_del_codigo` que el usuario no puede ni mirar se salta con su aviso, y
/// Landlock sigue: la orden no escribe fuera de su carpeta.
#[test]
fn una_ruta_ilegible_se_salta_y_landlock_sigue() {
    let ilegible = "/root/programator-prueba-ilegible";
    match std::fs::metadata(ilegible) {
        Err(fallo) if fallo.kind() == std::io::ErrorKind::PermissionDenied => {}
        otro => {
            eprintln!("SALTA: «{ilegible}» no da «acceso denegado» aquí ({otro:?})");
            return;
        }
    }
    let modulos = std::fs::read_to_string("/sys/kernel/security/lsm").unwrap_or_default();
    if !modulos.split(',').any(|modulo| modulo.trim() == "landlock") {
        eprintln!("SALTA: este núcleo no tiene Landlock");
        return;
    }
    let (trabajo, cache, fuera) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let mut config = sin_espacios_de_nombres();
    config.lectura_del_codigo.push(ilegible.to_string());
    let guion = format!(
        "echo dentro > dentro.txt; echo x > '{}/escrito' || echo ESCRITURA_NEGADA",
        fuera.path().display()
    );

    let (desenlace, vigilancia) = lanzar_con(&config, &guion, trabajo.path(), cache.path());

    let DesenlaceDeOrden::Terminada {
        salida, errores, ..
    } = &desenlace
    else {
        panic!("{desenlace:?}");
    };
    assert!(trabajo.path().join("dentro.txt").exists(), "{desenlace:?}");
    assert!(!fuera.path().join("escrito").exists(), "{desenlace:?}");
    assert!(salida.contains("ESCRITURA_NEGADA"), "{salida}");
    assert!(
        !vigilancia
            .carencias
            .contains(&programator::aislamiento::Carencia::SinLandlock),
        "{vigilancia:?}"
    );
    assert_eq!(vigilancia.rutas_saltadas.len(), 1, "{vigilancia:?}");
    assert_eq!(vigilancia.rutas_saltadas[0].ruta(), ilegible);
    assert!(!errores.contains("programator-ruta-saltada"), "{errores}");
}

/// Lanza `guion` con `sh -c` aislada con `config` y el prefijo que Programator elige de verdad
/// (`prefijo_probado`, con el envoltorio de respaldo si el de la configuración no funciona), en
/// `trabajo`. Devuelve cómo acabó y lo que vio el lanzador.
fn lanzar_como_el_banco(
    config: &ComprobacionLocal,
    guion: &str,
    trabajo: &Path,
) -> (DesenlaceDeOrden, Vigilancia) {
    let cache = tempfile::tempdir().unwrap();
    // Exigiendo, puede negarse ya al probar el envoltorio: ninguno se lanza.
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let mut lanzador = LanzadorLocal::para(config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let entorno = entornos(config, cache.path(), PUERTO_SIN_TRAMPA, &sistema).del_codigo;
    let probado = prefijo_probado(
        config,
        &mut lanzador,
        cache.path(),
        &sistema,
        trabajo,
        &entorno,
    )
    .unwrap();
    let probado = match probado {
        Ok(probado) => probado,
        Err(detalle) => return (DesenlaceDeOrden::NoSeLanzo(detalle), Vigilancia::default()),
    };
    let mut argumentos = probado.prefijo.para(trabajo);
    argumentos.extend(["sh".to_string(), "-c".to_string(), guion.to_string()]);
    let desenlace = lanzador.lanzar(&argumentos, trabajo, &entorno, TOPE);
    (desenlace, lanzador.vigilancia_de_la_ultima())
}

/// El bus de sesión de este usuario, si existe y hay `systemd-run`; si no, lo dice, y la prueba
/// se salta.
fn bus_de_la_sesion() -> Option<String> {
    let uid = Command::new("id").arg("-u").output().ok()?;
    let uid = String::from_utf8_lossy(&uid.stdout).trim().to_string();
    let bus = format!("/run/user/{uid}/bus");
    let hay_systemd_run = Command::new("systemd-run")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success());
    if !hay_systemd_run {
        eprintln!("SALTA: sin systemd-run");
        return None;
    }
    if !Path::new(&bus).exists() {
        eprintln!("SALTA: sin el bus de sesión de este usuario en /run/user");
        return None;
    }
    Some(bus)
}

/// Pide a systemd de usuario, por `bus`, que lance fuera del aislamiento un programa que escriba
/// en `fuera`.
fn guion_que_escapa_por_el_bus(bus: &str, fuera: &Path) -> String {
    format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path={bus} systemd-run --user --quiet --wait --pipe \
         --collect sh -c 'echo ESCAPADO > \"$0\"' '{}' 2>&1; echo \"SYSTEMD_RUN=$?\"",
        fuera.display()
    )
}

/// Una lista propia de `carpetas_tapadas` que deja a la vista alguna carpeta de los sockets del
/// equipo no abre el bus de sesión: el filtro niega los sockets UNIX y se avisa de la carpeta, y
/// exigiendo, la orden no se lanza. Los casos: la lista vacía, una sin `/run` y la vacía exigiendo;
/// antes de este arreglo, con bwrap, el código salía por el bus en los tres.
#[test]
fn una_lista_de_tapadas_sin_las_de_los_sockets_no_abre_el_bus() {
    let Some(bus) = bus_de_la_sesion() else {
        return;
    };
    let de_fabrica = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        ..ComprobacionLocal::default()
    };
    let casos = [
        ("E2", Vec::new(), false),
        (
            "E3",
            vec!["/tmp".to_string(), "/var/tmp".into(), "/dev/shm".into()],
            false,
        ),
        ("E4", Vec::new(), true),
    ];
    for (caso, tapadas, exigir) in casos {
        let config = ComprobacionLocal {
            carpetas_tapadas: tapadas,
            exigir_aislamiento_completo: exigir,
            ..de_fabrica.clone()
        };
        let home = std::env::var("HOME").unwrap();
        let (base, trabajo) = (
            tempfile::tempdir_in(&home).unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let fuera = base.path().join("escapado.txt");

        let (desenlace, vigilancia) = lanzar_como_el_banco(
            &config,
            &guion_que_escapa_por_el_bus(&bus, &fuera),
            trabajo.path(),
        );

        assert!(!fuera.exists(), "{caso}: escapó: {desenlace:?}");
        if exigir {
            // No se lanza: ni al probar el envoltorio ni la orden; la negativa dice qué cambiar.
            let negativa = match &desenlace {
                DesenlaceDeOrden::NoSeLanzo(detalle) => detalle.clone(),
                DesenlaceDeOrden::Terminada {
                    salida, errores, ..
                } => {
                    assert!(
                        !salida.contains("SYSTEMD_RUN="),
                        "{caso}: se lanzó: {salida}"
                    );
                    errores.clone()
                }
                otro => panic!("{caso}: {otro:?}"),
            };
            assert!(negativa.contains("carpetas_tapadas"), "{caso}: {negativa}");
            continue;
        }
        let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
            panic!("{caso}: {desenlace:?}");
        };
        assert!(!salida.contains("SYSTEMD_RUN=0"), "{caso}: {salida}");
        assert!(salida.contains("SYSTEMD_RUN="), "{caso}: {desenlace:?}");
        let sin_tapar = vigilancia
            .carencias
            .contains(&programator::aislamiento::Carencia::SocketsSinTapar);
        let sin_tapas = vigilancia
            .carencias
            .contains(&programator::aislamiento::Carencia::SinTapas);
        assert!(sin_tapar || sin_tapas, "{caso}: {vigilancia:?}");
        if sin_tapar {
            assert!(
                vigilancia.sockets_sin_tapar.iter().any(|c| c == "/run"),
                "{caso}: {vigilancia:?}"
            );
        }
    }
}
