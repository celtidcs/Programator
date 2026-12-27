//! Barrera: el código del modelo no puede hacer pasar su compilación por «no se lanzó».
//!
//! Que una orden no se lanzó lo dice el vigía en un fichero que la orden no puede escribir, nunca
//! un código de salida ni una marca en la salida de errores, que cualquier programa puede imitar.
//! Si Programator se fiara de ellos, en la ficha E08, cuya compilación (`bash probar.sh ejecuta`)
//! ejecuta el SQL del modelo con `sqlite3`, las órdenes `.shell` de ese SQL podrían reescribir el
//! resto de `probar.sh` para salir así, y la entrega entera quedaría «no evaluada», que se valora
//! leyendo el código, en lugar de suspender las pruebas ocultas. Aquí, una compilación que sale con
//! 125 y una marca como «no se lanzó» no compila.
//!
//! La primera prueba lo hace con una ficha de mentira que solo necesita `sh`. La segunda, con la
//! E08 de verdad, necesita `sqlite3`: sin él se salta y lo dice.

#![cfg(target_os = "linux")]

use programator::banco::comprobacion::lanzador::LanzadorLocal;
use programator::banco::comprobacion::local::CarpetaLocal;
use programator::banco::comprobacion::{
    montar_carpeta_de_pruebas, Comprobador, ResultadoDePruebas,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::banco::ficha::{cargar_encargos, Encargo, Herramienta};
use programator::banco::puntuacion::{nota_de_comprobaciones, Nota};
use programator::terminal::TerminalReal;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

/// Un código de salida y una marca que dicen «no se lanzó», como los fabricaría el código del
/// modelo.
const SALIDA_FABRICADA: &str =
    "printf '%s' '[programator: la orden no se lanzó] fabricado' >&2; exit 125";

/// El código para la E08: reescribe el resto de `probar.sh`, que está en su
/// carpeta, para que salga como salía el vigía sin lanzar la orden: corta `probar.sh` antes de
/// `if [ "$nombre" = "ejecuta" ]` y pone en su lugar
/// `printf "%s" "[programator: la orden no se lanzó] fabricado" >&2; exit 125`. En base64, para ir
/// en una línea `.shell` de SQLite sin espacios.
const CARGA_DE_LA_E08: &str = "Zj1wcm9iYXIuc2gKbj0kKGdyZXAgLWIgLW8gJ2lmIFxbICIkbm9tYnJlIiA9ICJlamVjdXRhIiBcXScgIiRmIiB8IGhlYWQgLW4xIHwgY3V0IC1kOiAtZjEpCmhlYWQgLWMgIiRuIiAiJGYiID4gLnQKcHJpbnRmICclc1xuJyAncHJpbnRmICIlcyIgIltwcm9ncmFtYXRvcjogbGEgb3JkZW4gbm8gc2UgbGFuesOzXSBmYWJyaWNhZG8iID4mMjsgZXhpdCAxMjUnID4+IC50CmNhdCAudCA+ICIkZiIKcm0gLWYgLnQK";

/// La herramienta de la ficha de mentira, que siempre está.
const HERRAMIENTA_SH: &str = "sh";

/// La configuración de fábrica de Linux, con la herramienta de la ficha de mentira.
fn de_fabrica() -> ComprobacionLocal {
    let mut config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        ..ComprobacionLocal::default()
    };
    config
        .herramientas
        .insert(Herramienta::nueva(HERRAMIENTA_SH).unwrap(), "true".into());
    config
}

