//! La copia de un proyecto que es miembro de un workspace de más arriba, convertida en la raíz de
//! su propio workspace.
//!
//! La copia de `preparar:` vive dentro del proyecto, en `.gestor/programator/preparacion/`, y cargo
//! busca el workspace subiendo de carpeta: «When inside a subdirectory within the workspace, Cargo
//! will automatically search the parent directories for a `Cargo.toml` file with a `[workspace]`
//! definition to determine which workspace to use»
//! (<https://doc.rust-lang.org/cargo/reference/workspaces.html>, «The `members` and `exclude`
//! fields»). Si el proyecto es miembro de un workspace de más arriba, cargo llega a ese workspace,
//! que no lista la copia, y se niega: «current package believes it's in a workspace when it's
//! not», ya en `cargo fetch` (medido en Linux y en Windows, 18/12/2026). El mismo error dice cómo
//! arreglarlo: «add an empty `[workspace]` table to the package's manifest». Con esa sección, el
//! paquete es la raíz de su workspace: «If the `[workspace]` section is added to a `Cargo.toml` that
//! already defines a `[package]`, the package is the _root package_ of the workspace» (la misma
//! página, «Root package»), y cargo ya no sube a buscar otro.
//!
//! Se añade solo a la copia, nunca al proyecto, y solo cuando hace falta: el `Cargo.toml` de la raíz
//! de la copia tiene `[package]` y no `[workspace]`, y alguno de encima tiene `[workspace]`. No se
//! añade si la propuesta es ese mismo `Cargo.toml`, porque entonces cambiaría lo que se enseña de
//! ella. Lo que un miembro hereda del workspace (`edition.workspace = true` y parecidos) se escribe
//! en el manifiesto de la copia con su valor ([`super::herencia`]), porque en su propio workspace
//! ya no tendría de dónde salir. Y sus dependencias por ruta hacia otros miembros se escriben
//! absolutas y se dejan leer a las órdenes aisladas ([`super::dependencias_por_ruta`]).

use std::path::{Path, PathBuf};

/// El manifiesto de cargo.
pub const MANIFIESTO: &str = "Cargo.toml";
/// Lo que se añade al manifiesto de la copia para que sea la raíz de su propio workspace.
pub const SECCION_DE_WORKSPACE: &str = "\n[workspace]\n";

/// La sección del manifiesto que hace de un paquete o de una carpeta un workspace.
const CLAVE_WORKSPACE: &str = "workspace";
/// La sección que define un paquete.
const CLAVE_PACKAGE: &str = "package";

/// Si `manifiesto` (el texto de un `Cargo.toml`) tiene la sección `clave` en su raíz. Uno que no se
/// puede leer como TOML no la tiene.
fn tiene_la_seccion(manifiesto: &str, clave: &str) -> bool {
    manifiesto
        .parse::<toml::Table>()
        .is_ok_and(|tabla| tabla.contains_key(clave))
}

/// Si a la copia, cuyo manifiesto de la raíz es `de_la_copia`, le hace falta su propia raíz de
/// workspace: es un paquete sin `[workspace]` y alguno de `de_arriba` (los manifiestos de las
/// carpetas que la contienen) lo tiene.
pub fn hace_falta(de_la_copia: &str, de_arriba: &[String]) -> bool {
    tiene_la_seccion(de_la_copia, CLAVE_PACKAGE)
        && !tiene_la_seccion(de_la_copia, CLAVE_WORKSPACE)
        && de_arriba
            .iter()
            .any(|manifiesto| tiene_la_seccion(manifiesto, CLAVE_WORKSPACE))
}

/// El manifiesto de la copia como raíz de su propio workspace: con lo que hereda del primero de
/// `de_arriba` (carpeta y manifiesto, de dentro afuera) que tiene `[workspace]`, que es el que
/// encontraría cargo, ya escrito, y con la sección de workspace al final.
fn como_raiz(de_la_copia: &str, de_arriba: &[(PathBuf, String)]) -> String {
    let resuelto = workspace_de(de_arriba)
        .and_then(|(carpeta, manifiesto)| {
            super::herencia::resolver(de_la_copia, manifiesto, carpeta)
        })
        .unwrap_or_else(|| de_la_copia.to_string());
    format!("{resuelto}{SECCION_DE_WORKSPACE}")
}

/// En qué quedó el manifiesto de la copia ([`dar_su_raiz`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ManifiestoDeLaCopia {
    /// Si se le añadió la sección de workspace.
    pub con_su_raiz: bool,
    /// Lo que las órdenes aisladas tienen que poder leer, solo leer, para que cargo encuentre las
    /// dependencias por ruta de fuera del proyecto ([`super::dependencias_por_ruta`]): sus
    /// carpetas y, si hay alguna, el manifiesto de la raíz del workspace, del que pueden heredar.
    pub para_leer: Vec<PathBuf>,
}

