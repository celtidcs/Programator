//! La lista de compilaciones comprobadas tal como la devuelve la API de contenidos de GitHub: un
//! JSON con el fichero en base64 en `content`, partido en líneas
//! (https://docs.github.com/en/rest/repos/contents#get-repository-content). Aquí solo se
//! descodifica; quien la pide es el hilo del aviso de versión, con la consulta de la biblioteca.

use serde::Deserialize;

use crate::motor::compilacion::{ListaDeCompatibles, ListaInvalida};

/// Dónde está la lista en el repositorio.
pub const RUTA_DE_LA_LISTA: &str = "motor/compatibles.toml";

/// La rama de la que se lee: la de lo publicado.
pub const RAMA_DE_LA_LISTA: &str = "main";

/// La codificación con que GitHub entrega el contenido de un fichero.
const CODIFICACION_BASE64: &str = "base64";

/// Por qué no llegó la respuesta con la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FalloAlPedirLaLista {
    /// GitHub contestó que el fichero no existe (HTTP 404): el repositorio no tiene la lista en esa
    /// rama, como antes de publicar la primera versión que la trae. No es un fallo de red.
    NoEsta,
    /// Cualquier otro fallo de la consulta (sin red, tiempo agotado, otro estado HTTP), con su
    /// texto técnico.
    Otro(String),
}

/// Por qué no se pudo leer la lista de la respuesta.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FalloDeLaListaRemota {
    #[error("GitHub no devolvió un JSON con el contenido del fichero: {0}")]
    Json(String),
    #[error("GitHub devolvió el fichero en «{0}», no en base64")]
    Codificacion(String),
    #[error("el contenido del fichero no es base64 válido")]
    Base64,
    #[error("el contenido del fichero no es texto UTF-8")]
    Utf8,
    #[error(transparent)]
    Lista(#[from] ListaInvalida),
}

#[derive(Debug, Deserialize)]
struct RespuestaDeContenidos {
    content: String,
    encoding: String,
}

/// La lista que trae `json`, la respuesta de la API de contenidos para [`RUTA_DE_LA_LISTA`].
pub fn lista_de_la_respuesta(json: &str) -> Result<ListaDeCompatibles, FalloDeLaListaRemota> {
    let texto = texto_de_la_respuesta(json)?;
    Ok(ListaDeCompatibles::leer(&texto)?)
}

/// El texto del fichero que trae `json`.
pub fn texto_de_la_respuesta(json: &str) -> Result<String, FalloDeLaListaRemota> {
    let respuesta: RespuestaDeContenidos = serde_json::from_str(json)
        .map_err(|fallo| FalloDeLaListaRemota::Json(fallo.to_string()))?;
    if respuesta.encoding != CODIFICACION_BASE64 {
        return Err(FalloDeLaListaRemota::Codificacion(respuesta.encoding));
    }
    let bytes = descodificar_base64(&respuesta.content).ok_or(FalloDeLaListaRemota::Base64)?;
    String::from_utf8(bytes).map_err(|_| FalloDeLaListaRemota::Utf8)
}

