//! El código del modelo aislado no recibe el entorno de Programator: las pruebas ocultas del banco y
//! las órdenes aisladas de `preparar:` arrancan con el entorno vacío, más las variables que permite
//! la configuración y las de su tanda. Una variable con un secreto de quien usa Programator (un
//! `GH_TOKEN`, una clave de nube) no le llega.
//!
//! Hace de secreto [`DE_PROGRAMATOR`], que el proceso de estas pruebas siempre tiene y que no está
//! en ninguna lista permitida. Se prueba con el lanzador real, con el entorno que componen el banco
//! y `preparar:` ([`entornos`]); en Linux, además, a través de los envoltorios que se puedan usar
//! aquí. Las órdenes que no se aíslan (`aislamiento = "ninguno"` y las previas de `preparar:`)
//! siguen heredando el entorno.

use programator::banco::comprobacion::lanzador::{
    FormaDeLanzar, LanzadorConEntorno, LanzadorLocal,
};
use programator::banco::comprobacion::local::entornos;
use programator::banco::config::ComprobacionLocal;
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// Una variable que cargo pone en el entorno de las pruebas que lanza: «Note that this applies for
/// running binaries with cargo run and cargo test as well»
/// (<https://doc.rust-lang.org/cargo/reference/environment-variables.html>). Ninguna lista
/// permitida la nombra.
const DE_PROGRAMATOR: &str = "CARGO_PKG_NAME";

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);

/// Cada cuánto se mira la red de la orden, como el valor por defecto.
const VIGILAR_CADA: Duration = Duration::from_millis(50);

/// Lo que precede al valor que ve la orden, para encontrarlo en su salida.
const MARCA: &str = "VISTO=";

/// Una orden que escribe [`MARCA`], el valor de `variable` entre corchetes y el de `TMPDIR` o
/// `TEMP`, una variable de la tanda.
fn eco(variable: &str) -> Vec<String> {
    if cfg!(windows) {
        ["cmd", "/C"]
            .map(String::from)
            .into_iter()
            .chain([format!("echo {MARCA}[%{variable}%] TANDA=[%TEMP%]")])
            .collect()
    } else {
        ["sh", "-c"]
            .map(String::from)
            .into_iter()
            .chain([format!("echo \"{MARCA}[${variable}] TANDA=[$TMPDIR]\"")])
            .collect()
    }
}

/// El valor que vio la orden, como lo escribe [`eco`]: vacío si no la tenía (en Windows, `cmd`
/// deja `%VARIABLE%` tal cual si no existe).
fn lo_visto(salida: &str, variable: &str) -> String {
    let desde = salida
        .find(MARCA)
        .map_or("", |i| &salida[i + MARCA.len()..]);
    let valor = desde
        .strip_prefix('[')
        .and_then(|resto| resto.split_once(']'))
        .map_or("", |(valor, _)| valor);
    if valor == format!("%{variable}%") {
        String::new()
    } else {
        valor.to_string()
    }
}

/// Las variables de este proceso, como las recibe el banco.
fn sistema() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// El entorno del código del modelo que compone el banco con la configuración de fábrica.
fn del_codigo(cache: &Path) -> Vec<(String, String)> {
    entornos(&ComprobacionLocal::default(), cache, 9, &sistema()).del_codigo
}

/// La salida de una orden que terminó, o el desenlace si no.
fn salida(desenlace: &DesenlaceDeOrden) -> String {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => format!("{salida}{errores}"),
        otro => panic!("{otro:?}"),
    }
}

/// Calibra la medida: el proceso de las pruebas sí tiene la variable.
fn valor_de_programator() -> String {
    let valor = std::env::var(DE_PROGRAMATOR).unwrap_or_default();
    assert!(!valor.is_empty(), "cargo no puso {DE_PROGRAMATOR}");
    valor
}

/// Una orden aislada (la forma de lanzar de `espacio_de_nombres`, aquí sin envoltorio delante) no
/// ve la variable de Programator, y sí las de su tanda y el `PATH`, con el que encuentra el
/// intérprete.
#[test]
fn la_orden_aislada_no_recibe_las_variables_de_programator() {
    valor_de_programator();
    let carpeta = tempfile::tempdir().unwrap();
    let mut lanzador = LanzadorLocal::nuevo(FormaDeLanzar::EnEspacioDeRed {
        vigilar_red_cada: VIGILAR_CADA,
    });

    let desenlace = lanzador.lanzar(
        &eco(DE_PROGRAMATOR),
        carpeta.path(),
        &del_codigo(carpeta.path()),
        TOPE,
    );

    let texto = salida(&desenlace);
    assert_eq!(lo_visto(&texto, DE_PROGRAMATOR), "", "{texto}");
    assert!(texto.contains("TANDA=["), "{texto}");
    assert!(!texto.contains("TANDA=[]"), "{texto}");
}

