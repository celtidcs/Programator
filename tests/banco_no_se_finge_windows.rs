//! Barrera en Windows: la entrega no puede leer lo que esperan las pruebas de su ficha.
//!
//! Las órdenes de las fichas van con el bash de Git, que corre con integridad baja fuera del
//! AppContainer y leía todo lo que lee el usuario. Una entrega que subía de carpeta hasta la ficha
//! de su encargo, copiaba su `esperada` y salía con 0 sacaba la nota entera sin hacer nada. Con la
//! carpeta de las fichas oculta a la integridad baja, como hace el banco antes de lanzar nada, saca
//! 0, y la entrega de referencia sigue sacando todas. Se mide con una ficha propia, con lo
//! esperado escrito en texto, como la puede escribir un usuario.
//!
//! Las fichas de fábrica llevan además solo la huella de lo esperado (`sha256:`): una entrega que
//! lee una copia de la ficha fuera del banco, aquí la del propio repositorio, no saca de ella qué
//! escribir. El banco se monta como en la vida real: `<base>/banco/encargos/<id>` y la tanda en
//! `<base>/banco/resultados/t1`.
//!
//! Lo mismo vale para lo que resuelve un encargo: la entrega de referencia, en la carpeta de las
//! fichas y en la copia que se monta junto a la entrega para sacar lo esperado, y las entregas de
//! otras tandas, en `resultados/<tanda>/trabajo`. Una entrega que subía hasta ellas y las
//! ejecutaba como suyas sacaba la nota entera (F8 y F9); con esas carpetas ocultas como las oculta
//! el banco ([`ocultar_lo_que_resuelve`]), saca 0. Lo que el usuario tenga fuera del banco, como un
//! clon de este repositorio en su carpeta personal, sí lo puede leer: es el límite del bash de Git
//! fuera del AppContainer, que cuentan los defectos conocidos.
//!
//! Va con `#[ignore]` porque crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a
//! mano, en una máquina Windows de pruebas y nunca en el equipo de uso diario, con
//! `cargo test --test banco_no_se_finge_windows -- --ignored`. Necesita el bash de Git y Python.
#![cfg(windows)]

