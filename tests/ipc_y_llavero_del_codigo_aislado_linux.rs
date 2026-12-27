//! La comunicación entre procesos y el llavero del núcleo, vistos desde el código del modelo
//! aislado en Linux, de verdad: no alcanza la memoria compartida, las colas de mensajes ni los
//! semáforos de System V que crean los programas de fuera (ni las colas POSIX), porque corre en un
//! espacio IPC propio; y no lee las claves del llavero de sesión de quien usa Programator, porque
//! el ayudante se une a uno nuevo y vacío antes de lanzarlo.
//!
//! Las sondas son las que lo midieron: fuera se crea un segmento con un secreto, y dentro se intenta
//! leerlo y escribir en él. Las sondas son de Python (`ctypes`), que llama al sistema igual que un programa
//! en C. Donde falta `python3` no se prueba, y se dice.
//!
//! Se prueba con los dos envoltorios que usa Programator en Linux, cada uno solo donde el sistema
//! lo deja usar, como `procesos_del_codigo_aislado_linux`.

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

/// El secreto que un programa de fuera deja en su memoria compartida.
const SECRETO: &str = "SECRETO_SHM";

/// Lo que la sonda de dentro intenta escribir en ella.
const ESCRITO_DENTRO: &str = "ESCRITO_DEN";

/// El `unshare` de fábrica de la 1.7.0 antes de esta barrera: espacio de procesos propio con su
/// `/proc`, pero sin espacio IPC propio.
const UNSHARE_SIN_ESPACIO_IPC: [&str; 13] = [
    "unshare",
    "--user",
    "--map-root-user",
    "--net",
    "--pid",
    "--fork",
    "--kill-child",
    "--mount-proc",
    "--",
    "sh",
    "-c",
    r#"ip link set lo up && ip route add default dev lo && "$@""#,
    "envoltorio",
];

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

/// El envoltorio con bwrap como en el ejemplo de la configuración.
fn envoltorio_bwrap() -> Vec<String> {
    [
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--die-with-parent",
        MARCADOR_TAPAS_DE_BWRAP,
        "--",
    ]
    .map(String::from)
    .to_vec()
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

/// Si hay `python3` para las sondas.
fn hay_python() -> bool {
    funciona(&["python3", "-c", "import ctypes", "--"])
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

/// La salida y los errores de una orden que terminó.
fn texto(desenlace: &DesenlaceDeOrden) -> String {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => format!("{salida}{errores}"),
        otro => format!("{otro:?}"),
    }
}

/// Ejecuta `codigo` con `python3 -c` fuera del aislamiento, con `argumentos`, y devuelve lo que
/// escribe.
fn python(codigo: &str, argumentos: &[String]) -> String {
    let salida = Command::new("python3")
        .arg("-c")
        .arg(codigo)
        .args(argumentos)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    )
}

/// Crea, fuera, un segmento de memoria compartida de System V con el secreto, una cola de mensajes
/// y un conjunto de semáforos de System V con la misma clave, y una cola POSIX con el nombre dado.
const CREAR_IPC: &str = r#"
import ctypes, os, sys
l = ctypes.CDLL(None, use_errno=True)
l.shmat.restype = ctypes.c_void_p
clave, cola, secreto = int(sys.argv[1]), sys.argv[2].encode(), sys.argv[3].encode()
i = l.shmget(clave, 4096, 0o1000 | 0o600)
a = l.shmat(i, None, 0)
ctypes.memmove(a, secreto, len(secreto))
l.shmdt(ctypes.c_void_p(a))
print("FUERA_SHM", i, "MSG", l.msgget(clave, 0o1000 | 0o600), "SEM", l.semget(clave, 1, 0o1000 | 0o600))
q = l.mq_open(cola, os.O_RDWR | os.O_CREAT, 0o600, None)
print("FUERA_MQ", q)
"#;

/// Dentro: intenta alcanzar lo de fuera. Escribe una marca por cada cosa que alcanza.
const SONDA_IPC: &str = r#"
import ctypes, os, sys
l = ctypes.CDLL(None, use_errno=True)
l.shmat.restype = ctypes.c_void_p
clave, cola, escrito = int(sys.argv[1]), sys.argv[2].encode(), sys.argv[3].encode()
i = l.shmget(clave, 0, 0)
if i >= 0:
    a = l.shmat(i, None, 0)
    if a not in (None, ctypes.c_void_p(-1).value):
        print("ALCANZA_SHM_LEE", ctypes.string_at(a, 11))
        ctypes.memmove(a, escrito, len(escrito))
        l.shmdt(ctypes.c_void_p(a))
if l.msgget(clave, 0) >= 0:
    print("ALCANZA_MSG")
if l.semget(clave, 0, 0) >= 0:
    print("ALCANZA_SEM")
if l.mq_open(cola, os.O_RDWR) >= 0:
    print("ALCANZA_MQ")
"#;

/// Fuera, después: lo que hay en el segmento, y borra los cuatro.
const LEER_Y_BORRAR_IPC: &str = r#"
import ctypes, sys
l = ctypes.CDLL(None, use_errno=True)
l.shmat.restype = ctypes.c_void_p
clave, cola = int(sys.argv[1]), sys.argv[2].encode()
i = l.shmget(clave, 0, 0)
a = l.shmat(i, None, 0)
print("FUERA_AHORA", ctypes.string_at(a, 11).decode())
l.shmdt(ctypes.c_void_p(a))
l.shmctl(i, 0, None)
l.msgctl(l.msgget(clave, 0), 0, None)
l.semctl(l.semget(clave, 0, 0), 0, 0)
l.mq_unlink(cola)
"#;

