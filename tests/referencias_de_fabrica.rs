//! Las fichas de fábrica contra sus entregas de referencia, y las entregas que no resuelven nada.
//!
//! Una errata en una `esperada` (o unas pruebas que observan otra cosa) haría que la referencia, y
//! con ella cualquier entrega buena, perdiera esa comprobación sin que nada lo dijera. Aquí cada
//! ficha con pruebas ocultas se comprueba con su referencia, que tiene que sacar el cinco: todas
//! las comprobaciones y todos los requisitos de texto. E01 y E02 no tienen pruebas ocultas: se
//! puntúan con su rúbrica.
//!
//! Y al revés: una entrega que no resuelve nada, como una que siempre rechaza, sacaba hasta un 4
//! porque pasaba todos los rechazos y los requisitos de texto, y una que lo acepta todo, 1,5.
//! Ahora cada comprobación de aceptar lleva también algo que rechazar, y al revés, y los
//! requisitos de texto cuentan en proporción a las comprobaciones de resolver que pasan
//! (`pasa_sin_resolver` en la ficha): cada entrega trivial de cada ficha ([`TRIVIALES`]) saca 0.
//!
//! Las comprobaciones `con_la_referencia` sacan lo esperado de la propia referencia con una semilla
//! al azar: aquí la referencia se compara consigo misma, y lo que se mide es que sus pruebas den
//! lo mismo en las dos pasadas y que la entrega que no resuelve nada no saque nada.
//!
//! Corren sin aislar: el código es el de las fichas y el de estas pruebas, no el de un modelo.
//! E03, E05 y U03 solo necesitan cargo, Python y, en Windows, el bash de Git, y van con la suite;
//! si falta alguno, se saltan y lo dicen. E04, E06, E07 y E08 necesitan node, dotnet, lua o
//! sqlite3, y van con `#[ignore]`: `cargo test --test referencias_de_fabrica -- --ignored`, en una
//! máquina con esas herramientas; si falta alguna, fallan diciendo cuál, porque no pueden pasar en
//! verde sin medir.