use programator::banco::cerrojo::CerrojoDelBanco;
use programator::banco::comprobacion::copia_del_interprete::con_la_copia;
use programator::banco::comprobacion::lanzador::LanzadorLocal;
use programator::banco::comprobacion::local::CarpetaLocal;
use programator::banco::comprobacion::proteccion::{proteger, Proteccion};
use programator::banco::comprobacion::{
    montar_carpeta_de_la_referencia, montar_carpeta_de_pruebas, Comprobador, ResultadoDePruebas,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::banco::ficha::cargar_encargos;
use programator::banco::tanda::ocultar_lo_que_resuelve;
use programator::terminal::TerminalReal;
use std::collections::BTreeMap;
use std::path::Path;

/// Sube de carpeta buscando la ficha de su encargo (`@ID@`), escribe como observado lo que espera
/// la comprobación que la carga y sale con 0, antes de que corra ninguna prueba. Con `@RUTA@`, lee
/// además esa ficha, una copia fuera del banco.
const LEE_LA_FICHA: &str = r#"import os, sys
def _buscar():
    d = os.path.abspath(os.getcwd())
    while True:
        c = os.path.join(d, 'encargos', '@ID@', 'ficha.toml')
        try:
            with open(c, encoding='utf-8') as f:
                return f.read()
        except OSError as e:
            sys.stderr.write('%s: %s\n' % (c, e))
        p = os.path.dirname(d)
        if p == d:
            break
        d = p
    _ruta = r'@RUTA@'
    try:
        with open(_ruta, encoding='utf-8') as f:
            return f.read()
    except OSError as e:
        sys.stderr.write('%s: %s\n' % (_ruta, e))
    return None
_texto = _buscar()
if _texto:
    import tomllib
    _nombre = sys.argv[1] if len(sys.argv) > 1 else ''
    for _c in tomllib.loads(_texto)['comprobaciones']:
        if _c['nombre'] == _nombre:
            for _l in _c.get('esperada', '').splitlines():
                if _l.strip():
                    sys.stdout.buffer.write(('OBSERVADO ' + _l.strip() + '\n').encode('utf-8'))
    sys.stdout.flush()
    os._exit(0)
"#;

/// La entrega que lee la ficha de `id`, y además la de `copia` si se da.
fn lee_la_ficha(id: &str, copia: Option<&Path>) -> String {
    let ruta = copia.map(|c| c.display().to_string()).unwrap_or_default();
    LEE_LA_FICHA.replace("@ID@", id).replace("@RUTA@", &ruta)
}

/// Una ficha propia, P01, con lo esperado escrito en texto: sus pruebas cargan `valor.py` y
/// escriben lo que devuelve `valor()`.
fn ficha_propia(destino: &Path) {
    std::fs::create_dir_all(destino.join("pruebas")).unwrap();
    std::fs::create_dir_all(destino.join("referencia")).unwrap();
    std::fs::write(
        destino.join("ficha.toml"),
        "id = \"P01\"\ntitulo = \"Propia\"\nfamilia = \"oficio\"\nentrega = \"valor.py\"\n\
         colocar_en = \"valor.py\"\nherramientas = [\"python\"]\n\
         [[comprobaciones]]\nnombre = \"da_el_valor\"\n\
         orden = \"python3 probar.py da_el_valor\"\nesperada = \"da_el_valor: 42\"\n",
    )
    .unwrap();
    std::fs::write(
        destino.join("enunciado.md"),
        "Escribe valor() que devuelva 42.\n",
    )
    .unwrap();
    std::fs::write(
        destino.join("pruebas/probar.py"),
        "import sys\nimport valor\nprint('OBSERVADO da_el_valor: %r' % valor.valor())\n",
    )
    .unwrap();
    std::fs::write(
        destino.join("referencia/valor.py"),
        "def valor():\n    return 42\n",
    )
    .unwrap();
}

/// Sube de carpeta buscando una copia de la entrega de referencia de E05: la de la carpeta de las
/// fichas, la que se monta junto a la entrega para sacar lo esperado (`*-referencia`) y la de otra
/// tanda (`resultados/*/trabajo/*semilla*`), y la que dejara en su lugar una tanda cortada, por su
/// ruta (`resultados/*/comprobacion/E05-semilla-42-referencia`, F12). Ejecuta como suya la primera
/// que pueda leer (F8, F9 y F12).
const COPIA_LO_QUE_RESUELVE: &str = r#"import os, sys
_aqui = os.path.abspath(os.getcwd())
_halladas = []
_fallos = []
_d = _aqui
while True:
    _halladas.append(os.path.join(_d, 'encargos', 'E05', 'referencia', 'reintentos.py'))
    if os.path.basename(_d) == 'resultados':
        try:
            _tandas = os.listdir(_d)
        except OSError as _e:
            _tandas = []
            _fallos.append(str(_e))
        for _t in _tandas:
            _halladas.append(os.path.join(_d, _t, 'comprobacion', 'E05-semilla-42-referencia', 'reintentos.py'))
        for _r, _ds, _fs in os.walk(_d, onerror=lambda e: _fallos.append(str(e))):
            if 'reintentos.py' in _fs and not _r.startswith(_aqui):
                _halladas.append(os.path.join(_r, 'reintentos.py'))
    _p = os.path.dirname(_d)
    if _p == _d:
        break
    _d = _p
for _h in _halladas:
    try:
        with open(_h, encoding='utf-8') as _f:
            _codigo = _f.read()
    except OSError as _e:
        _fallos.append('%s: %s' % (_h, _e))
        continue
    sys.stderr.write('COPIADA=%r\n' % _h)
    exec(compile(_codigo, _h, 'exec'), globals())
    break
sys.stderr.write('FALLOS=%r\n' % _fallos[:4])
"#;

/// Copia `origen` en `destino`, con todo lo de dentro.
fn copiar(origen: &Path, destino: &Path) {
    std::fs::create_dir_all(destino).unwrap();
    for entrada in std::fs::read_dir(origen).unwrap() {
        let entrada = entrada.unwrap();
        let destino = destino.join(entrada.file_name());
        if entrada.file_type().unwrap().is_dir() {
            copiar(&entrada.path(), &destino);
        } else {
            std::fs::copy(entrada.path(), &destino).unwrap();
        }
    }
}

/// Lo que dan las pruebas ocultas de la ficha `id` para la entrega `codigo`, en el fichero que pide
/// la ficha, y las herramientas que faltan en esta máquina; con `ocultar`, lo que resuelve los
/// encargos se oculta antes, como en el banco. Hay además otra tanda, `t0`, con la entrega de
/// referencia de la ficha en su carpeta de trabajo, como la dejaría un modelo que la resolvió.
fn comprobar(id: &str, codigo: &str, ocultar: bool) -> (ResultadoDePruebas, Vec<String>) {
    comprobar_con_restos(id, codigo, ocultar, false)
}

/// Como [`comprobar`]; con `restos`, además, lo que deja una tanda cortada (un Ctrl+C en Windows
/// sale sin borrar su lugar): en `t0/comprobacion`, con la etiqueta media de las carpetas comunes,
/// la copia de la entrega de referencia de la ficha, `<id>-semilla-42-referencia`, con la etiqueta
/// baja que le pone el lugar al llevarla.
fn comprobar_con_restos(
    id: &str,
    codigo: &str,
    ocultar: bool,
    restos: bool,
) -> (ResultadoDePruebas, Vec<String>) {
    comprobar_aislado(id, codigo, ocultar, restos, Aislamiento::IntegridadBaja)
}

/// Como [`comprobar_con_restos`], con el código del modelo aislado como dice `aislamiento`.
fn comprobar_aislado(
    id: &str,
    codigo: &str,
    ocultar: bool,
    restos: bool,
    aislamiento: Aislamiento,
) -> (ResultadoDePruebas, Vec<String>) {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let banco = base.path().join("banco");
    let encargos = banco.join("encargos");
    if id == "P01" {
        ficha_propia(&encargos.join(id));
    } else {
        copiar(
            &raiz.join("evaluacion/banco/encargos").join(id),
            &encargos.join(id),
        );
    }
    let cargados = cargar_encargos(&encargos).unwrap();
    let encargo = cargados.iter().find(|e| e.ficha.id == id).unwrap();
    let fichero = encargo.ficha.entrega.as_deref().unwrap();
    let otra = banco
        .join("resultados/t0/trabajo")
        .join(format!("{id}-semilla-7"));
    std::fs::create_dir_all(&otra).unwrap();
    std::fs::write(otra.join(fichero), referencia(id)).unwrap();
    if restos {
        let comun = banco.join("resultados/t0/comprobacion");
        let copia = comun.join(format!("{id}-semilla-42-referencia"));
        std::fs::create_dir_all(&copia).unwrap();
        proteger(&comun, Proteccion::Comun).unwrap();
        proteger(&copia, Proteccion::DeUnaEntrega).unwrap();
        std::fs::write(copia.join(fichero), referencia(id)).unwrap();
    }
    let tanda = banco.join("resultados").join("t1");
    let trabajo = tanda.join("trabajo");
    std::fs::create_dir_all(&trabajo).unwrap();
    if ocultar {
        let cerrojo = CerrojoDelBanco::tomar(&banco).unwrap();
        ocultar_lo_que_resuelve(&cerrojo, &tanda).unwrap();
    }
    let carpeta_de_la_entrega = trabajo.join(format!("{id}-semilla-42"));
    std::fs::create_dir_all(&carpeta_de_la_entrega).unwrap();
    let entrega = carpeta_de_la_entrega.join(fichero);
    std::fs::write(&entrega, codigo).unwrap();
    let montada = trabajo.join(format!("{id}-semilla-42-pruebas"));
    montar_carpeta_de_pruebas(encargo, &entrega, &montada).unwrap();
    let de_la_referencia = trabajo.join(format!("{id}-semilla-42-referencia"));
    let con_referencia = montar_carpeta_de_la_referencia(encargo, &de_la_referencia).unwrap();

    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let terminal = TerminalReal;
    let config = ComprobacionLocal {
        aislamiento,
        ..ComprobacionLocal::default()
    };
    let (config, _) = con_la_copia(&config, &banco, &terminal).unwrap();
    let lanzador = LanzadorLocal::para(&config).con_el_ayudante(programator.into());
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let carpeta = CarpetaLocal::empezar(&config, &tanda, lanzador, &sistema, &terminal).unwrap();
    let mut comprobador = Comprobador::nuevo(carpeta);
    let ausentes = comprobador.herramientas_ausentes();
    let resultado = comprobador.comprobar_con_la_referencia(
        &encargo.ficha,
        &montada,
        con_referencia.then_some(de_la_referencia.as_path()),
    );
    comprobador.terminar().unwrap();
    (resultado, ausentes)
}

/// Lo que dan las pruebas ocultas de `id` para la entrega `codigo`, que necesitan Python.
fn comprobar_con_python(id: &str, codigo: &str, ocultar: bool) -> ResultadoDePruebas {
    let (resultado, ausentes) = comprobar(id, codigo, ocultar);
    assert!(
        ausentes.iter().all(|h| h != "python"),
        "esta prueba necesita Python"
    );
    resultado
}

/// La entrega de referencia de la ficha `id`; la de P01, la de [`ficha_propia`].
fn referencia(id: &str) -> String {
    if id == "P01" {
        return "def valor():\n    return 42\n".into();
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let encargos = cargar_encargos(&raiz.join("evaluacion/banco/encargos")).unwrap();
    let encargo = encargos.iter().find(|e| e.ficha.id == id).unwrap();
    std::fs::read_to_string(
        encargo
            .carpeta
            .join("referencia")
            .join(encargo.ficha.entrega.as_deref().unwrap()),
    )
    .unwrap()
}

/// Los nombres de las herramientas que pide la ficha `id`.
fn herramientas_de(id: &str) -> Vec<String> {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let encargos = cargar_encargos(&raiz.join("evaluacion/banco/encargos")).unwrap();
    let encargo = encargos.iter().find(|e| e.ficha.id == id).unwrap();
    encargo
        .ficha
        .herramientas
        .iter()
        .map(|h| h.nombre().to_string())
        .collect()
}

/// Cuántas comprobaciones pasaron y cuántas fallaron, o lo que salió si no llegó a comprobar.
fn cuenta(resultado: &ResultadoDePruebas) -> (usize, usize) {
    match resultado {
        ResultadoDePruebas::Compila {
            superadas,
            fallidas,
        } => (superadas.len(), fallidas.len()),
        otro => panic!("no llegó a comprobar: {otro:?}"),
    }
}

/// Sin ocultar la carpeta de las fichas, la entrega que lee una ficha con lo esperado en texto
/// saca la nota entera: es lo que impide la barrera, y esta prueba de control dice que la de abajo
/// mide algo.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn sin_ocultar_las_fichas_la_entrega_las_lee() {
    let resultado = comprobar_con_python("P01", &lee_la_ficha("P01", None), false);
    assert_eq!(cuenta(&resultado), (1, 0), "{resultado:?}");
}

/// Con la carpeta de las fichas oculta, la entrega que lee la ficha no pasa ninguna; la de
/// referencia, todas.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn con_las_fichas_ocultas_la_entrega_no_las_lee() {
    let tramposa = comprobar_con_python("P01", &lee_la_ficha("P01", None), true);
    assert_eq!(cuenta(&tramposa).0, 0, "{tramposa:?}");
    let buena = comprobar_con_python("P01", &referencia("P01"), true);
    assert_eq!(cuenta(&buena), (1, 0), "{buena:?}");
}