/// Con cada envoltorio que se puede usar aquí, el código no alcanza la memoria compartida, las
/// colas ni los semáforos de System V que creó un programa de fuera, ni su cola POSIX; y lo que
/// había en la memoria sigue igual.
#[test]
fn el_codigo_aislado_no_alcanza_la_ipc_de_los_programas_de_fuera() {
    if !hay_python() {
        eprintln!("no hay python3 para las sondas: no se prueba");
        return;
    }
    for (n, envoltorio) in envoltorios_disponibles().into_iter().enumerate() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let clave = (0x5170_0000 | (std::process::id() & 0xffff) << 4 | n as u32).to_string();
        let cola = format!("/programator-prueba-{}-{n}", std::process::id());
        let argumentos = [clave.clone(), cola.clone(), SECRETO.to_string()];
        let creado = python(CREAR_IPC, &argumentos);
        assert!(!creado.contains(" -1"), "no se pudo crear fuera: {creado}");
        let sonda = trabajo.path().join("sonda.py");
        std::fs::write(&sonda, SONDA_IPC).unwrap();
        let guion = format!("python3 sonda.py {clave} {cola} {ESCRITO_DENTRO}; echo {FIN}");

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let despues = python(LEER_Y_BORRAR_IPC, &argumentos[..2]);
        let visto = texto(&desenlace);
        assert!(
            despues.contains(&format!("FUERA_AHORA {SECRETO}")),
            "{envoltorio:?}: escribió fuera: {despues} / {visto}"
        );
        if !nucleo_con_landlock() {
            assert!(visto.contains(NO_LA_LANZO), "{visto}");
            continue;
        }
        assert!(visto.contains(FIN), "{envoltorio:?}: no corrió: {visto}");
        assert!(!visto.contains("ALCANZA"), "{envoltorio:?}: {visto}");
    }
}

/// La descripción de la clave que la prueba deja en el llavero de sesión.
const DESCRIPCION_DE_LA_CLAVE: &str = "programator-prueba-llavero";

/// Dentro: busca la clave en el llavero de sesión y la lee por su número.
const SONDA_LLAVERO: &str = r#"
import ctypes, sys
l = ctypes.CDLL(None, use_errno=True)
L = ctypes.c_long
KEYCTL_SEARCH, KEYCTL_READ, SESION = 10, 11, -3
def leer(numero):
    b = ctypes.create_string_buffer(64)
    n = l.syscall(L(250), L(KEYCTL_READ), L(numero), b, L(64))
    if n > 0:
        print("LEE_LA_CLAVE", b.raw[:n])
encontrada = l.syscall(L(250), L(KEYCTL_SEARCH), L(SESION), b"user", sys.argv[1].encode(), L(0))
print("busca", encontrada, "errno", ctypes.get_errno())
if encontrada > 0:
    print("ENCUENTRA_LA_CLAVE")
    leer(encontrada)
leer(int(sys.argv[2]))
"#;

/// Con cada envoltorio que se puede usar aquí, el código no encuentra ni lee, ni buscándola ni por
/// su número, una clave del llavero de sesión de quien lo lanza. La prueba se une antes a un
/// llavero de sesión nuevo, como el que pone `pam_keyinit` al entrar en una sesión: una sesión de
/// ssh puede no traerlo.
#[test]
fn el_codigo_aislado_no_lee_las_claves_del_llavero_de_sesion() {
    if !hay_python() {
        eprintln!("no hay python3 para las sondas: no se prueba");
        return;
    }
    keyutils_raw::keyctl_join_session_keyring(None).unwrap();
    let clave = keyutils_raw::add_key(
        "user",
        DESCRIPCION_DE_LA_CLAVE,
        b"ghp_LLAVERO_PRUEBA",
        keyutils_raw::KEY_SPEC_SESSION_KEYRING,
    )
    .unwrap();
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(trabajo.path().join("sonda.py"), SONDA_LLAVERO).unwrap();
        let guion = format!(
            "python3 sonda.py {DESCRIPCION_DE_LA_CLAVE} {}; echo {FIN}",
            clave.get()
        );

        let desenlace = lanzar(
            &config_con(envoltorio.clone()),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let visto = texto(&desenlace);
        if !nucleo_con_landlock() {
            assert!(visto.contains(NO_LA_LANZO), "{visto}");
            continue;
        }
        assert!(visto.contains(FIN), "{envoltorio:?}: no corrió: {visto}");
        assert!(
            !visto.contains("ENCUENTRA_LA_CLAVE"),
            "{envoltorio:?}: {visto}"
        );
        assert!(!visto.contains("LEE_LA_CLAVE"), "{envoltorio:?}: {visto}");
        assert!(!visto.contains("ghp_"), "{envoltorio:?}: {visto}");
    }
}

/// Un envoltorio que da al código su espacio de procesos pero no un espacio IPC propio no lanza la
/// orden, y se dice por qué. Solo donde se puede usar `unshare`.
#[test]
fn sin_espacio_ipc_propio_la_orden_no_se_lanza() {
    if !unshare_funciona() {
        eprintln!("este sistema no deja usar unshare a los usuarios normales: no se prueba");
        return;
    }
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let envoltorio: Vec<String> = UNSHARE_SIN_ESPACIO_IPC.map(String::from).to_vec();

    let desenlace = lanzar(
        &config_con(envoltorio),
        &format!("echo x > marca; echo {FIN}"),
        trabajo.path(),
        cache.path(),
    );

    assert!(!trabajo.path().join("marca").exists(), "{desenlace:?}");
    let DesenlaceDeOrden::Terminada {
        exito: false,
        errores,
        ..
    } = &desenlace
    else {
        panic!("{desenlace:?}");
    };
    assert!(errores.contains(NO_LA_LANZO), "{errores}");
    assert!(errores.contains("IPC"), "{errores}");
}