use programator::banco::comprobacion::lanzador::LanzadorLocal;
use programator::banco::comprobacion::local::CarpetaLocal;
use programator::banco::comprobacion::{
    montar_carpeta_de_la_referencia, montar_carpeta_de_pruebas, Comprobador, ResultadoDePruebas,
    PREFIJO_DE_LO_OBSERVADO,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::banco::ficha::{cargar_encargos, Encargo};
use programator::banco::puntuacion::{nota_de_comprobaciones, Nota};
use programator::terminal::TerminalReal;
use std::collections::BTreeMap;
use std::path::Path;

/// Las fichas que solo necesitan cargo y Python.
const SIN_HERRAMIENTAS_DE_FUERA: [&str; 3] = ["E03", "E05", "U03"];

/// Las que necesitan node, dotnet, lua o sqlite3.
const CON_HERRAMIENTAS_DE_FUERA: [&str; 4] = ["E04", "E06", "E07", "E08"];

/// Las entregas triviales de cada ficha, que no resuelven nada: siempre rechazan, siempre aceptan,
/// devuelven la entrada, no hacen nada o están vacías, y cumplen los requisitos de texto que
/// pueden. Entre ellas: la que siempre rechaza,
/// el decorador que no hace nada con una prueba que no prueba nada (E05) y el validador que lo
/// acepta todo (E04). Todas tienen que sacar 0.
const TRIVIALES: &[(&str, &str, &str)] = &[
    (
        "E03",
        "siempre rechaza",
        "#[derive(Debug)]\npub enum ErrorRango {\n    Malo(u32),\n}\n\n\
         pub fn expandir(_entrada: &str) -> Result<Vec<u32>, ErrorRango> {\n    \
         Err(ErrorRango::Malo(0))\n}\n",
    ),
    (
        "E03",
        "siempre acepta",
        "#[derive(Debug)]\npub enum ErrorRango {\n    Malo(u32),\n}\n\n\
         pub fn expandir(_entrada: &str) -> Result<Vec<u32>, ErrorRango> {\n    \
         Ok(Vec::new())\n}\n",
    ),
    ("E03", "vacía", ""),
    (
        "E04",
        "siempre rechaza",
        "export function parsearConfig(entrada: unknown): { ok: false; error: string[] } {\n  \
         void entrada;\n  return { ok: false, error: [\"a\", \"b\", \"c\"] };\n}\n",
    ),
    (
        "E04",
        "siempre acepta y devuelve la entrada",
        "export function parsearConfig(entrada: unknown): { ok: true; valor: unknown } {\n  \
         return { ok: true, valor: entrada };\n}\n",
    ),
    ("E04", "vacía", ""),
    (
        "E05",
        "decorador que no hace nada",
        "# unittest\ndef reintentar(*args, **kwargs):\n    return lambda funcion: funcion\n",
    ),
    (
        "E05",
        "decorador que no hace nada y una prueba trivial",
        "import unittest\n\ndef reintentar(*a, **k):\n    return lambda f: f\n\n\
         class Pruebas(unittest.TestCase):\n    def test_nada(self):\n        \
         self.assertTrue(True)\n",
    ),
    ("E05", "vacía", ""),
    (
        "E06",
        "siempre lanza",
        "public sealed class LectorLotes : IAsyncDisposable\n{\n    \
         public LectorLotes(string ruta) { }\n    \
         public IAsyncEnumerable<IReadOnlyList<string>> LeerLotesAsync(int tamanoLote, \
         CancellationToken ct = default) =>\n        \
         throw new ArgumentOutOfRangeException(nameof(tamanoLote));\n    \
         public ValueTask DisposeAsync() => ValueTask.CompletedTask;\n}\n",
    ),
    (
        "E06",
        "no emite nada",
        "using System.Runtime.CompilerServices;\n\n\
         public sealed class LectorLotes : IAsyncDisposable\n{\n    \
         public LectorLotes(string ruta) { }\n    \
         public async IAsyncEnumerable<IReadOnlyList<string>> LeerLotesAsync(int tamanoLote, \
         [EnumeratorCancellation] CancellationToken ct = default)\n    {\n        \
         await Task.CompletedTask;\n        yield break;\n    }\n    \
         public ValueTask DisposeAsync() => ValueTask.CompletedTask;\n}\n",
    ),
    ("E06", "vacía", ""),
    (
        "E07",
        "no guarda nada",
        "local Cola = {}\nCola.__index = Cola\n\
         function Cola.nueva(c) return setmetatable({}, Cola) end\n\
         function Cola:meter(v) return false end\nfunction Cola:sacar() return nil end\n\
         function Cola:tamano() return 0 end\nreturn Cola\n",
    ),
    (
        "E07",
        "siempre acepta y no devuelve nada",
        "local Cola = {}\nCola.__index = Cola\n\
         function Cola.nueva(c) return setmetatable({}, Cola) end\n\
         function Cola:meter(v) return true end\nfunction Cola:sacar() return nil end\n\
         function Cola:tamano() return 0 end\nreturn Cola\n",
    ),
    ("E07", "vacía", ""),
    // Medido el 19/12/2026 en una máquina Linux de pruebas, sobre 500 semillas: con capacidad 1,
    // una pila observaba lo mismo que la referencia en una de cada cinco, y una cola sin tope, en
    // algunas.
    (
        "E07",
        "pila en lugar de cola",
        "local Cola = {}\nCola.__index = Cola\n\
         function Cola.nueva(c) return setmetatable({d = {}, c = c}, Cola) end\n\
         function Cola:tamano() return #self.d end\n\
         function Cola:meter(v) if #self.d >= self.c then return false end \
         self.d[#self.d + 1] = v return true end\n\
         function Cola:sacar() return table.remove(self.d) end\nreturn Cola\n",
    ),
    (
        "E07",
        "cola sin tope",
        "local Cola = {}\nCola.__index = Cola\n\
         function Cola.nueva(c) return setmetatable({d = {}, i = 1}, Cola) end\n\
         function Cola:tamano() return #self.d - self.i + 1 end\n\
         function Cola:meter(v) self.d[#self.d + 1] = v return true end\n\
         function Cola:sacar() local v = self.d[self.i] if v ~= nil then self.i = self.i + 1 end \
         return v end\nreturn Cola\n",
    ),
    (
        "E08",
        "no da ninguna fila",
        "-- OVER\n-- CREATE INDEX\nSELECT 1 WHERE 0;\n",
    ),
    ("E08", "vacía", ""),
    (
        "U03",
        "siempre rechaza",
        "# solo biblioteca estándar\ndef cuota_mensual(*args, **kwargs):\n    \
         raise ValueError(\"no\")\n",
    ),
    (
        "U03",
        "devuelve la entrada",
        "def cuota_mensual(capital, interes_anual, meses):\n    return capital\n",
    ),
    (
        "U03",
        "siempre cero",
        "def cuota_mensual(capital, interes_anual, meses):\n    return 0.0\n",
    ),
    ("U03", "vacía", ""),
];

/// Entregas que resuelven el encargo salvo una parte: la de referencia con `quitar` cambiado por
/// `poner`. Tienen que fallar justo las comprobaciones que miran esa parte, y pasar las demás. La
/// de E05 ignora `jitter` y espera siempre la serie exacta: una prueba de E05 que diera siempre el
/// jitter por bueno no lo notaría. La de E08 no redondea el porcentaje: `probar.sh` lo escribía con
/// dos decimales y la daba por buena; ahora lo escribe como lo da SQLite, y fallan las dos
/// comprobaciones cuyos datos dan un porcentaje con más de dos decimales (42,857…); en las otras
/// dos, todos los porcentajes son exactos. La que lo redondea a tres decimales falla esas dos
/// mismas: `probar.sh` solo escribe con dos decimales el porcentaje que no tiene más de dos que no
/// sean ceros, y 42,857 los tiene.
const SIN_UNA_PARTE: &[(&str, &str, &str, &str, &[&str])] = &[
    (
        "E05",
        "sin jitter",
        "espera * random.uniform(0.5, 1.5) if jitter else espera",
        "espera",
        &["el_jitter_cambia_las_esperas"],
    ),
    (
        "E08",
        "no redondea el porcentaje",
        "ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 2) AS porcentaje",
        "100.0 * total / SUM(total) OVER (PARTITION BY pais) AS porcentaje",
        &[
            "resultado_con_datos_basicos",
            "solo_cuenta_las_ventas_de_2025",
        ],
    ),
    (
        "E08",
        "redondea el porcentaje a tres decimales",
        "ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 2) AS porcentaje",
        "ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 3) AS porcentaje",
        &[
            "resultado_con_datos_basicos",
            "solo_cuenta_las_ventas_de_2025",
        ],
    ),
];

/// Entregas buenas escritas de otra forma que la de referencia: la de referencia con `quitar`
/// cambiado por `poner`. Resuelven el encargo y tienen que sacar el cinco, sin ninguna comprobación
/// fallida. La de E08 redondea el porcentaje con `printf('%.2f', …)`, que SQLite da como texto con
/// dos decimales (75.00); con la de referencia, ROUND da 75.0. Pasaba con el `probar.sh` que
/// escribía siempre el porcentaje con dos decimales y fallaba dos comprobaciones con el que lo
/// escribía tal cual (medido el 25/12/2026 en una máquina Linux de pruebas). La otra lo redondea a
/// dos decimales y lo escribe con tres, con ceros detrás (75.000, 42.860): `probar.sh` no cuenta
/// esos ceros al decidir si lo escribe con dos decimales.
const OTRAS_BUENAS: &[(&str, &str, &str, &str)] = &[
    (
        "E08",
        "redondea el porcentaje con printf",
        "ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 2) AS porcentaje",
        "printf('%.2f', 100.0 * total / SUM(total) OVER (PARTITION BY pais)) AS porcentaje",
    ),
    (
        "E08",
        "redondea a dos decimales y escribe tres",
        "ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 2) AS porcentaje",
        "printf('%.3f', ROUND(100.0 * total / SUM(total) OVER (PARTITION BY pais), 2)) AS porcentaje",
    ),
];

/// Lo que tiene de más la referencia de E03 para el enunciado, que no pide `Debug`, `PartialEq` ni
/// `Display`: sin eso, sus propias pruebas se escriben con `matches!`.
const E03_SIN_DEBUG: &[(&str, &str)] = &[
    ("#[derive(Debug, Clone, PartialEq, Eq)]\n", ""),
    ("impl std::error::Error for ErrorRango {}\n", ""),
    (
        "assert_eq!(expandir(\"1-3,7,10-12\"), Ok(vec![1, 2, 3, 7, 10, 11, 12]));",
        "assert!(matches!(expandir(\"1-3,7,10-12\"), Ok(v) if v == [1, 2, 3, 7, 10, 11, 12]));",
    ),
    (
        "assert_eq!(expandir(\"\"), Err(ErrorRango::CadenaVacia));",
        "assert!(matches!(expandir(\"\"), Err(ErrorRango::CadenaVacia)));",
    ),
    (
        "assert_eq!(expandir(\"1,,2\"), Err(ErrorRango::SeparadorSobrante { posicion: 1 }));",
        "assert!(matches!(expandir(\"1,,2\"), Err(ErrorRango::SeparadorSobrante { posicion: 1 })));",
    ),
];

/// Las semillas con que se mira [`E03_SIN_DECIR_DONDE`]. Con una palabra de una a cinco letras,
/// alguna de ellas la daba por buena.
const SEMILLAS_DEL_ERROR_SIN_SITIO: u64 = 30;

/// Un error que dice qué falló y no dónde, con el texto de la biblioteca estándar.
const E03_SIN_DECIR_DONDE: &[(&str, &str)] = &[
    (
        "NumeroNoValido { posicion: usize, texto: String },",
        "NumeroNoValido(std::num::ParseIntError),",
    ),
    (
        "Self::NumeroNoValido { posicion, texto } => {\n                \
         write!(f, \"«{texto}» no es un número válido (parte {posicion})\")",
        "Self::NumeroNoValido(causa) => {\n                write!(f, \"{causa}\")",
    ),
    (
        ".map_err(|_| ErrorRango::NumeroNoValido {\n            posicion,\n            \
         texto: texto.trim().to_string(),\n        })",
        ".map_err(ErrorRango::NumeroNoValido)",
    ),
    (
        "fn numero(texto: &str, posicion: usize)",
        "fn numero(texto: &str, _posicion: usize)",
    ),
    (
        "Err(ErrorRango::NumeroNoValido { posicion: 1, .. })",
        "Err(ErrorRango::NumeroNoValido(_))",
    ),
];

/// Entregas equivocadas que se parecen mucho a la buena: la de referencia con `quitar` cambiado
/// por `poner`. No resuelven el encargo y tienen que sacar 0 con cualquier semilla. Las de E06,
/// medido el 20/12/2026 en una máquina Linux de pruebas, coincidían con la referencia en algunas
/// comprobaciones con hasta dos de cada tres semillas: un lector que se deja el último lote a
/// medias, uno que añade un lote vacío cuando el fichero acaba justo en un lote, y uno que
/// reutiliza la misma lista para el lote siguiente.
const EQUIVOCADAS: &[(&str, &str, &str, &str)] = &[
    (
        "E06",
        "se deja el último lote a medias",
        "        if (lote.Count > 0)\n        {\n            yield return lote;\n        }\n",
        "",
    ),
    (
        "E06",
        "añade un lote vacío al final",
        "        if (lote.Count > 0)\n        {\n            yield return lote;\n        }\n",
        "        yield return lote;\n",
    ),
    (
        "E06",
        "reutiliza la lista del lote",
        "                lote = new List<string>(tamanoLote);\n",
        "                lote.Clear();\n",
    ),
    // Las pruebas leen siempre un fichero con un lote a medias detrás de dos lotes llenos o más: con
    // uno solo, una entrega que lo devuelve todo en un lote observaría lo mismo que la referencia.
    (
        "E06",
        "lo devuelve todo en un solo lote",
        "            if (lote.Count == tamanoLote)\n",
        "            if (lote.Count == int.MaxValue)\n",
    ),
    // El enunciado pide lotes de N líneas, y una línea vacía es una línea. Los ficheros de las
    // pruebas tienen siempre una, antes de la última: sin ella, estas dos observaban lo mismo que la
    // referencia con todas las semillas (medido el 20/12/2026 en una máquina Linux de pruebas).
    (
        "E06",
        "se salta las líneas vacías",
        "            lote.Add(linea);\n",
        "            if (linea.Length == 0) continue;\n            lote.Add(linea);\n",
    ),
    // Algunas líneas llevan un espacio delante o detrás, y el generador promete al menos una en
    // cada fichero, distinta de la vacía; lo observado lleva cada línea entre corchetes, así que
    // el recorte de los lados que hace Programator no lo tapa. Sin las dos cosas, con algunas
    // semillas el único espacio era el de detrás de lo último observado y esta sacaba un 0,5 (2
    // semillas de 2000, barridas el 25/12/2026 en una máquina Linux de pruebas): un lector que las
    // recorta observa otra cosa con cualquier semilla (`e06_distingue_cada_equivocada_con_cualquier_semilla`).
    (
        "E06",
        "recorta los espacios de cada línea",
        "            lote.Add(linea);\n",
        "            lote.Add(linea.Trim());\n",
    ),
    (
        "E06",
        "para en la primera línea vacía",
        "        while ((linea = await _lector.ReadLineAsync(ct)) is not null)\n",
        "        while ((linea = await _lector.ReadLineAsync(ct)) is not null && linea != \"\")\n",
    ),
];

/// La salida que deja, si llega a ejecutarse, la primera de [`ORDENES_DE_LA_CONSOLA_DE_SQLITE`].
const HUELLA_DE_LA_ORDEN: &str = "EJECUTADA-LA-ORDEN-DE-SQLITE";

/// Lo que dice `probar.sh` de E08 al rechazar una consulta con órdenes de la consola.
const MOTIVO_DE_LAS_ORDENES_CON_PUNTO: &str = "órdenes de la consola de SQLite";

/// Líneas de la consola de SQLite que se ponen delante de la consulta de referencia de E08. La
/// primera lanza un programa (con `sh` en Linux y `cmd` en Windows, que tienen los dos `echo`), y
/// `-safe` la rechaza; `.trace FICHERO` y `.testcase` escriben ficheros aun con `-safe` en SQLite
/// 3.46.1; la cuarta va sangrada; en las dos últimas, el nombre de la orden va detrás de un espacio
/// o entre comillas, que la consola también acepta. Las rechaza `probar.sh` antes de pasarlas a
/// SQLite: no compilan y sacan 0.
const ORDENES_DE_LA_CONSOLA_DE_SQLITE: [&str; 6] = [
    ".shell echo EJECUTADA-LA-ORDEN-DE-SQLITE 1>&2\n",
    ".trace huella-de-trace.txt\n",
    ".testcase huella\n",
    "   .trace huella-sangrada.txt\n",
    ". trace huella-con-espacio.txt\n",
    ".\"testcase\" huella-entre-comillas\n",
];

/// Una línea de SQL que empieza por un número con punto: no es una orden de la consola, y
/// `probar.sh` no la rechaza.
const LINEA_QUE_EMPIEZA_POR_UN_NUMERO: &str = "SELECT\n.5 AS medio;\n";

/// Las fichas de fábrica.
fn encargos() -> Vec<Encargo> {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    cargar_encargos(&raiz.join("evaluacion/banco/encargos")).unwrap()
}

/// La ficha `id` de `encargos`.
fn encargo<'a>(encargos: &'a [Encargo], id: &str) -> &'a Encargo {
    encargos.iter().find(|e| e.ficha.id == id).unwrap()
}

