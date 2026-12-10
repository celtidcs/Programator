//! El enlace a un aviso de GitHub ya escrito, para que la persona a la que el motor le falla en su
//! equipo pueda contárselo al autor si quiere.
//!
//! Programator no envía nada: compone una dirección
//! `https://github.com/<repositorio>/issues/new?title=…&body=…` que la persona abre, lee en GitHub
//! y decide si envía. Por eso el aviso solo lleva datos técnicos, y **por construcción**: los
//! campos de [`DatosDelAviso`] son la versión de Programator (una constante del código), la
//! compilación y la variante del motor (tipos validados), el sistema operativo (constantes de
//! Rust), el modelo de tarjeta (un [`Identificador`], que no puede llevar rutas), la causa de la
//! lista cerrada y la tabla de la comprobación, que solo nombra puntos y causas fijas. No hay
//! campo donde quepa una ruta, un nombre de usuario, algo del canal o del proyecto, ni el nombre
//! del fichero del modelo.
//!
//! Este módulo solo compone; quien junta los datos del equipo es [`del_equipo`].

pub mod del_equipo;

use super::compatibilidad::{Desconocido, ModeloMasNuevo};
use super::compilacion::{NumeroDeCompilacion, Variante};
use super::comprobacion::{CausaDelFallo, Comprobacion};
use crate::registro_tecnico::eventos::Identificador;

/// Lo más largo que se compone la dirección. GitHub no documenta un largo máximo para crear un
/// aviso desde la dirección (https://docs.github.com/en/issues/tracking-your-work-with-issues/
/// using-issues/creating-an-issue#creating-an-issue-from-a-url-query); No comprobado cuál admite.
/// Se usa el mínimo que el estándar de HTTP recomienda que admitan emisores y receptores, 8000
/// octetos (RFC 9110, apartado 4.1, https://www.rfc-editor.org/rfc/rfc9110#section-4.1).
pub const LARGO_MAXIMO_DE_LA_URL: usize = 8000;

/// La web de GitHub, donde se abre el aviso.
const WEB_DE_GITHUB: &str = "https://github.com";

/// Lo que se pone donde no se sabe un dato.
const DESCONOCIDO: &str = "desconocida";

/// Lo que lleva el aviso. Ningún campo admite texto libre: ver el comentario del módulo.
#[derive(Debug, Clone, Copy)]
pub struct DatosDelAviso<'a> {
    /// La versión de Programator: `env!("CARGO_PKG_VERSION")`, una constante del código.
    pub programator: &'static str,
    /// La compilación del motor, si la dice.
    pub compilacion: Option<NumeroDeCompilacion>,
    /// La variante del motor, si lo instaló Programator; `None` si lo puso la persona a mano.
    pub variante: Option<Variante>,
    /// El modelo de la tarjeta, si se pudo medir.
    pub tarjeta: Option<&'a Identificador>,
    /// Por qué falló, de la lista cerrada.
    pub causa: CausaDelFallo,
    /// La comprobación del motor, si se hizo.
    pub comprobacion: Option<&'a Comprobacion>,
}

/// La dirección del aviso en `repositorio` (`propietario/nombre`, el de `[actualizaciones]
/// repositorio`); `None` si el repositorio no tiene esa forma o si ni sin la tabla cabe en
/// [`LARGO_MAXIMO_DE_LA_URL`].
pub fn enlace(repositorio: &str, datos: &DatosDelAviso) -> Option<String> {
    enlace_con_tope(repositorio, datos, LARGO_MAXIMO_DE_LA_URL)
}

/// Como [`enlace`], con el tope que se dé. Si con la tabla no cabe, se intenta sin ella.
fn enlace_con_tope(repositorio: &str, datos: &DatosDelAviso, tope: usize) -> Option<String> {
    if !es_repositorio(repositorio) {
        return None;
    }
    let titulo = titulo_del_aviso(datos);
    [datos.comprobacion, None]
        .into_iter()
        .map(|comprobacion| {
            format!(
                "{WEB_DE_GITHUB}/{repositorio}/issues/new?title={}&body={}",
                codificar_para_url(&titulo),
                codificar_para_url(&cuerpo_del_aviso(datos, comprobacion))
            )
        })
        .find(|direccion| direccion.len() <= tope)
}

