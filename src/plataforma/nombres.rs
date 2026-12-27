//! Los nombres de fichero que Windows lee de otra forma que como se escriben.
//!
//! **Por qué existe.** Programator escribe por la ruta extendida (`\\?\`), que llega tal cual al
//! sistema de ficheros, pero todo lo demás (el comprobador, el agente que lee el canal, el
//! explorador) lee por la ruta normal de Win32, que quita el punto o el espacio del final de cada
//! tramo, toma `a:b` por el flujo `b` del fichero `a` y toma `NUL.rs` por el dispositivo `NUL`. Un
//! nombre así haría que lo que se escribe y lo que se lee fueran ficheros distintos. Se rechazan
//! en todos los sistemas, para que un proyecto se comporte igual se abra donde se abra.
//!
//! Fuente de las reglas: «Naming Conventions» de
//! <https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file> (consultada el
//! 2026-12-17): caracteres reservados `<>:"/\|?*`, los de control del 0 al 31, los nombres
//! reservados CON, PRN, AUX, NUL, COM1-9, COM¹²³, LPT1-9 y LPT¹²³ (también seguidos de una
//! extensión, como `NUL.txt` o `NUL.tar.gz`), y ningún nombre que acabe en espacio o en punto.

/// Los caracteres que Windows reserva en un nombre, sin las dos barras, que separan tramos y se
/// tratan aparte. Los dos puntos van aquí: además de reservados, abren un flujo alternativo.
const CARACTERES_RESERVADOS: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// Los dispositivos de Windows que no llevan número.
const DISPOSITIVOS_SIN_NUMERO: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Los dispositivos que llevan número detrás (`COM1`, `LPT³`).
const DISPOSITIVOS_CON_NUMERO: [&str; 2] = ["com", "lpt"];

/// Los números que Windows acepta detrás de COM y LPT: del 1 al 9 y los superíndices ¹, ² y ³ de
/// ISO 8859-1, que también reconoce como cifras.
const NUMEROS_DE_DISPOSITIVO: [char; 12] =
    ['1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³'];

/// Por qué un tramo de ruta no vale como nombre de fichero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TramoNoValido {
    /// El tramo está vacío.
    Vacio,
    /// Acaba en punto o en espacio, que Windows quita al leer (`.` y `..` también caen aquí).
    AcabaEnPuntoOEspacio(String),
    /// Lleva un carácter reservado (`<>:"|?*`) o uno de control.
    CaracterNoPermitido(String, char),
    /// Es un dispositivo de Windows, solo o con extensión (`NUL`, `con.rs`).
    NombreReservado(String),
}

impl std::fmt::Display for TramoNoValido {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Vacio => write!(f, "hay un tramo vacío"),
            Self::AcabaEnPuntoOEspacio(tramo) => write!(
                f,
                "«{}» acaba en punto o en espacio, y Windows lo leería sin ellos",
                tramo.escape_debug()
            ),
            Self::CaracterNoPermitido(tramo, caracter) => write!(
                f,
                "«{}» lleva «{}», que no vale en un nombre de fichero",
                tramo.escape_debug(),
                caracter.escape_debug()
            ),
            Self::NombreReservado(tramo) => write!(
                f,
                "«{}» es un nombre reservado de Windows (un dispositivo, no un fichero)",
                tramo.escape_debug()
            ),
        }
    }
}

/// Comprueba un tramo de ruta: un nombre de fichero o de carpeta, sin barras.
///
/// Devuelve por qué no vale, o nada si vale. No mira el disco.
pub fn comprobar_tramo(tramo: &str) -> Result<(), TramoNoValido> {
    if tramo.is_empty() {
        return Err(TramoNoValido::Vacio);
    }
    if let Some(caracter) = tramo
        .chars()
        .find(|c| c.is_control() || CARACTERES_RESERVADOS.contains(c))
    {
        return Err(TramoNoValido::CaracterNoPermitido(
            tramo.to_string(),
            caracter,
        ));
    }
    if tramo.ends_with(['.', ' ']) {
        return Err(TramoNoValido::AcabaEnPuntoOEspacio(tramo.to_string()));
    }
    if es_dispositivo(tramo) {
        return Err(TramoNoValido::NombreReservado(tramo.to_string()));
    }
    Ok(())
}

