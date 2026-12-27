//! Lo que el comprobador vuelca al modelo no puede traer ficheros de fuera de su ámbito.
//!
//! **El problema.** El comprobador (por ejemplo `rustc`) corre con los permisos del usuario y lee lo
//! que la propuesta le pida: `include_str!("/home/x/.ssh/id_ed25519")` o `#include "/etc/..."`. Si
//! la comprobación falla, su salida va al modelo y, resumida, al canal: con un error de sintaxis en
//! el fichero incluido, o con `compile_error!(include_str!(…))`, esa salida trae el contenido del
//! fichero. `leer_fichero` está confinado; el comprobador no lo estaría.
//!
//! **Por qué se corta aquí y no al lanzarlo.** Impedir que el comprobador lea fuera del proyecto
//! pide aislar sus lecturas en el sistema (en Linux, un espacio de montaje como el de `bwrap`; en
//! Windows, un AppContainer), que hoy no se tiene: la integridad baja de Windows solo impide
//! escribir, y en Linux el envoltorio solo corta la red. Mientras no se aíslen las lecturas, se
//! corta lo que sale: la salida de un rechazo **no llega** al modelo ni al canal si
//! - cita un fichero que existe fuera de la carpeta de trabajo (es la marca de un error en un
//!   fichero incluido: `--> /ruta:1:1`, `File "/ruta"`, `/ruta:3:5: error`), o
//! - la propuesta es de Rust y usa `include!`, `include_str!` o `include_bytes!`, que meten un
//!   fichero en la compilación y lo pueden volcar desde la propia propuesta (`compile_error!`), o
//!   `env!` u `option_env!`, que meten el valor de una variable de entorno (además, el comprobador
//!   ya no hereda el entorno de Programator: `verificacion::entorno`).
//!
//! **Rutas de red y de dispositivo.** Una cita que empieza por dos separadores (`\\servidor\recurso`,
//! `//servidor/recurso`, `\\?\UNC\…`, `\\.\dispositivo`) cuenta como de fuera **sin mirarla**: en
//! Windows, comprobar si existe abre una conexión SMB con las credenciales del usuario al servidor
//! que diga la salida, y si no responde, espera unos 21 segundos (medido en Windows 11). Se decide
//! por el texto.
//!
//! **Rutas relativas.** Se toman desde las dos carpetas desde donde un comprobador las escribe: la
//! de la propuesta (como hace el compilador con lo que ella incluye) y la carpeta de trabajo en la
//! que corrió (como `tsc`, que cita relativo a su directorio actual).
//!
//! El veredicto sigue siendo «no pasa» y se dice por qué no se muestra la salida. Se pierde algo de
//! ayuda para corregir: también cuando la salida cita, sin culpa de la propuesta, un fichero de
//! fuera que existe (el código de la biblioteca estándar, si está instalado con `rust-src`; una
//! traza de Python por su biblioteca). Se prefiere eso a filtrar un fichero. Un fichero que no
//! existe (como las rutas `/rustc/<hash>/library/…` que `rustc` pone a la biblioteca estándar sin
//! `rust-src`) no se pudo leer y no cuenta.

use super::Veredicto;
use std::path::{Component, Path, PathBuf};

/// Las macros de Rust que meten en la compilación el contenido de otro fichero
/// (<https://doc.rust-lang.org/std/macro.include.html>, `include_str`, `include_bytes`). Se buscan
/// como identificadores sueltos: `macro_rules!` no puede componer un identificador nuevo, así que
/// para usarlas hay que escribirlas.
const MACROS_QUE_LEEN_FICHEROS: [&str; 3] = ["include", "include_str", "include_bytes"];

/// Las macros de Rust que meten en la compilación el valor de una variable de entorno
/// (<https://doc.rust-lang.org/std/macro.env.html>, `option_env`). `env` es también el nombre del
/// módulo `std::env`, de uso corriente: cuentan seguidas de `!` o renombradas con `as`, aunque haya
/// comentarios en medio, y en cualquier sitio si la propuesta define macros con `macro_rules!`,
/// porque una macro puede recibir `env` como identificador e invocarlo (`$i!(…)`).
const MACROS_QUE_LEEN_VARIABLES: [&str; 2] = ["env", "option_env"];

/// La palabra con que Rust renombra lo que importa (`use std::env as e;`, y después `e!`).
const RENOMBRAR: &str = "as";

