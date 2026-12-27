//! Los ficheros de las carpetas que contienen a la de una orden que el código del modelo necesita
//! leer aunque no pueda leer esas carpetas.
//!
//! Cargo busca su configuración y su workspace subiendo de carpeta en carpeta. De la configuración:
//! «It looks for configuration files in the current directory and all parent directories», y
//! también «Cargo also reads config files without the `.toml` extension, such as `.cargo/config`»
//! (<https://doc.rust-lang.org/cargo/reference/config.html>, «Hierarchical structure»). Del
//! workspace: «Cargo will automatically search the parent directories for a `Cargo.toml` file with
//! a `[workspace]` definition to determine which workspace to use»
//! (<https://doc.rust-lang.org/cargo/reference/workspaces.html>, «The `members` and `exclude` fields»). La
//! copia de `preparar:` vive dentro del proyecto, y sin poder leer el `Cargo.toml` del proyecto ni
//! los `.cargo/config.toml` de encima, cargo no arranca. Se concede leer esos ficheros concretos,
//! solo si existen, y nada más de esas carpetas.

use std::path::{Path, PathBuf};

/// Las rutas de los ficheros `nombres` (relativos, como `.cargo/config.toml`) en cada carpeta que
/// contiene a `carpeta`, sin ella, de la más honda a la raíz. No mira el disco.
pub fn candidatos(carpeta: &Path, nombres: &[String]) -> Vec<PathBuf> {
    carpeta
        .ancestors()
        .skip(1)
        .flat_map(|antepasado| nombres.iter().map(move |nombre| antepasado.join(nombre)))
        .collect()
}

/// De `candidatos`, los que son ficheros en el disco: una carpeta con ese nombre no se concede.
pub fn los_que_existen(candidatos: Vec<PathBuf>) -> Vec<PathBuf> {
    candidatos
        .into_iter()
        .filter(|ruta| ruta.is_file())
        .collect()
}

/// Los ficheros `nombres` que existen en las carpetas que contienen a `carpeta`.
pub fn ficheros(carpeta: &Path, nombres: &[String]) -> Vec<PathBuf> {
    los_que_existen(candidatos(carpeta, nombres))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nombres() -> Vec<String> {
        vec!["Cargo.toml".into(), ".cargo/config.toml".into()]
    }

    /// Cada antepasado con cada nombre, de la carpeta más honda a la raíz, y nunca la carpeta de la
    /// orden, que ya se puede escribir.
    #[test]
    fn los_candidatos_son_cada_nombre_en_cada_antepasado() {
        let carpeta = Path::new("/p/.gestor/copia");
        assert_eq!(
            candidatos(carpeta, &nombres()),
            [
                "/p/.gestor/Cargo.toml",
                "/p/.gestor/.cargo/config.toml",
                "/p/Cargo.toml",
                "/p/.cargo/config.toml",
                "/Cargo.toml",
                "/.cargo/config.toml",
            ]
            .map(PathBuf::from)
        );
        assert!(candidatos(Path::new("/"), &nombres()).is_empty());
        assert!(candidatos(carpeta, &[]).is_empty());
    }

    /// Solo quedan los ficheros que existen; una carpeta con el nombre de uno, no.
    #[test]
    fn solo_se_conceden_los_ficheros_que_existen() {
        let proyecto = tempfile::tempdir().unwrap();
        let copia = proyecto.path().join("a").join("copia");
        std::fs::create_dir_all(&copia).unwrap();
        std::fs::write(proyecto.path().join("Cargo.toml"), "").unwrap();
        std::fs::create_dir_all(proyecto.path().join("a").join("Cargo.toml")).unwrap();
        std::fs::create_dir_all(proyecto.path().join(".cargo")).unwrap();
        std::fs::write(proyecto.path().join(".cargo").join("config.toml"), "").unwrap();
        std::fs::write(copia.join("Cargo.toml"), "").unwrap();

        let concedidos = ficheros(&copia, &nombres());

        assert!(concedidos.contains(&proyecto.path().join("Cargo.toml")));
        assert!(concedidos.contains(&proyecto.path().join(".cargo").join("config.toml")));
        assert!(!concedidos.contains(&proyecto.path().join("a").join("Cargo.toml")));
        assert!(!concedidos.contains(&copia.join("Cargo.toml")));
        assert!(concedidos.iter().all(|ruta| ruta.is_file()));
    }
}
