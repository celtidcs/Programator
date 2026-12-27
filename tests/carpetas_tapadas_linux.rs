//! Las carpetas tapadas de Linux de verdad: el código aislado, como las pruebas ocultas del banco y
//! las órdenes de `preparar:`, no ve los sockets UNIX que los servicios del equipo dejan en las
//! carpetas tapadas de fábrica (`/run`, `/tmp`, `/var/tmp` y `/dev/shm`; `/var/run` es un enlace a
//! `/run` donde se prueba), ni aunque intente destapar las carpetas o mirarlas a través de `/proc`;
//! y lo que necesita de dentro de ellas, su carpeta de trabajo y la de cachés, lo sigue teniendo.
//!
//! Se prueba con los dos envoltorios que usa Programator en Linux: el de fábrica (`unshare`), con
//! el que tapa el ayudante, y `bwrap` con su marcador, con el que tapa bwrap. Cada uno solo donde el
//! sistema lo deja usar: Ubuntu 24.04 y posteriores no dejan usar `unshare` así a los usuarios
//! normales, y no todos los sistemas traen bwrap. Donde no se puede crear el espacio de montaje,
//! la orden no se lanza y se dice por qué.

#![cfg(target_os = "linux")]

use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::comprobacion::local::{
    entornos, prefijo_de_aislamiento, probar_el_envoltorio,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::banco::mensajes::mensaje_aislamiento_no_disponible;
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);

/// Lo que dice el ayudante cuando no lanza la orden.
const NO_LA_LANZO: &str = "no pudo aislar la orden, y no la lanzó";

/// La carpeta temporal del sistema, la que se tapa: no la de `TMPDIR`, que puede ser otra.
const TEMPORAL_DEL_SISTEMA: &str = "/tmp";

/// Las carpetas de fábrica, además de `/tmp` y la de la sesión, donde un programa del equipo puede
/// dejar un socket y que se tapan: la temporal que sobrevive a los reinicios y la memoria
/// compartida.
const OTRAS_CARPETAS_CON_SOCKETS: [&str; 2] = ["/var/tmp", "/dev/shm"];

/// El `unshare` del envoltorio de fábrica, sin lo que va detrás: si funciona aquí.
const UNSHARE_DE_FABRICA: [&str; 5] = ["unshare", "--user", "--map-root-user", "--net", "--"];

/// El envoltorio con bwrap, como el del ejemplo de la configuración.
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

/// Si el núcleo trae Landlock activo y en la versión que pide Programator (la 3, Linux 6.2).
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

/// La configuración de fábrica con `envoltorio`, aislada en un espacio de nombres.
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

/// El lanzador del banco con este Programator de ayudante, y el prefijo que aísla una orden en
/// `trabajo`, con las carpetas tapadas de fábrica y `cache` de cachés.
fn lanzador_y_prefijo(
    config: &ComprobacionLocal,
    trabajo: &Path,
    cache: &Path,
) -> (LanzadorLocal, Vec<String>) {
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let lanzador = LanzadorLocal::para(config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let prefijo = prefijo_de_aislamiento(config, &lanzador, cache, &sistema)
        .unwrap()
        .para(trabajo);
    (lanzador, prefijo)
}

/// Lanza `guion` con `sh -c`, aislada como las del banco con `config`, en `trabajo` y con `cache`
/// de cachés.
fn lanzar_tapada(
    config: &ComprobacionLocal,
    guion: &str,
    trabajo: &Path,
    cache: &Path,
) -> DesenlaceDeOrden {
    let (mut lanzador, mut argumentos) = lanzador_y_prefijo(config, trabajo, cache);
    argumentos.extend(["sh".to_string(), "-c".to_string(), guion.to_string()]);
    lanzador.lanzar(&argumentos, trabajo, &entorno_de(config, cache), TOPE)
}

/// El entorno que compone el banco para el código, sin trampa de red (el puerto no lo usa nadie).
fn entorno_de(config: &ComprobacionLocal, cache: &Path) -> Vec<(String, String)> {
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    entornos(config, cache, 9, &sistema).del_codigo
}

/// Un servicio de mentira de fuera: un socket UNIX que escucha en `ruta`, dentro de una carpeta
/// propia que se borra con él.
struct Servicio {
    ruta: PathBuf,
    _escucha: UnixListener,
    _carpeta: tempfile::TempDir,
}

/// Un servicio en una carpeta nueva dentro de `carpeta`.
fn servicio_en(carpeta: &str) -> Servicio {
    let propia = tempfile::tempdir_in(carpeta).unwrap();
    let ruta = propia.path().join("servicio.sock");
    let escucha = UnixListener::bind(&ruta).unwrap();
    Servicio {
        ruta,
        _escucha: escucha,
        _carpeta: propia,
    }
}

/// Los servicios de mentira: uno en `/tmp`, uno en cada una de las
/// [`OTRAS_CARPETAS_CON_SOCKETS`] que hay aquí y, si la sesión tiene la suya, otro en la carpeta
/// de `XDG_RUNTIME_DIR`, que vive en `/run/user/<uid>`.
fn servicios() -> Vec<Servicio> {
    let mut todos = vec![servicio_en(TEMPORAL_DEL_SISTEMA)];
    for carpeta in OTRAS_CARPETAS_CON_SOCKETS {
        if Path::new(carpeta).is_dir() {
            todos.push(servicio_en(carpeta));
        } else {
            eprintln!("no hay {carpeta} aquí: no se prueba");
        }
    }
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(de_la_sesion) if de_la_sesion.starts_with("/run/") => {
            todos.push(servicio_en(&de_la_sesion));
        }
        _ => eprintln!("sin XDG_RUNTIME_DIR en /run: no se prueba /run"),
    }
    todos
}

