//! Poda de buzones.
//!
//! Programator **nunca edita un buzón ajeno**: produce una propuesta que el dueño revisa y aplica.
//! La regla dura es *mover, nunca reescribir*: un bloque se archiva tal cual o se queda donde está.
//! `verificar_integridad` lo comprueba byte a byte antes de que nada llegue al disco.

use super::carpetas::{CARPETA_DE_CANDIDATOS, CARPETA_DE_LA_PODA, EXTENSION_DEL_BUZON};
use crate::error::{Error, Resultado};
use std::path::{Path, PathBuf};

/// Un fragmento indivisible del buzón, tal y como lo escribió su dueño.
#[derive(Debug, Clone)]
pub struct Bloque {
    pub texto: String,
}

/// Decisión del modelo sobre un bloque. Solo hay dos opciones a propósito: ante la duda, `Vivo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clasificacion {
    Vivo,
    Superado,
}

/// Resultado de una poda: qué se queda y qué se retira.
#[derive(Debug, Clone)]
pub struct Propuesta {
    pub podado: String,
    pub archivo: String,
}

/// El separador es una línea que dice exactamente `---`. Se compara la línea entera en vez de
/// buscar la cadena `"\n---\n"` dentro del texto: esa búsqueda literal no encuentra ni una sola
/// coincidencia en un fichero con finales de línea de Windows (`"\r\n---\r\n"`), y este es un
/// proyecto de Windows. Un buzón de tres secciones salía entonces como un bloque único y la poda
/// solo podía ser todo-o-nada.
const SEPARADOR_LINEA: &str = "---";

/// Límite de caracteres para la muestra de texto que se adjunta en diagnósticos de poda inválida.
const TOPE_CARACTERES_MUESTRA_DIAGNOSTICO: usize = 60;

/// Una línea del buzón con lo que hace falta para cortar por ella sin perder un byte.
struct Linea<'a> {
    /// El texto de la línea, ya sin su terminador.
    texto: &'a str,
    /// Índice del byte siguiente a la línea **con** su terminador. Cortar aquí, y no en el final
    /// del texto, es lo que mantiene la reconstrucción byte a byte con `\n` y con `\r\n`.
    fin: usize,
    /// ¿La línea termina en un salto de línea propio? La última línea de un fichero que no acaba
    /// en salto no lo tiene, y sin él no puede cerrar un bloque: el separador de siempre exigía un
    /// salto por detrás.
    tiene_terminador: bool,
}

/// Parte el contenido en líneas conservando la posición de su terminador, sea `\n`, `\r\n` o
/// ninguno al final del fichero.
fn dividir_en_lineas(contenido: &str) -> Vec<Linea<'_>> {
    let mut lineas = Vec::new();
    let mut inicio = 0;

    while inicio < contenido.len() {
        let fin = match contenido[inicio..].find('\n') {
            Some(desplazamiento) => inicio + desplazamiento + 1,
            None => contenido.len(),
        };

        let mut fin_texto = fin;
        if contenido[inicio..fin_texto].ends_with('\n') {
            fin_texto -= 1;
            if contenido[inicio..fin_texto].ends_with('\r') {
                fin_texto -= 1;
            }
        }

        lineas.push(Linea {
            texto: &contenido[inicio..fin_texto],
            fin,
            tiene_terminador: fin > fin_texto,
        });
        inicio = fin;
    }

    lineas
}

/// Las comillas invertidas que abren una valla de código, como mínimo: CommonMark 0.31.2, §4.5
/// «Fenced code blocks» (https://spec.commonmark.org/0.31.2/#fenced-code-blocks).
const MINIMO_DE_UNA_VALLA: usize = 3;

/// Cuenta las comillas invertidas al inicio de una línea recortada, o devuelve 0 si no hay.
fn contar_comillas_invertidas_de_apertura(linea: &str) -> usize {
    let recortada = linea.trim();
    if !recortada.starts_with('`') {
        return 0;
    }
    recortada.chars().take_while(|c| *c == '`').count()
}

/// Devuelve el número de comillas invertidas si la línea no tiene otra cosa (cierre), 0 si no.
fn contar_comillas_invertidas_de_cierre(linea: &str) -> usize {
    let recortada = linea.trim();
    if recortada.is_empty() || !recortada.starts_with('`') {
        return 0;
    }
    // Si toda la línea es solo comillas invertidas, es un cierre potencial
    if recortada.chars().all(|c| c == '`') {
        recortada.len()
    } else {
        0
    }
}

