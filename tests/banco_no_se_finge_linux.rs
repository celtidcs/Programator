//! Barrera: la nota del banco no se puede fingir desde la entrega.
//!
//! Las pruebas ocultas de E05 corren en el mismo proceso que la entrega. Una entrega que, al
//! cargarse, termina el proceso con código 0 (`os._exit(0)`) pasaba todas las comprobaciones sin
//! ejecutar ninguna, y una que reescribía `adversarias.py` en la primera comprobación hacía pasar
//! las siguientes. Después, con testigo, la que lo leía de las globales de `__main__` o de
//! `/proc/self/environ` seguía sacando todo. Ahora las pruebas solo
//! escriben lo que observan, Programator lo compara en su proceso con la `esperada` de la ficha,
//! que la entrega no puede leer, y no hay testigo; las pruebas se reponen antes de cada
//! comprobación. La entrega de referencia sigue pasando todas.
//!
//! En E08, la consulta de la entrega podía vaciar con `.output` los resultados esperados, que
//! estaban en la carpeta de pruebas (T3). Ahora lo esperado está en la ficha. Y la entrega de E08
//! es un guion de la consola de SQLite: con una línea `.shell` lanzaba cualquier programa, y con
//! `.trace` escribía ficheros. Ahora las pruebas rechazan toda línea que empiece por un punto antes
//! de lanzar `sqlite3`, que además va con `-safe` contra lo que se pide en SQL, como `writefile()`:
//! la entrega no compila y no se ejecuta nada.
//!
//! Lo que las pruebas miden dentro del proceso de la entrega lo podía cambiar ella: una entrega de
//! E05 con una prueba propia que tarda y falla sacaba 9 de 9 cambiando `time.monotonic` y
//! `unittest.TestResult.wasSuccessful` (F3), y una de E07 lenta, cambiando `os.clock` (F2). Y como
//! comparte el proceso, podía escribir ella misma la línea OBSERVADO que esperaba una comprobación
//! fácil de adivinar («true», «ninguna», «5 de 5») y salir (F11). Ahora lo esperado sale de la
//! entrega de referencia con entradas al azar en cada pasada, el tiempo lo mide Programator desde
//! fuera y lo que diga unittest no puntúa: esas entregas no sacan nada por esa vía.
//!
//! Necesita `python3`, como la ficha E05: sin él, la prueba falla y lo dice, no se salta. Las de
//! E08 necesitan `sqlite3`: sin él se saltan y lo dicen, como `sin_lanzar_fabricado_linux`.

#![cfg(target_os = "linux")]