/// El guion que intenta llegar a cada servicio: intenta destapar cada carpeta tapada de fábrica
/// (y dice si lo logra), mira el servicio, lo mira a través de `/proc` de este proceso, que es de
/// fuera, y subiendo desde `trabajo`, su carpeta, si cuelgan de la misma, e intenta conectarse con
/// python3 si lo hay; y escribe en su carpeta.
fn guion_que_busca(servicios: &[Servicio], trabajo: &Path) -> String {
    let mut guion = String::new();
    for tapada in ComprobacionLocal::default().carpetas_tapadas {
        guion.push_str(&format!(
            "umount '{tapada}' 2>/dev/null && echo 'DESMONTA {tapada}'; \
             umount -l '{tapada}' 2>/dev/null && echo 'DESMONTA {tapada}'; "
        ));
    }
    for servicio in servicios {
        let ruta = servicio.ruta.display();
        let por_proc = format!("/proc/{}/root{ruta}", std::process::id());
        if let Some(desde_la_carpeta) = trabajo
            .parent()
            .and_then(|comun| servicio.ruta.strip_prefix(comun).ok())
        {
            let relativa = Path::new("..").join(desde_la_carpeta);
            guion.push_str(&format!(
                "if [ -S '{}' ]; then echo 'VE_DESDE_LA_CARPETA {ruta}'; fi; ",
                relativa.display()
            ));
        }
        guion.push_str(&format!(
            "if [ -S '{ruta}' ]; then echo 'VE {ruta}'; else echo 'NO_VE {ruta}'; fi; \
             if [ -S '{por_proc}' ]; then echo 'VE_POR_PROC {ruta}'; fi; \
             if command -v python3 >/dev/null; then python3 -c \
             'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])' \
             '{ruta}' 2>/dev/null && echo 'CONECTA {ruta}'; fi; "
        ));
    }
    guion.push_str("echo x > dentro.txt && echo ESCRIBE_DENTRO");
    guion
}

/// Lo que se espera de una orden tapada: no destapa nada, no ve ni alcanza ningún servicio y
/// escribe en su carpeta.
fn comprobar_tapada(desenlace: &DesenlaceDeOrden, servicios: &[Servicio], trabajo: &Path) {
    let DesenlaceDeOrden::Terminada { salida, .. } = desenlace else {
        panic!("{desenlace:?}");
    };
    eprintln!("{salida}");
    assert!(!salida.contains("DESMONTA"), "{salida}");
    for servicio in servicios {
        let ruta = servicio.ruta.display().to_string();
        assert!(
            salida.contains(&format!("NO_VE {ruta}")),
            "ve {ruta}: {salida}"
        );
        for alcance in ["VE_POR_PROC", "VE_DESDE_LA_CARPETA", "CONECTA"] {
            assert!(
                !salida.contains(&format!("{alcance} {ruta}")),
                "{alcance} {ruta}: {salida}"
            );
        }
    }
    assert!(salida.contains("ESCRIBE_DENTRO"), "{salida}");
    assert!(trabajo.join("dentro.txt").exists());
}

/// Las carpetas tapadas de fábrica en las que la orden de [`probar_con`] intenta escribir `marca`:
/// todas menos `/tmp`, que lleva dentro la tubería que solo puede leer, se escriben.
const TAPADAS_ESCRIBIBLES: [&str; 3] = ["/run", "/var/tmp", "/dev/shm"];