/// Si el tramo es un dispositivo de Windows: lo que va antes del primer punto, sin los espacios
/// del final y sin distinguir mayúsculas, es uno de los nombres reservados.
fn es_dispositivo(tramo: &str) -> bool {
    let base = tramo
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_lowercase();
    if DISPOSITIVOS_SIN_NUMERO.contains(&base.as_str()) {
        return true;
    }
    DISPOSITIVOS_CON_NUMERO.iter().any(|prefijo| {
        base.strip_prefix(prefijo).is_some_and(|resto| {
            let mut caracteres = resto.chars();
            matches!(
                (caracteres.next(), caracteres.next()),
                (Some(numero), None) if NUMEROS_DE_DISPOSITIVO.contains(&numero)
            )
        })
    })
}

/// Por qué una ruta relativa escrita en la configuración o recibida de fuera no vale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RutaRelativaNoValida {
    /// Está vacía.
    Vacia,
    /// Es absoluta: empieza por barra o lleva letra de unidad.
    Absoluta,
    /// Lleva un tramo `.` o `..`, que la sacaría o la dejaría en la carpeta de arriba.
    Ascenso,
    /// Un tramo no vale como nombre.
    Tramo(TramoNoValido),
}

impl std::fmt::Display for RutaRelativaNoValida {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Vacia => write!(f, "está vacía"),
            Self::Absoluta => write!(f, "es absoluta, y tiene que ser relativa"),
            Self::Ascenso => write!(f, "lleva «.» o «..», que no se admiten"),
            Self::Tramo(tramo) => tramo.fmt(f),
        }
    }
}

/// Comprueba una ruta relativa que va a colgar de una carpeta conocida: no vacía, no absoluta, sin
/// `.` ni `..` y con cada tramo válido. Separa por `/` y por `\` en todos los sistemas, para que
/// una ruta se lea igual en Windows y en Linux. Una barra al final o dos seguidas se admiten.
pub fn comprobar_ruta_relativa(ruta: &str) -> Result<(), RutaRelativaNoValida> {
    if ruta.trim().is_empty() {
        return Err(RutaRelativaNoValida::Vacia);
    }
    if ruta.starts_with(['/', '\\']) {
        return Err(RutaRelativaNoValida::Absoluta);
    }
    for tramo in ruta.split(['/', '\\']).filter(|tramo| !tramo.is_empty()) {
        if tramo == "." || tramo == ".." {
            return Err(RutaRelativaNoValida::Ascenso);
        }
        // `C:` o `C:x` es una unidad de Windows: se dice que es absoluta, no que lleva «:».
        if es_letra_de_unidad(tramo) {
            return Err(RutaRelativaNoValida::Absoluta);
        }
        comprobar_tramo(tramo).map_err(RutaRelativaNoValida::Tramo)?;
    }
    Ok(())
}