/// Parte el buzón por sus separadores, ignorando los que aparecen dentro de vallas de código.
///
/// La concatenación de todos los bloques devuelve el original byte a byte, con finales de línea
/// `\n` y con `\r\n`. Esa propiedad es la que hace comprobable la integridad de la poda, y nada
/// aquí puede romperla: el corte se hace siempre justo detrás del terminador de la línea
/// separadora, sea cual sea ese terminador.
///
/// Un `---` separa si y solo si: es la línea entera, no es la primera del fichero (el separador
/// de siempre exigía un salto de línea por delante), tiene terminador propio y **no cae dentro de
/// una valla de código abierta**. La línea que *cierra* la valla ya está fuera a estos efectos:
/// cerrar un bloque de código justo antes de un `---` es de lo más común en un buzón real, y antes
/// ese `---` no separaba.
pub fn trocear(contenido: &str) -> Vec<Bloque> {
    let lineas = dividir_en_lineas(contenido);

    let mut bloques = Vec::new();
    let mut inicio_bloque = 0usize;
    let mut en_valla = false;
    let mut comillas_de_apertura = 0usize;

    for (indice, linea) in lineas.iter().enumerate() {
        // Estado de valla **antes** de procesar esta línea: la que abre la valla queda fuera, y la
        // que la cierra queda dentro. El `---` que se juzga es el de esta misma línea, no el byte
        // del salto anterior, así que la valla se respeta línea a línea sin enmascarar nada.
        let dentro_de_valla = en_valla;

        if en_valla {
            // Cierre: línea de solas comillas invertidas, al menos tantas como las de la apertura.
            let comillas_de_cierre = contar_comillas_invertidas_de_cierre(linea.texto);
            if comillas_de_cierre > 0 && comillas_de_cierre >= comillas_de_apertura {
                en_valla = false;
            }
        } else {
            // Apertura: línea que empieza por comillas invertidas (con o sin etiqueta de lenguaje).
            let comillas_invertidas = contar_comillas_invertidas_de_apertura(linea.texto);
            if comillas_invertidas >= MINIMO_DE_UNA_VALLA {
                en_valla = true;
                comillas_de_apertura = comillas_invertidas;
            }
        }

        let es_separador = !dentro_de_valla
            && indice > 0
            && linea.tiene_terminador
            && linea.texto == SEPARADOR_LINEA;

        if es_separador {
            bloques.push(Bloque {
                texto: contenido[inicio_bloque..linea.fin].to_string(),
            });
            inicio_bloque = linea.fin;
        }
    }

    if inicio_bloque < contenido.len() {
        bloques.push(Bloque {
            texto: contenido[inicio_bloque..].to_string(),
        });
    }

    bloques
}

/// Reparte los bloques entre la versión podada y el material archivado.
pub fn componer(bloques: &[Bloque], clases: &[Clasificacion]) -> Resultado<Propuesta> {
    if bloques.len() != clases.len() {
        return Err(Error::PodaInvalida(mensaje_clasificaciones_incompletas(
            bloques.len(),
            clases.len(),
        )));
    }

    let mut podado = String::new();
    let mut archivo = String::new();

    for (bloque, clase) in bloques.iter().zip(clases) {
        match clase {
            Clasificacion::Vivo => podado.push_str(&bloque.texto),
            Clasificacion::Superado => archivo.push_str(&bloque.texto),
        }
    }

    Ok(Propuesta { podado, archivo })
}