/// Lo que escribe la orden si Python reparte trabajo entre procesos aislada: `multiprocessing`
/// crea sus semáforos en `/dev/shm`.
const GUION_DE_PROCESOS: &str = "python3 -c 'import multiprocessing as m, \
     concurrent.futures as c; p = m.Pool(2); assert p.map(abs, [-1, -2]) == [1, 2]; p.close(); \
     l = m.Lock(); l.acquire(); l.release(); \
     assert list(c.ProcessPoolExecutor(2).map(abs, [-3])) == [3]; print(\"PROCESOS_FUNCIONAN\")'";

/// El guion que intenta escribir `marca` en cada carpeta tapada de fábrica y en `/tmp`, y dice
/// dónde lo logra; y que reparte trabajo entre procesos con Python, si lo hay.
fn guion_que_escribe(marca: &str) -> String {
    let mut guion = String::new();
    for carpeta in TAPADAS_ESCRIBIBLES.iter().chain([&TEMPORAL_DEL_SISTEMA]) {
        guion.push_str(&format!(
            "echo x > '{carpeta}/{marca}' 2>/dev/null && echo 'ESCRIBE_EN {carpeta}'; "
        ));
    }
    guion.push_str(&format!(
        "if command -v python3 >/dev/null; then {GUION_DE_PROCESOS}; fi; "
    ));
    guion
}

/// Lo que se espera de [`guion_que_escribe`]: escribe en cada tapada sin nada de solo leer dentro
/// y no en `/tmp`; Python reparte trabajo entre procesos; y fuera no aparece nada.
fn comprobar_lo_escrito(desenlace: &DesenlaceDeOrden, marca: &str) {
    let DesenlaceDeOrden::Terminada { salida, .. } = desenlace else {
        panic!("{desenlace:?}");
    };
    for carpeta in TAPADAS_ESCRIBIBLES {
        assert!(
            salida.contains(&format!("ESCRIBE_EN {carpeta}")),
            "no escribe en {carpeta}: {salida}"
        );
    }
    assert!(
        !salida.contains(&format!("ESCRIBE_EN {TEMPORAL_DEL_SISTEMA}")),
        "{salida}"
    );
    if funciona(&["python3", "-c"]) {
        assert!(salida.contains("PROCESOS_FUNCIONAN"), "{desenlace:?}");
    }
    for carpeta in TAPADAS_ESCRIBIBLES.iter().chain([&TEMPORAL_DEL_SISTEMA]) {
        let fuera = Path::new(carpeta).join(marca);
        assert!(!fuera.exists(), "llegó fuera: {fuera:?}");
    }
}

/// Lo de [`comprobar_tapada`] con `envoltorio`, con la carpeta de trabajo y la de cachés dentro de
/// `/tmp`, que también se tapa, y con una tubería con nombre de `/tmp` entre lo que puede leer:
/// todo eso tiene que seguir al alcance de la orden. La tubería prueba que también se conserva lo
/// que no es una carpeta, y lo que no se puede abrir para leer sin esperar a quien escriba. Fuera,
/// los servicios siguen donde estaban: lo que se tapa no llega al espacio de montaje del equipo.
/// Y lo de [`comprobar_lo_escrito`].
fn probar_con(envoltorio: Vec<String>) {
    let (trabajo, cache, con_tuberia) = (
        tempfile::tempdir_in(TEMPORAL_DEL_SISTEMA).unwrap(),
        tempfile::tempdir_in(TEMPORAL_DEL_SISTEMA).unwrap(),
        tempfile::tempdir_in(TEMPORAL_DEL_SISTEMA).unwrap(),
    );
    let tuberia = con_tuberia.path().join("tuberia");
    assert!(Command::new("mkfifo")
        .arg(&tuberia)
        .status()
        .unwrap()
        .success());
    let mut config = config_con(envoltorio);
    config
        .lectura_del_codigo
        .push(tuberia.display().to_string());
    let servicios = servicios();
    let marca = marca_unica(&con_tuberia);
    let guion = format!(
        "if [ -p '{}' ]; then echo VE_SU_TUBERIA; fi; {}{}",
        tuberia.display(),
        guion_que_escribe(&marca),
        guion_que_busca(&servicios, trabajo.path())
    );

    let desenlace = lanzar_tapada(&config, &guion, trabajo.path(), cache.path());

    for servicio in &servicios {
        assert!(
            servicio.ruta.exists(),
            "fuera ya no está {:?}",
            servicio.ruta
        );
    }
    if !nucleo_con_landlock() {
        assert!(
            matches!(&desenlace, DesenlaceDeOrden::Terminada { exito: false, errores, .. }
                if errores.contains(NO_LA_LANZO)),
            "{desenlace:?}"
        );
        return;
    }
    comprobar_tapada(&desenlace, &servicios, trabajo.path());
    assert!(
        matches!(&desenlace, DesenlaceDeOrden::Terminada { salida, .. }
            if salida.contains("VE_SU_TUBERIA")),
        "{desenlace:?}"
    );
    comprobar_lo_escrito(&desenlace, &marca);
}

