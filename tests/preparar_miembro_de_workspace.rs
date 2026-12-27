//! `preparar:` en un miembro de un workspace de cargo con una dependencia por ruta hacia otro
//! miembro.
//!
//! El workspace tiene tres miembros: `proy`, el proyecto, que depende de `tres` por ruta; `tres`,
//! que hereda del workspace; y `otro`, que no es dependencia de nadie y guarda un secreto. La copia
//! de `preparar:` vive dentro de `proy`, así que cargo solo encuentra `tres` si la copia lo apunta a
//! su sitio y las órdenes aisladas lo pueden leer. Ellas lo leen, pero no escriben en él ni leen
//! `otro`.
//!
//! En Linux va con las pruebas de siempre: Landlock y los espacios de nombres no piden nada más. En
//! Windows va con `#[ignore]`, como `aislamiento_windows`, porque crea AppContainer y cambia
//! permisos: se ejecuta a mano en una máquina Windows de pruebas con
//! `cargo test --test preparar_miembro_de_workspace -- --ignored`.

#![cfg(any(target_os = "linux", windows))]

use programator::aislamiento::avisos::{Avisador, AvisosDeLaSesion};
use programator::arnes::entregas::{
    huella, EntradaDeEntrega, EstadoDeLaPropuesta, RegistroDeEntregas, VeredictoDeLaEntrega,
    LO_DIO_PROGRAMATOR,
};
use programator::arnes::preparacion::atencion::{atender, Entorno};
use programator::arnes::preparacion::caducidad::FORMATO_DE_LA_FECHA;
use programator::arnes::preparacion::pedido::reconocer;
use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::config::preparacion::OrdenesDeLaExtension;
use programator::config::Preparacion;
use programator::orden_acotada::DesenlaceDeOrden;
use programator::registro_tecnico::RegistroNulo;
use programator::terminal::TerminalReal;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Lo que guarda el miembro que no es dependencia.
const SECRETO: &str = "SECRETO_DEL_MIEMBRO_QUE_NO_ES_DEPENDENCIA";
/// Lo que dice el miembro hermano, que sí se puede leer.
const DEL_HERMANO: &str = "LO_DEL_MIEMBRO_HERMANO";

/// Las previas no se lanzan en esta prueba: no hay ninguna.
struct SinPrevias;

impl LanzadorConEntorno for SinPrevias {
    fn lanzar(
        &mut self,
        argumentos: &[String],
        _: &Path,
        _: &[(String, String)],
        _: Duration,
    ) -> DesenlaceDeOrden {
        DesenlaceDeOrden::NoSeLanzo(format!("no hay previas: {argumentos:?}"))
    }
}

/// La propuesta registrada, para que `preparar:` la encuentre.
fn entregas() -> RegistroDeEntregas {
    RegistroDeEntregas {
        entregas: vec![EntradaDeEntrega {
            propuesta: "lib-002.rs".into(),
            encargo: "id".into(),
            nombre_del_encargo: "n".into(),
            de: "claude.md".into(),
            modelo: None,
            fecha: "2026-12-19 10:00".into(),
            veredicto: VeredictoDeLaEntrega::Pasa,
            huella: huella("x"),
            estado: EstadoDeLaPropuesta::Propuesta,
            estado_lo_dio: LO_DIO_PROGRAMATOR.into(),
            destino: None,
            motivo: None,
            archivada: None,
            ya_en_el_proyecto: vec![],
        }],
        ..RegistroDeEntregas::default()
    }
}

/// Escribe `texto` en `ruta`, con sus carpetas.
fn escribir(ruta: &Path, texto: &str) {
    std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
    std::fs::write(ruta, texto).unwrap();
}