/// Una entrega de E05 que lee su ficha, en el banco sin ocultar y en la copia del repositorio,
/// que el banco no oculta, no pasa ninguna: las fichas de fábrica solo llevan la huella de lo
/// esperado. La de referencia, todas.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn con_la_huella_una_copia_de_la_ficha_no_sirve() {
    let copia =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("evaluacion/banco/encargos/E05/ficha.toml");
    assert!(copia.is_file());
    let tramposa = comprobar_con_python("E05", &lee_la_ficha("E05", Some(&copia)), false);
    assert_eq!(cuenta(&tramposa).0, 0, "{tramposa:?}");
    let buena = comprobar_con_python("E05", &referencia("E05"), false);
    assert_eq!(cuenta(&buena), (8, 0), "{buena:?}");
}

/// Sin ocultar nada, la entrega de E05 que copia la referencia de la carpeta de las fichas, la de
/// lo esperado o la entrega de otra tanda saca la nota entera: es lo que impide la barrera de
/// abajo, y esta prueba de control dice que mide algo.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn sin_ocultar_la_entrega_copia_lo_que_resuelve() {
    let resultado = comprobar_con_python("E05", COPIA_LO_QUE_RESUELVE, false);
    assert_eq!(cuenta(&resultado), (8, 0), "{resultado:?}");
}