/// Prepara el manifiesto de la raíz de la `copia` del `proyecto`, si existe y la propuesta, ya en
/// la copia (`propuesta`), no es él:
/// - las rutas de sus dependencias que salen del proyecto se escriben absolutas;
/// - si hace falta ([`hace_falta`]), se le añade la sección de workspace, con lo que hereda;
/// - se dice qué dependencias de fuera del proyecto, dentro de su workspace, tienen que poder leer
///   las órdenes aisladas.
pub fn dar_su_raiz(
    copia: &Path,
    propuesta: &Path,
    proyecto: &Path,
) -> crate::error::Resultado<ManifiestoDeLaCopia> {
    let manifiesto = copia.join(MANIFIESTO);
    if propuesta == manifiesto || !manifiesto.is_file() {
        return Ok(ManifiestoDeLaCopia::default());
    }
    let leido = crate::ficheros::leer(&manifiesto)?;
    let reescrito = super::dependencias_por_ruta::con_rutas_de_fuera_absolutas(&leido, proyecto);
    let de_la_copia = reescrito.clone().unwrap_or(leido);
    let de_arriba: Vec<(PathBuf, String)> = copia
        .ancestors()
        .skip(1)
        .filter_map(|carpeta| {
            let texto = std::fs::read_to_string(carpeta.join(MANIFIESTO)).ok()?;
            Some((carpeta.to_path_buf(), texto))
        })
        .collect();
    let textos: Vec<String> = de_arriba.iter().map(|(_, texto)| texto.clone()).collect();
    let con_su_raiz = hace_falta(&de_la_copia, &textos);
    let final_de_la_copia = if con_su_raiz {
        como_raiz(&de_la_copia, &de_arriba)
    } else {
        de_la_copia
    };
    if con_su_raiz || reescrito.is_some() {
        crate::ficheros::escribir(&manifiesto, &final_de_la_copia)?;
    }
    let para_leer = workspace_de(&de_arriba)
        .map(|(raiz, del_workspace)| {
            let carpetas = super::dependencias_por_ruta::para_leer(
                &final_de_la_copia,
                proyecto,
                (raiz, del_workspace),
            );
            let manifiesto_de_arriba = (!carpetas.is_empty()).then(|| raiz.join(MANIFIESTO));
            carpetas.into_iter().chain(manifiesto_de_arriba).collect()
        })
        .unwrap_or_default();
    Ok(ManifiestoDeLaCopia {
        con_su_raiz,
        para_leer,
    })
}

