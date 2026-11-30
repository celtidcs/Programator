//! Vigila que la documentación de la biblioteca hable de lo que hace la biblioteca y no del
//! proceso interno con que se escribe: ni el README ni los comentarios de documentación del
//! código pueden nombrar las herramientas ni las técnicas del desarrollo. Lee los archivos desde
//! la carpeta del paquete y no necesita red.

use std::path::Path;

/// Palabras que no pueden aparecer en la documentación: delatan el proceso interno con que se
/// escribió o nombran a quien la escribió en vez de lo que hace la biblioteca. Se comparan en
/// minúsculas y como palabra completa, para no confundirlas con otras más largas que empiezan
/// igual.
const PALABRAS_DEL_PROCESO_INTERNO: [&str; 6] = [
    "agente",
    "agentes",
    "mutación",
    "mutaciones",
    "claude",
    "codex",
];

/// Qué rastro interno lleva un texto, si lleva alguno.
fn rastro_interno(texto: &str) -> Option<String> {
    texto
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .find(|palabra| PALABRAS_DEL_PROCESO_INTERNO.contains(palabra))
        .map(|palabra| format!("la palabra «{palabra}»"))
}

/// Las líneas de documentación de un archivo de código: las que empiezan por tres barras o
/// por dos barras y una exclamación, sin ese prefijo.
fn lineas_de_documentacion(codigo: &str) -> Vec<(usize, String)> {
    codigo
        .lines()
        .enumerate()
        .filter_map(|(indice, linea)| {
            let recortada = linea.trim_start();
            recortada
                .strip_prefix("///")
                .or_else(|| recortada.strip_prefix("//!"))
                .map(|resto| (indice + 1, resto.to_string()))
        })
        .collect()
}

/// Las quejas de un texto de documentación, con su origen y su línea.
fn quejas_de(origen: &str, lineas: Vec<(usize, String)>) -> Vec<String> {
    let mut quejas = Vec::new();
    for (numero, linea) in lineas {
        if let Some(motivo) = rastro_interno(&linea) {
            quejas.push(format!("{origen}:{numero}: {motivo}"));
        }
    }
    quejas
}

/// El detector reconoce los rastros del proceso interno y deja pasar la prosa normal, para que
/// la barrera no pase en verde por no saber reconocer nada.
#[test]
fn el_detector_de_rastros_internos_distingue_lo_prohibido() {
    for malo in [
        "Implementado por Claude.",
        "Pasó dos mutaciones.",
        "Lo escribió un agente.",
    ] {
        assert!(
            rastro_interno(malo).is_some(),
            "«{malo}» delata el proceso interno"
        );
    }
    for bueno in [
        "La biblioteca consulta la API de GitHub.",
        "Se guarda en el directorio del programa.",
        "cargo test",
    ] {
        assert!(
            rastro_interno(bueno).is_none(),
            "«{bueno}» es prosa y no delata nada"
        );
    }
}

/// El README y todos los comentarios de documentación del código hablan de la biblioteca, sin
/// rastros del proceso interno con que se escribieron.
#[test]
fn la_documentacion_no_tiene_rastros_internos() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut quejas = Vec::new();

    let leer = |ruta: &Path| {
        std::fs::read_to_string(ruta)
            .unwrap_or_else(|error| panic!("no se puede leer {}: {error}", ruta.display()))
    };
    let readme = leer(&raiz.join("README.md"));
    quejas.extend(quejas_de(
        "README.md",
        readme
            .lines()
            .enumerate()
            .map(|(i, linea)| (i + 1, linea.to_string()))
            .collect(),
    ));

    let carpeta = raiz.join("src");
    let mut fuentes: Vec<_> = std::fs::read_dir(&carpeta)
        .expect("la carpeta src tiene que poder leerse")
        .map(|entrada| entrada.expect("entrada legible").path())
        .filter(|ruta| ruta.extension().is_some_and(|e| e == "rs"))
        .collect();
    fuentes.sort();
    assert!(fuentes.len() >= 5, "faltan archivos de código: {fuentes:?}");
    for fuente in fuentes {
        let nombre = format!(
            "src/{}",
            fuente
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default()
        );
        quejas.extend(quejas_de(&nombre, lineas_de_documentacion(&leer(&fuente))));
    }

    assert!(
        quejas.is_empty(),
        "la documentación no puede tener rastros del proceso interno:\n  - {}",
        quejas.join("\n  - ")
    );
}