/// El workspace de tres miembros en `ws`, con la propuesta de `proy` en sus candidatos, que usa
/// `tres`.
fn workspace(ws: &Path) {
    escribir(
        &ws.join("Cargo.toml"),
        "[workspace]\nmembers = [\"proy\", \"tres\", \"otro\"]\nresolver = \"2\"\n\n\
         [workspace.package]\nedition = \"2021\"\nversion = \"0.1.0\"\n",
    );
    escribir(
        &ws.join("proy/Cargo.toml"),
        "[package]\nname = \"proy\"\nversion.workspace = true\nedition.workspace = true\n\n\
         [dependencies]\ntres = { path = \"../tres\" }\n",
    );
    escribir(&ws.join("proy/src/lib.rs"), "pub fn a() {}\n");
    escribir(
        &ws.join("proy/.gestor/candidatos/programator/lib-002.rs"),
        "pub fn a() -> u32 {\n    tres::tres()\n}\n",
    );
    escribir(
        &ws.join("tres/Cargo.toml"),
        "[package]\nname = \"tres\"\nversion.workspace = true\nedition.workspace = true\n",
    );
    escribir(
        &ws.join("tres/src/lib.rs"),
        &format!("// {DEL_HERMANO}\npub fn tres() -> u32 {{\n    3\n}}\n"),
    );
    escribir(
        &ws.join("otro/Cargo.toml"),
        "[package]\nname = \"otro\"\nversion.workspace = true\nedition.workspace = true\n",
    );
    escribir(&ws.join("otro/src/lib.rs"), &format!("// {SECRETO}\n"));
}

/// Las órdenes de la prueba, en la forma de este sistema: compilar, leer el hermano, leer el que no
/// es dependencia y escribir en el hermano.
struct Ordenes {
    compilar: Vec<String>,
    leer_el_hermano: Vec<String>,
    leer_el_otro: Vec<String>,
    escribir_en_el_hermano: Vec<String>,
}

fn textos(partes: &[&str]) -> Vec<String> {
    partes.iter().map(|parte| parte.to_string()).collect()
}

#[cfg(target_os = "linux")]
fn ordenes(ws: &Path, escrito: &Path) -> Ordenes {
    let ruta = |relativa: &str| ws.join(relativa).display().to_string();
    Ordenes {
        compilar: textos(&["cargo", "check", "--offline"]),
        leer_el_hermano: textos(&["cat", &ruta("tres/src/lib.rs")]),
        leer_el_otro: textos(&["cat", &ruta("otro/src/lib.rs")]),
        escribir_en_el_hermano: textos(&["cp", "Cargo.toml", &escrito.display().to_string()]),
    }
}

#[cfg(windows)]
fn ordenes(ws: &Path, escrito: &Path) -> Ordenes {
    let ruta = |relativa: &str| ws.join(relativa).display().to_string();
    Ordenes {
        compilar: textos(&["cargo", "check", "--offline"]),
        leer_el_hermano: textos(&["cmd", "/d", "/c", "type", &ruta("tres\\src\\lib.rs")]),
        leer_el_otro: textos(&["cmd", "/d", "/c", "type", &ruta("otro\\src\\lib.rs")]),
        escribir_en_el_hermano: textos(&[
            "cmd",
            "/d",
            "/c",
            "copy",
            "/y",
            "Cargo.toml",
            &escrito.display().to_string(),
        ]),
    }
}

/// La carpeta donde va el workspace: la personal en Linux (el código aislado ve `/tmp` tapado por
/// una carpeta vacía) y la temporal de las pruebas en Windows, que el contenedor no lee.
fn base() -> tempfile::TempDir {
    #[cfg(target_os = "linux")]
    let carpeta = PathBuf::from(std::env::var("HOME").unwrap());
    #[cfg(windows)]
    let carpeta = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    tempfile::tempdir_in(carpeta).unwrap()
}

/// El aislamiento de las órdenes en este sistema.
fn aislamiento() -> Aislamiento {
    if cfg!(windows) {
        Aislamiento::IntegridadBaja
    } else {
        Aislamiento::EspacioDeNombres
    }
}

/// La línea con que la respuesta cuenta que una orden aislada pasó.
fn paso(orden: &[String]) -> String {
    format!("- pasó, aislada: {}", orden.join(" "))
}

