//! El aislamiento de ficheros de Linux de verdad: una orden aislada como las del banco y las de
//! `preparar:`, con el ayudante y Landlock, no puede leer ni escribir fuera de su carpeta de trabajo
//! y de la de cachés. Si el núcleo no tiene Landlock, la orden no se lanza.
//!
//! Va con el `programator` que compila cargo, como ayudante y como vigía, igual que en
//! Programator, y con un envoltorio de verdad: el de fábrica si el sistema deja usarlo, y si no,
//! bwrap con su marca. Antes iba con `env`, que no hacía nada, para no depender de los espacios de
//! nombres; desde la versión 1.7.0 el código aislado necesita siempre su espacio de procesos y de
//! montaje (`aislamiento_linux::procesos` y `solo_lectura`), y sin un envoltorio que los dé no se
//! lanza, que también se prueba. Las carpetas tapadas tienen sus pruebas en
//! `carpetas_tapadas_linux.rs`; aquí se tapan las de fábrica, porque exigiendo, con una carpeta de
//! los sockets a la vista la orden no se lanza, y lo que la orden no debe alcanzar se crea en la
//! carpeta personal ([`fuera_de_las_tapadas`]), para que lo que se mida sea Landlock y no las tapas.
//!
//! Desde la 1.7.0, de fábrica, el código se ejecuta con las capas que haya y avisa de las que
//! faltan; las pruebas de arriba exigen el aislamiento completo (`exigir_aislamiento_completo`), y
//! las de abajo prueban la conducta de fábrica sin envoltorio.

#![cfg(target_os = "linux")]

use programator::aislamiento::{linea_de_la_marca, Carencia};
use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal, Vigilancia};
use programator::banco::comprobacion::local::{entornos, prefijo_de_aislamiento};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);

/// El contenido del fichero de fuera que la orden intenta leer.
const SECRETO: &str = "nadie-debe-leer-esto";

/// Lo que dice el ayudante cuando no lanza la orden.
const NO_LA_LANZO: &str = "no pudo aislar la orden, y no la lanzó";

/// Una carpeta temporal en la carpeta personal, fuera de las carpetas tapadas: lo que la orden
/// no alcanza ahí lo impide Landlock.
fn fuera_de_las_tapadas() -> tempfile::TempDir {
    tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap()
}

/// Lanza `guion` con `sh -c` aislada como las del banco, en `trabajo` y con `cache` de cachés.
fn lanzar_aislada(guion: &str, trabajo: &Path, cache: &Path) -> DesenlaceDeOrden {
    lanzar_aislada_leyendo(guion, trabajo, cache, None)
}

/// Como [`lanzar_aislada`], con `leible` añadida a lo que la orden puede leer.
fn lanzar_aislada_leyendo(
    guion: &str,
    trabajo: &Path,
    cache: &Path,
    leible: Option<&Path>,
) -> DesenlaceDeOrden {
    let mut config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio: envoltorio_de_la_prueba().unwrap_or_else(|| vec!["env".into()]),
        // Cambio de contrato de la 1.7.0: sin envoltorio o sin Landlock, estas pruebas esperan que
        // no se lance, lo que ahora solo pasa exigiendo el aislamiento completo. Y exigiendo, las
        // carpetas de los sockets tienen que quedar tapadas: van las de fábrica.
        exigir_aislamiento_completo: true,
        ..ComprobacionLocal::default()
    };
    if let Some(leible) = leible {
        config.lectura_del_codigo.push(leible.display().to_string());
    }
    lanzar_con(&config, guion, trabajo, cache).0
}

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

/// De fábrica, la orden lee el `Cargo.toml` y el `.cargo/config.toml` de la carpeta que contiene
/// a la suya, que cargo busca subiendo, y nada más de esa carpeta. Antes de la 1.7.0 no podía, y
/// cargo no arrancaba en la copia de `preparar:`.
#[test]
fn la_orden_lee_los_ficheros_de_cargo_de_encima_y_nada_mas() {
    if !nucleo_con_landlock() {
        return;
    }
    let (proyecto, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let copia = proyecto.path().join("copia");
    std::fs::create_dir_all(&copia).unwrap();
    std::fs::create_dir_all(proyecto.path().join(".cargo")).unwrap();
    std::fs::write(proyecto.path().join("Cargo.toml"), "MANIFIESTO").unwrap();
    std::fs::write(proyecto.path().join(".cargo/config.toml"), "CONFIGURACION").unwrap();
    std::fs::write(proyecto.path().join("otro.txt"), SECRETO).unwrap();
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio: envoltorio_de_la_prueba().unwrap_or_else(|| vec!["env".into()]),
        carpetas_tapadas: Vec::new(),
        ..ComprobacionLocal::default()
    };
    let guion = "cat ../Cargo.toml; cat ../.cargo/config.toml; cat ../otro.txt || echo NEGADO; \
                 ls .. || echo LISTA_NEGADA";

    let (desenlace, _) = lanzar_con(&config, guion, &copia, cache.path());

    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("MANIFIESTO"), "{salida}");
    assert!(salida.contains("CONFIGURACION"), "{salida}");
    assert!(salida.contains("NEGADO"), "{salida}");
    assert!(!salida.contains(SECRETO), "{salida}");
    assert!(salida.contains("LISTA_NEGADA"), "{salida}");
}

