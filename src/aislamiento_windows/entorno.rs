//! Las variables de entorno al cruzar al AppContainer, y cómo se devuelven a las de la orden.
//!
//! Al crear un proceso de AppContainer, Windows le cambia `LOCALAPPDATA`, `TEMP` y `TMP` por
//! carpetas del perfil del contenedor (`%LOCALAPPDATA%\Packages\<nombre>\AC` y su `Temp`), y sin
//! `LOCALAPPDATA` en el entorno de quien lo crea, `CreateProcessW` falla con
//! `ERROR_ENVVAR_NOT_FOUND` (203). Las dos cosas, medidas en una máquina Windows de pruebas el
//! 17/12/2026 con `cmd /c set` dentro del contenedor.
//!
//! La orden tiene que recibir las variables que Programator le dio (la tanda pone `TEMP` y `TMP`
//! en su carpeta de cachés) y ninguna más. Así que el ayudante, antes de cruzar, guarda cada una
//! de esas tres que tenía en una variable de paso, y pone `LOCALAPPDATA` si no estaba; ya dentro,
//! devuelve cada una a su valor, quita las que no tenía y quita las de paso. Solo código seguro y
//! sin tocar el disco: decide; aplicarlo es de quien llama.

use std::ffi::{OsStr, OsString};

/// Las variables que Windows cambia al crear un proceso de AppContainer (medido, ver arriba).
pub const VARIABLES_QUE_CAMBIA_WINDOWS: [&str; 3] = ["LOCALAPPDATA", "TEMP", "TMP"];
/// La que `CreateProcessW` necesita para crear el proceso del contenedor.
pub const VARIABLE_DE_LA_CARPETA_LOCAL: &str = "LOCALAPPDATA";
/// Lo que va delante del nombre de cada variable de paso.
pub const PREFIJO_DE_PASO: &str = "PROGRAMATOR_ORIGINAL_";

/// Si dos nombres de variable son la misma: en Windows no distinguen mayúsculas.
fn mismo_nombre(uno: &OsStr, otro: &str) -> bool {
    uno.to_str()
        .is_some_and(|uno| uno.eq_ignore_ascii_case(otro))
}

/// El valor de `nombre` en `variables`, si está.
fn valor<'a>(variables: &'a [(OsString, OsString)], nombre: &str) -> Option<&'a OsString> {
    variables
        .iter()
        .find(|(propio, _)| mismo_nombre(propio, nombre))
        .map(|(_, valor)| valor)
}

/// El entorno con que el ayudante crea el proceso del contenedor: el suyo, `propias`, más una
/// variable de paso por cada una de [`VARIABLES_QUE_CAMBIA_WINDOWS`] que tenga, y
/// `LOCALAPPDATA` con `carpeta_local` si no la tiene.
pub fn para_cruzar(
    propias: Vec<(OsString, OsString)>,
    carpeta_local: OsString,
) -> Vec<(OsString, OsString)> {
    let de_paso: Vec<_> = VARIABLES_QUE_CAMBIA_WINDOWS
        .iter()
        .filter_map(|nombre| {
            valor(&propias, nombre).map(|valor| {
                (
                    OsString::from(format!("{PREFIJO_DE_PASO}{nombre}")),
                    valor.clone(),
                )
            })
        })
        .collect();
    let falta_la_local = valor(&propias, VARIABLE_DE_LA_CARPETA_LOCAL).is_none();
    let mut cruzadas = propias;
    cruzadas.extend(de_paso);
    if falta_la_local {
        cruzadas.push((VARIABLE_DE_LA_CARPETA_LOCAL.into(), carpeta_local));
    }
    cruzadas
}

/// Lo que hay que cambiar en el entorno de dentro del contenedor para que la orden reciba el que
/// tenía el ayudante antes de cruzar.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Devolucion {
    /// Las que vuelven a su valor.
    pub poner: Vec<(OsString, OsString)>,
    /// Las que se quitan: las de paso y las que el ayudante no tenía.
    pub quitar: Vec<OsString>,
}

/// Cómo devolver el entorno de dentro del contenedor, `actuales`, al de antes de cruzar.
pub fn devolver(actuales: &[(OsString, OsString)]) -> Devolucion {
    let mut devolucion = Devolucion::default();
    for nombre in VARIABLES_QUE_CAMBIA_WINDOWS {
        let de_paso = format!("{PREFIJO_DE_PASO}{nombre}");
        match valor(actuales, &de_paso) {
            Some(original) => devolucion
                .poner
                .push((OsString::from(nombre), original.clone())),
            None => devolucion.quitar.push(OsString::from(nombre)),
        }
        devolucion.quitar.push(OsString::from(de_paso));
    }
    devolucion
}