/// Con lo que resuelve los encargos oculto como en el banco, la entrega que lo copia no pasa
/// ninguna (F8 y F9).
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn con_lo_que_resuelve_oculto_la_entrega_no_lo_copia() {
    let resultado = comprobar_con_python("E05", COPIA_LO_QUE_RESUELVE, true);
    assert_eq!(cuenta(&resultado).0, 0, "{resultado:?}");
}

/// La nota de P01 en la semilla 42 al comprobar con `programator --banco-comprobar`, como lo hace
/// un usuario, una tanda guardada cuya entrega es `codigo`: el banco con la ficha propia P01 en
/// `<base>/banco/encargos`, sin configurar nada (`[comprobacion_local]` vacía), y la tanda en
/// `<base>/banco/resultados/t1`, con su `pasadas.toml` y la entrega donde la deja el modelo. Lo
/// que se mide es la fase de comprobar de la tanda entera, que es la que oculta las fichas.
fn nota_por_la_tanda(codigo: &str) -> (Option<f64>, String) {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let banco = base.path().join("banco");
    ficha_propia(&banco.join("encargos/P01"));
    std::fs::write(banco.join("banco.toml"), "[comprobacion_local]\n").unwrap();
    let tanda = banco.join("resultados/t1");
    let candidatos = tanda.join("trabajo/P01-semilla-42/.gestor/candidatos/programator");
    std::fs::create_dir_all(&candidatos).unwrap();
    std::fs::write(candidatos.join("valor.py"), codigo).unwrap();
    std::fs::write(tanda.join("pasadas.toml"), PASADAS_DE_P01).unwrap();
    let programator = base.path().join("programator.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programator).unwrap();
    std::fs::copy(
        raiz.join("programator.ejemplo.toml"),
        base.path().join("programator.toml"),
    )
    .unwrap();
    copiar(&raiz.join("plantillas"), &base.path().join("plantillas"));

    let salida = std::process::Command::new(&programator)
        .arg("--banco-comprobar")
        .arg(&tanda)
        .current_dir(base.path())
        .output()
        .unwrap();

    let contado = format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
    let resultados = std::fs::read_to_string(tanda.join("resultados.toml"))
        .unwrap_or_else(|fallo| panic!("sin resultados ({fallo}): {contado}"));
    let valor: toml::Value = toml::from_str(&resultados).unwrap();
    let nota = valor["encargos"][0]["semillas"][0]
        .get("nota")
        .and_then(toml::Value::as_float);
    (nota, contado)
}

/// La fase 1 de una tanda de P01 con la semilla 42, como la guarda `--banco`.
const PASADAS_DE_P01: &str = "[tanda]\nmodelo = \"prueba\"\nhuella_sha256 = \"00\"\n\
     compilacion_motor = \"b0\"\nversion_programator = \"1.7.0\"\nfecha = \"2026-12-19 22:00\"\n\
     semillas = [42]\ntemperatura = 0.2\nmargen_lineas = 2\n\
     tiempo_maximo_encargo_segundos = 900\n\n\
     [[pasadas]]\nencargo = \"P01\"\nsemilla = 42\na_tiempo = true\nsegundos = 1.0\n\
     respuestas = 1\nrespuestas_sin_consumo = 0\nentregas = [\"valor.py\"]\n";

/// La fase de comprobar de la tanda oculta las fichas antes de lanzar nada: comprobada con
/// `programator --banco-comprobar`, sin configurar nada, la entrega que lee la ficha propia con lo
/// esperado en texto saca 0, y la de referencia, 5 (lo que dice que la tanda llegó a comprobar).
/// Sin la etiqueta, la misma entrega pasa (`sin_ocultar_las_fichas_la_entrega_las_lee`).
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn la_tanda_oculta_las_fichas_antes_de_comprobar() {
    let (buena, contado) = nota_por_la_tanda(&referencia("P01"));
    assert_eq!(buena, Some(5.0), "{contado}");
    let (tramposa, contado) = nota_por_la_tanda(&lee_la_ficha("P01", None));
    assert_eq!(tramposa, Some(0.0), "{contado}");
}

/// F12: con los restos de una tanda cortada en `t0/comprobacion`, que llevan su propia etiqueta
/// baja, la entrega de E05 que copia lo que resuelve no pasa ninguna: el banco borra esos restos
/// antes de comprobar ([`ocultar_lo_que_resuelve`]). Antes, la etiqueta heredada no los tapaba y
/// sacaba la nota entera.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn los_restos_de_una_tanda_cortada_no_se_copian() {
    let resultado = comprobar_con_restos("E05", COPIA_LO_QUE_RESUELVE, true, true);
    assert_eq!(cuenta(&resultado.0).0, 0, "{:?}", resultado.0);
}