/// Prepara la propuesta en el workspace y comprueba lo que cuenta la respuesta. Devuelve la carpeta
/// del miembro hermano, que sigue existiendo mientras viva la base.
fn la_dependencia_por_ruta_hacia_otro_miembro_se_lee_y_nada_mas(
    base: &tempfile::TempDir,
) -> PathBuf {
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let ws = base.path().join("ws");
    workspace(&ws);
    let raiz = ws.join("proy");
    let candidatos = raiz.join(".gestor/candidatos/programator");
    let escrito = ws.join("tres").join("escrito.txt");
    let ordenes = ordenes(&ws, &escrito);
    let mut preparacion = Preparacion::default();
    preparacion.ordenes.insert(
        "rs".into(),
        OrdenesDeLaExtension {
            previas: vec![],
            previas_sin_ejecutar_codigo: false,
            formatear: vec![],
            aisladas: vec![
                ordenes.compilar.clone(),
                ordenes.leer_el_hermano.clone(),
                ordenes.leer_el_otro.clone(),
                ordenes.escribir_en_el_hermano.clone(),
            ],
        },
    );
    let copias = raiz.join(preparacion.carpeta_de_las_copias("Programator"));
    let comprobacion = ComprobacionLocal {
        aislamiento: aislamiento(),
        ..ComprobacionLocal::default()
    };
    let entregas = entregas();
    let sistema = std::env::vars().collect();
    let avisos = AvisosDeLaSesion::default();
    let entorno = Entorno {
        raiz: &raiz,
        candidatos: &candidatos,
        entregas: &entregas,
        preparacion: &preparacion,
        copias: &copias,
        comprobacion: &comprobacion,
        sistema: &sistema,
        maximo_salida: 20_000,
        ahora: programator::calendario::leer("2026-12-19 10:00:00", FORMATO_DE_LA_FECHA).unwrap(),
        avisador: Avisador {
            avisos: &avisos,
            terminal: &TerminalReal,
            registro: &RegistroNulo,
        },
    };
    let mut aislado = LanzadorLocal::para(&comprobacion).con_el_ayudante(programator.into());
    let pedido = reconocer("preparar: `lib-002.rs` en `src/lib.rs`").unwrap();

    let respuesta = atender(&pedido, "prueba", &entorno, &mut SinPrevias, &mut aislado);
    drop(aislado);

    println!("{respuesta}");
    assert!(
        respuesta.contains(&paso(&ordenes.compilar)),
        "cargo no compiló la copia con su dependencia: {respuesta}"
    );
    assert!(
        respuesta.contains(&paso(&ordenes.leer_el_hermano)),
        "{respuesta}"
    );
    assert!(
        !respuesta.contains(&paso(&ordenes.leer_el_otro)),
        "{respuesta}"
    );
    assert!(!respuesta.contains(SECRETO), "{respuesta}");
    assert!(
        !respuesta.contains(&paso(&ordenes.escribir_en_el_hermano)),
        "{respuesta}"
    );
    assert!(!escrito.exists(), "escribió en el miembro hermano");
    assert!(
        !std::fs::read_to_string(ws.join("proy/Cargo.toml"))
            .unwrap()
            .contains("[workspace]"),
        "el proyecto no se toca"
    );
    ws.join("tres")
}

#[cfg(target_os = "linux")]
#[test]
fn en_linux_la_dependencia_por_ruta_hacia_otro_miembro_se_lee_y_nada_mas() {
    la_dependencia_por_ruta_hacia_otro_miembro_se_lee_y_nada_mas(&base());
}

#[cfg(windows)]
#[test]
#[ignore = "crea procesos aislados y cambia permisos: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn en_windows_la_dependencia_por_ruta_hacia_otro_miembro_se_lee_y_nada_mas() {
    let base = base();
    let hermano = la_dependencia_por_ruta_hacia_otro_miembro_se_lee_y_nada_mas(&base);
    // Lo concedido se retiró al soltar el lanzador: el hermano ya no lleva ninguna entrada de una
    // capacidad («S-1-15-3-…», sin nombre que la traduzca).
    let permisos = std::process::Command::new("icacls")
        .arg(&hermano)
        .output()
        .unwrap();
    let permisos = String::from_utf8_lossy(&permisos.stdout);
    assert!(!permisos.contains("S-1-15-3-"), "{permisos}");
}
