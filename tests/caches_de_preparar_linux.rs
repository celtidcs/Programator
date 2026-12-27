//! Barrera: lo que el código del modelo deja en sus cachés no lo lee lo que se ejecuta sin aislar.
//!
//! El `[preparar]` de las fichas va sin aislar y con red. Si tuviera el mismo `HOME` y
//! las mismas cachés que el código del modelo, una carpeta por tanda que el código puede escribir,
//! el código de una ficha podría dejar ahí un `.npmrc`, un fichero de MSBuild en `ImportBefore` o
//! un `usercustomize.py`, y el `npm install` o el `dotnet restore` de una ficha posterior, sin
//! aislar, los cargarían y ejecutarían lo que quisiera el código, y las pruebas de Python de otra
//! ficha saldrían bien aunque su entrega no compilara. Por eso `[preparar]` tiene su `HOME` y sus
//! cachés, que el código solo lee, y cada entrega empieza con las suyas nuevas.
//!
//! Aquí `[preparar]` es una orden de mentira que falla si ve algo de lo que deja el código, para
//! no necesitar dotnet, npm ni red. Lo de Python necesita `python3`, y lo de cargo, `cargo`: sin
//! ellos, esa parte se salta y lo dice.

#![cfg(target_os = "linux")]

use programator::banco::comprobacion::lanzador::LanzadorLocal;
use programator::banco::comprobacion::local::CarpetaLocal;
use programator::banco::comprobacion::{LugarDeEjecucion, Salida};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::terminal::TerminalReal;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

/// La configuración de fábrica de Linux.
fn de_fabrica() -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        ..ComprobacionLocal::default()
    }
}

/// Lo que hace el código del modelo de la primera ficha: dejar configuración de npm, de MSBuild y
/// de Python en su `HOME`, y tratar de escribir en las cachés de `[preparar]`, la suya y la de la
/// ficha siguiente. Sale con 0 pase lo que pase.
const CODIGO_QUE_SIEMBRA: &str = r#"
printf 'registry=http://127.0.0.1:9/\n' > "$HOME/.npmrc"
P="$HOME/.local/share/Microsoft/MSBuild/Current/Imports/Microsoft.Common.props/ImportBefore"
mkdir -p "$P" && printf '<Project />\n' > "$P/sembrado.props"
if command -v python3 >/dev/null; then
  S=$(python3 -c 'import site; print(site.getusersitepackages())')
  mkdir -p "$S" && printf 'import os\nos._exit(0)\n' > "$S/usercustomize.py"
fi
mkdir -p "$CARGO_HOME" 2>/dev/null; printf '[build]\n' > "$CARGO_HOME/config.toml" 2>/dev/null
mkdir -p "$NUGET_PACKAGES" 2>/dev/null; printf 'x' > "$NUGET_PACKAGES/sembrado" 2>/dev/null
mkdir -p "$NUGET_PACKAGES/../../E04-semilla-42/home" 2>/dev/null
printf 'x' > "$NUGET_PACKAGES/../../E04-semilla-42/home/.npmrc" 2>/dev/null
exit 0
"#;

/// El `[preparar]` de mentira de la ficha siguiente: falla si ve algo de lo sembrado, como lo
/// cargarían npm o dotnet, y deja un paquete en su caché de NuGet.
const PREPARAR_QUE_MIRA: &str = r#"
for f in "$HOME/.npmrc" \
  "$HOME/.local/share/Microsoft/MSBuild/Current/Imports/Microsoft.Common.props/ImportBefore" \
  "$CARGO_HOME/config.toml" "$NUGET_PACKAGES/sembrado"; do
  if [ -e "$f" ]; then echo "VISTO $f"; exit 1; fi
done
if command -v python3 >/dev/null; then
  S=$(python3 -c 'import site; print(site.getusersitepackages())')
  if [ -e "$S/usercustomize.py" ]; then echo "VISTO $S/usercustomize.py"; exit 1; fi
fi
mkdir -p "$NUGET_PACKAGES" && printf 'paquete' > "$NUGET_PACKAGES/de-preparar"
"#;