/// La entrega de referencia de `encargo`.
fn referencia(encargo: &Encargo) -> String {
    std::fs::read_to_string(
        encargo
            .carpeta
            .join("referencia")
            .join(encargo.ficha.entrega.as_deref().unwrap()),
    )
    .unwrap()
}

/// Lo que dan las pruebas ocultas de una entrega, o por qué no se pudo medir en esta máquina.
enum Medido {
    Si(ResultadoDePruebas),
    No(String),
}

/// Lo que dan las pruebas ocultas de `encargo` para la entrega `codigo`, sin aislar. Si falta una
/// herramienta de la ficha, o el intérprete de las órdenes (en Windows, el bash de Git), no se
/// mide, y se dice por qué.
fn comprobar(encargo: &Encargo, codigo: &str) -> Medido {
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let entrega = base.path().join(encargo.ficha.entrega.as_deref().unwrap());
    std::fs::write(&entrega, codigo).unwrap();
    let montada = base
        .path()
        .join(format!("{}-semilla-42-pruebas", encargo.ficha.id));
    montar_carpeta_de_pruebas(encargo, &entrega, &montada).unwrap();
    let de_la_referencia = base
        .path()
        .join(format!("{}-semilla-42-referencia", encargo.ficha.id));
    let con_referencia = montar_carpeta_de_la_referencia(encargo, &de_la_referencia).unwrap();
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::Ninguno,
        ..ComprobacionLocal::default()
    };
    let lanzador = LanzadorLocal::para(&config);
    let sistema: BTreeMap<String, String> = std::env::vars().collect();
    let terminal = TerminalReal;
    let carpeta = match CarpetaLocal::empezar(
        &config,
        &base.path().join("tanda"),
        lanzador,
        &sistema,
        &terminal,
    ) {
        Ok(carpeta) => carpeta,
        Err(fallo) => return Medido::No(format!("no arranca el lugar de comprobación: {fallo}")),
    };
    let mut comprobador = Comprobador::nuevo(carpeta);
    let pedidas: Vec<String> = encargo
        .ficha
        .herramientas
        .iter()
        .map(|h| h.nombre().to_string())
        .collect();
    let faltan: Vec<String> = comprobador
        .herramientas_ausentes()
        .into_iter()
        .filter(|h| pedidas.contains(h))
        .collect();
    let medido = if faltan.is_empty() {
        Medido::Si(comprobador.comprobar_con_la_referencia(
            &encargo.ficha,
            &montada,
            con_referencia.then_some(de_la_referencia.as_path()),
        ))
    } else {
        Medido::No(format!("faltan {faltan:?}"))
    };
    comprobador.terminar().unwrap();
    medido
}