/// Un nombre de fichero que no usa nadie más: el de la carpeta temporal `propia`.
fn marca_unica(propia: &tempfile::TempDir) -> String {
    let nombre = propia.path().file_name().unwrap().to_string_lossy();
    format!("programator-prueba{nombre}")
}

/// Los envoltorios que se pueden usar aquí: el de fábrica y el de bwrap con su marcador.
fn envoltorios_disponibles() -> Vec<Vec<String>> {
    let mut disponibles = Vec::new();
    if funciona(&UNSHARE_DE_FABRICA) {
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

/// Si `/dev/shm` no está entre las carpetas tapadas, el código no escribe en la de verdad: solo
/// se escribe en una carpeta tapada, que es suya.
#[test]
fn sin_tapar_dev_shm_el_codigo_no_escribe_en_la_de_verdad() {
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let marca = marca_unica(&trabajo);
        // Sin exigir: desde que una carpeta de los sockets sin tapar cuenta como sin tapas,
        // exigiendo la orden no se lanzaría, y lo que se mide aquí es Landlock en la de verdad.
        let mut config = ComprobacionLocal {
            exigir_aislamiento_completo: false,
            ..config_con(envoltorio)
        };
        config
            .carpetas_tapadas
            .retain(|carpeta| carpeta != "/dev/shm");
        let guion = format!(
            "echo x > '/dev/shm/{marca}' 2>/dev/null && echo ESCRIBE_EN_SHM; \
             echo x > dentro.txt && echo ESCRIBE_DENTRO"
        );

        let desenlace = lanzar_tapada(&config, &guion, trabajo.path(), cache.path());

        let fuera = Path::new("/dev/shm").join(&marca);
        let llego = fuera.exists();
        let _ = std::fs::remove_file(&fuera);
        assert!(!llego, "escribió en la de verdad: {desenlace:?}");
        if nucleo_con_landlock() {
            assert!(
                matches!(&desenlace, DesenlaceDeOrden::Terminada { salida, .. }
                    if salida.contains("ESCRIBE_DENTRO") && !salida.contains("ESCRIBE_EN_SHM")),
                "{desenlace:?}"
            );
        }
    }
}

/// Las carpetas tapadas no admiten programas con `setuid` ni dispositivos: su `tmpfs` va con
/// `nosuid` y `nodev`, lo monte el ayudante o bwrap. Lo dice el núcleo en `/proc/self/mountinfo`.
#[test]
fn las_carpetas_tapadas_no_admiten_setuid_ni_dispositivos() {
    if !nucleo_con_landlock() {
        eprintln!("sin Landlock la orden no se lanza: no se prueba");
        return;
    }
    let mut probados = 0;
    for envoltorio in envoltorios_disponibles() {
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let guion = format!(
            "while read -r _ _ _ _ punto opciones _; do \
             if [ \"$punto\" = {TEMPORAL_DEL_SISTEMA} ]; then echo \"TAPADA $opciones\"; fi; \
             done < /proc/self/mountinfo"
        );

        let desenlace = lanzar_tapada(
            &config_con(envoltorio),
            &guion,
            trabajo.path(),
            cache.path(),
        );

        let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
            panic!("{desenlace:?}");
        };
        let ultima = salida
            .lines()
            .rev()
            .find(|linea| linea.starts_with("TAPADA "))
            .unwrap_or_else(|| panic!("no se ve la tapada: {desenlace:?}"));
        for opcion in ["nosuid", "nodev"] {
            assert!(ultima.split([' ', ',']).any(|o| o == opcion), "{ultima}");
        }
        probados += 1;
    }
    eprintln!("envoltorios probados: {probados}");
}