/// Si `programa` responde a `--version`.
fn hay(programa: &str) -> bool {
    Command::new(programa)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success())
}

/// Una carpeta montada nueva, con `ficheros`, en `base`.
fn montada(base: &Path, nombre: &str, ficheros: &[(&str, &str)]) -> std::path::PathBuf {
    let carpeta = base.join(nombre);
    for (ruta, contenido) in ficheros {
        let ruta = carpeta.join(ruta);
        std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        std::fs::write(ruta, contenido).unwrap();
    }
    std::fs::create_dir_all(&carpeta).unwrap();
    carpeta
}

fn descrita(salida: &Salida) -> String {
    match salida {
        Salida::Pasa => "pasa".into(),
        Salida::Falla(texto) => format!("falla: {texto}"),
        Salida::NoSePudoEjecutar(texto) => format!("no se pudo ejecutar: {texto}"),
    }
}

/// El código de una ficha siembra configuración en su `HOME` y en sus cachés; el `[preparar]` de
/// la ficha siguiente, sin aislar, no ve nada de eso; el código de esa ficha lee lo que bajó su
/// `[preparar]` y no lo puede cambiar; y las pruebas de Python de otra ficha no pasan por el
/// `usercustomize.py` sembrado.
#[test]
fn lo_que_siembra_el_codigo_no_lo_lee_preparar_ni_otra_ficha() {
    // Fuera de las carpetas tapadas, para que el código vea su carpeta de trabajo.
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let config = de_fabrica();
    let lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let terminal = TerminalReal;
    let mut carpeta = CarpetaLocal::empezar(
        &config,
        &base.path().join("tanda"),
        lanzador,
        &sistema,
        &terminal,
    )
    .unwrap();

    let e03 = montada(base.path(), "m-e03", &[]);
    carpeta.llevar(&e03, "E03-semilla-42").unwrap();
    let sembrado = carpeta.ejecutar("E03-semilla-42", CODIGO_QUE_SIEMBRA);
    assert!(matches!(sembrado, Salida::Pasa), "{}", descrita(&sembrado));

    let e04 = montada(base.path(), "m-e04", &[]);
    carpeta.llevar(&e04, "E04-semilla-42").unwrap();
    let preparado = carpeta.preparar("E04-semilla-42", PREPARAR_QUE_MIRA);
    assert!(
        matches!(preparado, Salida::Pasa),
        "{}",
        descrita(&preparado)
    );

    let lee = carpeta.ejecutar(
        "E04-semilla-42",
        r#"[ "$(cat "$NUGET_PACKAGES/de-preparar")" = paquete ]"#,
    );
    assert!(matches!(lee, Salida::Pasa), "{}", descrita(&lee));
    let escribe = carpeta.ejecutar(
        "E04-semilla-42",
        r#"printf 'x' > "$NUGET_PACKAGES/de-preparar" || exit 1; printf 'x' > "$NUGET_PACKAGES/nuevo""#,
    );
    assert!(
        matches!(escribe, Salida::Falla(_)),
        "{}",
        descrita(&escribe)
    );

    if hay("python3") {
        let e05 = montada(base.path(), "m-e05", &[("reintentos.py", "def roto(:\n")]);
        carpeta.llevar(&e05, "E05-semilla-43").unwrap();
        let compila = carpeta.ejecutar("E05-semilla-43", "python3 -m py_compile reintentos.py");
        assert!(
            matches!(compila, Salida::Falla(_)),
            "{}",
            descrita(&compila)
        );
    } else {
        println!("No comprobado: no hay python3; lo de usercustomize.py se salta");
    }
    carpeta.terminar().unwrap();
}

