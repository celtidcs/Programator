//! Las compilaciones del motor que no pasaron la comprobación en este equipo, o de las que la
//! persona volvió con `--motor-anterior`: no se vuelven a descargar ni a adoptar. Viven en
//! `motor-rechazadas.toml`, en la carpeta de las herramientas.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::Resultado;
use crate::ficheros;
use crate::motor::compilacion::NumeroDeCompilacion;

/// El nombre del fichero, en la carpeta de las herramientas.
pub const NOMBRE_DE_LAS_RECHAZADAS: &str = "motor-rechazadas.toml";

#[derive(Debug, Deserialize)]
struct RechazadasCrudas {
    #[serde(default)]
    rechazadas: Vec<String>,
}

/// Las rechazadas que dice `texto`; las entradas que no son un número de compilación se dejan
/// fuera, y un texto que no se entiende no rechaza ninguna.
pub fn leer_texto(texto: &str) -> Vec<NumeroDeCompilacion> {
    toml::from_str::<RechazadasCrudas>(texto)
        .map(|crudas| {
            crudas
                .rechazadas
                .iter()
                .filter_map(|texto| NumeroDeCompilacion::desde_texto(texto))
                .collect()
        })
        .unwrap_or_default()
}

/// El texto del fichero con `rechazadas`.
pub fn componer(rechazadas: &[NumeroDeCompilacion]) -> String {
    let lista: Vec<String> = rechazadas
        .iter()
        .map(|numero| format!("\"{numero}\""))
        .collect();
    format!(
        "# Compilaciones del motor que no pasaron la comprobación en este equipo, o de las que se\n\
         # volvió a la anterior. Programator no las vuelve a probar; borra una para que lo haga.\n\
         rechazadas = [{}]\n",
        lista.join(", ")
    )
}

fn ruta(carpeta: &Path) -> PathBuf {
    carpeta.join(NOMBRE_DE_LAS_RECHAZADAS)
}

/// Las rechazadas anotadas en `carpeta`; ninguna si no hay fichero.
pub fn leer(carpeta: &Path) -> Vec<NumeroDeCompilacion> {
    std::fs::read_to_string(ruta(carpeta))
        .map(|texto| leer_texto(&texto))
        .unwrap_or_default()
}

/// Anota `numero` como rechazada en `carpeta`, si no lo estaba. Se escribe de una vez: si se corta,
/// siguen las que había; con el fichero a medias se olvidarían todas.
///
/// Errores: el de escribir el fichero, y entonces siguen las que había.
pub fn anotar(carpeta: &Path, numero: NumeroDeCompilacion) -> Resultado<()> {
    let mut rechazadas = leer(carpeta);
    if rechazadas.contains(&numero) {
        return Ok(());
    }
    rechazadas.push(numero);
    ficheros::escribir_de_una_vez(&ruta(carpeta), &componer(&rechazadas))
}

/// Quita `numero` de las rechazadas de `carpeta`, si estaba: la persona ha vuelto a ella.
///
/// Errores: los de [`anotar`].
pub fn quitar(carpeta: &Path, numero: NumeroDeCompilacion) -> Resultado<()> {
    let mut rechazadas = leer(carpeta);
    if !rechazadas.contains(&numero) {
        return Ok(());
    }
    rechazadas.retain(|rechazada| *rechazada != numero);
    ficheros::escribir_de_una_vez(&ruta(carpeta), &componer(&rechazadas))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    #[test]
    fn se_anotan_una_vez_y_se_leen() {
        let carpeta = tempfile::tempdir().unwrap();
        assert!(leer(carpeta.path()).is_empty());
        anotar(carpeta.path(), b("b2")).unwrap();
        anotar(carpeta.path(), b("b3")).unwrap();
        anotar(carpeta.path(), b("b2")).unwrap();
        assert_eq!(leer(carpeta.path()), vec![b("b2"), b("b3")]);
        quitar(carpeta.path(), b("b2")).unwrap();
        quitar(carpeta.path(), b("b9")).unwrap();
        assert_eq!(leer(carpeta.path()), vec![b("b3")]);
    }

    /// Se escriben de una vez: si no se puede (aquí, porque el nombre de su temporal es el de una
    /// carpeta), siguen las de antes; y bien escritas no dejan rastro.
    #[test]
    fn se_escriben_enteras_o_siguen_las_de_antes() {
        let carpeta = tempfile::tempdir().unwrap();
        let temporal = ficheros::ruta_del_temporal(&ruta(carpeta.path()));
        anotar(carpeta.path(), b("b2")).unwrap();
        assert!(!temporal.exists());
        std::fs::create_dir_all(temporal.join("dentro")).unwrap();
        assert!(anotar(carpeta.path(), b("b3")).is_err());
        assert!(quitar(carpeta.path(), b("b2")).is_err());
        assert_eq!(leer(carpeta.path()), vec![b("b2")]);
    }

    #[test]
    fn lo_que_no_se_entiende_no_rechaza_nada() {
        assert!(leer_texto("rechazadas = ").is_empty());
        assert_eq!(leer_texto("rechazadas = [\"b5\", \"x\"]"), vec![b("b5")]);
    }
}