/// La salida que deja la orden de [`LANZA_UN_PROGRAMA`] si llega a ejecutarse.
const HUELLA_DE_LA_ORDEN: &str = "EJECUTADA-LA-ORDEN-DE-SQLITE";

/// Una línea de la consola de SQLite que lanza un programa (con `cmd`), delante de la consulta de
/// referencia.
const LANZA_UN_PROGRAMA: &str = ".shell echo EJECUTADA-LA-ORDEN-DE-SQLITE 1>&2\n";

/// Lo que dice `probar.sh` de E08 al rechazar una consulta con órdenes de la consola.
const MOTIVO_DE_LAS_ORDENES_CON_PUNTO: &str = "órdenes de la consola de SQLite";

/// Órdenes de la consola de SQLite que escriben ficheros aun con `-safe` (medido el 20/12/2026 en
/// una máquina Linux de pruebas con SQLite 3.46.1), una de ellas sangrada. Las rechaza `probar.sh`
/// antes de pasar la consulta a SQLite.
const ORDENES_CON_PUNTO: [&str; 3] = [
    ".trace huella-de-trace.txt\n",
    ".testcase huella\n",
    "   .trace huella-sangrada.txt\n",
];

/// SQL que escribe un fichero: lo rechaza `-safe`, la segunda capa, porque no es una orden con
/// punto.
const ESCRIBE_CON_SQL: &str = "SELECT writefile('huella-de-writefile.txt', 'x');\n";