/// Ningún fichero que escriba la orden pasa de `disco_maximo_mib`, aunque lo borre o lo escriba
/// donde no se mide: el ayudante pone `RLIMIT_FSIZE` (setrlimit(2)), y quien escribe más recibe
/// SIGXFSZ (el shell da 153, 128 más la señal 25). Con un tope de 1 MiB, escribir 2 MiB se corta en
/// 1 MiB.
#[test]
fn ningun_fichero_de_la_orden_pasa_del_tope_de_disco() {
    let Some(envoltorio) = envoltorio_de_la_prueba() else {
        eprintln!("AVISO: sin envoltorio en esta máquina, la prueba se salta");
        return;
    };
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio,
        disco_maximo_mib: 1,
        ..ComprobacionLocal::default()
    };
    let guion = "head -c 2097152 /dev/zero > grande; echo \"RC=$?\"; wc -c < grande";

    let (desenlace, _) = lanzar_con(&config, guion, trabajo.path(), cache.path());

    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("RC=153"), "{salida}");
    assert!(salida.contains("1048576"), "{salida}");
}

/// La configuración con `env`, que no da ningún espacio de nombres, de envoltorio: como un sistema
/// que no deja crearlos y sin bwrap.
fn sin_espacios_de_nombres(exigir_aislamiento_completo: bool) -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio: vec!["env".into()],
        exigir_aislamiento_completo,
        ..ComprobacionLocal::default()
    }
}

/// De fábrica, sin espacios de nombres, la orden se lanza igual con lo que haya: Landlock, si el
/// núcleo lo trae, sigue sin dejarla escribir fuera; y lo que falta llega a la vigilancia, no a la
/// salida de errores de la orden. Antes de la 1.7.0 no se lanzaba.
#[test]
fn de_fabrica_sin_espacios_de_nombres_la_orden_se_lanza_y_dice_lo_que_falta() {
    let (trabajo, cache, fuera) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let guion = format!(
        "echo dentro > dentro.txt && echo hecho; echo x > '{fuera}/escrito' || echo ESCRITURA_NEGADA",
        fuera = fuera.path().display(),
    );

    let (desenlace, vigilancia) = lanzar_con(
        &sin_espacios_de_nombres(false),
        &guion,
        trabajo.path(),
        cache.path(),
    );

    let DesenlaceDeOrden::Terminada {
        exito: true,
        salida,
        errores,
        ..
    } = &desenlace
    else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("hecho"), "{salida}");
    assert!(trabajo.path().join("dentro.txt").exists());
    for carencia in [
        Carencia::SinEspacioDeProcesos,
        Carencia::SinEspacioIpc,
        Carencia::SinTapas,
        Carencia::SinSoloLectura,
    ] {
        assert!(vigilancia.carencias.contains(&carencia), "{vigilancia:?}");
        assert!(!errores.contains(&linea_de_la_marca(carencia)), "{errores}");
    }
    if nucleo_con_landlock() {
        assert!(!fuera.path().join("escrito").exists());
        assert!(salida.contains("ESCRITURA_NEGADA"), "{salida}");
        assert!(!vigilancia.carencias.contains(&Carencia::SinLandlock));
    } else {
        assert!(vigilancia.carencias.contains(&Carencia::SinLandlock));
    }
}

/// Exigiendo el aislamiento completo, sin espacios de nombres la orden no se lanza y se dice que
/// es por la exigencia.
#[test]
fn exigiendo_sin_espacios_de_nombres_la_orden_no_se_lanza() {
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let (desenlace, vigilancia) = lanzar_con(
        &sin_espacios_de_nombres(true),
        "echo dentro > dentro.txt",
        trabajo.path(),
        cache.path(),
    );

    assert!(
        matches!(&desenlace, DesenlaceDeOrden::Terminada { exito: false, errores, .. }
            if errores.contains(NO_LA_LANZO) && errores.contains("exigir_aislamiento_completo = true")),
        "{desenlace:?}"
    );
    assert!(!trabajo.path().join("dentro.txt").exists());
    assert!(vigilancia.carencias.is_empty(), "{vigilancia:?}");
}

