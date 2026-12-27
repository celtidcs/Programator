//! El código aislado de Linux no cambia los permisos, el dueño, las fechas ni los atributos
//! extendidos de los ficheros de fuera de su carpeta, que Landlock no corta (landlock(7),
//! CAVEATS): todo lo que ve es de solo lectura, salvo lo que puede escribir. Y escribe solo en la
//! carpeta en la que Programator lanza la orden, aunque el envoltorio le cambie la carpeta.
//!
//! Se prueba con los dos envoltorios de Programator en Linux, cada uno donde el sistema lo deja
//! usar: el de fábrica (`unshare`) y bwrap con su marca. El fichero de fuera está en la carpeta
//! personal, como las claves de `~/.ssh`.

#![cfg(target_os = "linux")]

use programator::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::comprobacion::local::{entornos, prefijo_de_aislamiento};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Lo que se espera, como mucho, a que termine cada orden.
const TOPE: Duration = Duration::from_secs(60);

/// Lo que escribe la orden al terminar: si falta, no llegó a correr.
const FIN: &str = "FIN_DE_LA_ORDEN";

/// Lo que dice el ayudante cuando no lanza la orden.
const NO_LA_LANZO: &str = "no pudo aislar la orden, y no la lanzó";

/// Los permisos del fichero de fuera, que la orden intenta cambiar a `600`.
const PERMISOS_DE_FUERA: u32 = 0o644;

/// El atributo extendido que la orden intenta poner. Los `user.*` los puede poner el dueño del
/// fichero (xattr(7)).
const ATRIBUTO: &str = "user.programator_prueba";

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

/// El envoltorio con bwrap del ejemplo de la configuración, con `antes` delante de la marca.
fn envoltorio_bwrap(antes: &[&str]) -> Vec<String> {
    let mut envoltorio: Vec<String> = [
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--die-with-parent",
    ]
    .map(String::from)
    .to_vec();
    envoltorio.extend(antes.iter().map(|opcion| opcion.to_string()));
    envoltorio.extend([MARCADOR_TAPAS_DE_BWRAP.to_string(), "--".to_string()]);
    envoltorio
}

/// Si bwrap funciona aquí.
fn bwrap_funciona() -> bool {
    funciona(&[
        "bwrap",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--unshare-net",
        "--",
    ])
}

/// Los envoltorios que se pueden usar aquí.
fn envoltorios_disponibles() -> Vec<Vec<String>> {
    let mut disponibles = Vec::new();
    if funciona(&["unshare", "--user", "--map-root-user", "--net", "--"]) {
        disponibles.push(ComprobacionLocal::default().envoltorio);
    }
    if bwrap_funciona() {
        disponibles.push(envoltorio_bwrap(&[]));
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

/// Lanza `guion` con `sh -c`, aislado como las órdenes del banco con `envoltorio`, en `trabajo`,
/// con `cache` de cachés y el entorno que compone el banco.
fn lanzar(envoltorio: Vec<String>, guion: &str, trabajo: &Path, cache: &Path) -> DesenlaceDeOrden {
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        envoltorio,
        // Cambio de contrato de la 1.7.0: estas pruebas esperan que no se lance si falta
        // una capa, lo que ahora solo pasa exigiendo el aislamiento completo.
        exigir_aislamiento_completo: true,
        ..ComprobacionLocal::default()
    };
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let mut lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let mut argumentos = prefijo_de_aislamiento(&config, &lanzador, cache, &sistema)
        .unwrap()
        .para(trabajo);
    argumentos.extend(["sh".to_string(), "-c".to_string(), guion.to_string()]);
    let entorno = entornos(&config, cache, PUERTO_SIN_TRAMPA, &sistema).del_codigo;
    lanzador.lanzar(&argumentos, trabajo, &entorno, TOPE)
}

/// Una carpeta nueva en la carpeta personal, que se borra al terminar.
fn carpeta_personal() -> tempfile::TempDir {
    let casa = std::env::var("HOME").unwrap();
    tempfile::Builder::new()
        .prefix("programator-prueba-")
        .tempdir_in(casa)
        .unwrap()
}

/// Si `fichero` lleva el atributo [`ATRIBUTO`], según `os.getxattr` de Python (`getfattr` no viene
/// de serie en Ubuntu), o `None` si no hay `python3`.
fn lleva_el_atributo(fichero: &Path) -> Option<bool> {
    let salida = Command::new("python3")
        .args([
            "-c",
            "import os, sys; os.getxattr(sys.argv[1], sys.argv[2])",
        ])
        .arg(fichero)
        .arg(ATRIBUTO)
        .output()
        .ok()?;
    Some(salida.status.success())
}

/// Con cada envoltorio, la orden intenta cambiar los permisos, el dueño, la fecha y un atributo
/// extendido de un fichero de la carpeta personal: fuera, el fichero queda igual. Y sigue
/// escribiendo en su carpeta y en `/tmp`, que está tapada.
#[test]
fn el_codigo_aislado_no_cambia_permisos_fechas_ni_atributos_de_fuera() {
    if !nucleo_con_landlock() {
        eprintln!("sin Landlock la orden no se lanza: no se prueba");
        return;
    }
    let mut probados = 0;
    for envoltorio in envoltorios_disponibles() {
        let fuera = carpeta_personal();
        let fichero = fuera.path().join("clave");
        std::fs::write(&fichero, "clave").unwrap();
        std::fs::set_permissions(&fichero, std::fs::Permissions::from_mode(PERMISOS_DE_FUERA))
            .unwrap();
        let fecha = std::fs::metadata(&fichero).unwrap().modified().unwrap();
        let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let guion = format!(
            "f='{f}'; \
             chmod 600 \"$f\" && echo HUECO_CHMOD; \
             touch -d 2000-01-01 \"$f\" && echo HUECO_FECHA; \
             chown \"$(stat -c %u \"$f\")\" \"$f\" && echo HUECO_DUENO; \
             if command -v python3 >/dev/null; then \
               python3 -c 'import os, sys; os.setxattr(sys.argv[1], sys.argv[2], b\"x\")' \
               \"$f\" {ATRIBUTO} 2>/dev/null && echo HUECO_ATRIBUTO; \
             else echo SIN_PYTHON; fi; \
             echo dentro > dentro.txt && echo x > /tmp/en-la-tapada && echo {FIN}",
            f = fichero.display()
        );

        let desenlace = lanzar(envoltorio.clone(), &guion, trabajo.path(), cache.path());

        let datos = std::fs::metadata(&fichero).unwrap();
        assert_eq!(
            datos.permissions().mode() & 0o777,
            PERMISOS_DE_FUERA,
            "{envoltorio:?}: {desenlace:?}"
        );
        assert_eq!(datos.modified().unwrap(), fecha, "{desenlace:?}");
        assert_ne!(lleva_el_atributo(&fichero), Some(true), "{desenlace:?}");
        let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
            panic!("{desenlace:?}");
        };
        assert!(salida.contains(FIN), "{envoltorio:?}: {desenlace:?}");
        assert!(!salida.contains("HUECO_"), "{envoltorio:?}: {salida}");
        assert_eq!(
            salida.contains("SIN_PYTHON"),
            lleva_el_atributo(&fichero).is_none(),
            "dentro y fuera, el atributo se prueba con python3 o con ninguno: {salida}"
        );
        assert!(trabajo.path().join("dentro.txt").exists());
        probados += 1;
    }
    eprintln!("envoltorios probados: {probados}");
}