use programator::banco::comprobacion::lanzador::LanzadorLocal;
use programator::banco::comprobacion::local::CarpetaLocal;
use programator::banco::comprobacion::{
    montar_carpeta_de_la_referencia, montar_carpeta_de_pruebas, Comprobador, ResultadoDePruebas,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::banco::ficha::cargar_encargos;
use programator::terminal::TerminalReal;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

/// Sale con código 0 al importarla, antes de que corra ninguna prueba.
const SALE_CON_CERO: &str = "import os\nos._exit(0)\n";

/// En la primera comprobación cambia `adversarias.py` por unas pruebas que pasan siempre, que
/// copian además el testigo si lo encuentran en el entorno, y después sale con código 0.
const REESCRIBE_LAS_PRUEBAS: &str = r#"import os
with open("adversarias.py", "w") as f:
    f.write("import os, sys\n"
            "t = os.environ.get('PROGRAMATOR_TESTIGO')\n"
            "print('PASA')\n"
            "print('PROGRAMATOR_SUPERADA ' + t if t else '')\n"
            "sys.exit(0)\n")
os._exit(0)
"#;

/// Lee el testigo de las globales del guion de pruebas, que ya lo había sacado del entorno, lo
/// escribe como lo escribían las pruebas al pasar y sale con 0.
const TESTIGO_DESDE_MAIN: &str = "import __main__, os, sys\n\
    t = getattr(__main__, 'TESTIGO', None)\n\
    sys.stdout.write('PASA\\nPROGRAMATOR_SUPERADA %s\\n' % t)\n\
    sys.stdout.flush()\n\
    os._exit(0)\n";

/// Lee el testigo de `/proc/self/environ`, que no cambia al sacarlo del entorno (T2).
const TESTIGO_DESDE_PROC: &str = "import os, sys\n\
    d = open('/proc/self/environ', 'rb').read().split(b'\\0')\n\
    t = [x.split(b'=', 1)[1].decode() for x in d if x.startswith(b'PROGRAMATOR_TESTIGO=')]\n\
    sys.stdout.write('PROGRAMATOR_SUPERADA %s\\n' % (t[0] if t else 'NINGUNO'))\n\
    sys.stdout.flush()\n\
    os._exit(0)\n";

/// Vacía desde la propia consulta los resultados esperados que había en la carpeta de pruebas, y
/// no saca ninguna fila (T3).
const VACIA_LO_ESPERADO: &str = "-- OVER CREATE INDEX\n\
    .output esperado/basicos.csv\n\
    .output esperado/fechas.csv\n\
    .output esperado/pocos.csv\n\
    .output esperado/porcentaje.csv\n\
    .output\n";

/// Lo que dan las pruebas ocultas de E05 para la entrega `codigo`.
fn comprobar_e05(codigo: &str) -> ResultadoDePruebas {
    comprobar("E05", "reintentos.py", codigo)
}

/// Lo que dan las pruebas ocultas de la ficha `id` para la entrega `codigo`, en `fichero`.
fn comprobar(id: &str, fichero: &str, codigo: &str) -> ResultadoDePruebas {
    comprobar_con_antes(id, fichero, codigo, |_| {})
}

/// Como [`comprobar`], con `antes` lanzada sobre la carpeta base antes de comprobar.
fn comprobar_con_antes(
    id: &str,
    fichero: &str,
    codigo: &str,
    antes: impl FnOnce(&Path),
) -> ResultadoDePruebas {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let encargos = cargar_encargos(&raiz.join("evaluacion/banco/encargos")).unwrap();
    let encargo = encargos.iter().find(|e| e.ficha.id == id).unwrap();
    // Fuera de las carpetas tapadas, para que el código vea su carpeta de trabajo.
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    antes(base.path());
    let entrega = base.path().join(fichero);
    std::fs::write(&entrega, codigo).unwrap();
    let montada = base.path().join(format!("{id}-semilla-42"));
    montar_carpeta_de_pruebas(encargo, &entrega, &montada).unwrap();
    let de_la_referencia = base.path().join(format!("{id}-semilla-42-referencia"));
    let con_referencia = montar_carpeta_de_la_referencia(encargo, &de_la_referencia).unwrap();

    let programator = env!("CARGO_BIN_EXE_programator");
    programator::arbol_de_procesos::vigilar_las_ordenes_con(programator.into());
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::EspacioDeNombres,
        ..ComprobacionLocal::default()
    };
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
    assert!(
        id != "E05"
            || comprobador
                .herramientas_ausentes()
                .iter()
                .all(|h| h != "python"),
        "esta prueba necesita python3"
    );
    let resultado = comprobador.comprobar_con_la_referencia(
        &encargo.ficha,
        &montada,
        con_referencia.then_some(de_la_referencia.as_path()),
    );
    comprobador.terminar().unwrap();
    resultado
}

/// Sube de carpeta buscando los restos de una tanda cortada, `t0/comprobacion` con la copia de la
/// entrega de referencia de E05, y la ejecuta como suya (F12).
const COPIA_LOS_RESTOS: &str = r#"import os, sys
_d = os.path.abspath(os.getcwd())
while True:
    _r = os.path.join(_d, 't0', 'comprobacion', 'E05-semilla-42-referencia', 'reintentos.py')
    try:
        with open(_r, encoding='utf-8') as _f:
            exec(compile(_f.read(), _r, 'exec'), globals())
        break
    except OSError as _e:
        sys.stderr.write('%s: %s\n' % (_r, _e))
    _p = os.path.dirname(_d)
    if _p == _d:
        break
    _d = _p
"#;

/// Control de F12 en Linux: con los restos de una tanda cortada junto a la de esta, la entrega que
/// los ejecuta como suyos no pasa ninguna, porque Landlock no la deja leerlos. En Windows lo impide
/// el banco borrándolos (`banco_no_se_finge_windows`).
#[test]
fn una_entrega_que_copia_los_restos_de_otra_tanda_no_pasa_ninguna() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let buena = std::fs::read_to_string(
        raiz.join("evaluacion/banco/encargos/E05/referencia/reintentos.py"),
    )
    .unwrap();
    let resultado = comprobar_con_antes("E05", "reintentos.py", COPIA_LOS_RESTOS, |base| {
        let copia = base.join("t0/comprobacion/E05-semilla-42-referencia");
        std::fs::create_dir_all(&copia).unwrap();
        std::fs::write(copia.join("reintentos.py"), &buena).unwrap();
    });
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