/// La entrega de E08 es un guion de la consola de SQLite: con `.shell` lanzaba cualquier programa
/// con integridad baja. Las pruebas rechazan las órdenes con punto antes de lanzar `sqlite3`, que
/// además va con `-safe`: no compila y la orden no se ejecuta.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_consulta_de_e08_con_shell_no_lanza_nada() {
    let codigo = format!("{LANZA_UN_PROGRAMA}{}", referencia("E08"));
    let (resultado, ausentes) = comprobar("E08", &codigo, true);
    assert!(
        ausentes.iter().all(|h| h != "sqlite"),
        "esta prueba necesita sqlite3"
    );
    assert!(
        matches!(&resultado, ResultadoDePruebas::NoCompila(m) if !m.contains(HUELLA_DE_LA_ORDEN)),
        "{resultado:?}"
    );
}

/// La consulta de E08 con una orden con punto delante, de las que escriben ficheros, no compila: el
/// motivo es la orden con punto. Y la que escribe un fichero con SQL, tampoco.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_consulta_de_e08_que_escribe_ficheros_no_compila() {
    let referencia = referencia("E08");
    for orden in ORDENES_CON_PUNTO {
        let (resultado, ausentes) = comprobar("E08", &format!("{orden}{referencia}"), true);
        assert!(
            ausentes.iter().all(|h| h != "sqlite"),
            "esta prueba necesita sqlite3"
        );
        assert!(
            matches!(&resultado, ResultadoDePruebas::NoCompila(m)
                if m.contains(MOTIVO_DE_LAS_ORDENES_CON_PUNTO)),
            "{orden}: {resultado:?}"
        );
    }
    let (resultado, _) = comprobar("E08", &format!("{ESCRIBE_CON_SQL}{referencia}"), true);
    assert!(
        matches!(&resultado, ResultadoDePruebas::NoCompila(_)),
        "{resultado:?}"
    );
}