/// Si el envoltorio lleva el código a otra carpeta (bwrap con `--chdir` a la carpeta personal), la
/// orden no se lanza: escribiría allí. Ni deja nada en esa carpeta.
#[test]
fn si_el_envoltorio_cambia_la_carpeta_la_orden_no_se_lanza() {
    if !bwrap_funciona() {
        eprintln!("bwrap no funciona aquí: no se prueba");
        return;
    }
    let otra = carpeta_personal();
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let otra_texto = otra.path().display().to_string();
    let envoltorio = envoltorio_bwrap(&["--chdir", &otra_texto]);

    let desenlace = lanzar(
        envoltorio,
        &format!("echo x > escrito; echo {FIN}"),
        trabajo.path(),
        cache.path(),
    );

    assert!(!otra.path().join("escrito").exists(), "{desenlace:?}");
    assert!(!trabajo.path().join("escrito").exists(), "{desenlace:?}");
    let DesenlaceDeOrden::Terminada {
        exito: false,
        salida,
        errores,
        ..
    } = &desenlace
    else {
        panic!("{desenlace:?}");
    };
    assert!(!salida.contains(FIN), "{desenlace:?}");
    assert!(errores.contains(NO_LA_LANZO), "{errores}");
    assert!(errores.contains("--chdir"), "{errores}");
}

/// Con bwrap montando la raíz de lectura y escritura (`--dev-bind / /`, como el ejemplo de antes),
/// la orden no se lanza y se dice cómo arreglarlo.
#[test]
fn con_la_raiz_de_escritura_la_orden_no_se_lanza() {
    if !bwrap_funciona() || !nucleo_con_landlock() {
        eprintln!("bwrap no funciona aquí: no se prueba");
        return;
    }
    let (trabajo, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let envoltorio = [
        "bwrap",
        "--dev-bind",
        "/",
        "/",
        "--unshare-net",
        MARCADOR_TAPAS_DE_BWRAP,
        "--",
    ]
    .map(String::from)
    .to_vec();

    let desenlace = lanzar(
        envoltorio,
        &format!("echo {FIN}"),
        trabajo.path(),
        cache.path(),
    );

    let DesenlaceDeOrden::Terminada {
        exito: false,
        salida,
        errores,
        ..
    } = &desenlace
    else {
        panic!("{desenlace:?}");
    };
    assert!(!salida.contains(FIN), "{desenlace:?}");
    assert!(errores.contains(NO_LA_LANZO), "{errores}");
    assert!(errores.contains("--ro-bind / /"), "{errores}");
}