/// La única forma estable de definir macros en un fichero sin dependencias
/// (<https://doc.rust-lang.org/reference/macros-by-example.html>): una macro así puede invocar como
/// macro un identificador que recibe, como `env`.
const DEFINIR_MACROS: &str = "macro_rules";

/// Lo que abre un comentario de línea en Rust, hasta el final de la línea.
const COMENTARIO_DE_LINEA: &str = "//";
/// Lo que abre y cierra un comentario de bloque en Rust, que puede llevar otros dentro
/// (<https://doc.rust-lang.org/reference/comments.html>: «Nested block comments are supported.»).
const ABRE_COMENTARIO: &str = "/*";
const CIERRA_COMENTARIO: &str = "*/";

/// La extensión de las propuestas de Rust, la única con esas macros.
const EXTENSION_DE_RUST: &str = "rs";

/// Las marcas con que `rustc` señala dónde está un error (`-->`) o una nota (`:::`); detrás va la
/// ruta entera, con espacios si los tiene.
const MARCAS_DE_UBICACION: [&str; 2] = ["-->", ":::"];

/// Los separadores de ruta que acepta Windows; dos al principio son una ruta de red o de
/// dispositivo (<https://learn.microsoft.com/en-us/dotnet/standard/io/file-path-formats>).
const SEPARADORES: [char; 2] = ['\\', '/'];

/// Cuántos tramos tiene que nombrar una ruta de red para ser un fichero o un recurso: servidor y
/// recurso (`\\servidor\recurso`), o el prefijo y el dispositivo (`\\.\COM1`, `\\?\C:`). Con
/// menos, como el `//comentario` de un fragmento de código citado, no nombra ninguno.
const TRAMOS_DE_UNA_RUTA_DE_RED: usize = 2;

/// Por qué no se muestra la salida de un comprobador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retencion {
    /// La propuesta de Rust usa una macro que mete otro fichero en la compilación.
    IncluyeFicheros,
    /// La propuesta de Rust usa una macro que mete una variable de entorno en la compilación.
    LeeVariablesDeEntorno,
    /// La salida cita un fichero que existe fuera de la carpeta de trabajo, o una ruta de red o de
    /// dispositivo.
    CitaFicherosDeFuera,
}

/// La propuesta comprobada y dónde: lo que hace falta para saber si la salida del comprobador
/// puede traer algo de fuera.
#[derive(Debug, Clone, Copy)]
pub struct Comprobada<'a> {
    /// La propuesta.
    pub fichero: &'a Path,
    /// Lo que se escribió en ella.
    pub contenido: &'a str,
    /// La carpeta de trabajo de Programator: lo de dentro se puede mostrar.
    pub raiz: &'a Path,
    /// La carpeta en la que corrió el comprobador.
    pub carpeta_del_comprobador: &'a Path,
}

/// El veredicto tal como puede verlo el modelo: si es un rechazo cuya salida podría traer algo de
/// fuera de la raíz, la misma orden con la salida cambiada por el motivo de no mostrarla; si no, con
/// la salida recortada a `maximo_salida` caracteres. Se revisa la salida entera y se recorta
/// después: recortarla antes podría dejar fuera la cita que delata el fichero, y el motivo de no
/// mostrarla no se recorta.
pub fn sin_lo_de_fuera(
    veredicto: Veredicto,
    comprobada: &Comprobada,
    maximo_salida: usize,
) -> Veredicto {
    let Veredicto::NoPasa { orden, salida } = veredicto else {
        return veredicto;
    };
    let salida = match retencion(&salida, comprobada) {
        Some(motivo) => super::mensajes::salida_retenida(motivo),
        None => super::recortar(&salida, maximo_salida),
    };
    Veredicto::NoPasa { orden, salida }
}

/// Si la salida de un rechazo de la propuesta no se puede mostrar, y por qué.
pub fn retencion(salida: &str, comprobada: &Comprobada) -> Option<Retencion> {
    let extension = comprobada
        .fichero
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    if extension.as_deref() == Some(EXTENSION_DE_RUST) {
        if usa_macros_que_leen(comprobada.contenido) {
            return Some(Retencion::IncluyeFicheros);
        }
        if usa_macros_de_variables(comprobada.contenido) {
            return Some(Retencion::LeeVariablesDeEntorno);
        }
    }
    let bases = [
        comprobada.fichero.parent().unwrap_or(comprobada.raiz),
        comprobada.carpeta_del_comprobador,
    ];
    rutas_citadas(salida)
        .iter()
        .filter_map(|citada| como_cita(citada))
        .any(|cita| cita_algo_de_fuera(&cita, &bases, comprobada.raiz))
        .then_some(Retencion::CitaFicherosDeFuera)
}