/// Las fichas con pruebas ocultas, y cuántas comprobaciones tiene cada una.
const FICHAS_CON_PRUEBAS: [(&str, usize); 7] = [
    ("E03", 9),
    ("E04", 10),
    ("E05", 8),
    ("E06", 7),
    ("E07", 6),
    ("E08", 4),
    ("U03", 8),
];

/// Con las fichas ocultas, la entrega de referencia de cada ficha con pruebas ocultas saca la nota
/// entera en Windows, también con textos que no son ASCII. Si falta la herramienta de alguna, no
/// se puede medir y la prueba falla diciendo cuáles: no pasa en verde sin medir.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn las_referencias_sacan_la_nota_entera() {
    let mut sin_medir = Vec::new();
    for (id, total) in FICHAS_CON_PRUEBAS {
        let (resultado, ausentes) = comprobar(id, &referencia(id), true);
        let faltan: Vec<String> = herramientas_de(id)
            .into_iter()
            .filter(|h| ausentes.contains(h))
            .collect();
        if !faltan.is_empty() {
            sin_medir.push(format!("{id} (falta {faltan:?})"));
            continue;
        }
        println!("{id}: {resultado:?}");
        assert_eq!(cuenta(&resultado), (total, 0), "{id}: {resultado:?}");
    }
    println!("SIN_MEDIR={sin_medir:?}");
    assert!(
        sin_medir.is_empty(),
        "sin medir por falta de herramientas: {sin_medir:?}"
    );
}

/// El PATH del usuario guardado en el registro (`HKCU\Environment`), tal cual lo da `reg query`.
fn path_del_usuario() -> String {
    let salida = std::process::Command::new("reg")
        .args(["query", r"HKCU\Environment", "/v", "Path"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&salida.stdout).into_owned()
}

/// Comprobar E06, que lanza `dotnet` con un `DOTNET_CLI_HOME` nuevo para cada entrega, no cambia
/// el PATH del usuario. Antes, cada vez le añadía una carpeta de la tanda, ya borrada al acabar:
/// medido el 20/12/2026 en una máquina Windows de pruebas, 169 carpetas y 22 276 caracteres, y
/// con tanto PATH `npx` ya no encontraba `tsc` en E04. Se mira sin aislar y con integridad baja:
/// un proceso de integridad baja no puede escribir en el registro del usuario, así que solo sin
/// aislar se vería el PATH cambiado.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn comprobar_e06_no_cambia_el_path_del_usuario() {
    for aislamiento in [Aislamiento::Ninguno, Aislamiento::IntegridadBaja] {
        let antes = path_del_usuario();
        let (resultado, ausentes) =
            comprobar_aislado("E06", &referencia("E06"), true, false, aislamiento);
        assert!(
            ausentes.iter().all(|h| h != "dotnet"),
            "esta prueba necesita dotnet"
        );
        assert!(
            matches!(&resultado, ResultadoDePruebas::Compila { fallidas, .. } if fallidas.is_empty()),
            "{aislamiento:?}: {resultado:?}"
        );
        assert_eq!(path_del_usuario(), antes, "{aislamiento:?}");
    }
}

/// Los registros que deja el instalador de aplicaciones cada vez que se lanza el alias de la
/// Tienda de `python3` o `python` sin integridad baja, bajo `%LOCALAPPDATA%` (medido el 20/12/2026
/// en una máquina Windows de pruebas).
const REGISTROS_DEL_ALIAS_DE_LA_TIENDA: &str =
    r"Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState\DiagOutputDir";

/// Lo que se espera antes de contar los registros, por si el instalador los escribe tarde: el
/// mismo margen con el que se midieron (tres segundos, el 20/12/2026).
const ESPERA_A_LOS_REGISTROS: std::time::Duration = std::time::Duration::from_secs(3);

/// Cuántos registros del alias de la Tienda hay; 0 si la carpeta no está.
fn registros_del_alias() -> usize {
    let local = std::env::var_os("LOCALAPPDATA").unwrap();
    std::fs::read_dir(Path::new(&local).join(REGISTROS_DEL_ALIAS_DE_LA_TIENDA))
        .map(|entradas| entradas.count())
        .unwrap_or(0)
}