/// Un bloque de entorno como lo pide `CreateProcessW` con `CREATE_UNICODE_ENVIRONMENT`: cada
/// `NOMBRE=valor` en UTF-16 terminado en cero, y un cero más al final.
pub fn bloque(variables: &[(OsString, OsString)]) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut bloque: Vec<u16> = Vec::new();
    for (nombre, valor) in variables {
        bloque.extend(nombre.encode_wide());
        bloque.push(u16::from(b'='));
        bloque.extend(valor.encode_wide());
        bloque.push(0);
    }
    if bloque.is_empty() {
        // Un bloque vacío también termina en dos ceros.
        bloque.push(0);
    }
    bloque.push(0);
    bloque
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pares(lista: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        lista
            .iter()
            .map(|(nombre, valor)| (OsString::from(nombre), OsString::from(valor)))
            .collect()
    }

    #[test]
    fn al_cruzar_se_guardan_las_que_cambia_windows_y_se_pone_la_local_si_falta() {
        let propias = pares(&[
            ("PATH", "C:\\w"),
            ("Temp", "C:\\t\\tmp"),
            ("TMP", "C:\\t\\tmp"),
        ]);

        let cruzadas = para_cruzar(propias.clone(), "C:\\U\\AppData\\Local".into());

        let mut esperadas = propias;
        esperadas.extend(pares(&[
            ("PROGRAMATOR_ORIGINAL_TEMP", "C:\\t\\tmp"),
            ("PROGRAMATOR_ORIGINAL_TMP", "C:\\t\\tmp"),
            ("LOCALAPPDATA", "C:\\U\\AppData\\Local"),
        ]));
        assert_eq!(cruzadas, esperadas);
    }

    #[test]
    fn si_ya_tiene_la_local_no_se_pone_otra_y_se_guarda() {
        let propias = pares(&[("LocalAppData", "C:\\mia")]);

        let cruzadas = para_cruzar(propias, "C:\\otra".into());

        assert_eq!(
            cruzadas,
            pares(&[
                ("LocalAppData", "C:\\mia"),
                ("PROGRAMATOR_ORIGINAL_LOCALAPPDATA", "C:\\mia")
            ])
        );
    }

    /// Dentro, Windows cambió las tres; vuelven las que había y se quitan las demás y las de paso.
    #[test]
    fn dentro_vuelven_las_que_habia_y_se_quitan_las_demas() {
        let dentro = pares(&[
            ("PATH", "C:\\w"),
            ("LOCALAPPDATA", "C:\\AC"),
            ("TEMP", "C:\\AC\\Temp"),
            ("TMP", "C:\\AC\\Temp"),
            ("PROGRAMATOR_ORIGINAL_TEMP", "C:\\t\\tmp"),
            ("PROGRAMATOR_ORIGINAL_TMP", "C:\\t\\tmp2"),
        ]);

        let devolucion = devolver(&dentro);

        assert_eq!(
            devolucion,
            Devolucion {
                poner: pares(&[("TEMP", "C:\\t\\tmp"), ("TMP", "C:\\t\\tmp2")]),
                quitar: [
                    "LOCALAPPDATA",
                    "PROGRAMATOR_ORIGINAL_LOCALAPPDATA",
                    "PROGRAMATOR_ORIGINAL_TEMP",
                    "PROGRAMATOR_ORIGINAL_TMP"
                ]
                .map(OsString::from)
                .to_vec(),
            }
        );
    }

    /// Cruzar y devolver deja el entorno de antes: lo que se pone y se quita, aplicado al de
    /// dentro, da el de fuera.
    #[test]
    fn cruzar_y_devolver_deja_el_entorno_de_antes() {
        let fuera = pares(&[("PATH", "C:\\w"), ("TEMP", "C:\\t")]);
        let mut dentro = para_cruzar(fuera.clone(), "C:\\L".into());
        for (nombre, valor) in dentro.iter_mut() {
            if VARIABLES_QUE_CAMBIA_WINDOWS
                .iter()
                .any(|v| mismo_nombre(nombre, v))
            {
                *valor = "C:\\AC".into();
            }
        }

        let devolucion = devolver(&dentro);
        dentro.retain(|(nombre, _)| !devolucion.quitar.contains(nombre));
        for (nombre, valor) in devolucion.poner {
            dentro.retain(|(propio, _)| *propio != nombre);
            dentro.push((nombre, valor));
        }

        let mut esperado = fuera;
        esperado.sort();
        dentro.sort();
        assert_eq!(dentro, esperado);
    }

    #[test]
    fn el_bloque_lleva_cada_variable_terminada_en_cero_y_un_cero_final() {
        let esperado: Vec<u16> = "A=1\0B=dos\0\0".encode_utf16().collect();
        assert_eq!(bloque(&pares(&[("A", "1"), ("B", "dos")])), esperado);
        assert_eq!(bloque(&[]), vec![0, 0]);
    }
}