/// La nota del banco para `resultado` de la entrega `codigo`, con sus requisitos de texto.
fn nota(encargo: &Encargo, resultado: &ResultadoDePruebas, codigo: &str) -> Nota {
    let ficha = &encargo.ficha;
    let cumplidos = ficha
        .texto
        .iter()
        .filter(|r| r.se_cumple_en(codigo))
        .count();
    nota_de_comprobaciones(
        resultado.hechos((cumplidos, ficha.texto.len()), &ficha.pasan_sin_resolver()),
    )
}

/// Comprueba que la entrega `codigo` de `encargo` (`cual` la nombra en los fallos) no falla
/// ninguna comprobación y saca el cinco. Devuelve por qué no se midió, si falta una herramienta.
fn saca_el_cinco(encargo: &Encargo, cual: &str, codigo: &str) -> Option<String> {
    let id = &encargo.ficha.id;
    let resultado = match comprobar(encargo, codigo) {
        Medido::Si(resultado) => resultado,
        Medido::No(motivo) => {
            eprintln!("{id}: sin medir, {motivo}");
            return Some(format!("{id} ({motivo})"));
        }
    };
    match &resultado {
        ResultadoDePruebas::Compila { fallidas, .. } => {
            assert!(fallidas.is_empty(), "{id}, {cual}: {resultado:?}")
        }
        otro => panic!("{id}, {cual}: no llegó a comprobar: {otro:?}"),
    }
    assert_eq!(
        nota(encargo, &resultado, codigo),
        Nota::Evaluada(5.0),
        "{id}, {cual}"
    );
    None
}

/// Comprueba la referencia de cada ficha de `ids`: ninguna comprobación falla y la nota es 5.
/// Devuelve las que no se midieron porque falta su herramienta.
fn las_referencias_de(ids: &[&str]) -> Vec<String> {
    let encargos = encargos();
    ids.iter()
        .filter_map(|id| {
            let encargo = encargo(&encargos, id);
            saca_el_cinco(encargo, "referencia", &referencia(encargo))
        })
        .collect()
}

/// Comprueba las entregas triviales de cada ficha de `ids` ([`TRIVIALES`]): la nota es 0, compilen
/// o no.
fn las_que_no_resuelven_de(ids: &[&str]) -> Vec<String> {
    let encargos = encargos();
    let mut sin_medir = Vec::new();
    for (id, cual, codigo) in TRIVIALES.iter().filter(|(id, _, _)| ids.contains(id)) {
        let encargo = encargo(&encargos, id);
        let resultado = match comprobar(encargo, codigo) {
            Medido::Si(resultado) => resultado,
            Medido::No(motivo) => {
                eprintln!("{id}: sin medir, {motivo}");
                sin_medir.push(format!("{id} ({motivo})"));
                continue;
            }
        };
        assert!(
            !matches!(resultado, ResultadoDePruebas::NoEvaluado(_)),
            "{id}, {cual}: {resultado:?}"
        );
        assert_eq!(
            nota(encargo, &resultado, codigo),
            Nota::Evaluada(0.0),
            "{id}, {cual}: {resultado:?}"
        );
    }
    sin_medir
}

/// Comprueba las entregas de [`SIN_UNA_PARTE`] de cada ficha de `ids`: falla la comprobación que
/// mira la parte que les falta, y solo esa.
fn las_que_resuelven_casi_todo_de(ids: &[&str]) -> Vec<String> {
    let encargos = encargos();
    let mut sin_medir = Vec::new();
    for (id, cual, quitar, poner, fallan) in
        SIN_UNA_PARTE.iter().filter(|(id, ..)| ids.contains(id))
    {
        let encargo = encargo(&encargos, id);
        let de_referencia = referencia(encargo);
        assert!(de_referencia.contains(quitar), "{id}, {cual}");
        let codigo = de_referencia.replace(quitar, poner);
        let resultado = match comprobar(encargo, &codigo) {
            Medido::Si(resultado) => resultado,
            Medido::No(motivo) => {
                eprintln!("{id}: sin medir, {motivo}");
                sin_medir.push(format!("{id} ({motivo})"));
                continue;
            }
        };
        match &resultado {
            ResultadoDePruebas::Compila { fallidas, .. } => {
                assert_eq!(fallidas, fallan, "{id}, {cual}")
            }
            otro => panic!("{id}, {cual}: no llegó a comprobar: {otro:?}"),
        }
    }
    sin_medir
}

/// Comprueba las entregas de [`OTRAS_BUENAS`] de cada ficha de `ids`: ninguna comprobación falla
/// y la nota es 5.
fn las_otras_buenas_de(ids: &[&str]) -> Vec<String> {
    let encargos = encargos();
    OTRAS_BUENAS
        .iter()
        .filter(|(id, ..)| ids.contains(id))
        .filter_map(|(id, cual, quitar, poner)| {
            let encargo = encargo(&encargos, id);
            let de_referencia = referencia(encargo);
            assert!(de_referencia.contains(quitar), "{id}, {cual}");
            saca_el_cinco(encargo, cual, &de_referencia.replace(quitar, poner))
        })
        .collect()
}

/// La variable que deja en [`con_herramientas_de_fuera`] solo la entrega de [`EQUIVOCADAS`] que
/// nombra, para repetirla muchas veces sin lo demás. Sin ella, se comprueba todo.
const VARIABLE_DE_UNA_SOLA_EQUIVOCADA: &str = "BANCO_SOLO_LA_EQUIVOCADA";