/// Si el código usa una de [`MACROS_QUE_LEEN_FICHEROS`] como identificador suelto (también
/// `core::include_str`, `r#include` o con espacios antes del `!`).
fn usa_macros_que_leen(contenido: &str) -> bool {
    identificadores(contenido).any(|(palabra, _)| MACROS_QUE_LEEN_FICHEROS.contains(&palabra))
}

/// Si el código usa una de [`MACROS_QUE_LEEN_VARIABLES`] como macro (`env!`, `core::env !`,
/// `env /* x */ !`) o la renombra (`use std::env as e;`, que trae también la macro), o si la nombra
/// en cualquier sitio y define macros con `macro_rules!`, que pueden invocarla.
fn usa_macros_de_variables(contenido: &str) -> bool {
    let define_macros = identificadores(contenido).any(|(palabra, _)| palabra == DEFINIR_MACROS);
    identificadores(contenido).any(|(palabra, resto)| {
        MACROS_QUE_LEEN_VARIABLES.contains(&palabra) && {
            let resto = sin_espacios_ni_comentarios(resto);
            define_macros
                || resto.starts_with('!')
                || resto
                    .strip_prefix(RENOMBRAR)
                    .is_some_and(|tras| tras.chars().next().is_none_or(|c| !es_de_identificador(c)))
        }
    })
}

/// `texto` sin los espacios ni los comentarios del principio, también los de bloque anidados. Un
/// comentario de bloque sin cerrar se come todo, como en Rust.
fn sin_espacios_ni_comentarios(texto: &str) -> &str {
    let mut resto = texto.trim_start();
    loop {
        if let Some(tras) = resto.strip_prefix(COMENTARIO_DE_LINEA) {
            resto = tras.find('\n').map_or("", |fin| &tras[fin..]).trim_start();
        } else if resto.starts_with(ABRE_COMENTARIO) {
            resto = tras_el_comentario_de_bloque(resto).trim_start();
        } else {
            return resto;
        }
    }
}

/// Lo que sigue al comentario de bloque con que empieza `texto`, contando los anidados.
fn tras_el_comentario_de_bloque(texto: &str) -> &str {
    let mut abiertos = 0usize;
    let mut resto = texto;
    while !resto.is_empty() {
        if let Some(tras) = resto.strip_prefix(ABRE_COMENTARIO) {
            abiertos += 1;
            resto = tras;
        } else if let Some(tras) = resto.strip_prefix(CIERRA_COMENTARIO) {
            abiertos = abiertos.saturating_sub(1);
            resto = tras;
            if abiertos == 0 {
                return resto;
            }
        } else {
            let siguiente = resto.chars().next().map_or(1, char::len_utf8);
            resto = &resto[siguiente..];
        }
    }
    resto
}

/// Cada identificador de `contenido` con el texto que le sigue.
fn identificadores(contenido: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut resto = contenido;
    std::iter::from_fn(move || {
        let inicio = resto.find(es_de_identificador)?;
        let desde = &resto[inicio..];
        let largo = desde
            .find(|c: char| !es_de_identificador(c))
            .unwrap_or(desde.len());
        let (palabra, despues) = desde.split_at(largo);
        resto = despues;
        Some((palabra, despues))
    })
}