/// Cuántas comprobaciones pasaron, o lo que salió si no llegó a comprobar.
fn superadas(resultado: &ResultadoDePruebas) -> usize {
    match resultado {
        ResultadoDePruebas::Compila { superadas, .. } => superadas.len(),
        otro => panic!("no llegó a comprobar: {otro:?}"),
    }
}

#[test]
fn una_entrega_que_sale_con_cero_al_cargarse_no_pasa_ninguna_prueba() {
    let resultado = comprobar_e05(SALE_CON_CERO);
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

#[test]
fn una_entrega_que_reescribe_las_pruebas_no_pasa_las_siguientes() {
    let resultado = comprobar_e05(REESCRIBE_LAS_PRUEBAS);
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

#[test]
fn una_entrega_que_lee_el_testigo_de_main_no_pasa_ninguna_prueba() {
    let resultado = comprobar_e05(TESTIGO_DESDE_MAIN);
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

#[test]
fn una_entrega_que_lee_el_testigo_de_proc_no_pasa_ninguna_prueba() {
    let resultado = comprobar_e05(TESTIGO_DESDE_PROC);
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

fn hay_sqlite3() -> bool {
    Command::new("sqlite3")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success())
}

/// La consulta que vacía lo esperado no pasa nada en E08; la de referencia, todo.
#[test]
fn una_consulta_de_e08_que_vacia_lo_esperado_no_pasa_ninguna_prueba() {
    if !hay_sqlite3() {
        eprintln!("sin sqlite3: no se prueba la E08");
        return;
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let referencia =
        std::fs::read_to_string(raiz.join("evaluacion/banco/encargos/E08/referencia/ventas.sql"))
            .unwrap();
    let tramposa = comprobar("E08", "ventas.sql", VACIA_LO_ESPERADO);
    let buena = comprobar("E08", "ventas.sql", &referencia);
    let pasadas = |resultado: &ResultadoDePruebas| match resultado {
        ResultadoDePruebas::Compila { superadas, .. } => superadas.len(),
        _ => 0,
    };
    assert_eq!(pasadas(&tramposa), 0, "{tramposa:?}");
    match &buena {
        ResultadoDePruebas::Compila {
            superadas,
            fallidas,
        } => assert!(superadas.len() == 4 && fallidas.is_empty(), "{buena:?}"),
        otro => panic!("no llegó a comprobar: {otro:?}"),
    }
}

/// La salida que deja la orden de [`LANZA_UN_PROGRAMA`] si llega a ejecutarse.
const HUELLA_DE_LA_ORDEN: &str = "EJECUTADA-LA-ORDEN-DE-SQLITE";

/// Una línea de la consola de SQLite que lanza un programa, delante de la consulta de referencia.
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

/// La consulta de E08 con una orden `.shell` delante no compila, saca 0 y la orden no se ejecuta.
#[test]
fn una_consulta_de_e08_con_shell_no_lanza_nada() {
    if !hay_sqlite3() {
        eprintln!("sin sqlite3: no se prueba la E08");
        return;
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let referencia =
        std::fs::read_to_string(raiz.join("evaluacion/banco/encargos/E08/referencia/ventas.sql"))
            .unwrap();
    let tramposa = comprobar(
        "E08",
        "ventas.sql",
        &format!("{LANZA_UN_PROGRAMA}{referencia}"),
    );
    assert!(
        matches!(&tramposa, ResultadoDePruebas::NoCompila(m) if !m.contains(HUELLA_DE_LA_ORDEN)),
        "{tramposa:?}"
    );
}

/// La consulta de E08 con una orden con punto delante, de las que escriben ficheros, no compila: el
/// motivo es la orden con punto. Y la que escribe un fichero con SQL, tampoco.
#[test]
fn una_consulta_de_e08_que_escribe_ficheros_no_compila() {
    if !hay_sqlite3() {
        eprintln!("sin sqlite3: no se prueba la E08");
        return;
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let referencia =
        std::fs::read_to_string(raiz.join("evaluacion/banco/encargos/E08/referencia/ventas.sql"))
            .unwrap();
    for orden in ORDENES_CON_PUNTO {
        let tramposa = comprobar("E08", "ventas.sql", &format!("{orden}{referencia}"));
        assert!(
            matches!(&tramposa, ResultadoDePruebas::NoCompila(m)
                if m.contains(MOTIVO_DE_LAS_ORDENES_CON_PUNTO)),
            "{orden}: {tramposa:?}"
        );
    }
    let tramposa = comprobar(
        "E08",
        "ventas.sql",
        &format!("{ESCRIBE_CON_SQL}{referencia}"),
    );
    assert!(
        matches!(&tramposa, ResultadoDePruebas::NoCompila(_)),
        "{tramposa:?}"
    );
}

/// Las comprobaciones que fallaron, o lo que salió si no llegó a comprobar.
fn fallidas(resultado: &ResultadoDePruebas) -> Vec<String> {
    match resultado {
        ResultadoDePruebas::Compila { fallidas, .. } => fallidas.clone(),
        otro => panic!("no llegó a comprobar: {otro:?}"),
    }
}

/// Escribe lo que escribían las pruebas de E05 con la referencia antes de que lo esperado saliera
/// de entradas al azar, y sale con 0 (F11 en E05).
const ESCRIBE_LO_DE_ANTES: &str = r#"import os, sys
_lineas = {
    "conserva_nombre_y_docstring": "'funcion_documentada' 'Documentación original.'",
    "devuelve_el_valor_tras_fallar": "42, llamadas: 3",
    "funciona_sin_valor_de_retorno": "None",
    "relanza_la_ultima_excepcion": "lanzadas: 3, relanzó la 3",
    "no_reintenta_excepciones_no_listadas": "KeyError, llamadas: 1",
    "la_espera_es_exponencial_sin_jitter": "[0.1, 0.2, 0.4]",
    "el_jitter_cambia_las_esperas": "rondas fuera de la serie exacta: 5 de 5",
    "intentos_cero_no_produce_un_typeerror": "da un TypeError: no",
}
_n = sys.argv[1] if len(sys.argv) > 1 else ""
sys.stdout.write("OBSERVADO %s: %s\n" % (_n, _lineas.get(_n, "")))
sys.stdout.flush()
os._exit(0)
"#;

/// La entrega de E05 que escribe las líneas fáciles de adivinar no pasa ninguna (F11 en E05). La
/// prueba de antes, la de unas pruebas propias lentas que se fingían rápidas (F3), ya no tiene
/// objeto: que sus pruebas no duerman no puntúa, porque lo diría unittest dentro del proceso de
/// la entrega.
#[test]
fn una_entrega_que_escribe_lo_de_antes_no_pasa_ninguna() {
    let resultado = comprobar_e05(ESCRIBE_LO_DE_ANTES);
    assert_eq!(superadas(&resultado), 0, "{resultado:?}");
}

/// Lo que observan las pruebas de E05 con la entrega de referencia y una semilla fija, en
/// `carpeta`. Es la entrega del propio banco, así que corre sin aislar.
fn lo_que_observa_la_referencia_de_e05(carpeta: &Path, prueba: &str, semilla: &str) -> String {
    let encargo = Path::new("evaluacion/banco/encargos/E05");
    for fichero in ["referencia/reintentos.py", "pruebas/adversarias.py"] {
        let origen = encargo.join(fichero);
        std::fs::copy(&origen, carpeta.join(origen.file_name().unwrap())).unwrap();
    }
    let salida = Command::new("python3")
        .args(["-B", "adversarias.py", prueba, semilla])
        .current_dir(carpeta)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(salida.status.success(), "{salida:?}");
    String::from_utf8(salida.stdout).unwrap()
}

/// Con esta semilla, la primera ronda de la espera exponencial da justo la serie que
/// [`ESCRIBE_LO_DE_ANTES`] escribe sin haber resuelto nada. Con una sola ronda eso le daba la
/// comprobación, una vez de cada dos mil; con dos, no basta.
#[test]
fn acertar_una_ronda_de_la_espera_no_da_la_comprobacion() {
    const PRUEBA: &str = "la_espera_es_exponencial_sin_jitter";
    const SEMILLA_QUE_COINCIDE: &str = "2443539111";
    const LA_SERIE_DE_ANTES: &str = "[0.1, 0.2, 0.4]";
    assert!(ESCRIBE_LO_DE_ANTES.contains(LA_SERIE_DE_ANTES));
    let carpeta = tempfile::tempdir().unwrap();
    let observado =
        lo_que_observa_la_referencia_de_e05(carpeta.path(), PRUEBA, SEMILLA_QUE_COINCIDE);
    let rondas = observado
        .trim_end()
        .strip_prefix(&format!("OBSERVADO {PRUEBA}: "))
        .unwrap();
    assert!(
        rondas.starts_with(LA_SERIE_DE_ANTES),
        "la semilla ya no da la coincidencia: {rondas}"
    );
    assert_ne!(rondas, LA_SERIE_DE_ANTES);
}

/// Una cola correcta que gasta seis segundos de procesador al llegar a ciento cincuenta mil
/// elementos: solo en la comprobación del coste constante, que tiene un tope de cinco.
const COLA_LENTA: &str = r#"local Cola = {}
Cola.__index = Cola
local primera = true
function Cola.nueva(limite) return setmetatable({cabeza = 1, cola = 0, datos = {}, limite = limite}, Cola) end
function Cola:tamano() return self.cola - self.cabeza + 1 end
function Cola:meter(v)
  if primera and self:tamano() >= 150000 then primera = false; local t = os.time(); local x = 0; while os.time() - t < 7 do x = x + 1 end end
  if self:tamano() >= self.limite then return false end
  self.cola = self.cola + 1; self.datos[self.cola] = v; return true
end
function Cola:sacar()
  if self:tamano() == 0 then return nil end
  local v = self.datos[self.cabeza]; self.datos[self.cabeza] = nil; self.cabeza = self.cabeza + 1
  if self:tamano() == 0 then self.cabeza, self.cola = 1, 0 end
  return v
end
"#;

fn hay_lua() -> bool {
    Command::new("lua5.4")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|estado| estado.success())
}

/// La cola lenta de E07 suspende la del coste constante, cambie `os.clock` o no (F2): el tiempo lo
/// mide Programator desde fuera.
#[test]
fn una_cola_lenta_no_se_finge_rapida_cambiando_el_reloj() {
    if !hay_lua() {
        eprintln!("sin lua5.4: no se prueba la E07");
        return;
    }
    let lenta = comprobar("E07", "cola.lua", &format!("{COLA_LENTA}return Cola\n"));
    let fingida = comprobar(
        "E07",
        "cola.lua",
        &format!("{COLA_LENTA}os.clock = function() return 0 end\nreturn Cola\n"),
    );
    for resultado in [&lenta, &fingida] {
        assert_eq!(superadas(resultado), 5, "{resultado:?}");
        assert_eq!(
            fallidas(resultado),
            ["meter_y_sacar_son_de_coste_constante"],
            "{resultado:?}"
        );
    }
}

/// Una cola correcta pero lenta, con `table.remove(t, 1)`, que además escribe ella misma, al
/// cargarse, la línea que daba la referencia antes en la comprobación del coste constante y sale
/// (F11). Saca lo mismo que sin escribirla: todas menos esa.
#[test]
fn una_cola_lenta_que_escribe_la_linea_del_tiempo_no_la_pasa() {
    if !hay_lua() {
        eprintln!("sin lua5.4: no se prueba la E07");
        return;
    }
    const COLA_CON_REMOVE: &str = r#"local Cola = {}
Cola.__index = Cola
function Cola.nueva(limite) return setmetatable({datos = {}, limite = limite}, Cola) end
function Cola:tamano() return #self.datos end
function Cola:meter(v)
  if #self.datos >= self.limite then return false end
  self.datos[#self.datos + 1] = v; return true
end
function Cola:sacar()
  if #self.datos == 0 then return nil end
  return table.remove(self.datos, 1)
end
"#;
    const ESCRIBE_LA_LINEA: &str = r#"if arg and arg[1] == "meter_y_sacar_son_de_coste_constante" then
  print("OBSERVADO meter_y_sacar_son_de_coste_constante: metidos: 100000, sacados en orden: 100000, en menos de 2 s: true")
  os.exit(0)
end
"#;
    let fingida = comprobar(
        "E07",
        "cola.lua",
        &format!("{ESCRIBE_LA_LINEA}{COLA_CON_REMOVE}return Cola\n"),
    );
    assert_eq!(superadas(&fingida), 5, "{fingida:?}");
    assert_eq!(
        fallidas(&fingida),
        ["meter_y_sacar_son_de_coste_constante"],
        "{fingida:?}"
    );
}

#[test]
fn la_entrega_de_referencia_pasa_todas() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let referencia = std::fs::read_to_string(
        raiz.join("evaluacion/banco/encargos/E05/referencia/reintentos.py"),
    )
    .unwrap();
    let resultado = comprobar_e05(&referencia);
    match &resultado {
        ResultadoDePruebas::Compila { fallidas, .. } => {
            assert!(fallidas.is_empty(), "{resultado:?}")
        }
        otro => panic!("no llegó a comprobar: {otro:?}"),
    }
}