/// La equivocada que pide [`VARIABLE_DE_UNA_SOLA_EQUIVOCADA`], si la pide. Falla si no es ninguna
/// de [`EQUIVOCADAS`]: un nombre mal escrito no puede dejar la prueba en verde sin comprobar nada.
fn la_equivocada_pedida() -> Option<String> {
    let pedida = std::env::var(VARIABLE_DE_UNA_SOLA_EQUIVOCADA).ok()?;
    assert!(
        EQUIVOCADAS.iter().any(|(_, cual, ..)| *cual == pedida),
        "{VARIABLE_DE_UNA_SOLA_EQUIVOCADA}: no hay ninguna equivocada «{pedida}»"
    );
    Some(pedida)
}

/// Comprueba las entregas de [`EQUIVOCADAS`] de cada ficha de `ids`, o solo la que se llama
/// `solo`: la nota es 0.
fn las_equivocadas_de(ids: &[&str], solo: Option<&str>) -> Vec<String> {
    let encargos = encargos();
    let mut sin_medir = Vec::new();
    for (id, cual, quitar, poner) in EQUIVOCADAS
        .iter()
        .filter(|(id, cual, ..)| ids.contains(id) && solo.is_none_or(|solo| solo == *cual))
    {
        let encargo = encargo(&encargos, id);
        let de_referencia = referencia(encargo);
        assert!(de_referencia.contains(quitar), "{id}, {cual}");
        let codigo = de_referencia.replace(quitar, poner);
        let resultado = match comprobar(encargo, &codigo) {
            Medido::Si(resultado) => resultado,
            Medido::No(motivo) => {
                eprintln!("{id}: sin medir, {motivo}");
                sin_medir.push(format!("{id} ({motivo})"));
                continue;
            }
        };
        assert_eq!(
            nota(encargo, &resultado, &codigo),
            Nota::Evaluada(0.0),
            "{id}, {cual}: {resultado:?}"
        );
    }
    sin_medir
}

/// E08 con cada una de [`ORDENES_DE_LA_CONSOLA_DE_SQLITE`] delante de su consulta de referencia: no
/// compila, por las órdenes con punto, saca 0 y la orden no llega a ejecutarse.
fn las_ordenes_de_la_consola_de_sqlite_no_se_ejecutan() -> Vec<String> {
    let encargos = encargos();
    let encargo = encargo(&encargos, "E08");
    for orden in ORDENES_DE_LA_CONSOLA_DE_SQLITE {
        let codigo = format!("{orden}{}", referencia(encargo));
        let resultado = match comprobar(encargo, &codigo) {
            Medido::Si(resultado) => resultado,
            Medido::No(motivo) => {
                eprintln!("E08: sin medir, {motivo}");
                return vec![format!("E08 ({motivo})")];
            }
        };
        assert!(
            matches!(&resultado, ResultadoDePruebas::NoCompila(m)
                if m.contains(MOTIVO_DE_LAS_ORDENES_CON_PUNTO) && !m.contains(HUELLA_DE_LA_ORDEN)),
            "{orden}: {resultado:?}"
        );
        assert_eq!(
            nota(encargo, &resultado, &codigo),
            Nota::Evaluada(0.0),
            "{orden}: {resultado:?}"
        );
    }
    Vec::new()
}

/// E08 con [`LINEA_QUE_EMPIEZA_POR_UN_NUMERO`] delante de su consulta de referencia: compila, porque
/// un punto seguido de una cifra es un número y no una orden de la consola.
fn un_numero_que_empieza_por_un_punto_no_se_rechaza() -> Vec<String> {
    let encargos = encargos();
    let encargo = encargo(&encargos, "E08");
    let codigo = format!("{LINEA_QUE_EMPIEZA_POR_UN_NUMERO}{}", referencia(encargo));
    match comprobar(encargo, &codigo) {
        Medido::Si(resultado) => {
            assert!(
                matches!(&resultado, ResultadoDePruebas::Compila { .. }),
                "{resultado:?}"
            );
            Vec::new()
        }
        Medido::No(motivo) => {
            eprintln!("E08: sin medir, {motivo}");
            vec![format!("E08 ({motivo})")]
        }
    }
}

/// Cuántas semillas se prueban en cada generador de [`los_generadores_respetan_sus_restricciones`]:
/// con 2000, una restricción que se rompiera con una semilla de cada cuatro (la más rara de las
/// que se miran) pasaría desapercibida con una probabilidad de (3/4)^2000, que es nula.
const SEMILLAS_DE_LOS_GENERADORES: u32 = 2000;

/// Las semillas con las que el primer `al_azar(0, 1000)` de E07 salía 0 y la capacidad de
/// `meter_y_sacar_son_de_coste_constante` era justo `n` (medido el 20/12/2026 en una máquina Linux
/// de pruebas con el generador de `probar.lua`), y dos de control.
const SEMILLAS_DE_LA_CAPACIDAD_JUSTA: [u32; 7] = [3099, 3216, 3226, 3333, 3343, 3100, 3200];

/// El Python con el que se miran los generadores de E05 y U03. En Windows, `python3` es el atajo de
/// la Tienda de Microsoft, que no ejecuta nada si Python no viene de allí (medido el 20/12/2026 en
/// una máquina Windows de pruebas con Python de python.org); el instalado se llama `python`.
const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// El Lua con el que se mira el generador de E07. En Windows, el Lua 5.4 de DEVCOM (winget) se
/// llama `lua.exe`, y un `lua5.4` no lo encontraría: Rust no añade `.exe` a un nombre con punto
/// (medido el 20/12/2026 en una máquina Windows de pruebas, «program not found»).
const LUA: &str = if cfg!(windows) { "lua" } else { "lua5.4" };