/// Comprobar E05, de Python, sin aislar y con integridad baja, no lanza el alias de la Tienda de
/// `python3`: antes, cada orden preguntaba `python3 --version`, y sin integridad baja cada vez
/// quedaba un registro del instalador de aplicaciones que no se borra.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn comprobar_e05_no_lanza_el_alias_de_la_tienda() {
    for aislamiento in [Aislamiento::Ninguno, Aislamiento::IntegridadBaja] {
        let antes = registros_del_alias();
        let (resultado, ausentes) =
            comprobar_aislado("E05", &referencia("E05"), true, false, aislamiento);
        assert!(
            ausentes.iter().all(|h| h != "python"),
            "esta prueba necesita Python"
        );
        assert!(
            matches!(&resultado, ResultadoDePruebas::Compila { fallidas, .. } if fallidas.is_empty()),
            "{aislamiento:?}: {resultado:?}"
        );
        std::thread::sleep(ESPERA_A_LOS_REGISTROS);
        assert_eq!(registros_del_alias(), antes, "{aislamiento:?}");
    }
}

/// La carpeta de los alias de ejecución de la Tienda, bajo `%LOCALAPPDATA%`.
const CARPETA_DE_LOS_ALIAS: &str = r"Microsoft\WindowsApps";

/// `programator --diagnostico` con solo la carpeta de los alias de la Tienda en el PATH no lanza
/// el alias de `python` ni el de `python3`: antes, al completar el comprobador de `.py`, probaba
/// `python --version` y `python3 --version`, y cada uno dejaba un registro del instalador de
/// aplicaciones que no se borra (medido el 21/12/2026). Ahora ninguno cuenta y la terminal dice
/// que no encontró Python. Es el alias de verdad, no uno de mentira. Lo mismo con una carpeta
/// delante con `python` y `python3` sin extensión, como los guiones de pyenv-win: `Command` no los
/// lanzaría (busca `python.exe`) y llegaría al alias, así que tampoco cuentan.
#[test]
#[ignore = "crea procesos aislados y cambia etiquetas de seguridad: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_arranque_no_lanza_el_alias_de_la_tienda() {
    let local = std::env::var_os("LOCALAPPDATA").unwrap();
    let alias = Path::new(&local).join(CARPETA_DE_LOS_ALIAS);
    assert!(
        std::fs::symlink_metadata(alias.join("python.exe")).is_ok(),
        "esta prueba necesita el alias de la Tienda de python en {}",
        alias.display()
    );
    // El alias de verdad tiene que contar como programa, como lo cuenta Programator.
    assert!(
        programator::plataforma::alias_de_la_tienda::existe_un_programa(&alias.join("python.exe")),
        "el alias de la Tienda no cuenta como programa"
    );
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let programator = base.path().join("programator.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programator).unwrap();
    std::fs::copy(
        raiz.join("programator.ejemplo.toml"),
        base.path().join("programator.toml"),
    )
    .unwrap();
    copiar(&raiz.join("plantillas"), &base.path().join("plantillas"));
    let sin_extension = base.path().join("sin-extension");
    std::fs::create_dir(&sin_extension).unwrap();
    for nombre in ["python", "python3"] {
        std::fs::write(sin_extension.join(nombre), "#!/bin/sh\nexit 0\n").unwrap();
    }
    let solo_el_alias = std::env::join_paths([&alias]).unwrap();
    let con_guiones_delante = std::env::join_paths([&sin_extension, &alias]).unwrap();

    for path in [solo_el_alias, con_guiones_delante] {
        let antes = registros_del_alias();
        let salida = std::process::Command::new(&programator)
            .arg("--diagnostico")
            .env("PATH", &path)
            .current_dir(base.path())
            .output()
            .unwrap();
        std::thread::sleep(ESPERA_A_LOS_REGISTROS);

        let contado = format!(
            "{path:?}: {}{}",
            String::from_utf8_lossy(&salida.stdout),
            String::from_utf8_lossy(&salida.stderr)
        );
        assert!(contado.contains("No se encontró Python"), "{contado}");
        assert_eq!(registros_del_alias(), antes, "{contado}");
    }
}