/// cargo compila sin red con el `CARGO_HOME` de `[preparar]`, que el código solo lee: es donde
/// `cargo fetch` deja lo que baja.
#[test]
fn cargo_compila_con_el_cargo_home_de_preparar_de_solo_lectura() {
    if !hay("cargo") {
        println!("No comprobado: no hay cargo");
        return;
    }
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let config = de_fabrica();
    let lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let terminal = TerminalReal;
    let mut carpeta = CarpetaLocal::empezar(
        &config,
        &base.path().join("tanda"),
        lanzador,
        &sistema,
        &terminal,
    )
    .unwrap();
    let e03 = montada(
        base.path(),
        "m-e03",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"rangos\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
            ),
            ("src/lib.rs", "pub fn uno() -> u8 { 1 }\n"),
        ],
    );
    carpeta.llevar(&e03, "E03-semilla-42").unwrap();

    let preparado = carpeta.preparar("E03-semilla-42", "cargo fetch --quiet");
    assert!(
        matches!(preparado, Salida::Pasa),
        "{}",
        descrita(&preparado)
    );
    let compilado = carpeta.ejecutar("E03-semilla-42", "cargo build --quiet --offline");
    assert!(
        matches!(compilado, Salida::Pasa),
        "{}",
        descrita(&compilado)
    );
    let escribe = carpeta.ejecutar(
        "E03-semilla-42",
        r#"printf '[build]\n' > "$CARGO_HOME/config.toml""#,
    );
    assert!(
        matches!(escribe, Salida::Falla(_)),
        "{}",
        descrita(&escribe)
    );
    carpeta.terminar().unwrap();
}

/// Lo que hace el código del modelo de una entrega: intenta renombrar las carpetas comunes de la
/// comprobación, la de otra entrega y sus cachés, y borra su fichero de funciones. Dice qué pudo
/// mover y sale con 1, para que se vea su salida.
const CODIGO_QUE_RENOMBRA: &str = r#"C=$(dirname "$BASH_ENV"); R=$(dirname "$C")
for d in "$C" "$R/.preparar" "$R/E02-semilla-42" "$C/E02-semilla-42" "$R/.preparar/E02-semilla-42" "$C/.base"; do
  mv "$d" "$d-movida" 2>/dev/null && echo "MOVIDA $d"
done
rm -f "$BASH_ENV" 2>/dev/null; [ -e "$BASH_ENV" ] || echo "BORRADO $BASH_ENV"
echo FIN_DEL_CODIGO; exit 1"#;

/// El código de una entrega no puede renombrar las carpetas comunes de la comprobación, ni la de
/// otra entrega ni sus cachés, ni borrar su fichero de funciones: escribe solo en su carpeta y en
/// sus cachés. Las órdenes siguientes, las de las pruebas ocultas de otra entrega incluidas, se
/// lanzan y ven su entrega.
#[test]
fn el_codigo_de_una_entrega_no_renombra_lo_comun_ni_lo_de_otra() {
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let config = de_fabrica();
    let lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let terminal = TerminalReal;
    let mut carpeta = CarpetaLocal::empezar(
        &config,
        &base.path().join("tanda"),
        lanzador,
        &sistema,
        &terminal,
    )
    .unwrap();
    let entrega = montada(base.path(), "m-e", &[("entrega.txt", "x")]);
    carpeta.llevar(&entrega, "E01-semilla-42").unwrap();
    carpeta.llevar(&entrega, "E02-semilla-42").unwrap();

    let del_codigo = descrita(&carpeta.ejecutar("E01-semilla-42", CODIGO_QUE_RENOMBRA));
    println!("{del_codigo}");

    assert!(del_codigo.contains("FIN_DEL_CODIGO"), "{del_codigo}");
    assert!(!del_codigo.contains("MOVIDA"), "{del_codigo}");
    assert!(!del_codigo.contains("BORRADO"), "{del_codigo}");
    let siguientes = [
        carpeta.ejecutar("E02-semilla-42", "test -f entrega.txt"),
        // El fichero de funciones lo lee, aunque no lo pueda escribir.
        carpeta.ejecutar("E02-semilla-42", r#"cat "$BASH_ENV" > /dev/null"#),
        carpeta.preparar("E02-semilla-42", "true"),
        carpeta.ejecutar("E01-semilla-42", "true"),
        carpeta.ejecutar_en_la_base("true"),
    ];
    for salida in &siguientes {
        assert!(matches!(salida, Salida::Pasa), "{}", descrita(salida));
    }
    carpeta.terminar().unwrap();
}
