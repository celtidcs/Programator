//! Cuándo dos nombres solo cambian en las mayúsculas, con un solo criterio para todos los nombres de
//! modelos, y qué fichero de una carpeta abre un nombre escrito con otras, como hacen Windows y algunos
//! discos montados en Linux.
//!
//! Se decide solo con los nombres. Que dos rutas lleven al mismo contenido no dice que sean el mismo
//! nombre: dos modelos pueden compartir una parte por un enlace duro, y hay discos de red que dan el
//! mismo número a todos los ficheros.

/// El nombre sin distinguir las mayúsculas, sean o no ASCII: dos que solo cambian en ellas dan lo
/// mismo. Solo cuentan las letras que son la una la mayúscula de la otra: la «ı» turca se escribe «I»
/// en mayúscula, pero la minúscula de la «I» es la «i». La «ᾈ» griega sí es la «ᾀ», aunque esta se
/// escriba en mayúscula con dos letras: Windows abre la una con la otra.
pub fn sin_distinguir_mayusculas(nombre: &str) -> String {
    nombre.chars().map(en_minuscula).collect()
}

/// La minúscula de `letra`, si vuelve a ella al ponerla en mayúscula o no tiene una mayúscula de una
/// sola letra a la que volver; si no, la misma letra.
fn en_minuscula(letra: char) -> char {
    let mut minusculas = letra.to_lowercase();
    match (minusculas.next(), minusculas.next()) {
        (Some(una), None) if vuelve_a(una, letra) => una,
        _ => letra,
    }
}

fn vuelve_a(minuscula: char, letra: char) -> bool {
    let mayuscula = minuscula.to_uppercase();
    mayuscula.len() > 1 || mayuscula.eq([letra])
}

/// Si dos nombres son el mismo o solo cambian en las mayúsculas. No dice que el sistema los tome por
/// el mismo: en Linux son dos.
pub fn solo_cambian_en_mayusculas(uno: &str, otro: &str) -> bool {
    uno.chars()
        .map(en_minuscula)
        .eq(otro.chars().map(en_minuscula))
}

/// Cuál de `los_que_hay` en la carpeta se abre con `nombre`: el que se llama justo así o, si no hay y
/// el sistema lo abre con ese nombre (`lo_abre`), el único que solo cambia en las mayúsculas. Si hay
/// varios, no se sabe cuál.
pub fn el_que_se_abre_con<'l>(
    nombre: &str,
    los_que_hay: impl Iterator<Item = &'l str> + Clone,
    lo_abre: impl Fn(&str, &str) -> bool,
) -> Option<&'l str> {
    if let Some(igual) = los_que_hay.clone().find(|otro| *otro == nombre) {
        return Some(igual);
    }
    let mut parecidos = los_que_hay.filter(|otro| solo_cambian_en_mayusculas(otro, nombre));
    let unico = parecidos.next().filter(|_| parecidos.next().is_none())?;
    lo_abre(nombre, unico).then_some(unico)
}

/// Para probar que con «ñ» y «Ñ» pasa lo mismo que con dos letras ASCII: las mismas situaciones con
/// «w» y «W», que no salen en ningún texto de Programator, y la respuesta traducida.
#[cfg(test)]
pub mod de_prueba {
    /// El mismo nombre con todas las combinaciones de mayúsculas.
    const NOMBRES: [&str; 4] = ["wu", "WU", "Wu", "wU"];

    /// Los nombres de fichero que salen de poner cada uno de los `finales` a cada nombre.
    pub fn con_cada_nombre(finales: &[&str]) -> Vec<String> {
        NOMBRES
            .iter()
            .flat_map(|nombre| finales.iter().map(move |f| format!("{nombre}{f}")))
            .collect()
    }

    /// Todas las carpetas de uno a tres ficheros distintos que se pueden hacer con `nombres`.
    pub fn carpetas(nombres: &[String]) -> Vec<Vec<String>> {
        let mut todas: Vec<Vec<String>> = Vec::new();
        for (i, uno) in nombres.iter().enumerate() {
            todas.push(vec![uno.clone()]);
            for (j, dos) in nombres.iter().enumerate().skip(i + 1) {
                todas.push(vec![uno.clone(), dos.clone()]);
                for tres in &nombres[j + 1..] {
                    todas.push(vec![uno.clone(), dos.clone(), tres.clone()]);
                }
            }
        }
        todas
    }

    /// Las de [`carpetas`] que caben donde dan igual las mayúsculas: sin dos nombres que solo cambien en
    /// ellas.
    pub fn carpetas_sin_choques(nombres: &[String]) -> Vec<Vec<String>> {
        let caben = |hay: &Vec<String>| {
            let distintos: std::collections::BTreeSet<String> = hay
                .iter()
                .map(|nombre| super::sin_distinguir_mayusculas(nombre))
                .collect();
            distintos.len() == hay.len()
        };
        carpetas(nombres).into_iter().filter(caben).collect()
    }

    pub fn con_enye(texto: &str) -> String {
        texto.replace('w', "ñ").replace('W', "Ñ")
    }

    pub fn todos_con_enye(textos: &[String]) -> Vec<String> {
        textos.iter().map(|texto| con_enye(texto)).collect()
    }

    /// Cómo abre los ficheros de una carpeta un sistema al que le dan igual las mayúsculas.
    pub fn como_windows(los_que_hay: &[String]) -> impl Fn(&str, &str) -> bool + '_ {
        let nombres = || los_que_hay.iter().map(String::as_str);
        move |buscado, hallado| {
            super::el_que_se_abre_con(buscado, nombres(), |_, _| true) == Some(hallado)
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_mayusculas_que_no_son_ascii_tambien_cuentan_como_la_misma_letra() {
        for (uno, otro) in [
            ("ñu.gguf", "ÑU.GGUF"),
            ("m", "m"),
            ("Ωmega", "ωMEGA"),
            ("ᾀ", "ᾈ"),
        ] {
            assert!(solo_cambian_en_mayusculas(uno, otro), "{uno} {otro}");
        }
        // Las cinco últimas comparten mayúscula o minúscula con la otra, y son letras distintas.
        for (uno, otro) in [
            ("ñu", "nu"),
            ("alfa", "beta"),
            ("m", "mm"),
            ("mm", "m"),
            ("ı", "i"),
            ("ı", "I"),
            ("ſ", "s"),
            ("\u{212a}", "k"),
            ("ǆ", "ǅ"),
        ] {
            assert!(!solo_cambian_en_mayusculas(uno, otro), "{uno} {otro}");
        }
    }

    #[test]
    fn se_abre_el_que_se_llama_asi_o_el_unico_que_cambia_en_las_mayusculas() {
        let hay = ["a.gguf", "ñu.gguf", "Doble.gguf", "doble.gguf"];
        let con = |nombre: &str, se_abre: bool| {
            el_que_se_abre_con(nombre, hay.iter().copied(), |_, _| se_abre)
        };
        assert_eq!(con("ñu.gguf", false), Some("ñu.gguf"));
        assert_eq!(con("ÑU.gguf", true), Some("ñu.gguf"));
        // Como en Linux: el sistema no abre ese nombre.
        assert_eq!(con("ÑU.gguf", false), None);
        assert_eq!(con("doble.gguf", true), Some("doble.gguf"));
        // No se puede saber cuál, ni inventar uno que no se parece.
        assert_eq!(con("DOBLE.gguf", true), None);
        assert_eq!(con("otro.gguf", true), None);
    }
}