/// Verifica que la propuesta es una partición válida del original.
///
/// Es la barrera contra la invención: el modelo no puede reescribir ni duplicar contenido, ni
/// reinventar texto. Comprueba:
/// 1. Recuento: el número de bloques poda + archivo == bloques original
/// 2. Contenido: multiconjunto de bloques idéntico (detecta pérdidas e invenciones)
/// 3. Orden: cada sección mantiene el orden original de sus bloques
///
/// Si el modelo reescribió una sola palabra, la propuesta se descarta sin llegar al disco.
/// Los textos de `de` que no tienen pareja en `frente_a`, contando copias: si `de` trae dos
/// iguales y `frente_a` una, sobra una.
fn sobrantes<'a>(de: &'a [String], frente_a: &[String]) -> Vec<&'a String> {
    let mut disponibles: std::collections::BTreeMap<&str, usize> =
        std::collections::BTreeMap::new();
    for texto in frente_a {
        *disponibles.entry(texto.as_str()).or_default() += 1;
    }
    de.iter()
        .filter(|texto| match disponibles.get_mut(texto.as_str()) {
            Some(quedan) if *quedan > 0 => {
                *quedan -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

/// El principio de un bloque, para nombrarlo en un diagnóstico sin copiarlo entero.
fn muestra_de(texto: &str) -> String {
    texto
        .chars()
        .take(TOPE_CARACTERES_MUESTRA_DIAGNOSTICO)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn verificar_integridad(original: &str, propuesta: &Propuesta) -> Resultado<()> {
    let bloques_original = trocear(original);
    let bloques_podado = trocear(&propuesta.podado);
    let bloques_archivo = trocear(&propuesta.archivo);

    // 1. Recuento: mismo número total de bloques
    if bloques_podado.len() + bloques_archivo.len() != bloques_original.len() {
        return Err(Error::PodaInvalida(mensaje_recuento_de_bloques(
            bloques_original.len(),
            bloques_podado.len(),
            bloques_archivo.len(),
        )));
    }

    // 2. Igualdad de multiconjuntos: mismo contenido en ambas partes
    let mut textos_original: Vec<String> =
        bloques_original.iter().map(|b| b.texto.clone()).collect();
    let mut textos_propuesta: Vec<String> = bloques_podado
        .iter()
        .chain(bloques_archivo.iter())
        .map(|b| b.texto.clone())
        .collect();

    textos_original.sort();
    textos_propuesta.sort();

    if textos_original != textos_propuesta {
        // Qué sobra en cada lado, contando copias: con «A, A, B» frente a «A, B, B» no falta ningún
        // texto distinto, pero se perdió una «A» y se inventó una «B». Sin contar copias, el
        // diagnóstico saldría vacío.
        let perdidos = sobrantes(&textos_original, &textos_propuesta);
        let inventados = sobrantes(&textos_propuesta, &textos_original);

        let mut diagnostico = String::new();
        if let Some(primero) = perdidos.first() {
            diagnostico.push_str(&mensaje_perdidos(perdidos.len(), &muestra_de(primero)));
        }
        if let Some(primero) = inventados.first() {
            if !diagnostico.is_empty() {
                diagnostico.push_str("; ");
            }
            diagnostico.push_str(&mensaje_inventados(inventados.len(), &muestra_de(primero)));
        }

        return Err(Error::PodaInvalida(mensaje_contenido_modificado(
            &diagnostico,
        )));
    }

    // 3. Orden preservado: cada sección es una subsecuencia del original
    fn es_subsecuencia(subsecuencia: &[Bloque], secuencia: &[Bloque]) -> bool {
        let mut indice_sub = 0;
        for bloque in secuencia {
            if indice_sub < subsecuencia.len() && bloque.texto == subsecuencia[indice_sub].texto {
                indice_sub += 1;
            }
        }
        indice_sub == subsecuencia.len()
    }

    if !es_subsecuencia(&bloques_podado, &bloques_original) {
        return Err(Error::PodaInvalida(mensaje_orden_perdido_en_lo_podado()));
    }

    if !es_subsecuencia(&bloques_archivo, &bloques_original) {
        return Err(Error::PodaInvalida(mensaje_orden_perdido_en_el_archivo()));
    }

    Ok(())
}

/// Genera una propuesta de poda para un buzón ajeno tras el cierre de un encargo.
///
/// Localiza el bloque indivisible que contiene el encargo recién cerrado, lo clasifica como
/// `Superado` y mantiene el resto de bloques como `Vivo`. Verifica la integridad byte a byte
/// antes de devolver la propuesta; si algo no cuadra o no se encuentra el bloque, devuelve `None`.
pub fn proponer_poda_por_cierre(
    contenido_original: &str,
    encargo_texto: &str,
) -> Option<Propuesta> {
    let bloques = trocear(contenido_original);
    if bloques.is_empty() {
        return None;
    }

    let mut candidatos = Vec::new();
    let lineas: Vec<&str> = encargo_texto
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    for (indice, bloque) in bloques.iter().enumerate() {
        // El primer bloque es el encabezado del buzón ajeno, nunca se poda por cierre de encargo
        if indice == 0 && bloques.len() > 1 {
            continue;
        }

        if bloque.texto.contains(encargo_texto) {
            candidatos.push(indice);
            continue;
        }

        if !lineas.is_empty() {
            let mut pos = 0;
            let mut todas_encontradas = true;
            for linea in &lineas {
                if let Some(desplazamiento) = bloque.texto[pos..].find(linea) {
                    pos += desplazamiento + linea.len();
                } else {
                    todas_encontradas = false;
                    break;
                }
            }
            if todas_encontradas {
                candidatos.push(indice);
            }
        }
    }

    if candidatos.is_empty() {
        return None;
    }

    // Si hay coincidencias, tomamos la última correspondiente al encargo cerrado
    let indice_superado = *candidatos.last()?;

    let clases: Vec<Clasificacion> = (0..bloques.len())
        .map(|i| {
            if i == indice_superado {
                Clasificacion::Superado
            } else {
                Clasificacion::Vivo
            }
        })
        .collect();

    let propuesta = componer(&bloques, &clases).ok()?;
    verificar_integridad(contenido_original, &propuesta).ok()?;
    Some(propuesta)
}

/// El nombre del buzón sin la extensión `.md`, se escriba como se escriba (`Claude.MD`): si solo
/// se quitara en minúsculas, saldría `claude.md.md`.
pub fn nombre_del_buzon(fichero: &str) -> &str {
    let corte = fichero.len().saturating_sub(EXTENSION_DEL_BUZON.len());
    match fichero.get(corte..) {
        Some(final_) if final_.eq_ignore_ascii_case(EXTENSION_DEL_BUZON) => &fichero[..corte],
        _ => fichero,
    }
}

/// Guarda una propuesta de poda en `.gestor/candidatos/poda/<agente>.md` y
/// `.gestor/candidatos/poda/<agente>-archivo.md`.
///
/// Devuelve las rutas absolutas del fichero podado y del archivo histórico.
///
/// No sigue enlaces: la carpeta tiene que quedar, ya resuelta, dentro de la carpeta de trabajo
/// (si no, [`Error::FueraDeAmbito`]); los dos ficheros se escriben de una vez, con lo que un enlace
/// en su sitio se sustituye en lugar de escribir a través de él, y un archivo que no es un
/// fichero corriente no se lee: se empieza de nuevo.
pub fn guardar_propuesta_poda(
    carpeta_trabajo: &Path,
    agente_origen: &str,
    propuesta: &Propuesta,
) -> Resultado<(PathBuf, PathBuf)> {
    let carpeta_de_la_poda = super::carpetas::carpeta_del_gestor(carpeta_trabajo)
        .join(CARPETA_DE_CANDIDATOS)
        .join(CARPETA_DE_LA_PODA);
    // Antes de crear nada: si un enlace de por medio lleva fuera, la carpeta se crearía allí.
    comprobar_que_queda_dentro(lo_que_ya_existe(&carpeta_de_la_poda), carpeta_trabajo)?;
    crate::ficheros::crear_carpeta(&carpeta_de_la_poda)?;
    comprobar_que_queda_dentro(&carpeta_de_la_poda, carpeta_trabajo)?;

    let nombre_limpio = nombre_del_buzon(agente_origen.trim()).to_lowercase();
    let ruta_podado = carpeta_de_la_poda.join(format!("{nombre_limpio}.md"));
    let ruta_archivo = carpeta_de_la_poda.join(format!("{nombre_limpio}-archivo.md"));

    crate::ficheros::escribir_de_una_vez(&ruta_podado, &propuesta.podado)?;

    // Acumular en archivo histórico respetando separaciones previas si ya existía
    let es_un_fichero = std::fs::symlink_metadata(&ruta_archivo).is_ok_and(|datos| datos.is_file());
    if es_un_fichero {
        let mut contenido_archivo = crate::ficheros::leer(&ruta_archivo)?;
        if !contenido_archivo.contains(propuesta.archivo.trim()) {
            if !contenido_archivo.is_empty() && !contenido_archivo.ends_with('\n') {
                contenido_archivo.push('\n');
            }
            if !contenido_archivo.ends_with("\n---\n") && !propuesta.archivo.starts_with("---") {
                contenido_archivo.push_str("\n---\n\n");
            }
            contenido_archivo.push_str(&propuesta.archivo);
            crate::ficheros::escribir_de_una_vez(&ruta_archivo, &contenido_archivo)?;
        }
    } else {
        crate::ficheros::escribir_de_una_vez(&ruta_archivo, &propuesta.archivo)?;
    }

    Ok((ruta_podado, ruta_archivo))
}

/// Que `carpeta`, con sus enlaces y uniones resueltos, cuelgue de `raiz`: una carpeta de la poda
/// que fuera un enlace hacia fuera llevaría allí la escritura.
/// El ancestro más profundo de `carpeta` que ya existe (ella misma, si existe), sin seguir
/// enlaces para decidirlo: un enlace existe aunque apunte a algo que no.
fn lo_que_ya_existe(carpeta: &Path) -> &Path {
    carpeta
        .ancestors()
        .find(|ancestro| std::fs::symlink_metadata(ancestro).is_ok())
        .unwrap_or(carpeta)
}

fn comprobar_que_queda_dentro(carpeta: &Path, raiz: &Path) -> Resultado<()> {
    let canonica = |ruta: &Path| {
        ruta.canonicalize().map_err(|causa| Error::Lectura {
            ruta: ruta.to_path_buf(),
            causa,
        })
    };
    let real = canonica(carpeta)?;
    if real.starts_with(canonica(raiz)?) {
        Ok(())
    } else {
        Err(Error::FueraDeAmbito(real))
    }
}

/// El modelo devolvió menos (o más) clasificaciones que bloques.
fn mensaje_clasificaciones_incompletas(bloques: usize, clasificaciones: usize) -> String {
    format!(
        "hay {bloques} bloques y {clasificaciones} clasificaciones: el modelo no clasificó todo"
    )
}

/// La versión podada y el archivo no suman los bloques del original.
fn mensaje_recuento_de_bloques(original: usize, podado: usize, archivo: usize) -> String {
    format!(
        "recuento de bloques: {} original, {} podado + {} archivo = {} total",
        original,
        podado,
        archivo,
        podado + archivo
    )
}

/// Cuántos bloques del original faltan en la poda, con el primero.
fn mensaje_perdidos(cuantos: usize, primero: &str) -> String {
    format!("perdidos: {cuantos}; primer perdido: «{primero}»")
}

/// Cuántos bloques de la poda no estaban en el original, con el primero.
fn mensaje_inventados(cuantos: usize, primero: &str) -> String {
    format!("inventados: {cuantos}; primer inventado: «{primero}»")
}

/// La versión podada desordenó los bloques.
fn mensaje_orden_perdido_en_lo_podado() -> String {
    "bloques de la versión podada no mantienen su orden original".to_string()
}

/// El archivo desordenó los bloques.
fn mensaje_orden_perdido_en_el_archivo() -> String {
    "bloques del archivo no mantienen su orden original".to_string()
}

/// La poda cambió el texto de algún bloque; el diagnóstico dice qué se perdió o se inventó.
fn mensaje_contenido_modificado(diagnostico: &str) -> String {
    format!("contenido modificado: {diagnostico}")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const BUZON: &str = "\
# Claude

**LATIDO:** 10:00 — antiguo

---

Acuerdo cerrado sobre el formato.

---

**LATIDO:** 14:00 — vigente

---

Tarea en curso sin terminar.
";

    #[test]
    fn trocea_el_buzon_por_separadores() {
        let bloques = trocear(BUZON);

        assert!(
            bloques.len() >= 4,
            "se esperaban al menos cuatro bloques y hubo {}",
            bloques.len()
        );
    }

    #[test]
    fn el_troceado_conserva_todo_el_contenido() {
        let bloques = trocear(BUZON);

        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, BUZON,
            "trocear no puede perder ni añadir un byte"
        );
    }

    #[test]
    fn componer_reparte_cada_bloque_entre_podado_y_archivo() {
        let bloques = trocear(BUZON);
        let clases: Vec<Clasificacion> = bloques
            .iter()
            .map(|b| {
                if b.texto.contains("Acuerdo cerrado") {
                    Clasificacion::Superado
                } else {
                    Clasificacion::Vivo
                }
            })
            .collect();

        let propuesta = componer(&bloques, &clases).unwrap();

        assert!(propuesta.podado.contains("Tarea en curso"));
        assert!(!propuesta.podado.contains("Acuerdo cerrado"));
        assert!(propuesta.archivo.contains("Acuerdo cerrado"));
    }

    #[test]
    fn la_integridad_pasa_cuando_todo_se_movio_sin_reescribir() {
        let bloques = trocear(BUZON);
        let clases = vec![Clasificacion::Vivo; bloques.len()];
        let propuesta = componer(&bloques, &clases).unwrap();

        verificar_integridad(BUZON, &propuesta).unwrap();
    }

    #[test]
    fn la_integridad_descarta_una_propuesta_con_texto_reescrito() {
        let propuesta = Propuesta {
            podado: "Tarea en curso sin terminar, pero con mis palabras.\n".to_string(),
            archivo: String::new(),
        };

        let fallo = verificar_integridad(BUZON, &propuesta).unwrap_err();

        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    #[test]
    fn la_integridad_descarta_una_propuesta_que_pierde_un_bloque() {
        let bloques = trocear(BUZON);
        let clases = vec![Clasificacion::Vivo; bloques.len()];
        let mut propuesta = componer(&bloques, &clases).unwrap();
        propuesta.podado = propuesta
            .podado
            .replace("Acuerdo cerrado sobre el formato.", "");

        let fallo = verificar_integridad(BUZON, &propuesta).unwrap_err();

        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    #[test]
    fn componer_rechaza_un_numero_de_clasificaciones_que_no_cuadra() {
        let bloques = trocear(BUZON);

        let fallo = componer(&bloques, &[Clasificacion::Vivo]).unwrap_err();

        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    // ============== PRUEBAS NUEVAS OBLIGATORIAS (Ronda de arreglo 1) ==============

    #[test]
    fn ataque_1_bloque_duplicado_perdido() {
        // Original con dos bloques idénticos, propuesta que conserva solo uno
        let original = "\
Mensaje A

---

Mensaje B

---

Mensaje A
";

        let bloques = trocear(original);
        assert_eq!(bloques.len(), 3, "debe haber 3 bloques con dos copias de A");

        // Atacante: conserva solo una copia de "Mensaje A\n"
        let propuesta = Propuesta {
            podado: "\
Mensaje A

---

Mensaje B

---
"
            .to_string(),
            archivo: "Mensaje A\n".to_string(),
        };

        let fallo = verificar_integridad(original, &propuesta).unwrap_err();
        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    #[test]
    fn ataque_3_invension_financiada_por_duplicado_perdido() {
        // Pierde una copia de bloque duplicado + añade inventado de igual longitud
        let bloque_base = "Mensaje largo para financiar invención\n"; // 39 bytes
        let original = format!("{}---\n{}---\n{}", bloque_base, bloque_base, bloque_base);

        // Atacante: pierde un bloque, pero añade 39 bytes de inventado
        let inventado = "x".repeat(39);
        let propuesta = Propuesta {
            podado: format!("{}---\n{}---\n{}", bloque_base, bloque_base, inventado),
            archivo: String::new(),
        };

        let fallo = verificar_integridad(&original, &propuesta).unwrap_err();
        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    /// Con repetidos, el diagnóstico no sale «contenido modificado: » sin decir qué.
    #[test]
    fn con_bloques_repetidos_el_diagnostico_dice_que_se_perdio_y_que_se_invento() {
        let original = "A\n---\nA\n---\nB\n";
        let propuesta = Propuesta {
            podado: "A\n---\nB\n---\nB\n".to_string(),
            archivo: String::new(),
        };

        let fallo = verificar_integridad(original, &propuesta)
            .unwrap_err()
            .to_string();
        assert!(fallo.contains("perdidos: 1; primer perdido: «A"), "{fallo}");
        assert!(
            fallo.contains("inventados: 1; primer inventado: «B"),
            "{fallo}"
        );
    }

    #[test]
    fn rechazo_bloques_reordenados() {
        // Mismo contenido, distinto orden dentro de podado
        let original = "A\n---\nB\n---\nC\n";

        let propuesta = Propuesta {
            podado: "B\n---\nA\n---\nC\n".to_string(),
            archivo: String::new(),
        };

        let fallo = verificar_integridad(original, &propuesta).unwrap_err();
        assert!(matches!(fallo, crate::error::Error::PodaInvalida(_)));
    }

    #[test]
    fn aceptacion_poda_legitima_con_duplicados() {
        // Poda legítima: bloques duplicados conservados, uno en cada sección
        let original = "A\n---\nB\n---\nA\n";

        let propuesta = Propuesta {
            podado: "A\n---\nB\n---\n".to_string(),
            archivo: "A\n".to_string(),
        };

        verificar_integridad(original, &propuesta).unwrap();
    }

    #[test]
    fn trocear_respeta_valla_de_codigo_con_separador() {
        // Original con valla que contiene `---`: trocear no debe partir dentro de la valla
        let original =
            "Bloque 1\n\n---\n\n```\nEsto es código con --- dentro\n```\n\n---\n\nBloque 2\n";

        let bloques = trocear(original);

        // Debe haber exactamente 3 bloques: antes valla, valla completa, después valla
        assert_eq!(
            bloques.len(),
            3,
            "trocear debe respetar vallas: esperados 3, obtenidos {}",
            bloques.len()
        );

        // Verificar que la concatenación reproduce el original byte a byte
        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, original,
            "concatenación de bloques debe reproducir original exactamente"
        );

        // Verificar que la valla está intacta en el segundo bloque
        assert!(
            bloques[1].texto.contains("Esto es código con --- dentro"),
            "la valla debe contener el texto original"
        );
    }

    // ============== PRUEBAS NUEVAS OBLIGATORIAS (Ronda de arreglo 2) ==============

    #[test]
    fn valla_con_etiqueta_de_lenguaje_contiene_separador() {
        // Valla abierta con ```rust contiene --- dentro
        let original = "Inicio\n\n---\n\n```rust\nfn main() {\n    // --- esta es parte del código\n}\n```\n\n---\n\nFin\n";

        let bloques = trocear(original);

        // Debe haber 3 bloques, no más (no debe partir dentro de la valla)
        assert_eq!(
            bloques.len(),
            3,
            "valla con etiqueta debe ser respetada: esperados 3, obtenidos {}",
            bloques.len()
        );

        // Concatenación byte a byte
        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, original,
            "concatenación debe reproducir original exactamente"
        );

        // La valla con etiqueta debe estar intacta
        assert!(
            bloques[1].texto.contains("```rust"),
            "valla debe contener apertura con etiqueta"
        );
        assert!(
            bloques[1].texto.contains("// --- esta es parte del código"),
            "valla debe contener el --- del código"
        );
    }

    #[test]
    fn cierre_con_mas_comillas_invertidas_que_apertura() {
        // Valla abierta con ``` (3) y cerrada con ```` (4 comillas invertidas)
        // En markdown, el cierre con más comillas invertidas sigue siendo válido si no hay otra cosa
        let original = "Texto antes\n\n---\n\n```\nCódigo aquí\n````\n\n---\n\nTrabajo después\n";

        let bloques = trocear(original);

        // La valla abre con ``` y cierra con ```` (4 >= 3)
        // Así que hay 3 bloques: antes del ---,  la valla con código, después del ---
        assert_eq!(
            bloques.len(),
            3,
            "cierre con más backticks debe cerrarse: esperados 3, obtenidos {}",
            bloques.len()
        );

        // Concatenación byte a byte
        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, original,
            "concatenación debe reproducir original exactamente"
        );
    }

    #[test]
    fn valla_abierta_con_cuatro_comillas_invertidas_no_cierra_con_tres() {
        // Valla abierta con ```` (cuatro) y una línea de ``` (tres) dentro no cierra
        let original = "Bloque 1\n\n---\n\n````\nCódigo\n```\nSigue dentro de valla\n````\n\n---\n\nBloque 2\n";

        let bloques = trocear(original);

        // Debe haber 3 bloques: los --- deben ser respetados dentro de la valla de 4
        assert_eq!(
            bloques.len(),
            3,
            "cierre con menos backticks no cierra: esperados 3, obtenidos {}",
            bloques.len()
        );

        // Concatenación byte a byte
        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, original,
            "concatenación debe reproducir original exactamente"
        );

        // La valla interior (3 comillas invertidas) no cierra la valla exterior (4)
        assert!(
            bloques[1].texto.contains("```\nSigue dentro de valla"),
            "los 3 backticks no cierran una valla de 4"
        );
    }

    #[test]
    fn valla_sin_cerrar_al_final() {
        // Valla sin cerrar al final del fichero
        let original = "Contenido normal\n\n---\n\n```python\nEste código nunca cierra";

        let bloques = trocear(original);

        // Debe haber 2 bloques: el primero hasta la valla, todo lo demás es segundo bloque
        assert_eq!(
            bloques.len(),
            2,
            "valla sin cerrar al final: esperados 2, obtenidos {}",
            bloques.len()
        );

        // Concatenación byte a byte
        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(
            recompuesto, original,
            "concatenación debe reproducir original exactamente"
        );

        // El --- dentro de la valla no parte el bloque
        assert!(
            bloques[1].texto.contains("```python"),
            "valla sin cerrar debe estar en segundo bloque"
        );
    }

    // ============== PRUEBAS NUEVAS (tanda de arreglos finales) ==============

    #[test]
    fn un_separador_pegado_al_cierre_de_una_valla_si_parte() {
        // Cerrar un bloque de código justo antes del separador es de lo más común en un buzón
        // real, y antes no partía: la línea de cierre enmascaraba su propio salto de línea final,
        // que es el primer byte del separador.
        let original = "bloque a\n```\nlet x = 1;\n```\n---\nbloque b\n";

        let bloques = trocear(original);

        assert_eq!(
            bloques.len(),
            2,
            "el «---» pegado al cierre de la valla debe separar: esperados 2, obtenidos {}",
            bloques.len()
        );
        assert_eq!(bloques[0].texto, "bloque a\n```\nlet x = 1;\n```\n---\n");
        assert_eq!(bloques[1].texto, "bloque b\n");

        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(recompuesto, original, "reconstrucción byte a byte");
    }

    #[test]
    fn un_separador_a_solas_dentro_de_una_valla_abierta_sigue_sin_partir() {
        // Lo contrario del caso anterior, y la garantía que no se puede romper al arreglarlo.
        let original = "antes\n\n---\n\n```\n---\ntodavía dentro de la valla\n---\n```\n\nfinal\n";

        let bloques = trocear(original);

        assert_eq!(
            bloques.len(),
            2,
            "los «---» de dentro de la valla no separan: esperados 2, obtenidos {}",
            bloques.len()
        );
        assert!(
            bloques[1].texto.contains("todavía dentro de la valla"),
            "la valla entera debe quedar en un solo bloque: {:?}",
            bloques[1].texto
        );

        let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(recompuesto, original, "reconstrucción byte a byte");
    }

    #[test]
    fn trocea_un_buzon_con_finales_de_linea_de_windows() {
        // Con «\r\n» no había ni una coincidencia de «\n---\n»: el buzón entero salía como un
        // bloque único y la poda solo podía ser todo-o-nada. Este es un proyecto de Windows.
        let original =
            "Sección uno\r\n\r\n---\r\n\r\nSección dos\r\n\r\n---\r\n\r\nSección tres\r\n";

        let bloques = trocear(original);

        assert_eq!(
            bloques.len(),
            3,
            "un buzón CRLF de tres secciones da tres bloques, no uno: obtenidos {}",
            bloques.len()
        );
        assert!(bloques[0].texto.ends_with("---\r\n"));
        assert!(bloques[1].texto.contains("Sección dos"));
        assert!(bloques[2].texto.contains("Sección tres"));
    }

    #[test]
    fn la_reconstruccion_es_exacta_con_los_dos_finales_de_linea() {
        // La garantía sagrada: `trocear` no puede perder ni añadir un byte, con «\n» y con
        // «\r\n». Si el cálculo de posiciones se descuadrara un byte por línea, esto lo caza.
        let con_lf = "uno\n\n---\n\ndos\n```\ncódigo\n```\n---\ntres";
        let con_crlf = "uno\r\n\r\n---\r\n\r\ndos\r\n```\r\ncódigo\r\n```\r\n---\r\ntres";

        for original in [con_lf, con_crlf] {
            let bloques = trocear(original);
            let recompuesto: String = bloques.iter().map(|b| b.texto.as_str()).collect();
            assert_eq!(
                recompuesto, original,
                "trocear no puede perder ni añadir un byte: {original:?}"
            );
            assert_eq!(
                recompuesto.len(),
                original.len(),
                "ni uno de más ni uno de menos"
            );
        }
    }

    #[test]
    fn la_integridad_se_comprueba_igual_con_finales_de_linea_de_windows() {
        let original = "Acuerdo viejo\r\n\r\n---\r\n\r\nTarea en curso\r\n";
        let bloques = trocear(original);
        let clases: Vec<Clasificacion> = bloques
            .iter()
            .map(|b| {
                if b.texto.contains("Acuerdo viejo") {
                    Clasificacion::Superado
                } else {
                    Clasificacion::Vivo
                }
            })
            .collect();

        let propuesta = componer(&bloques, &clases).unwrap();

        verificar_integridad(original, &propuesta).unwrap();
        assert_eq!(
            format!("{}{}", propuesta.archivo, propuesta.podado),
            original,
            "mover sin reescribir: los CRLF llegan intactos a las dos partes"
        );
    }

    #[test]
    fn un_separador_sin_salto_de_linea_final_no_cierra_bloque() {
        // El separador de siempre («\n---\n») exigía un salto por detrás: un «---» que sea la
        // última línea del fichero, sin terminador, no cierra nada.
        let original = "algo\n---";

        let bloques = trocear(original);

        assert_eq!(bloques.len(), 1, "sin salto final no hay separador");
        assert_eq!(bloques[0].texto, original);
    }

    #[test]
    fn proponer_poda_por_cierre_aisla_el_encargo_y_mantiene_integridad() {
        let buzon = "\
# Claude

> Solo escribe Claude.

**LATIDO:** 10:00 — antiguo
**LEÍDO:** nada nuevo

---

## Para Programator — Tarea cerrada

Implementa la función suma en src/calc.rs.

---

## Para Gemini — Otra tarea viva

Revisa el plan de pruebas.
";
        let encargo_texto = "Implementa la función suma en src/calc.rs.";
        let propuesta =
            proponer_poda_por_cierre(buzon, encargo_texto).expect("debe generar propuesta válida");

        // El podado conserva encabezado y la otra tarea, sin la cerrada
        assert!(propuesta.podado.contains("# Claude"));
        assert!(propuesta
            .podado
            .contains("## Para Gemini — Otra tarea viva"));
        assert!(!propuesta.podado.contains("Tarea cerrada"));
        assert!(!propuesta.podado.contains("Implementa la función suma"));

        // El archivo contiene exactamente el bloque cerrado
        assert!(propuesta
            .archivo
            .contains("## Para Programator — Tarea cerrada"));
        assert!(propuesta
            .archivo
            .contains("Implementa la función suma en src/calc.rs."));

        // La integridad byte a byte debe cumplirse formalmente
        verificar_integridad(buzon, &propuesta).unwrap();
    }

    #[test]
    fn proponer_poda_por_cierre_funciona_con_finales_de_linea_crlf() {
        let buzon = "# Claude\r\n\r\n**LATIDO:** 10:00\r\n\r\n---\r\n\r\n## Para Programator\r\n\r\nEncargo Windows.\r\n\r\n---\r\n\r\nResto vivo.\r\n";
        let propuesta =
            proponer_poda_por_cierre(buzon, "Encargo Windows.").expect("debe funcionar con CRLF");

        assert!(!propuesta.podado.contains("Encargo Windows."));
        assert!(propuesta.archivo.contains("Encargo Windows."));
        verificar_integridad(buzon, &propuesta).unwrap();
    }

    #[test]
    fn proponer_poda_por_cierre_devuelve_none_si_encargo_no_existe() {
        let buzon = "# Claude\n\n**LATIDO:** 10:00\n\n---\n\nAlgo diferente.\n";
        assert!(proponer_poda_por_cierre(buzon, "Texto inexistente").is_none());
    }

    #[test]
    fn un_buzon_con_la_extension_en_mayusculas_no_la_duplica() {
        let carpeta = tempfile::tempdir().unwrap();
        let buzon = "# Claude\n\n**LATIDO:** 10:00\n\n---\n\n## Para Programator\n\nTarea A.\n";
        let propuesta = proponer_poda_por_cierre(buzon, "Tarea A.").unwrap();

        let (ruta_podado, ruta_archivo) =
            guardar_propuesta_poda(carpeta.path(), "Claude.MD", &propuesta).unwrap();

        assert_eq!(
            ruta_podado,
            carpeta.path().join(".gestor/candidatos/poda/claude.md")
        );
        assert_eq!(
            ruta_archivo,
            carpeta
                .path()
                .join(".gestor/candidatos/poda/claude-archivo.md")
        );
        assert_eq!(nombre_del_buzon("Claude.MD"), "Claude");
        assert_eq!(nombre_del_buzon("claude2.md"), "claude2");
        assert_eq!(nombre_del_buzon("notas"), "notas");
    }

    #[test]
    fn guardar_propuesta_poda_escribe_ficheros_en_candidatos() {
        let carpeta = tempfile::tempdir().unwrap();
        let buzon = "# Claude\n\n**LATIDO:** 10:00\n\n---\n\n## Para Programator\n\nTarea A.\n";
        let propuesta = proponer_poda_por_cierre(buzon, "Tarea A.").unwrap();

        let (ruta_podado, ruta_archivo) =
            guardar_propuesta_poda(carpeta.path(), "claude.md", &propuesta).unwrap();

        assert!(ruta_podado.exists());
        assert!(ruta_archivo.exists());
        assert_eq!(
            ruta_podado,
            carpeta.path().join(".gestor/candidatos/poda/claude.md")
        );
        assert_eq!(
            ruta_archivo,
            carpeta
                .path()
                .join(".gestor/candidatos/poda/claude-archivo.md")
        );

        let contenido_podado = std::fs::read_to_string(ruta_podado).unwrap();
        let contenido_archivo = std::fs::read_to_string(ruta_archivo).unwrap();
        assert_eq!(contenido_podado, propuesta.podado);
        assert_eq!(contenido_archivo, propuesta.archivo);
    }

    /// Solo la usan las pruebas de enlaces, que son de Linux.
    fn propuesta_de_prueba() -> Propuesta {
        Propuesta {
            podado: "PODADO".to_string(),
            archivo: "ARCHIVO".to_string(),
        }
    }

    /// Los dos ficheros de la poda que sean enlaces hacia fuera se sustituyen: lo de fuera ni se
    /// lee ni se reescribe.
    #[cfg(unix)]
    #[test]
    fn guardar_la_poda_no_sigue_un_enlace_en_sus_ficheros() {
        let carpeta = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let poda = carpeta.path().join(".gestor/candidatos/poda");
        std::fs::create_dir_all(&poda).unwrap();
        for (nombre, enlace) in [("a.txt", "claude.md"), ("b.txt", "claude-archivo.md")] {
            std::fs::write(fuera.path().join(nombre), "SECRETO").unwrap();
            std::os::unix::fs::symlink(fuera.path().join(nombre), poda.join(enlace)).unwrap();
        }

        let (podado, archivo) =
            guardar_propuesta_poda(carpeta.path(), "claude.md", &propuesta_de_prueba()).unwrap();

        for nombre in ["a.txt", "b.txt"] {
            assert_eq!(
                std::fs::read_to_string(fuera.path().join(nombre)).unwrap(),
                "SECRETO"
            );
        }
        assert_eq!(std::fs::read_to_string(podado).unwrap(), "PODADO");
        assert_eq!(std::fs::read_to_string(archivo).unwrap(), "ARCHIVO");
    }

    /// Una carpeta de la poda que es un enlace hacia fuera no se usa: no se escribe nada fuera.
    #[cfg(unix)]
    #[test]
    fn guardar_la_poda_no_escribe_en_una_carpeta_enlazada_fuera() {
        let carpeta = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let candidatos = carpeta.path().join(".gestor/candidatos");
        std::fs::create_dir_all(&candidatos).unwrap();
        std::os::unix::fs::symlink(fuera.path(), candidatos.join("poda")).unwrap();

        let fallo = guardar_propuesta_poda(carpeta.path(), "claude.md", &propuesta_de_prueba())
            .unwrap_err();

        assert!(matches!(fallo, Error::FueraDeAmbito(_)), "{fallo}");
        assert_eq!(std::fs::read_dir(fuera.path()).unwrap().count(), 0);
    }

    /// Con una carpeta de más arriba enlazada fuera (`.gestor/candidatos`), no se crea nada fuera
    /// antes de ver que queda fuera: antes, `poda/` ya estaba creada allí cuando llegaba el error.
    #[cfg(unix)]
    #[test]
    fn guardar_la_poda_no_crea_nada_fuera_antes_de_comprobar() {
        let carpeta = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(carpeta.path().join(".gestor")).unwrap();
        std::os::unix::fs::symlink(fuera.path(), carpeta.path().join(".gestor/candidatos"))
            .unwrap();

        let fallo = guardar_propuesta_poda(carpeta.path(), "claude.md", &propuesta_de_prueba())
            .unwrap_err();

        assert!(matches!(fallo, Error::FueraDeAmbito(_)), "{fallo}");
        assert_eq!(std::fs::read_dir(fuera.path()).unwrap().count(), 0);
    }

    /// Sin enlaces, la carpeta de la poda se crea entera dentro, aunque falte desde `.gestor`.
    #[test]
    fn guardar_la_poda_crea_su_carpeta_si_falta() {
        let carpeta = tempfile::tempdir().unwrap();

        let (podado, _) =
            guardar_propuesta_poda(carpeta.path(), "claude.md", &propuesta_de_prueba()).unwrap();

        assert_eq!(std::fs::read_to_string(podado).unwrap(), "PODADO");
    }
}
