//! La cuenta de las comprobaciones seguidas en que la compilación descargada no arrancó al
//! adoptarla (ver [`super::VECES_SIN_ARRANCAR_PARA_RECHAZAR`]). Vive en `motor-sin-arrancar.toml`,
//! en la carpeta de las herramientas, junto a la descarga pendiente. Lo escribe Programator, nunca
//! el modelo, y es de la instalación, no de un motor: no se mueve al cambiarlo.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::SinArrancar;
use crate::error::Resultado;
use crate::ficheros;
use crate::motor::compilacion::NumeroDeCompilacion;

/// El nombre del fichero, en la carpeta de las herramientas.
pub const NOMBRE_DE_LA_CUENTA: &str = "motor-sin-arrancar.toml";

#[derive(Debug, Deserialize)]
struct CuentaCruda {
    compilacion: String,
    veces: u32,
}

/// La cuenta que dice `texto`; `None` si no se entiende, que es como no tener ninguna: a lo sumo
/// se vuelve a empezar a contar.
pub fn leer_texto(texto: &str) -> Option<SinArrancar> {
    let cruda = toml::from_str::<CuentaCruda>(texto).ok()?;
    Some(SinArrancar {
        compilacion: NumeroDeCompilacion::desde_texto(&cruda.compilacion)?,
        veces: cruda.veces,
    })
}

/// El texto del fichero con `cuenta`.
pub fn componer(cuenta: SinArrancar) -> String {
    format!(
        "# Comprobaciones seguidas en que la compilación descargada del motor no arrancó. La\n\
         # escribe Programator: a las {} la rechaza; borra el fichero para empezar de cero.\n\
         compilacion = \"{}\"\n\
         veces = {}\n",
        super::VECES_SIN_ARRANCAR_PARA_RECHAZAR,
        cuenta.compilacion,
        cuenta.veces
    )
}

fn ruta(carpeta: &Path) -> PathBuf {
    carpeta.join(NOMBRE_DE_LA_CUENTA)
}

/// La cuenta guardada en `carpeta`; `None` si no hay fichero o no se entiende.
pub fn leer(carpeta: &Path) -> Option<SinArrancar> {
    std::fs::read_to_string(ruta(carpeta))
        .ok()
        .and_then(|texto| leer_texto(&texto))
}

/// Guarda `cuenta` en `carpeta`, o borra el fichero si es `None`.
///
/// Errores: los de escribir o borrar el fichero, con su ruta.
pub fn guardar(carpeta: &Path, cuenta: Option<SinArrancar>) -> Resultado<()> {
    match cuenta {
        Some(cuenta) => ficheros::escribir(&ruta(carpeta), &componer(cuenta)),
        None => ficheros::borrar_fichero_si_existe(&ruta(carpeta)),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dos_de_la_b200() -> SinArrancar {
        SinArrancar {
            compilacion: NumeroDeCompilacion::desde_texto("b200").unwrap(),
            veces: 2,
        }
    }

    #[test]
    fn se_guarda_se_lee_y_se_borra() {
        let carpeta = tempfile::tempdir().unwrap();
        assert_eq!(leer(carpeta.path()), None);
        guardar(carpeta.path(), Some(dos_de_la_b200())).unwrap();
        assert_eq!(leer(carpeta.path()), Some(dos_de_la_b200()));
        guardar(carpeta.path(), None).unwrap();
        assert_eq!(leer(carpeta.path()), None);
        assert!(!carpeta.path().join(NOMBRE_DE_LA_CUENTA).exists());
        // Borrar sin fichero no es un error.
        guardar(carpeta.path(), None).unwrap();
    }

    #[test]
    fn lo_que_no_se_entiende_no_cuenta() {
        assert_eq!(leer_texto("compilacion = \"b200\"\n"), None);
        assert_eq!(leer_texto("compilacion = \"x\"\nveces = 2\n"), None);
        assert_eq!(leer_texto("veces = "), None);
        assert_eq!(
            leer_texto(&componer(dos_de_la_b200())),
            Some(dos_de_la_b200())
        );
    }
}