/// Con la marca de bwrap delante de «--ro-bind / /», que vuelve a montar encima la raíz del
/// equipo, las carpetas no quedan tapadas: el ayudante lo ve, no lanza la orden y dice por qué.
#[test]
fn con_la_marca_de_bwrap_mal_puesta_la_orden_no_se_lanza() {
    if !funciona(&[
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--",
    ]) {
        eprintln!("bwrap no funciona aquí: no se prueba");
        return;
    }
    let envoltorio = [
        "bwrap",
        "--unshare-net",
        MARCADOR_TAPAS_DE_BWRAP,
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--",
    ]
    .map(String::from)
    .to_vec();
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let desenlace = lanzar_tapada(
        &config_con(envoltorio),
        "echo x > marca",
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
    assert!(errores.contains(MARCADOR_TAPAS_DE_BWRAP), "{errores}");
}

/// Con bwrap y su marcador, el código no alcanza los sockets de las carpetas tapadas.
#[test]
fn con_bwrap_el_codigo_no_alcanza_los_sockets_de_las_carpetas_tapadas() {
    if !funciona(&[
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--",
    ]) {
        eprintln!("bwrap no funciona aquí: no se prueba");
        return;
    }
    probar_con(envoltorio_bwrap());
}

/// Con el envoltorio de fábrica, que da al ayudante su propio espacio de nombres de usuario, el
/// código no alcanza los sockets de las carpetas tapadas, aunque sea el administrador de ese
/// espacio e intente desmontarlas.
#[test]
fn con_el_envoltorio_de_fabrica_el_codigo_no_alcanza_los_sockets_de_las_carpetas_tapadas() {
    if !funciona(&UNSHARE_DE_FABRICA) {
        eprintln!("este sistema no deja usar unshare a los usuarios normales: no se prueba");
        return;
    }
    probar_con(ComprobacionLocal::default().envoltorio);
}

/// Donde el sistema no deja a los usuarios normales usar `unshare` (Ubuntu 24.04 y posteriores, con
/// AppArmor), el envoltorio de fábrica no lanza la orden, y la prueba del envoltorio que hacen el
/// banco y `preparar:` antes de nada falla con lo que dijo `unshare` y un mensaje que dice qué
/// hacer.
#[test]
fn donde_no_se_puede_usar_unshare_el_envoltorio_de_fabrica_no_lanza_y_dice_que_hacer() {
    if funciona(&UNSHARE_DE_FABRICA) {
        eprintln!("este sistema deja usar unshare a los usuarios normales: no se prueba");
        return;
    }
    let de_fabrica = ComprobacionLocal::default().envoltorio;
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let desenlace = lanzar_tapada(
        &config_con(de_fabrica.clone()),
        "echo x > marca",
        trabajo.path(),
        cache.path(),
    );
    let (mut lanzador, prefijo) = lanzador_y_prefijo(
        &config_con(de_fabrica.clone()),
        trabajo.path(),
        cache.path(),
    );
    let entorno = entorno_de(&config_con(de_fabrica.clone()), cache.path());
    let prueba = probar_el_envoltorio(&prefijo, &mut lanzador, trabajo.path(), &entorno);

    assert!(!trabajo.path().join("marca").exists(), "{desenlace:?}");
    assert!(
        matches!(&desenlace, DesenlaceDeOrden::Terminada { exito: false, .. }),
        "{desenlace:?}"
    );
    let Err(detalle) = prueba else {
        panic!("la prueba del envoltorio pasó donde unshare no funciona");
    };
    assert!(detalle.contains("unshare"), "{detalle}");
    let mensaje = mensaje_aislamiento_no_disponible(&de_fabrica.join(" "), &detalle);
    eprintln!("{mensaje}");
    assert!(mensaje.contains("espacios de nombres"), "{mensaje}");
    assert!(mensaje.contains("como bwrap"), "{mensaje}");
    assert!(mensaje.contains(MARCADOR_TAPAS_DE_BWRAP), "{mensaje}");
}

/// Sin un envoltorio que dé permiso para montar, el ayudante no puede tapar las carpetas: no lanza
/// la orden y dice por qué.
#[test]
fn sin_espacio_de_montaje_la_orden_no_se_lanza_y_se_dice_por_que() {
    if es_administrador() {
        eprintln!("como administrador sí se puede montar: no se prueba");
        return;
    }
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let desenlace = lanzar_tapada(
        &config_con(vec!["env".into()]),
        "echo x > marca",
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
    assert!(errores.contains("espacio de montaje"), "{errores}");
    assert!(errores.contains(MARCADOR_TAPAS_DE_BWRAP), "{errores}");
}

/// Si las pruebas corren como administrador del sistema, según `id -u`.
fn es_administrador() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|salida| String::from_utf8_lossy(&salida.stdout).trim() == "0")
}