/// Lo que compone el banco para el código del modelo trae el `PATH` del sistema y nada que no
/// esté en la lista permitida; lo de preparar, además, el proxy del sistema para descargar.
#[test]
fn el_entorno_compuesto_lleva_solo_lo_permitido_del_sistema() {
    let carpeta = tempfile::tempdir().unwrap();
    let mut sistema = BTreeMap::new();
    sistema.insert("PATH".to_string(), "/usr/bin".to_string());
    sistema.insert("GH_TOKEN".to_string(), "ghp_secreto".to_string());
    sistema.insert(
        "HTTPS_PROXY".to_string(),
        "http://proxy.empresa:3128".to_string(),
    );

    let compuestos = entornos(&ComprobacionLocal::default(), carpeta.path(), 9, &sistema);

    let tiene = |entorno: &[(String, String)], nombre: &str, valor: &str| {
        entorno.iter().any(|(n, v)| n == nombre && v == valor)
    };
    assert!(tiene(&compuestos.del_codigo, "PATH", "/usr/bin"));
    assert!(tiene(&compuestos.para_preparar, "PATH", "/usr/bin"));
    for entorno in [&compuestos.del_codigo, &compuestos.para_preparar] {
        assert!(
            !entorno.iter().any(|(_, valor)| valor == "ghp_secreto"),
            "{entorno:?}"
        );
    }
    assert!(tiene(
        &compuestos.para_preparar,
        "HTTPS_PROXY",
        "http://proxy.empresa:3128"
    ));
    // El código del modelo sigue con el proxy de la trampa: el del sistema no le llega.
    assert!(!tiene(
        &compuestos.del_codigo,
        "HTTPS_PROXY",
        "http://proxy.empresa:3128"
    ));
}

/// Lo que no se aísla sigue heredando el entorno: el motor y las previas de `preparar:` lo
/// necesitan, y con `aislamiento = "ninguno"` el código ya corre con todos los permisos del
/// usuario.
#[test]
fn la_orden_directa_sigue_heredando_el_entorno() {
    let valor = valor_de_programator();
    let carpeta = tempfile::tempdir().unwrap();
    let mut lanzador = LanzadorLocal::nuevo(FormaDeLanzar::Directa);

    let desenlace = lanzador.lanzar(&eco(DE_PROGRAMATOR), carpeta.path(), &[], TOPE);

    let texto = salida(&desenlace);
    assert_eq!(lo_visto(&texto, DE_PROGRAMATOR), valor, "{texto}");
}

/// En Linux, a través de cada envoltorio que se pueda usar aquí (el de fábrica, si el sistema deja
/// a los usuarios normales crear espacios de nombres, y bwrap con su marca), con el ayudante, las
/// carpetas tapadas y Landlock: el código no ve la variable de Programator.
#[cfg(target_os = "linux")]
#[test]
fn en_linux_el_codigo_aislado_por_el_envoltorio_no_recibe_las_variables_de_programator() {
    use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
    use programator::banco::comprobacion::local::prefijo_de_aislamiento;
    use programator::banco::config::Aislamiento;

    valor_de_programator();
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
    ]
    .map(String::from)
    .to_vec();
    let mut probados = 0;
    for envoltorio in [ComprobacionLocal::default().envoltorio, bwrap] {
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            envoltorio: envoltorio.clone(),
            ..ComprobacionLocal::default()
        };
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let programator = env!("CARGO_BIN_EXE_programator");
        programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
        let mut lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
        let mut argumentos = prefijo_de_aislamiento(&config, &lanzador, cache.path(), &sistema())
            .unwrap()
            .para(trabajo.path());
        argumentos.extend(eco(DE_PROGRAMATOR));
        let entorno = entornos(&config, cache.path(), 9, &sistema()).del_codigo;

        let desenlace = lanzador.lanzar(&argumentos, trabajo.path(), &entorno, TOPE);

        let texto = salida(&desenlace);
        if !texto.contains(MARCA) {
            eprintln!("el envoltorio {envoltorio:?} no aísla aquí: {texto}");
            continue;
        }
        probados += 1;
        assert_eq!(lo_visto(&texto, DE_PROGRAMATOR), "", "{texto}");
    }
    eprintln!("envoltorios probados: {probados}");
}