/// `propietario/nombre`, cada parte no vacía y solo con letras y cifras ASCII, `-`, `_` y `.`,
/// que es lo que admite GitHub en los dos nombres.
fn es_repositorio(texto: &str) -> bool {
    let parte_valida = |parte: &str| {
        !parte.is_empty()
            && parte != "."
            && parte != ".."
            && parte
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(texto.split_once('/'), Some((propietario, nombre))
        if parte_valida(propietario) && parte_valida(nombre))
}

/// Codifica `texto` para la consulta de una dirección: deja tal cual los caracteres no reservados
/// (letras y cifras ASCII, `-`, `.`, `_` y `~`, RFC 3986, apartado 2.3) y escribe los demás bytes
/// de su UTF-8 como `%XX` (RFC 3986, codificación por ciento).
pub fn codificar_para_url(texto: &str) -> String {
    texto
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// El título del aviso.
fn titulo_del_aviso(datos: &DatosDelAviso) -> String {
    format!(
        "El motor {} falla con Programator {}: {}",
        compilacion_o_desconocida(datos.compilacion),
        datos.programator,
        datos.causa.nombre()
    )
}

/// El cuerpo del aviso, con la tabla de `comprobacion` si se da.
fn cuerpo_del_aviso(datos: &DatosDelAviso, comprobacion: Option<&Comprobacion>) -> String {
    let variante = datos
        .variante
        .map_or("puesta a mano", |variante| variante.nombre());
    let tarjeta = datos
        .tarjeta
        .map_or(DESCONOCIDO, |tarjeta| tarjeta.como_texto());
    let mut cuerpo = format!(
        "Aviso escrito por Programator, solo con datos técnicos. Léelo antes de enviarlo.\n\n\
         - Programator: {}\n\
         - Motor: {} ({variante})\n\
         - Sistema: {} {}\n\
         - Tarjeta: {tarjeta}\n\
         - Causa: {}\n",
        datos.programator,
        compilacion_o_desconocida(datos.compilacion),
        std::env::consts::OS,
        std::env::consts::ARCH,
        datos.causa.nombre()
    );
    if let Some(comprobacion) = comprobacion {
        cuerpo.push_str(&format!(
            "\nComprobación del motor:\n\n```\n{}```\n",
            comprobacion.tabla()
        ));
    }
    cuerpo
}

fn compilacion_o_desconocida(compilacion: Option<NumeroDeCompilacion>) -> String {
    compilacion.map_or_else(|| DESCONOCIDO.to_string(), |numero| numero.to_string())
}

/// La causa de la lista cerrada de un motor que se cerró al cargar un modelo más nuevo que él.
pub fn causa_del_modelo_mas_nuevo(falta: &ModeloMasNuevo) -> CausaDelFallo {
    match falta.que {
        Desconocido::Arquitectura => CausaDelFallo::ArquitecturaDesconocida,
        Desconocido::PreTokenizador => CausaDelFallo::PreTokenizadorDesconocido,
    }
}

/// Deshace [`codificar_para_url`], para que las pruebas lean lo que dice la dirección.
#[cfg(test)]
pub(crate) fn descodificar(texto: &str) -> String {
    let bytes = texto.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
            salida.push(u8::from_str_radix(hex, 16).unwrap());
            i += 3;
        } else {
            salida.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(salida).unwrap()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::comprobacion::{Estado, Punto};

    #[test]
    fn la_causa_de_un_modelo_mas_nuevo_es_la_de_lo_que_no_reconoce() {
        let falta = |que| ModeloMasNuevo {
            que,
            nombre: "qwen4".into(),
        };
        assert_eq!(
            causa_del_modelo_mas_nuevo(&falta(Desconocido::Arquitectura)),
            CausaDelFallo::ArquitecturaDesconocida
        );
        assert_eq!(
            causa_del_modelo_mas_nuevo(&falta(Desconocido::PreTokenizador)),
            CausaDelFallo::PreTokenizadorDesconocido
        );
    }

    fn comprobacion_fallida() -> Comprobacion {
        Comprobacion {
            puntos: vec![
                (Punto::Opciones, Estado::Bien),
                (
                    Punto::Salud,
                    Estado::Falla(CausaDelFallo::PreTokenizadorDesconocido),
                ),
            ],
        }
    }

    fn datos<'a>(
        tarjeta: Option<&'a Identificador>,
        comprobacion: Option<&'a Comprobacion>,
    ) -> DatosDelAviso<'a> {
        DatosDelAviso {
            programator: "1.6.0",
            compilacion: NumeroDeCompilacion::desde_texto("b10993"),
            variante: Some(Variante::WindowsCuda124X64),
            tarjeta,
            causa: CausaDelFallo::PreTokenizadorDesconocido,
            comprobacion,
        }
    }

    #[test]
    fn la_codificacion_deja_los_no_reservados_y_escribe_el_resto_en_utf8() {
        assert_eq!(codificar_para_url("aZ09-._~"), "aZ09-._~");
        assert_eq!(codificar_para_url("a b&c=d"), "a%20b%26c%3Dd");
        assert_eq!(codificar_para_url("ñ\n#?/+%"), "%C3%B1%0A%23%3F%2F%2B%25");
    }

    #[test]
    fn el_enlace_lleva_los_datos_tecnicos_y_la_tabla() {
        let tarjeta = Identificador::de("NVIDIA GeForce RTX 3060");
        let comprobacion = comprobacion_fallida();
        let direccion = enlace(
            "celtidcs/Programator",
            &datos(Some(&tarjeta), Some(&comprobacion)),
        )
        .unwrap();
        let prefijo = "https://github.com/celtidcs/Programator/issues/new?title=";
        assert!(direccion.starts_with(prefijo), "{direccion}");
        let (titulo, cuerpo) = direccion[prefijo.len()..].split_once("&body=").unwrap();
        let titulo = descodificar(titulo);
        let cuerpo = descodificar(cuerpo);
        assert_eq!(
            titulo,
            "El motor b10993 falla con Programator 1.6.0: PreTokenizadorDesconocido"
        );
        for dato in [
            "Programator: 1.6.0",
            "Motor: b10993 (windows-cuda-12.4-x64)",
            std::env::consts::OS,
            "Tarjeta: NVIDIA GeForce RTX 3060",
            "Causa: PreTokenizadorDesconocido",
            &comprobacion.tabla(),
        ] {
            assert!(cuerpo.contains(dato), "falta «{dato}» en {cuerpo}");
        }
    }

    #[test]
    fn sin_datos_del_motor_ni_tarjeta_lo_dice() {
        let mut sin_nada = datos(None, None);
        sin_nada.compilacion = None;
        sin_nada.variante = None;
        let direccion = descodificar(&enlace("a/b", &sin_nada).unwrap());
        assert!(
            direccion.contains("Motor: desconocida (puesta a mano)"),
            "{direccion}"
        );
        assert!(direccion.contains("Tarjeta: desconocida"), "{direccion}");
        assert!(!direccion.contains("```"), "{direccion}");
    }

    #[test]
    fn un_repositorio_sin_la_forma_de_github_no_da_enlace() {
        let sin_nada = datos(None, None);
        for malo in [
            "",
            "programator",
            "a/b/c",
            "/b",
            "a/",
            "a b/c",
            "a/b?x=1",
            "../b",
            "a/..",
            "./b",
            "a/.",
            "https://otro.sitio/a",
        ] {
            assert_eq!(enlace(malo, &sin_nada), None, "{malo}");
        }
        assert!(enlace("Mi-org_1/proyecto.rs", &sin_nada).is_some());
    }

    /// Lo más largo que puede salir, con la tarjeta del largo máximo y la tabla de los siete
    /// puntos, cabe en el tope; y si un tope no deja sitio para la tabla, se quita la tabla antes
    /// que dejar sin enlace.
    #[test]
    fn el_enlace_respeta_el_largo_maximo() {
        let tarjeta = Identificador::de(&"N".repeat(1000));
        let comprobacion = Comprobacion {
            puntos: Punto::TODOS
                .iter()
                .map(|punto| {
                    (
                        *punto,
                        Estado::Aviso(CausaDelFallo::LineasDelRegistroAusentes),
                    )
                })
                .collect(),
        };
        let completos = datos(Some(&tarjeta), Some(&comprobacion));
        let entero = enlace("celtidcs/Programator", &completos).unwrap();
        assert!(entero.len() <= LARGO_MAXIMO_DE_LA_URL, "{}", entero.len());
        assert!(descodificar(&entero).contains("```"));

        let sin_tabla = enlace_con_tope("a/b", &datos(Some(&tarjeta), None), usize::MAX).unwrap();
        let recortado = enlace_con_tope("a/b", &completos, sin_tabla.len()).unwrap();
        assert_eq!(recortado, sin_tabla);
        assert_eq!(
            enlace_con_tope("a/b", &completos, sin_tabla.len() - 1),
            None
        );
    }
}