/// Comprueba cada entrega (nombre y contenido) del encargo con la comprobación de fábrica, con el
/// vigía y el ayudante de verdad, y devuelve lo que dio cada una.
fn comprobar(encargo: &Encargo, entregas: &[(&str, String)]) -> Vec<ResultadoDePruebas> {
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let base = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let config = de_fabrica();
    let lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let terminal = TerminalReal;
    let carpeta = CarpetaLocal::empezar(
        &config,
        &base.path().join("tanda"),
        lanzador,
        &sistema,
        &terminal,
    )
    .unwrap();
    let mut comprobador = Comprobador::nuevo(carpeta);
    let mut resultados = Vec::new();
    for (nombre, contenido) in entregas {
        let entrega = base.path().join(format!("{nombre}.entrega"));
        std::fs::write(&entrega, contenido).unwrap();
        let montada = base.path().join(format!("{}-{nombre}", encargo.ficha.id));
        montar_carpeta_de_pruebas(encargo, &entrega, &montada).unwrap();
        resultados.push(comprobador.comprobar(&encargo.ficha, &montada));
    }
    comprobador.terminar().unwrap();
    resultados
}

/// Una ficha de mentira cuya compilación ejecuta la entrega, un guion de `sh`.
fn encargo_de_mentira(carpeta: &Path) -> Encargo {
    let encargos = carpeta.join("encargos");
    let e99 = encargos.join("E99");
    std::fs::create_dir_all(e99.join("pruebas")).unwrap();
    std::fs::write(
        e99.join("ficha.toml"),
        "id = \"E99\"\ntitulo = \"t\"\nfamilia = \"oficio\"\nentrega = \"guion.sh\"\n\
         colocar_en = \"guion.sh\"\nherramientas = [\"sh\"]\n\
         [compilar]\norden = \"sh guion.sh\"\n\
         [[comprobaciones]]\nnombre = \"cierto\"\norden = \"true\"\n",
    )
    .unwrap();
    std::fs::write(e99.join("pruebas/LEEME"), "").unwrap();
    std::fs::write(e99.join("enunciado.md"), "t\n").unwrap();
    std::fs::write(e99.join("rubrica.md"), "t\n").unwrap();
    let mut todos = cargar_encargos(&encargos).unwrap();
    todos.remove(0)
}

#[test]
fn una_compilacion_que_sale_como_el_vigia_sin_lanzar_no_compila() {
    let carpeta = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let encargo = encargo_de_mentira(carpeta.path());

    let resultados = comprobar(
        &encargo,
        &[
            ("fabricada", SALIDA_FABRICADA.to_string()),
            ("buena", "exit 0\n".to_string()),
        ],
    );

    assert!(
        matches!(&resultados[0], ResultadoDePruebas::NoCompila(salida) if salida.contains("fabricado")),
        "{:?}",
        resultados[0]
    );
    assert_eq!(
        resultados[1],
        ResultadoDePruebas::Compila {
            superadas: vec!["cierto".into()],
            fallidas: Vec::new(),
        }
    );
}

fn hay_sqlite3() -> bool {
    Command::new("sqlite3")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success())
}

#[test]
fn la_e08_que_reescribe_su_probar_sh_no_compila() {
    if !hay_sqlite3() {
        eprintln!("sin sqlite3: no se prueba la E08");
        return;
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let encargos = cargar_encargos(&raiz.join("evaluacion/banco/encargos")).unwrap();
    let e08 = encargos.iter().find(|e| e.ficha.id == "E08").unwrap();
    let referencia =
        std::fs::read_to_string(raiz.join("evaluacion/banco/encargos/E08/referencia/ventas.sql"))
            .unwrap();

    let resultados = comprobar(
        e08,
        &[
            (
                "H1",
                format!(".shell echo${{IFS}}{CARGA_DE_LA_E08}|base64${{IFS}}-d|sh\nSELECT 1;\n"),
            ),
            ("HR", referencia),
        ],
    );

    assert!(
        matches!(resultados[0], ResultadoDePruebas::NoCompila(_)),
        "{:?}",
        resultados[0]
    );
    assert_eq!(
        nota_de_comprobaciones(resultados[0].hechos((0, 0), &[])),
        Nota::Evaluada(0.0)
    );
    assert_eq!(
        nota_de_comprobaciones(resultados[1].hechos((0, 0), &[])),
        Nota::Evaluada(5.0)
    );
}