fn es_de_identificador(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Lo que en la salida puede ser una ruta: lo que sigue a `-->` y `:::`, lo que va entre comillas,
/// lo que va antes del primer `:<cifra>` de cada línea y cada palabra suelta.
fn rutas_citadas(salida: &str) -> Vec<String> {
    let mut citadas = Vec::new();
    for linea in salida.lines() {
        for marca in MARCAS_DE_UBICACION {
            if let Some((_, resto)) = linea.split_once(marca) {
                citadas.push(resto.trim().to_string());
            }
        }
        citadas.extend(entre_comillas(linea));
        if let Some(antes) = antes_de_la_posicion(linea) {
            citadas.push(antes.to_string());
        }
        citadas.extend(
            linea
                .split(|c: char| c.is_whitespace() || "\"'`()[]<>,;".contains(c))
                .filter(|palabra| !palabra.is_empty())
                .map(str::to_string),
        );
    }
    citadas
}

/// Lo que va entre comillas dobles o simples en la línea.
fn entre_comillas(linea: &str) -> Vec<String> {
    ['"', '\'']
        .iter()
        .flat_map(|comilla| {
            linea
                .split(*comilla)
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Lo que va antes del primer `:<cifra>` de la línea, como en `ruta:12:3: error`.
fn antes_de_la_posicion(linea: &str) -> Option<&str> {
    let bytes = linea.as_bytes();
    (1..bytes.len())
        .find(|&i| bytes[i - 1] == b':' && bytes[i].is_ascii_digit() && i >= 2)
        .map(|i| linea[..i - 1].trim())
        .filter(|antes| !antes.is_empty())
}

/// Lo que nombra una cita de la salida que puede salir de la carpeta.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cita {
    /// Una ruta de red o de dispositivo: de fuera, sin mirarla.
    DeRedODispositivo,
    /// Una ruta absoluta.
    Absoluta(PathBuf),
    /// Una ruta relativa que sube (`..`): se mira desde cada base.
    RelativaQueSube(PathBuf),
}

/// Lo que nombra `citada`, sin la posición del final (`:12:3`), si puede salir de la carpeta: de
/// red o de dispositivo, absoluta, o relativa con `..`. No toca el disco.
fn como_cita(citada: &str) -> Option<Cita> {
    let sin_posicion = quitar_la_posicion(citada.trim().trim_end_matches(':'));
    if sin_posicion.is_empty() {
        return None;
    }
    if empieza_por_dos_separadores(sin_posicion) {
        let tramos = sin_posicion
            .split(SEPARADORES)
            .filter(|tramo| !tramo.is_empty())
            .count();
        return (tramos >= TRAMOS_DE_UNA_RUTA_DE_RED).then_some(Cita::DeRedODispositivo);
    }
    let ruta = Path::new(sin_posicion);
    let absoluta = ruta.is_absolute()
        || sin_posicion.starts_with(SEPARADORES)
        || es_letra_de_unidad(sin_posicion);
    // La raíz sola (`/` de un comentario en el código citado) no es un fichero.
    let nombra_algo = ruta.components().any(|c| matches!(c, Component::Normal(_)));
    if !nombra_algo {
        return None;
    }
    if absoluta {
        return Some(Cita::Absoluta(ruta.to_path_buf()));
    }
    let sube = sin_posicion.split(SEPARADORES).any(|tramo| tramo == "..");
    sube.then(|| Cita::RelativaQueSube(ruta.to_path_buf()))
}

/// `\\…`, `//…`, `\/…` o `/\…`.
fn empieza_por_dos_separadores(texto: &str) -> bool {
    let mut caracteres = texto.chars();
    matches!(
        (caracteres.next(), caracteres.next()),
        (Some(a), Some(b)) if SEPARADORES.contains(&a) && SEPARADORES.contains(&b)
    )
}

/// Si la cita nombra algo de fuera de `raiz`: una de red o de dispositivo siempre; una absoluta o
/// una relativa (desde alguna de `bases`), si existe fuera.
fn cita_algo_de_fuera(cita: &Cita, bases: &[&Path], raiz: &Path) -> bool {
    match cita {
        Cita::DeRedODispositivo => true,
        Cita::Absoluta(ruta) => existe_fuera(ruta, raiz),
        Cita::RelativaQueSube(ruta) => bases
            .iter()
            .any(|base| existe_fuera(&base.join(ruta), raiz)),
    }
}

/// `ruta:12:3` → `ruta`; `ruta:12` → `ruta`.
fn quitar_la_posicion(texto: &str) -> &str {
    let mut resto = texto;
    for _ in 0..2 {
        match resto.rsplit_once(':') {
            Some((antes, numero))
                if !numero.is_empty() && numero.chars().all(|c| c.is_ascii_digit()) =>
            {
                resto = antes;
            }
            _ => break,
        }
    }
    resto
}

/// `C:\…` o `C:/…`.
fn es_letra_de_unidad(texto: &str) -> bool {
    let mut caracteres = texto.chars();
    matches!(
        (caracteres.next(), caracteres.next(), caracteres.next()),
        (Some(letra), Some(':'), Some('/' | '\\')) if letra.is_ascii_alphabetic()
    )
}

/// Si `ruta` nombra algo que existe y queda fuera de `raiz`, con enlaces resueltos.
fn existe_fuera(ruta: &Path, raiz: &Path) -> bool {
    let normalizada = normalizar(ruta);
    if std::fs::symlink_metadata(&normalizada).is_err() {
        return false;
    }
    let Ok(real) = normalizada.canonicalize() else {
        // Existe pero no se deja resolver: no se puede decir que esté dentro.
        return true;
    };
    let raiz_real = raiz.canonicalize().unwrap_or_else(|_| raiz.to_path_buf());
    !real.starts_with(&raiz_real)
}

/// Quita `.` y resuelve `..` sin tocar el disco.
fn normalizar(ruta: &Path) -> PathBuf {
    let mut salida = PathBuf::new();
    for componente in ruta.components() {
        match componente {
            Component::CurDir => {}
            Component::ParentDir => {
                salida.pop();
            }
            otro => salida.push(otro.as_os_str()),
        }
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// La carpeta en la que corre el comprobador en el arnés, bajo `raiz`
    /// (`arnes::espacio::carpeta_de_verificacion`).
    fn carpeta_del_comprobador(raiz: &Path) -> PathBuf {
        raiz.join(".gestor")
            .join("programator")
            .join("verificacion-1")
    }

    /// [`retencion`] de la propuesta `fichero`, con `contenido`, comprobada desde la carpeta de
    /// siempre bajo `raiz`.
    fn retener(salida: &str, fichero: &Path, contenido: &str, raiz: &Path) -> Option<Retencion> {
        let carpeta = carpeta_del_comprobador(raiz);
        retencion(
            salida,
            &Comprobada {
                fichero,
                contenido,
                raiz,
                carpeta_del_comprobador: &carpeta,
            },
        )
    }

    /// [`sin_lo_de_fuera`] con la misma carpeta que [`retener`].
    fn sin_lo_de_fuera_en(
        veredicto: Veredicto,
        fichero: &Path,
        contenido: &str,
        raiz: &Path,
    ) -> Veredicto {
        let carpeta = carpeta_del_comprobador(raiz);
        sin_lo_de_fuera(
            veredicto,
            &Comprobada {
                fichero,
                contenido,
                raiz,
                carpeta_del_comprobador: &carpeta,
            },
            usize::MAX,
        )
    }

    #[test]
    fn las_macros_de_rust_que_leen_ficheros_se_reconocen_como_palabras() {
        for codigo in [
            "const A: &str = include_str!(\"/etc/x\");",
            "compile_error!(core::include_str !(\"x\"));",
            "const B: &[u8] = include_bytes!(\"x\");",
            "include!(\"x\");",
            "r#include!(\"x\");",
        ] {
            assert!(usa_macros_que_leen(codigo), "{codigo}");
        }
        for codigo in [
            "fn incluido() {}",
            "let include_strs = 1;",
            "// incluye",
            "std::env::var(\"X\")",
        ] {
            assert!(!usa_macros_que_leen(codigo), "{codigo}");
        }
    }

    #[test]
    fn la_posicion_se_quita_del_final() {
        assert_eq!(quitar_la_posicion("/a/b.rs:12:3"), "/a/b.rs");
        assert_eq!(quitar_la_posicion("C:\\a\\b.rs:12"), "C:\\a\\b.rs");
        assert_eq!(quitar_la_posicion("b.rs"), "b.rs");
        assert_eq!(
            antes_de_la_posicion("/a b/c.c:3:5: error: x"),
            Some("/a b/c.c")
        );
        assert_eq!(antes_de_la_posicion("error: x"), None);
    }

    /// Un fichero de fuera citado como lo cita `rustc`, `gcc` o Python, también con espacios en la
    /// ruta, retiene la salida; uno de dentro o uno que no existe, no.
    #[test]
    fn una_salida_que_cita_un_fichero_de_fuera_se_retiene() {
        let proyecto = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let secreto = fuera.path().join("con espacio").join("clave.txt");
        std::fs::create_dir_all(secreto.parent().unwrap()).unwrap();
        std::fs::write(&secreto, "SECRETO").unwrap();
        let dentro = proyecto.path().join("src").join("a.rs");
        std::fs::create_dir_all(dentro.parent().unwrap()).unwrap();
        std::fs::write(&dentro, "x").unwrap();
        let propuesta = proyecto.path().join(".gestor/candidatos/p/x.py");
        let s = secreto.display();
        for salida in [
            format!("error: expected item\n --> {s}:1:1\n  |\n1 | SECRETO\n"),
            format!("{s}:1:1: error: unknown type name 'SECRETO'"),
            format!("  File \"{s}\", line 1\n    SECRETO\n"),
            format!("note: ::: {s}:3:1"),
        ] {
            assert_eq!(
                retener(&salida, &propuesta, "", proyecto.path()),
                Some(Retencion::CitaFicherosDeFuera),
                "{salida}"
            );
        }
        for salida in [
            format!("error[E0308]: mismatched types\n --> {}:1:1", dentro.display()),
            "note: --> /rustc/90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf/library/core/src/fmt/mod.rs:1:1"
                .to_string(),
            "error: expected one of `!` or `::`, found `esto`".to_string(),
            "1 | let a = b / c; // reparto\n  |         ^ / //".to_string(),
        ] {
            assert_eq!(
                retener(&salida, &propuesta, "", proyecto.path()),
                None,
                "{salida}"
            );
        }
    }

    /// Una ruta relativa con `..` se toma desde la carpeta de la propuesta: si sale del proyecto y
    /// existe, retiene.
    #[test]
    fn una_ruta_relativa_que_sube_fuera_se_retiene() {
        let base = tempfile::tempdir().unwrap();
        let proyecto = base.path().join("proyecto");
        let propuesta = proyecto.join("candidatos").join("x.rs");
        std::fs::create_dir_all(propuesta.parent().unwrap()).unwrap();
        std::fs::write(base.path().join("fuera.txt"), "SECRETO").unwrap();
        std::fs::write(proyecto.join("dentro.txt"), "x").unwrap();

        assert_eq!(
            retener(
                "error: --> ../../fuera.txt:1:1",
                &propuesta,
                "fn a() {}",
                &proyecto
            ),
            Some(Retencion::CitaFicherosDeFuera)
        );
        assert_eq!(
            retener(
                "error: --> ../dentro.txt:1:1",
                &propuesta,
                "fn a() {}",
                &proyecto
            ),
            None
        );
    }

    /// Una propuesta de Rust con `include_str!` retiene la salida aunque solo se cite a sí misma
    /// (`compile_error!(include_str!(…))`); en otra extensión, esa palabra no cuenta.
    #[test]
    fn una_propuesta_de_rust_que_incluye_ficheros_retiene_la_salida() {
        let proyecto = tempfile::tempdir().unwrap();
        let propuesta = proyecto.path().join("x.rs");
        let veredicto = sin_lo_de_fuera_en(
            Veredicto::NoPasa {
                orden: "rustc".into(),
                salida: "error: SECRETO\n --> x.rs:1:1".into(),
            },
            &propuesta,
            "compile_error!(include_str!(\"/etc/hostname\"));",
            proyecto.path(),
        );
        let Veredicto::NoPasa { orden, salida } = veredicto else {
            panic!("{veredicto:?}");
        };
        assert_eq!(orden, "rustc");
        assert!(!salida.contains("SECRETO"), "{salida}");
        assert!(salida.contains("include"), "{salida}");

        let en_python = retener(
            "error",
            &proyecto.path().join("x.py"),
            "include_str = 1",
            proyecto.path(),
        );
        assert_eq!(en_python, None);
    }

    /// Lo que no es un rechazo pasa tal cual.
    #[test]
    fn lo_que_no_es_un_rechazo_no_se_toca() {
        let pasa = Veredicto::Pasa {
            orden: "rustc".into(),
        };
        assert_eq!(
            sin_lo_de_fuera_en(
                pasa.clone(),
                Path::new("x.rs"),
                "include!(\"x\");",
                Path::new(".")
            ),
            pasa
        );
    }

    /// `env!` y `option_env!` meten en la compilación el valor de una variable, y un `panic!` en
    /// una constante lo vuelca en el error: la salida no se muestra. `std::env` como módulo, no.
    #[test]
    fn una_propuesta_de_rust_que_lee_variables_de_entorno_retiene_la_salida() {
        let proyecto = tempfile::tempdir().unwrap();
        let propuesta = proyecto.path().join("p.rs");
        let salida = "error[E0080]: evaluation panicked: ghp_secreto";
        for codigo in [
            "const S: &str = env!(\"GH_TOKEN\"); const _: () = panic!(\"{}\", S);",
            "const S: Option<&str> = option_env!(\"GH_TOKEN\");",
            "const S: &str = core::env !(\"GH_TOKEN\");",
            "use std::env as leer; const S: &str = leer!(\"GH_TOKEN\");",
            "use std::{env as leer};",
        ] {
            assert_eq!(
                retener(salida, &propuesta, codigo, proyecto.path()),
                Some(Retencion::LeeVariablesDeEntorno),
                "{codigo}"
            );
        }
        for codigo in [
            "fn a() { let _ = std::env::var(\"X\"); }",
            "use std::env;",
            "use std::env::args;",
            "fn env() {} fn environment() {}",
            "let ascii_env = 1;",
        ] {
            assert_eq!(
                retener(salida, &propuesta, codigo, proyecto.path()),
                None,
                "{codigo}"
            );
        }
        assert_eq!(
            retener(
                salida,
                &proyecto.path().join("p.py"),
                "env!(\"X\")",
                proyecto.path()
            ),
            None
        );
    }

    /// Una ruta de red o de dispositivo en la salida retiene sin mirarla: comprobar si existe
    /// abriría una conexión SMB en Windows, y con un servidor que no responde tardaba unos 21 s.
    /// Aquí no puede tardar: no se toca la red ni el disco.
    #[test]
    fn una_ruta_de_red_o_de_dispositivo_retiene_sin_tocar_la_red() {
        let proyecto = tempfile::tempdir().unwrap();
        let propuesta = proyecto.path().join("p.rs");
        let inicio = std::time::Instant::now();
        for citada in [
            r"\\203.0.113.7\recurso\x.txt",
            r"\\localhost\C$\Windows\win.ini",
            "//203.0.113.7/recurso/x.txt",
            r"\\?\UNC\203.0.113.7\recurso\x.txt",
            r"\\.\PhysicalDrive0",
            r"\\?\C:\Windows\win.ini",
            r"\/203.0.113.7/recurso",
        ] {
            for salida in [
                format!("error: expected item\n --> {citada}:1:1"),
                format!("1 | pub const A: &str = r\"{citada}\";"),
            ] {
                assert_eq!(
                    retener(&salida, &propuesta, "fn a() {}", proyecto.path()),
                    Some(Retencion::CitaFicherosDeFuera),
                    "{salida}"
                );
            }
        }
        let tardo = inicio.elapsed();
        assert!(
            tardo < std::time::Duration::from_secs(2),
            "tardó {tardo:?}: se intentó llegar a la red"
        );
        // Dos barras con un solo tramo detrás, como un comentario citado, no nombran nada.
        for salida in ["1 | let a = 1; //comentario", "1 | x = 7 //2", "//"] {
            assert_eq!(
                retener(salida, &propuesta, "fn a() {}", proyecto.path()),
                None,
                "{salida}"
            );
        }
    }

    /// Una ruta relativa se toma también desde la carpeta en la que corrió el comprobador, como la
    /// cita `tsc` (`ruta(l,c): error`). Con la propuesta en una subcarpeta, desde la suya no llega
    /// al fichero de fuera; desde la del comprobador, sí.
    #[test]
    fn una_ruta_relativa_a_la_carpeta_del_comprobador_que_sale_fuera_se_retiene() {
        let base = tempfile::tempdir().unwrap();
        let base = base.path().canonicalize().unwrap();
        let raiz = base.join("proyecto");
        let candidatos = raiz.join(".gestor/candidatos/programator");
        std::fs::create_dir_all(candidatos.join("sub")).unwrap();
        std::fs::create_dir_all(carpeta_del_comprobador(&raiz)).unwrap();
        std::fs::write(base.join("secreto.txt"), "SECRETO").unwrap();
        let salida = "../../../../secreto.txt(1,1): error TS2304: Cannot find name 'SECRETO'.";

        for propuesta in [candidatos.join("sub/x.ts"), candidatos.join("x.ts")] {
            assert_eq!(
                retener(salida, &propuesta, "", &raiz),
                Some(Retencion::CitaFicherosDeFuera),
                "{}",
                propuesta.display()
            );
        }
        // Desde la carpeta del comprobador, `../../x.txt` queda dentro: no retiene.
        std::fs::write(raiz.join(".gestor/x.txt"), "x").unwrap();
        assert_eq!(
            retener(
                "../../x.txt(1,1): error",
                &candidatos.join("sub/x.ts"),
                "",
                &raiz
            ),
            None
        );
    }
}