/// El workspace que encontraría cargo desde la copia: el primero de `de_arriba` (carpeta y
/// manifiesto, de dentro afuera) con `[workspace]`.
fn workspace_de(de_arriba: &[(PathBuf, String)]) -> Option<(&Path, &str)> {
    de_arriba
        .iter()
        .find(|(_, manifiesto)| tiene_la_seccion(manifiesto, CLAVE_WORKSPACE))
        .map(|(carpeta, manifiesto)| (carpeta.as_path(), manifiesto.as_str()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const PAQUETE: &str = "[package]\nname = \"proy\"\nversion = \"0.1.0\"\n";
    const WORKSPACE: &str = "[workspace]\nmembers = [\"proy\"]\n";

    /// Solo un paquete sin workspace, con uno encima, necesita su raíz.
    #[test]
    fn solo_hace_falta_a_un_paquete_con_un_workspace_encima() {
        let arriba = vec![PAQUETE.to_string(), WORKSPACE.to_string()];
        assert!(hace_falta(PAQUETE, &arriba));
        assert!(!hace_falta(PAQUETE, &[PAQUETE.to_string()]));
        assert!(!hace_falta(PAQUETE, &[]));
        let con_workspace = format!("{PAQUETE}\n[workspace]\n");
        assert!(!hace_falta(&con_workspace, &arriba));
        assert!(!hace_falta(WORKSPACE, &arriba));
        assert!(!hace_falta("esto no es toml [", &arriba));
        // Una palabra «workspace» en un comentario o en otra sección no cuenta.
        let comentario = "# [workspace]\n[package]\nname = \"a\"\n".to_string();
        assert!(!hace_falta(PAQUETE, &[comentario]));
    }

    /// Dentro de un workspace de más arriba, la copia lleva su propia raíz; el proyecto no se
    /// toca; si la propuesta es el manifiesto, no se añade.
    #[test]
    fn la_copia_de_un_miembro_lleva_su_raiz_y_el_proyecto_no() {
        let carpeta = tempfile::tempdir().unwrap();
        let arriba = carpeta.path();
        std::fs::write(arriba.join(MANIFIESTO), WORKSPACE).unwrap();
        let proyecto = arriba.join("proy");
        let copia = proyecto.join(".gestor/programator/preparacion/x/proyecto");
        std::fs::create_dir_all(&copia).unwrap();
        std::fs::write(proyecto.join(MANIFIESTO), PAQUETE).unwrap();
        std::fs::write(copia.join(MANIFIESTO), PAQUETE).unwrap();

        assert!(
            !dar_su_raiz(&copia, &copia.join(MANIFIESTO), &copia)
                .unwrap()
                .con_su_raiz
        );
        assert_eq!(
            std::fs::read_to_string(copia.join(MANIFIESTO)).unwrap(),
            PAQUETE
        );
        assert!(
            dar_su_raiz(&copia, &copia.join("src/lib.rs"), &copia)
                .unwrap()
                .con_su_raiz
        );
        let nuevo = std::fs::read_to_string(copia.join(MANIFIESTO)).unwrap();
        assert_eq!(nuevo, format!("{PAQUETE}{SECCION_DE_WORKSPACE}"));
        assert!(nuevo.parse::<toml::Table>().is_ok());
        assert_eq!(
            std::fs::read_to_string(proyecto.join(MANIFIESTO)).unwrap(),
            PAQUETE
        );
        // Ya es raíz: otra vez no se añade.
        assert!(
            !dar_su_raiz(&copia, &copia.join("src/lib.rs"), &copia)
                .unwrap()
                .con_su_raiz
        );
    }

    /// Con cargo de verdad, la copia de un miembro que hereda del workspace de arriba su versión,
    /// su edición, sus lints y una dependencia por ruta se lee como paquete y resuelve esa
    /// dependencia.
    #[test]
    fn con_cargo_de_verdad_la_copia_de_un_miembro_que_hereda_se_lee() {
        let carpeta = tempfile::tempdir().unwrap();
        let arriba = carpeta.path();
        std::fs::write(
            arriba.join(MANIFIESTO),
            "[workspace]\nmembers = [\"proy\", \"tres\"]\n\n[workspace.package]\n\
             version = \"1.2.3\"\nedition = \"2021\"\n\n[workspace.dependencies]\n\
             tres = { path = \"tres\" }\n\n[workspace.lints.rust]\nunsafe_code = \"forbid\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(arriba.join("tres/src")).unwrap();
        std::fs::write(
            arriba.join("tres").join(MANIFIESTO),
            "[package]\nname = \"tres\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(arriba.join("tres/src/lib.rs"), "").unwrap();
        let miembro = "[package]\nname = \"proy\"\nversion.workspace = true\n\
                       edition.workspace = true\n\n[dependencies]\ntres.workspace = true\n\n\
                       [lints]\nworkspace = true\n";
        let copia = arriba.join("proy/.gestor/programator/preparacion/x/proyecto");
        std::fs::create_dir_all(copia.join("src")).unwrap();
        std::fs::write(copia.join(MANIFIESTO), miembro).unwrap();
        std::fs::write(copia.join("src/lib.rs"), "").unwrap();

        let hecho = dar_su_raiz(&copia, &copia.join("src/lib.rs"), &arriba.join("proy")).unwrap();
        assert!(hecho.con_su_raiz);
        assert_eq!(
            hecho.para_leer,
            [arriba.join("tres"), arriba.join(MANIFIESTO)],
            "la dependencia por ruta y el manifiesto del workspace, para leer"
        );
        let salida = std::process::Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--offline"])
            .current_dir(&copia)
            .output()
            .unwrap();
        let metadatos = String::from_utf8_lossy(&salida.stdout);
        assert!(
            salida.status.success(),
            "{}",
            String::from_utf8_lossy(&salida.stderr)
        );
        assert!(metadatos.contains("\"version\":\"1.2.3\""), "{metadatos}");
        assert!(metadatos.contains("\"name\":\"tres\""), "{metadatos}");
    }

    /// Con cargo de verdad, la copia de un miembro de un workspace de más arriba se lee como
    /// paquete: sin su raíz, cargo se niega. Necesita cargo, que no usa ni red ni GPU.
    #[test]
    fn con_cargo_de_verdad_la_copia_de_un_miembro_se_lee() {
        let carpeta = tempfile::tempdir().unwrap();
        let arriba = carpeta.path();
        std::fs::write(arriba.join(MANIFIESTO), WORKSPACE).unwrap();
        let copia = arriba.join("proy/.gestor/programator/preparacion/x/proyecto");
        std::fs::create_dir_all(copia.join("src")).unwrap();
        std::fs::create_dir_all(arriba.join("proy/src")).unwrap();
        std::fs::write(arriba.join("proy").join(MANIFIESTO), PAQUETE).unwrap();
        std::fs::write(arriba.join("proy/src/lib.rs"), "").unwrap();
        std::fs::write(copia.join(MANIFIESTO), PAQUETE).unwrap();
        std::fs::write(copia.join("src/lib.rs"), "").unwrap();
        let metadatos = || {
            std::process::Command::new("cargo")
                .args([
                    "metadata",
                    "--no-deps",
                    "--format-version",
                    "1",
                    "--offline",
                ])
                .current_dir(&copia)
                .output()
                .unwrap()
        };

        let sin_raiz = metadatos();
        assert!(!sin_raiz.status.success());
        assert!(String::from_utf8_lossy(&sin_raiz.stderr).contains("believes it's in a workspace"));

        assert!(
            dar_su_raiz(&copia, &copia.join("src/lib.rs"), &copia)
                .unwrap()
                .con_su_raiz
        );
        let con_raiz = metadatos();
        assert!(
            con_raiz.status.success(),
            "{}",
            String::from_utf8_lossy(&con_raiz.stderr)
        );
    }
}