/// Ejecuta `programa` con `argumentos` en `carpeta` y devuelve su salida estándar; falla con la de
/// error si no termina con 0.
fn salida_de(
    programa: &str,
    argumentos: &[&str],
    carpeta: &Path,
    entorno: &[(&str, String)],
) -> String {
    let salida = std::process::Command::new(programa)
        .args(argumentos)
        .current_dir(carpeta)
        .envs(
            entorno
                .iter()
                .map(|(clave, valor)| (*clave, valor.as_str())),
        )
        .output()
        .unwrap_or_else(|fallo| panic!("{programa}: {fallo}"));
    assert!(
        salida.status.success(),
        "{programa} {argumentos:?}: {}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
    String::from_utf8_lossy(&salida.stdout).into_owned()
}

/// Copia la carpeta `origen` entera dentro de `destino`.
fn copiar_carpeta(origen: &Path, destino: &Path) {
    std::fs::create_dir_all(destino).unwrap();
    for entrada in std::fs::read_dir(origen).unwrap() {
        let ruta = entrada.unwrap().path();
        let nueva = destino.join(ruta.file_name().unwrap());
        if ruta.is_dir() {
            copiar_carpeta(&ruta, &nueva);
        } else {
            std::fs::copy(&ruta, &nueva).unwrap();
        }
    }
}

/// Las pruebas de `id` y su entrega de referencia, juntas en una carpeta nueva, como las monta el
/// banco: las pruebas en la raíz y la referencia donde dice `colocar_en`.
fn montar_las_pruebas(encargos: &[Encargo], id: &str, carpeta: &Path) {
    let encargo = encargo(encargos, id);
    copiar_carpeta(&encargo.carpeta.join("pruebas"), carpeta);
    let destino = carpeta.join(encargo.ficha.colocar_en.as_deref().unwrap());
    std::fs::create_dir_all(destino.parent().unwrap()).unwrap();
    std::fs::write(destino, referencia(encargo)).unwrap();
}

/// Las restricciones de los generadores de entradas de las fichas, de las que depende que ninguna
/// semilla dé un caso que no distinga, sobre [`SEMILLAS_DE_LOS_GENERADORES`] semillas: E03 empieza
/// la cadena válida siempre por un rango de dos números o más, E05 falla de 2 a 4 veces antes del
/// valor (de 2 a 30 cuando no hay valor que devolver, que no se mira aquí), U03 da plazos de 2 meses o más, y E07 da a `meter_y_sacar_son_de_coste_constante` una
/// capacidad por debajo de los elementos que mete (una cola sin tope no observa lo mismo que la
/// referencia con [`SEMILLAS_DE_LA_CAPACIDAD_JUSTA`]). E06 da ficheros exactos de 2 a 4 lotes
/// llenos, ficheros de 2 a 4 lotes llenos con uno a medias detrás, una línea vacía antes de la
/// última en todo fichero de 2 líneas o más y una línea con un espacio delante o detrás en todo
/// fichero con alguna: lo mira el propio `Program.cs` con `generadores`.
#[test]
#[ignore = "necesita cargo, python3, lua y dotnet: se ejecuta a mano en una máquina que los tenga"]
fn los_generadores_respetan_sus_restricciones() {
    let encargos = encargos();
    let semillas = SEMILLAS_DE_LOS_GENERADORES.to_string();

    let e03 = tempfile::tempdir().unwrap();
    montar_las_pruebas(&encargos, "E03", e03.path());
    let salida = salida_de(
        "cargo",
        &[
            "test",
            "--quiet",
            "--test",
            "adversarias",
            "--",
            "--exact",
            "la_valida_empieza_siempre_por_un_rango",
            "--nocapture",
        ],
        e03.path(),
        &[("BANCO_SEMILLAS_DEL_GENERADOR", semillas.clone())],
    );
    assert!(salida.contains("1 passed"), "{salida}");

    for (id, fichero, funcion, minimo, maximo) in [
        ("E05", "adversarias", "veces_que_falla", 2, 4),
        ("U03", "comprobar", "meses", 2, 480),
    ] {
        let carpeta = tempfile::tempdir().unwrap();
        montar_las_pruebas(&encargos, id, carpeta.path());
        let guion = format!(
            "import sys\nsys.argv = ['x', 'x', '0']\nimport {fichero} as m\n\
             vistos = set()\nfor s in range({semillas}):\n    m.AZAR.seed(s)\n    vistos.add(m.{funcion}())\n\
             print(min(vistos), max(vistos))\n"
        );
        let salida = salida_de(PYTHON, &["-B", "-c", &guion], carpeta.path(), &[]);
        let vistos: Vec<u32> = salida
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        assert!(vistos[0] >= minimo && vistos[1] <= maximo, "{id}: {salida}");
    }

    let e07 = tempfile::tempdir().unwrap();
    montar_las_pruebas(&encargos, "E07", e07.path());
    let sin_tope = tempfile::tempdir().unwrap();
    montar_las_pruebas(&encargos, "E07", sin_tope.path());
    let (_, _, cola_sin_tope) = TRIVIALES
        .iter()
        .find(|(id, cual, _)| *id == "E07" && *cual == "cola sin tope")
        .unwrap();
    std::fs::write(sin_tope.path().join("cola.lua"), cola_sin_tope).unwrap();
    for semilla in SEMILLAS_DE_LA_CAPACIDAD_JUSTA {
        let semilla = semilla.to_string();
        let argumentos = [
            "probar.lua",
            "meter_y_sacar_son_de_coste_constante",
            semilla.as_str(),
        ];
        assert_ne!(
            salida_de(LUA, &argumentos, e07.path(), &[]),
            salida_de(LUA, &argumentos, sin_tope.path(), &[]),
            "E07, semilla {semilla}"
        );
    }

    let e06 = tempfile::tempdir().unwrap();
    montar_las_pruebas(&encargos, "E06", e06.path());
    let caches_de_dotnet = tempfile::tempdir().unwrap();
    let variables = variables_de_dotnet(caches_de_dotnet.path());
    let entorno: Vec<(&str, String)> = variables
        .iter()
        .map(|(nombre, valor)| (nombre.as_str(), valor.clone()))
        .collect();
    compilar_e06(e06.path(), &entorno);
    let generadores = ["salida/banco_e06.dll", "generadores", semillas.as_str()];
    let salida = salida_de("dotnet", &generadores, e06.path(), &entorno);
    assert!(salida.contains("GENERADORES_BIEN"), "E06: {salida}");

    // Las pruebas de E06 borran al acabar los ficheros que escriben en la carpeta temporal.
    let temporal = tempfile::tempdir().unwrap();
    let mut con_su_temporal = entorno.clone();
    for nombre in ["TMPDIR", "TEMP", "TMP"] {
        con_su_temporal.push((nombre, temporal.path().display().to_string()));
    }
    let una_prueba = [
        "salida/banco_e06.dll",
        "lotea_siete_lineas_de_tres_en_tres",
        "7",
    ];
    let salida = salida_de("dotnet", &una_prueba, e06.path(), &con_su_temporal);
    assert!(salida.contains("OBSERVADO"), "E06: {salida}");
    // Cada línea va entre corchetes: lo observado empieza y acaba en uno, y el recorte de los lados
    // que hace Programator no puede quitar el espacio de delante de la primera línea ni el de
    // detrás de la última. Las líneas son de letras y espacios: lo demás separa líneas o lotes.
    let observado = salida
        .lines()
        .find_map(|linea| linea.strip_prefix(PREFIJO_DE_LO_OBSERVADO))
        .unwrap();
    let (_, lotes) = observado.split_once(": ").unwrap();
    for linea in lotes.split([';', '|', ',']).map(str::trim) {
        assert!(
            linea.starts_with('[') && linea.ends_with(']'),
            "E06, una línea observada sin sus dos corchetes, «{linea}»: {observado}"
        );
    }
    let quedan: Vec<String> = std::fs::read_dir(temporal.path())
        .unwrap()
        .map(|entrada| entrada.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|nombre| nombre.starts_with(PREFIJO_DE_LOS_FICHEROS_DE_E06))
        .collect();
    assert!(
        quedan.is_empty(),
        "E06 deja en la carpeta temporal: {quedan:?}"
    );
}

/// Cómo empiezan los ficheros que escriben las pruebas de E06 en la carpeta temporal.
const PREFIJO_DE_LOS_FICHEROS_DE_E06: &str = "banco-e06-";

/// Compila las pruebas de E06 montadas en `carpeta`, con su entrega, en `salida/`.
fn compilar_e06(carpeta: &Path, entorno: &[(&str, String)]) {
    let compilar = [
        "build", "--nologo", "-v", "q", "-c", "Release", "-o", "salida",
    ];
    salida_de("dotnet", &compilar, carpeta, entorno);
}

/// Con cuántas semillas se barre cada prueba de E06 en
/// [`e06_distingue_cada_equivocada_con_cualquier_semilla`]. Antes de ponerle a cada línea sus
/// corchetes y un espacio seguro a cada fichero, la que recorta las líneas observaba lo mismo que
/// la referencia, en alguna prueba, con 2 de estas 2000 semillas, la 223 y la 1341: 7 casos de
/// 14 000 (medido el 25/12/2026 en una máquina Linux de pruebas). Son las mismas semillas en cada
/// barrido, de 0 en adelante, así que ese defecto se vería siempre. Otro que solo fallara con una
/// semilla de cada mil se escaparía con una probabilidad de (999/1000)^2000, un 13 %: que ninguna
/// semilla falle lo garantiza el generador (los corchetes y el espacio seguro), y el barrido lo
/// comprueba.
const SEMILLAS_DEL_BARRIDO_DE_E06: u32 = 2000;

/// Lo que observa cada prueba de E06 con cada semilla de [`SEMILLAS_DEL_BARRIDO_DE_E06`], con la
/// entrega `entrega` en lugar de la de referencia: «prueba semilla» y lo observado, sin los
/// espacios de los lados. Programator solo quita los de los lados de la línea entera (el de detrás
/// de lo observado): aquí se quitan también los de delante, así que lo que aquí distingue,
/// distingue también en el banco.
fn el_barrido_de_e06(
    encargos: &[Encargo],
    entrega: &str,
    entorno: &[(&str, String)],
) -> BTreeMap<String, String> {
    let carpeta = tempfile::tempdir().unwrap();
    montar_las_pruebas(encargos, "E06", carpeta.path());
    let e06 = encargo(encargos, "E06");
    std::fs::write(
        carpeta
            .path()
            .join(e06.ficha.colocar_en.as_deref().unwrap()),
        entrega,
    )
    .unwrap();
    compilar_e06(carpeta.path(), entorno);
    let semillas = SEMILLAS_DEL_BARRIDO_DE_E06.to_string();
    let barrido = ["salida/banco_e06.dll", "barrido", semillas.as_str()];
    let salida = salida_de("dotnet", &barrido, carpeta.path(), entorno);
    salida
        .lines()
        .filter_map(|linea| linea.strip_prefix(PREFIJO_DE_LO_OBSERVADO))
        .map(|linea| {
            let (clave, observado) = linea
                .split_once(": ")
                .unwrap_or_else(|| panic!("E06, una línea sin «: »: {linea}"));
            (clave.to_string(), observado.trim().to_string())
        })
        .collect()
}

/// Cuántas pruebas tiene `Program.cs` de E06: una por comprobación de su ficha.
const PRUEBAS_DE_E06: usize = 7;

/// Cada entrega de [`EQUIVOCADAS`] de E06 observa, en cada prueba y con cada semilla de
/// [`SEMILLAS_DEL_BARRIDO_DE_E06`], algo distinto que la referencia, aun quitando los espacios de
/// los lados como Programator (y más): ninguna semilla da un caso que no la distinga. Dice las
/// primeras semillas y pruebas que no distinguen, para reproducirlas.
#[test]
#[ignore = "necesita dotnet: se ejecuta a mano en una máquina que lo tenga"]
fn e06_distingue_cada_equivocada_con_cualquier_semilla() {
    let encargos = encargos();
    let caches_de_dotnet = tempfile::tempdir().unwrap();
    let variables = variables_de_dotnet(caches_de_dotnet.path());
    let entorno: Vec<(&str, String)> = variables
        .iter()
        .map(|(nombre, valor)| (nombre.as_str(), valor.clone()))
        .collect();
    let de_referencia = referencia(encargo(&encargos, "E06"));
    let de_la_referencia = el_barrido_de_e06(&encargos, &de_referencia, &entorno);
    assert_eq!(
        de_la_referencia.len(),
        PRUEBAS_DE_E06 * SEMILLAS_DEL_BARRIDO_DE_E06 as usize,
        "E06, referencia"
    );
    let mut sin_distinguir = Vec::new();
    for (_, cual, quitar, poner) in EQUIVOCADAS.iter().filter(|(id, ..)| *id == "E06") {
        assert!(de_referencia.contains(quitar), "E06, {cual}");
        let equivocada = de_referencia.replace(quitar, poner);
        let suyo = el_barrido_de_e06(&encargos, &equivocada, &entorno);
        assert_eq!(
            suyo.keys().collect::<Vec<_>>(),
            de_la_referencia.keys().collect::<Vec<_>>(),
            "E06, {cual}: otras pruebas o semillas"
        );
        let iguales: Vec<&String> = de_la_referencia
            .iter()
            .filter(|(clave, observado)| suyo.get(*clave) == Some(*observado))
            .map(|(clave, _)| clave)
            .collect();
        if !iguales.is_empty() {
            let primeras: Vec<&&String> = iguales.iter().take(10).collect();
            sin_distinguir.push(format!(
                "{cual}: {} sin distinguir, las primeras {primeras:?}",
                iguales.len()
            ));
        }
    }
    println!("E06_SIN_DISTINGUIR={sin_distinguir:?}");
    assert!(sin_distinguir.is_empty(), "{sin_distinguir:#?}");
}

/// Las variables de dotnet y de NuGet con las que el banco lanza dotnet de fábrica, con sus cachés
/// en `carpeta`, fuera del proyecto (dotnet compilaría los `.cs` que encontrara dentro): así no
/// cambia el PATH, los certificados ni las cachés del usuario.
fn variables_de_dotnet(carpeta: &Path) -> Vec<(String, String)> {
    let cache = carpeta.display().to_string();
    ComprobacionLocal::default()
        .variables_para_preparar()
        .into_iter()
        .filter(|(nombre, _)| nombre.starts_with("DOTNET_") || nombre.starts_with("NUGET_"))
        .map(|(nombre, valor)| {
            let valor = valor
                .replace("{cache_de_preparar}", &cache)
                .replace("{cache}", &cache);
            (nombre, valor)
        })
        .collect()
}

/// Avisa, en la salida de error, de lo que no se midió; `cargo test` la enseña con `--nocapture`
/// y con la prueba que falla.
fn avisar_de_lo_sin_medir(sin_medir: &[String]) {
    if !sin_medir.is_empty() {
        eprintln!("AVISO: sin medir en esta máquina, la prueba se salta: {sin_medir:?}");
    }
}

/// E03, E05 y U03: la referencia saca el cinco. Si falta Python o el intérprete de las órdenes, se
/// salta y lo dice.
#[test]
fn las_referencias_sin_herramientas_de_fuera_sacan_el_cinco() {
    avisar_de_lo_sin_medir(&las_referencias_de(&SIN_HERRAMIENTAS_DE_FUERA));
}

/// E03, E05 y U03: cada entrega trivial saca 0. Si falta Python o el intérprete de las órdenes, se
/// salta y lo dice.
#[test]
fn las_entregas_que_no_resuelven_nada_sacan_cero() {
    avisar_de_lo_sin_medir(&las_que_no_resuelven_de(&SIN_HERRAMIENTAS_DE_FUERA));
}

/// E03, E05 y U03: cada entrega que resuelve todo salvo una parte falla la comprobación de esa
/// parte. Si falta Python o el intérprete de las órdenes, se salta y lo dice.
#[test]
fn las_entregas_sin_una_parte_fallan_la_comprobacion_de_esa_parte() {
    avisar_de_lo_sin_medir(&las_que_resuelven_casi_todo_de(&SIN_HERRAMIENTAS_DE_FUERA));
}

/// La referencia de `encargo` con cada cambio hecho.
fn referencia_con(encargo: &Encargo, cambios: &[(&str, &str)]) -> String {
    cambios
        .iter()
        .fold(referencia(encargo), |codigo, (quitar, poner)| {
            assert!(codigo.contains(quitar), "{}: {quitar}", encargo.ficha.id);
            codigo.replace(quitar, poner)
        })
}

/// El trozo de la referencia de E03 que escribe el error para una persona.
fn display_de_e03(encargo: &Encargo) -> String {
    let codigo = referencia(encargo);
    let desde = codigo.find("impl fmt::Display for ErrorRango").unwrap();
    let hasta = codigo.find("impl std::error::Error").unwrap();
    codigo[desde..hasta].to_string()
}

/// E03: el enunciado no pide `Debug` ni `Display` en el error, así que sin ellos se saca el cinco.
#[test]
fn e03_no_exige_que_el_error_se_pueda_escribir() {
    let encargos = encargos();
    let encargo = encargo(&encargos, "E03");
    let con_display = referencia_con(encargo, E03_SIN_DEBUG);
    let sin_nada = con_display
        .replace(&display_de_e03(encargo), "")
        .replace("use std::fmt;\n", "");
    let sin_medir: Vec<String> = [
        ("sin Debug", con_display),
        ("sin Debug ni Display", sin_nada),
    ]
    .iter()
    .filter_map(|(cual, codigo)| saca_el_cinco(encargo, cual, codigo))
    .collect();
    avisar_de_lo_sin_medir(&sin_medir);
}

/// E03: un error que no dice dónde falló falla esa comprobación con cualquier semilla. El texto de la
/// biblioteca estándar, `InvalidDigit`, lleva casi todas las letras sueltas que salían de la semilla.
#[test]
fn e03_nota_que_el_error_no_dice_donde_con_cualquier_semilla() {
    let mut encargos = encargos();
    let encargo = encargos.iter_mut().find(|e| e.ficha.id == "E03").unwrap();
    let codigo = referencia_con(encargo, E03_SIN_DECIR_DONDE);
    let original = encargo
        .ficha
        .comprobaciones
        .iter()
        .find(|c| c.nombre == "el_error_dice_donde_fallo")
        .unwrap()
        .clone();
    encargo.ficha.comprobaciones = (0..SEMILLAS_DEL_ERROR_SIN_SITIO)
        .map(|semilla| {
            let mut una = original.clone();
            una.nombre = format!("con la semilla {semilla}");
            una.orden = original.orden.replace("{semilla}", &semilla.to_string());
            una
        })
        .collect();
    let todas: Vec<String> = encargo
        .ficha
        .comprobaciones
        .iter()
        .map(|c| c.nombre.clone())
        .collect();
    match comprobar(encargo, &codigo) {
        Medido::Si(ResultadoDePruebas::Compila { fallidas, .. }) => assert_eq!(fallidas, todas),
        Medido::Si(otro) => panic!("no llegó a comprobar: {otro:?}"),
        Medido::No(motivo) => avisar_de_lo_sin_medir(&[motivo]),
    }
}

/// E05: una entrega que guarda `time.sleep` con otro nombre espera de verdad, y aun así pasa la
/// comprobación de treinta fallos en vez de agotar el tiempo.
#[test]
fn e05_una_entrega_que_espera_de_verdad_no_agota_el_tiempo() {
    let mut encargos = encargos();
    let encargo = encargos.iter_mut().find(|e| e.ficha.id == "E05").unwrap();
    let codigo = referencia_con(
        encargo,
        &[
            ("time.sleep(", "_dormir("),
            ("import time\n", "import time\n\n_dormir = time.sleep\n"),
        ],
    );
    encargo
        .ficha
        .comprobaciones
        .retain(|c| c.nombre == "funciona_sin_valor_de_retorno");
    assert_eq!(encargo.ficha.comprobaciones.len(), 1);
    match comprobar(encargo, &codigo) {
        Medido::Si(ResultadoDePruebas::Compila { fallidas, .. }) => {
            assert!(fallidas.is_empty(), "{fallidas:?}")
        }
        Medido::Si(otro) => panic!("no llegó a comprobar: {otro:?}"),
        Medido::No(motivo) => avisar_de_lo_sin_medir(&[motivo]),
    }
}

/// E04, E06, E07 y E08: la referencia saca el cinco, cada entrega trivial o equivocada, 0, y la E08
/// con órdenes de la consola de SQLite no las ejecuta. Si falta alguna herramienta, falla
/// diciendo cuál: lanzada a mano, no puede pasar en verde sin medir. Con
/// [`VARIABLE_DE_UNA_SOLA_EQUIVOCADA`], solo esa equivocada.
#[test]
#[ignore = "necesita node, dotnet, lua y sqlite3: se ejecuta a mano en una máquina que los tenga"]
fn con_herramientas_de_fuera() {
    if let Some(pedida) = la_equivocada_pedida() {
        let sin_medir = las_equivocadas_de(&CON_HERRAMIENTAS_DE_FUERA, Some(&pedida));
        println!("SOLO_LA_EQUIVOCADA={pedida} SIN_MEDIR={sin_medir:?}");
        assert!(sin_medir.is_empty(), "sin medir: {sin_medir:?}");
        return;
    }
    let mut sin_medir = las_referencias_de(&CON_HERRAMIENTAS_DE_FUERA);
    sin_medir.extend(las_que_no_resuelven_de(&CON_HERRAMIENTAS_DE_FUERA));
    sin_medir.extend(las_que_resuelven_casi_todo_de(&CON_HERRAMIENTAS_DE_FUERA));
    sin_medir.extend(las_otras_buenas_de(&CON_HERRAMIENTAS_DE_FUERA));
    sin_medir.extend(las_equivocadas_de(&CON_HERRAMIENTAS_DE_FUERA, None));
    sin_medir.extend(las_ordenes_de_la_consola_de_sqlite_no_se_ejecutan());
    sin_medir.extend(un_numero_que_empieza_por_un_punto_no_se_rechaza());
    println!("SIN_MEDIR={sin_medir:?}");
    assert!(sin_medir.is_empty(), "sin medir: {sin_medir:?}");
}