/// El valor de cada carácter del alfabeto base64 normal (RFC 4648, apartado 4, tabla 1).
fn valor_base64(caracter: u8) -> Option<u32> {
    match caracter {
        b'A'..=b'Z' => Some(u32::from(caracter - b'A')),
        b'a'..=b'z' => Some(u32::from(caracter - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(caracter - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Caracteres de base64 por grupo y bytes que da cada grupo completo (RFC 4648, apartado 4).
const CARACTERES_POR_GRUPO: usize = 4;
const BITS_POR_CARACTER: u32 = 6;

/// Descodifica base64 (RFC 4648, apartado 4) sin los saltos de línea con que lo parte GitHub.
/// `None` si sobra o falta algo: un carácter de fuera del alfabeto, un relleno `=` en medio o un
/// largo que no es múltiplo de cuatro.
pub fn descodificar_base64(texto: &str) -> Option<Vec<u8>> {
    let limpio: Vec<u8> = texto
        .bytes()
        .filter(|b| !matches!(b, b'\n' | b'\r'))
        .collect();
    if !limpio.len().is_multiple_of(CARACTERES_POR_GRUPO) {
        return None;
    }
    let relleno = limpio.iter().rev().take_while(|b| **b == b'=').count();
    if relleno > 2 {
        return None;
    }
    let datos = &limpio[..limpio.len() - relleno];
    let mut salida = Vec::with_capacity(datos.len() * 3 / CARACTERES_POR_GRUPO);
    let mut acumulado: u32 = 0;
    let mut bits: u32 = 0;
    for caracter in datos {
        acumulado = (acumulado << BITS_POR_CARACTER) | valor_base64(*caracter)?;
        bits += BITS_POR_CARACTER;
        if bits >= 8 {
            bits -= 8;
            salida.push(((acumulado >> bits) & 0xFF) as u8);
            acumulado &= (1 << bits) - 1;
        }
    }
    Some(salida)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una respuesta real de la API de contenidos (`repos/celtidcs/Programator/contents/
    /// .gitattributes?ref=main`, 07/12/2026), con el base64 partido en líneas de 60 como lo da
    /// GitHub.
    const RESPUESTA_REAL: &str = include_str!("respuesta_de_ejemplo.json");

    /// Lo que dice ese fichero en la rama principal.
    const GITATTRIBUTES: &str = "* text=auto eol=lf\n\
                                 *.md text eol=lf working-tree-encoding=UTF-8\n\
                                 *.rs text eol=lf working-tree-encoding=UTF-8\n\
                                 *.toml text eol=lf\n\
                                 *.gguf binary\n\
                                 *.exe binary\n\
                                 *.png binary\n";

    /// Codifica en base64 y parte en líneas de 60, como GitHub, para las pruebas.
    fn codificar_como_github(bytes: &[u8]) -> String {
        const ALFABETO: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut salida = String::new();
        for grupo in bytes.chunks(3) {
            let n = grupo
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= grupo.len() {
                    salida.push(char::from(ALFABETO[((n >> (18 - 6 * i)) & 63) as usize]));
                } else {
                    salida.push('=');
                }
            }
        }
        let lineas: Vec<String> = salida
            .as_bytes()
            .chunks(60)
            .map(|linea| format!("{}\n", String::from_utf8_lossy(linea)))
            .collect();
        lineas.concat()
    }

    #[test]
    fn la_respuesta_real_de_github_se_descodifica() {
        assert_eq!(
            texto_de_la_respuesta(RESPUESTA_REAL).unwrap(),
            GITATTRIBUTES
        );
    }

    /// La lista incluida, servida como la serviría GitHub, se lee entera.
    #[test]
    fn la_lista_servida_como_github_se_lee() {
        let incluida = include_str!("../../../motor/compatibles.toml");
        let json = serde_json::json!({
            "name": "compatibles.toml",
            "path": RUTA_DE_LA_LISTA,
            "type": "file",
            "encoding": "base64",
            "content": codificar_como_github(incluida.as_bytes()),
        })
        .to_string();
        let lista = lista_de_la_respuesta(&json).unwrap();
        assert_eq!(Some(lista), crate::motor::compilacion::lista_incluida());
    }

    #[test]
    fn base64_con_y_sin_relleno() {
        // Vectores de prueba de RFC 4648, apartado 10.
        for (claro, cifrado) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(
                descodificar_base64(cifrado).as_deref(),
                Some(claro.as_bytes()),
                "{cifrado}"
            );
        }
        assert_eq!(
            descodificar_base64("Zm9v\nYmFy\n").as_deref(),
            Some(&b"foobar"[..])
        );
        // Los dos últimos signos del alfabeto (RFC 4648, tabla 1): + es 62 y / es 63.
        assert_eq!(
            descodificar_base64("+/8=").as_deref(),
            Some(&[0xfb, 0xff][..])
        );
    }

    #[test]
    fn base64_mal_formado_se_rechaza() {
        for malo in ["Zm9", "Zm9v!mFy", "Z===", "Zg=a", "=Zg="] {
            assert_eq!(descodificar_base64(malo), None, "{malo}");
        }
    }

    #[test]
    fn una_respuesta_que_no_vale_dice_por_que() {
        assert!(matches!(
            lista_de_la_respuesta("no es json"),
            Err(FalloDeLaListaRemota::Json(_))
        ));
        assert_eq!(
            lista_de_la_respuesta(r#"{"content":"","encoding":"none"}"#),
            Err(FalloDeLaListaRemota::Codificacion("none".into()))
        );
        assert_eq!(
            lista_de_la_respuesta(r#"{"content":"Zm9","encoding":"base64"}"#),
            Err(FalloDeLaListaRemota::Base64)
        );
        assert_eq!(
            lista_de_la_respuesta(r#"{"content":"/w==","encoding":"base64"}"#),
            Err(FalloDeLaListaRemota::Utf8)
        );
        assert!(matches!(
            lista_de_la_respuesta(r#"{"content":"Zm9v","encoding":"base64"}"#),
            Err(FalloDeLaListaRemota::Lista(_))
        ));
    }
}