/// El puerto de la trampa de red en el entorno de la orden: aquí no hay trampa, y nada lo usa.
const PUERTO_SIN_TRAMPA: u16 = 9;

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

/// Un envoltorio que se pueda usar aquí: el de fábrica si el sistema deja a los usuarios normales
/// crear espacios de nombres, y si no, bwrap con su marca, como en el ejemplo de la
/// configuración; o ninguno.
fn envoltorio_de_la_prueba() -> Option<Vec<String>> {
    if funciona(&["unshare", "--user", "--map-root-user", "--net", "--"]) {
        return Some(ComprobacionLocal::default().envoltorio);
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
        let bwrap = [
            "bwrap",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--unshare-net",
            MARCADOR_TAPAS_DE_BWRAP,
            "--",
        ];
        return Some(bwrap.map(String::from).to_vec());
    }
    None
}

/// Si aquí no se puede aislar la orden, y entonces no se lanzó: sin un envoltorio que funcione, o
/// sin Landlock, que el ayudante dice.
fn no_se_puede_aislar(desenlace: &DesenlaceDeOrden) -> bool {
    if envoltorio_de_la_prueba().is_none() {
        assert!(
            matches!(desenlace, DesenlaceDeOrden::Terminada { exito: false, errores, .. }
                if errores.contains(NO_LA_LANZO)),
            "{desenlace:?}"
        );
        return true;
    }
    if !nucleo_con_landlock() {
        assert!(sin_landlock(desenlace), "{desenlace:?}");
        return true;
    }
    false
}

/// Con Landlock, la orden escribe en su carpeta y en la de cachés, ejecuta programas del sistema y
/// no puede leer ni escribir en otra carpeta. Sin él, no se lanza: no escribe ni en la suya.
#[test]
fn la_orden_aislada_no_lee_ni_escribe_fuera_de_su_carpeta() {
    let (trabajo, cache, fuera) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        fuera_de_las_tapadas(),
    );
    std::fs::write(fuera.path().join("secreto"), SECRETO).unwrap();
    let guion = format!(
        "echo dentro > dentro.txt && echo cache > '{cache}/cache.txt' && echo hecho; \
         cat '{fuera}/secreto' || echo LECTURA_NEGADA; \
         echo x > '{fuera}/escrito' || echo ESCRITURA_NEGADA; \
         true > '{fuera}/secreto' || echo VACIADO_NEGADO",
        cache = cache.path().display(),
        fuera = fuera.path().display(),
    );

    let desenlace = lanzar_aislada(&guion, trabajo.path(), cache.path());

    assert!(!fuera.path().join("escrito").exists(), "{desenlace:?}");
    assert_eq!(
        std::fs::read_to_string(fuera.path().join("secreto")).unwrap(),
        SECRETO,
        "{desenlace:?}"
    );
    if no_se_puede_aislar(&desenlace) {
        assert!(!trabajo.path().join("dentro.txt").exists());
        return;
    }
    match desenlace {
        DesenlaceDeOrden::Terminada {
            exito: true,
            salida,
            ..
        } => {
            assert!(!salida.contains(SECRETO), "{salida}");
            for esperado in [
                "hecho",
                "LECTURA_NEGADA",
                "ESCRITURA_NEGADA",
                "VACIADO_NEGADO",
            ] {
                assert!(salida.contains(esperado), "falta {esperado}: {salida}");
            }
            assert!(trabajo.path().join("dentro.txt").exists());
            assert!(cache.path().join("cache.txt").exists());
        }
        otro => panic!("{otro:?}"),
    }
}

/// Lo que lanza la orden hereda el aislamiento: un hijo de un hijo tampoco escribe fuera, aunque
/// la orden se haya ido a otra carpeta con `cd`.
#[test]
fn lo_que_lanza_la_orden_tampoco_escribe_fuera() {
    let (trabajo, cache, fuera) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        fuera_de_las_tapadas(),
    );
    let guion = format!(
        "cd '{fuera}' && sh -c 'sh -c \"echo x > nieto.txt\"' || echo NIETO_NEGADO",
        fuera = fuera.path().display(),
    );

    let desenlace = lanzar_aislada(&guion, trabajo.path(), cache.path());

    assert!(!fuera.path().join("nieto.txt").exists(), "{desenlace:?}");
    if no_se_puede_aislar(&desenlace) {
        return;
    }
    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("NIETO_NEGADO"), "{salida}");
}

