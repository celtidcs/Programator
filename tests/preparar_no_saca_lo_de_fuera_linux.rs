//! `preparar:` no saca al canal un fichero que el código aislado no puede leer.
//!
//! Las órdenes aisladas de la copia escriben en ella, y pueden cambiar el fichero de la propuesta
//! por un enlace a un fichero de fuera, que Landlock no les deja leer. Programator, que lee el
//! fichero sin aislar para enseñar las diferencias, no puede seguir ese enlace: si lo siguiera,
//! el contenido de fuera iría en la respuesta del canal. Solo en Linux: en Windows, crear un enlace
//! simbólico de fichero pide un privilegio que el código aislado no tiene, y la lectura sin seguir
//! enlaces la prueba `ficheros` con una unión.

#![cfg(target_os = "linux")]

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
use std::path::Path;
use std::time::Duration;

/// Lo que diría el secreto si saliera.
const SECRETO: &str = "SECRETO_DE_FUERA_DE_LA_COPIA";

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

/// Una orden aislada no puede leer el secreto; otra cambia el fichero de la copia por un enlace a
/// él. La respuesta no trae el secreto y dice que el fichero ya no es un fichero normal.
#[test]
fn un_enlace_puesto_por_las_ordenes_aisladas_no_saca_lo_de_fuera() {
    // En la carpeta personal, no en /tmp: el código aislado ve /tmp tapado por una carpeta vacía.
    let base = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let secreto = base.path().join("fuera/secreto.txt");
    std::fs::create_dir_all(secreto.parent().unwrap()).unwrap();
    std::fs::write(&secreto, format!("{SECRETO}\n")).unwrap();
    let raiz = base.path().join("proyecto");
    std::fs::create_dir_all(raiz.join("src")).unwrap();
    std::fs::write(raiz.join("src/lib.rs"), "fn a() {}\n").unwrap();
    let candidatos = raiz.join(".gestor/candidatos/programator");
    std::fs::create_dir_all(&candidatos).unwrap();
    std::fs::write(candidatos.join("lib-002.rs"), "fn b() {}\n").unwrap();
    let ruta_del_secreto = secreto.display().to_string();
    let mut preparacion = Preparacion::default();
    preparacion.ordenes.insert(
        "rs".into(),
        OrdenesDeLaExtension {
            previas: vec![],
            previas_sin_ejecutar_codigo: false,
            formatear: vec![],
            aisladas: vec![
                vec!["cat".into(), ruta_del_secreto.clone()],
                vec![
                    "ln".into(),
                    "-sf".into(),
                    ruta_del_secreto,
                    "{fichero}".into(),
                ],
            ],
        },
    );
    let copias = raiz.join(preparacion.carpeta_de_las_copias("Programator"));
    let comprobacion = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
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
        maximo_salida: 4000,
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

    assert!(!respuesta.contains(SECRETO), "{respuesta}");
    assert!(
        respuesta.contains("ya no es un fichero normal"),
        "{respuesta}"
    );
}