/// Si el tramo empieza por una letra y dos puntos, como `C:` o `C:x`.
fn es_letra_de_unidad(tramo: &str) -> bool {
    let mut caracteres = tramo.chars();
    matches!(
        (caracteres.next(), caracteres.next()),
        (Some(letra), Some(':')) if letra.is_ascii_alphabetic()
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_nombres_corrientes_valen() {
        for tramo in [
            "calc.rs",
            "..raro.rs",
            ".oculto",
            "a.b.c.rs",
            "sin_extension",
            "consola.rs",
            "com10.rs",
            "lpt0",
            "nulo.txt",
            "con-guion",
            "auxiliar",
            "ñandú.md",
            "dos palabras",
        ] {
            assert_eq!(comprobar_tramo(tramo), Ok(()), "{tramo}");
        }
    }

    #[test]
    fn un_tramo_que_acaba_en_punto_o_espacio_no_vale() {
        for tramo in ["sub.", "calc.rs ", ".", "..", "a. ", "x..."] {
            assert_eq!(
                comprobar_tramo(tramo),
                Err(TramoNoValido::AcabaEnPuntoOEspacio(tramo.to_string())),
                "{tramo}"
            );
        }
    }

    #[test]
    fn los_caracteres_reservados_y_de_control_no_valen() {
        for (tramo, caracter) in [
            ("otro.rs:flujo.rs", ':'),
            ("a<b", '<'),
            ("a>b", '>'),
            ("a\"b", '"'),
            ("a|b", '|'),
            ("x?.rs", '?'),
            ("*.rs", '*'),
            ("a\u{0}b", '\u{0}'),
            ("a\u{1f}b", '\u{1f}'),
            ("a\tb", '\t'),
            ("linea\n", '\n'),
        ] {
            assert_eq!(
                comprobar_tramo(tramo),
                Err(TramoNoValido::CaracterNoPermitido(
                    tramo.to_string(),
                    caracter
                )),
                "{tramo}"
            );
        }
    }

    #[test]
    fn los_dispositivos_no_valen_ni_con_extension_ni_en_minusculas() {
        for tramo in [
            "CON",
            "PRN",
            "AUX",
            "NUL",
            "NUL.rs",
            "CON.rs",
            "con.rs",
            "nul.tar.gz",
            "Aux.md",
            "COM1",
            "com9.txt",
            "LPT1",
            "lpt9",
            "COM¹",
            "com².rs",
            "LPT³",
            "NUL .txt",
        ] {
            assert_eq!(
                comprobar_tramo(tramo),
                Err(TramoNoValido::NombreReservado(tramo.to_string())),
                "{tramo}"
            );
        }
        assert_eq!(comprobar_tramo(""), Err(TramoNoValido::Vacio));
    }

    #[test]
    fn una_ruta_relativa_valida_pasa_con_cualquier_barra() {
        for ruta in [
            "copias",
            "copias/aqui",
            "copias\\aqui",
            "copias/aqui/",
            "a//b",
            ".gestor/programator/preparacion",
            "src/lib.rs",
        ] {
            assert_eq!(comprobar_ruta_relativa(ruta), Ok(()), "{ruta}");
        }
    }

    #[test]
    fn una_ruta_vacia_absoluta_o_con_ascenso_no_vale() {
        for (ruta, esperado) in [
            ("", RutaRelativaNoValida::Vacia),
            ("  ", RutaRelativaNoValida::Vacia),
            ("/home/x", RutaRelativaNoValida::Absoluta),
            ("\\\\srv\\rec", RutaRelativaNoValida::Absoluta),
            ("C:\\x", RutaRelativaNoValida::Absoluta),
            ("c:/x", RutaRelativaNoValida::Absoluta),
            ("C:x", RutaRelativaNoValida::Absoluta),
            (".", RutaRelativaNoValida::Ascenso),
            ("./copias", RutaRelativaNoValida::Ascenso),
            ("../fuera", RutaRelativaNoValida::Ascenso),
            ("copias/../../fuera", RutaRelativaNoValida::Ascenso),
            ("copias\\..\\x", RutaRelativaNoValida::Ascenso),
        ] {
            assert_eq!(comprobar_ruta_relativa(ruta), Err(esperado), "{ruta}");
        }
        assert_eq!(
            comprobar_ruta_relativa("modelos/NUL.gguf"),
            Err(RutaRelativaNoValida::Tramo(TramoNoValido::NombreReservado(
                "NUL.gguf".to_string()
            )))
        );
    }

    #[test]
    fn los_motivos_se_leen() {
        assert_eq!(
            TramoNoValido::AcabaEnPuntoOEspacio("sub.".into()).to_string(),
            "«sub.» acaba en punto o en espacio, y Windows lo leería sin ellos"
        );
        assert_eq!(
            TramoNoValido::CaracterNoPermitido("a\nb".into(), '\n').to_string(),
            "«a\\nb» lleva «\\n», que no vale en un nombre de fichero"
        );
        assert_eq!(
            RutaRelativaNoValida::Absoluta.to_string(),
            "es absoluta, y tiene que ser relativa"
        );
    }
}
