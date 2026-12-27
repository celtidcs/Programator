//! La cuenta de las veces que una compilación descargada se vuelve a bajar porque le falta el
//! `llama-server`. Si algo se lo lleva cada vez, como un antivirus, bajarla otra vez en cada
//! arranque gastaría cientos de MB sin fin: a las [`VECES_QUE_SE_VUELVE_A_BAJAR`] se deja de hacer.
//! Vive en `motor-sin-ejecutable.toml`, en la carpeta de las herramientas.

use std::path::{Path, PathBuf};

use super::cuenta_en_disco;
use crate::error::Resultado;
use crate::motor::compilacion::NumeroDeCompilacion;

/// El nombre del fichero, en la carpeta de las herramientas.
pub const NOMBRE_DE_LAS_PERDIDAS: &str = "motor-sin-ejecutable.toml";

/// Cuántas veces se vuelve a bajar una compilación a la que le falta el `llama-server`. Las mismas
/// que se prueba una que no arranca ([`super::VECES_SIN_ARRANCAR_PARA_RECHAZAR`]), por lo mismo y
/// sin medirlo: una puede ser casual, y repetirlo sin fin no lo arregla.
pub const VECES_QUE_SE_VUELVE_A_BAJAR: u32 = 3;

fn ruta(carpeta: &Path) -> PathBuf {
    carpeta.join(NOMBRE_DE_LAS_PERDIDAS)
}

/// Las veces que se ha vuelto a bajar `numero`; la cuenta de otra compilación no vale.
pub fn veces(carpeta: &Path, numero: NumeroDeCompilacion) -> u32 {
    cuenta_en_disco::leer(&ruta(carpeta))
        .filter(|(compilacion, _)| *compilacion == numero)
        .map_or(0, |(_, veces)| veces)
}

/// Anota que se vuelve a bajar `numero` y devuelve cuántas van con esta.
///
/// Errores: los de escribir el fichero.
pub fn sumar(carpeta: &Path, numero: NumeroDeCompilacion) -> Resultado<u32> {
    let van = veces(carpeta, numero).saturating_add(1);
    guardar(carpeta, numero, van)?;
    Ok(van)
}

/// Quita la última que se sumó de `numero`: al final no se volvió a bajar.
///
/// Errores: los de escribir el fichero.
pub fn descontar(carpeta: &Path, numero: NumeroDeCompilacion) -> Resultado<()> {
    match veces(carpeta, numero).saturating_sub(1) {
        0 => olvidar(carpeta),
        van => guardar(carpeta, numero, van),
    }
}

fn guardar(carpeta: &Path, numero: NumeroDeCompilacion, van: u32) -> Resultado<()> {
    let explicacion = format!(
        "# Veces que se ha vuelto a descargar esta compilación del motor porque le faltaba el\n\
         # llama-server. La escribe Programator: a las {VECES_QUE_SE_VUELVE_A_BAJAR} deja de \
         descargarla; borra el fichero\n# para que lo intente otra vez.\n"
    );
    let texto = cuenta_en_disco::componer(&explicacion, numero, van);
    cuenta_en_disco::guardar(&ruta(carpeta), Some(texto))
}

/// Borra la cuenta: la compilación ya es el motor.
///
/// Errores: el de borrar el fichero.
pub fn olvidar(carpeta: &Path) -> Resultado<()> {
    cuenta_en_disco::guardar(&ruta(carpeta), None)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_suman_por_compilacion_y_se_olvidan() {
        let b = |texto| NumeroDeCompilacion::desde_texto(texto).unwrap();
        let carpeta = tempfile::tempdir().unwrap();
        assert_eq!(veces(carpeta.path(), b("b200")), 0);
        assert_eq!(sumar(carpeta.path(), b("b200")).unwrap(), 1);
        assert_eq!(sumar(carpeta.path(), b("b200")).unwrap(), 2);
        assert_eq!(veces(carpeta.path(), b("b200")), 2);
        assert_eq!(veces(carpeta.path(), b("b300")), 0);
        descontar(carpeta.path(), b("b200")).unwrap();
        assert_eq!(veces(carpeta.path(), b("b200")), 1);
        assert_eq!(sumar(carpeta.path(), b("b300")).unwrap(), 1);
        olvidar(carpeta.path()).unwrap();
        assert_eq!(veces(carpeta.path(), b("b300")), 0);
        assert!(!ruta(carpeta.path()).exists());
    }
}