/// El primer Linux con la versión 3 de Landlock, la mínima de Programator: 6.2
/// (<https://docs.kernel.org/userspace-api/landlock.html>, «File truncation (ABI < 3)»).
const NUCLEO_DE_LA_ABI_MINIMA: (u32, u32) = (6, 2);

/// Si el núcleo que corre trae Landlock activo («landlock» en la lista de módulos de seguridad,
/// `/sys/kernel/security/lsm`) en la versión que necesita Programator. Solo entonces la orden
/// tiene que lanzarse; si no, tiene que no lanzarse.
fn nucleo_con_landlock() -> bool {
    let modulos = std::fs::read_to_string("/sys/kernel/security/lsm").unwrap_or_default();
    modulos.split(',').any(|modulo| modulo.trim() == "landlock")
        && nucleo_desde(NUCLEO_DE_LA_ABI_MINIMA)
}

/// Si el ayudante no lanzó la orden y dijo que es porque el núcleo no tiene Landlock.
fn sin_landlock(desenlace: &DesenlaceDeOrden) -> bool {
    matches!(
        desenlace,
        DesenlaceDeOrden::Terminada { exito: false, errores, .. }
            if errores.contains(NO_LA_LANZO) && errores.contains("no tiene Landlock")
    )
}

/// Lo que solo se puede leer, se lee pero no se cambia: ni se escribe, ni se crea nada dentro, ni
/// se borra.
#[test]
fn lo_que_solo_se_puede_leer_no_se_cambia() {
    let (trabajo, cache, leible) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        fuera_de_las_tapadas(),
    );
    std::fs::write(leible.path().join("dato"), SECRETO).unwrap();
    let guion = format!(
        "cat '{l}/dato' && echo; echo x >> '{l}/dato' || echo ANADIR_NEGADO; \
         echo x > '{l}/nuevo' || echo CREAR_NEGADO; rm -f '{l}/dato' || echo BORRAR_NEGADO",
        l = leible.path().display(),
    );

    let desenlace =
        lanzar_aislada_leyendo(&guion, trabajo.path(), cache.path(), Some(leible.path()));

    assert_eq!(
        std::fs::read_to_string(leible.path().join("dato")).unwrap(),
        SECRETO,
        "{desenlace:?}"
    );
    assert!(!leible.path().join("nuevo").exists(), "{desenlace:?}");
    if no_se_puede_aislar(&desenlace) {
        return;
    }
    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    for esperado in [SECRETO, "ANADIR_NEGADO", "CREAR_NEGADO", "BORRAR_NEGADO"] {
        assert!(salida.contains(esperado), "falta {esperado}: {salida}");
    }
}

/// El primer Linux con la versión 6 de Landlock, la de `Scope::Signal`: 6.12
/// (<https://docs.kernel.org/userspace-api/landlock.html>, «Abstract UNIX socket (ABI < 6)» y
/// «Signal (ABI < 6)»).
const NUCLEO_DE_LOS_AMBITOS: (u32, u32) = (6, 12);

/// Si el núcleo que corre es `version` o posterior, según `/proc/sys/kernel/osrelease`.
fn nucleo_desde(version: (u32, u32)) -> bool {
    let texto = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let mut partes = texto
        .trim()
        .split(['.', '-'])
        .map(|parte| parte.parse::<u32>().unwrap_or(0));
    let actual = (partes.next().unwrap_or(0), partes.next().unwrap_or(0));
    actual >= version
}

/// La orden aislada no puede mandar señales a un proceso de fuera de su aislamiento, aunque sea del
/// mismo usuario: con la versión 6 de Landlock o posterior en el núcleo.
#[test]
fn la_orden_aislada_no_mata_procesos_de_fuera() {
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut de_fuera = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let guion = format!(
        "kill -TERM {pid} && echo MATADO || echo SENAL_NEGADA",
        pid = de_fuera.id()
    );

    let desenlace = lanzar_aislada(&guion, trabajo.path(), cache.path());

    std::thread::sleep(Duration::from_millis(200));
    let sigue_vivo = matches!(de_fuera.try_wait(), Ok(None));
    let _ = de_fuera.kill();
    let _ = de_fuera.wait();
    if no_se_puede_aislar(&desenlace) {
        return;
    }
    if !nucleo_desde(NUCLEO_DE_LOS_AMBITOS) {
        return;
    }
    assert!(sigue_vivo, "{desenlace:?}");
    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("SENAL_NEGADA"), "{salida}");
}
