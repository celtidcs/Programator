//! Lo que un miembro de un workspace de cargo hereda de él, escrito en el manifiesto de la copia.
//!
//! La copia de `preparar:` es la raíz de su propio workspace ([`super::raiz_propia`]), así que los
//! campos que el miembro hereda del workspace de arriba ya no tienen de dónde salir y cargo se
//! niega a leer el manifiesto. Aquí se copian en la copia, nunca en el proyecto, con las reglas de
//! <https://doc.rust-lang.org/cargo/reference/workspaces.html>:
//! - `{clave}.workspace = true` en `[package]` toma el valor de `[workspace.package]`;
//!   «`license-file` and `readme` are relative to the workspace root», así que esas dos rutas se
//!   escriben desde la raíz del workspace;
//! - una dependencia con `workspace = true` toma la de `[workspace.dependencies]`; «`features`
//!   declared in this table are additive with the `features` from `[dependencies]`», y el miembro
//!   puede añadir `optional` y `default-features`; un `path` de allí es relativo a la raíz del
//!   workspace y se escribe desde ella;
//! - `[lints] workspace = true` toma `[workspace.lints]`.

use std::path::Path;
use toml_edit::{Array, DocumentMut, InlineTable, Item, TableLike, Value};

/// La clave con que un miembro pide heredar algo.
const CLAVE_WORKSPACE: &str = "workspace";
/// Las claves de `[package]` heredadas que son rutas relativas a la raíz del workspace.
const RUTAS_DEL_PAQUETE: [&str; 2] = ["license-file", "readme"];
/// Las tablas de dependencias de un manifiesto, en su raíz y en cada `[target.<plataforma>]`.
pub(super) const TABLAS_DE_DEPENDENCIAS: [&str; 3] =
    ["dependencies", "dev-dependencies", "build-dependencies"];
/// La clave de una dependencia que la trae por ruta.
pub(super) const CLAVE_PATH: &str = "path";
/// La clave de una dependencia con sus funcionalidades, que se suman.
const CLAVE_FEATURES: &str = "features";

/// El manifiesto `del_miembro` con lo que hereda de `del_workspace`, el de la raíz del workspace en
/// `raiz_del_workspace`, ya escrito en él. `None` si no hereda nada o si alguno no se puede leer:
/// entonces se deja como está y cargo dirá lo que le falte.
pub fn resolver(
    del_miembro: &str,
    del_workspace: &str,
    raiz_del_workspace: &Path,
) -> Option<String> {
    let mut miembro: DocumentMut = del_miembro.parse().ok()?;
    let workspace: DocumentMut = del_workspace.parse().ok()?;
    let seccion = workspace.get(CLAVE_WORKSPACE)?.as_table_like()?;
    let mut cambiado = false;

    if let Some(paquete) = miembro.get_mut("package").and_then(Item::as_table_like_mut) {
        let de_arriba = seccion.get("package").and_then(Item::as_table_like);
        cambiado |= heredar_del_paquete(paquete, de_arriba, raiz_del_workspace);
    }
    let dependencias = seccion.get("dependencies").and_then(Item::as_table_like);
    for tabla in TABLAS_DE_DEPENDENCIAS {
        if let Some(propias) = miembro.get_mut(tabla).and_then(Item::as_table_like_mut) {
            cambiado |= heredar_dependencias(propias, dependencias, raiz_del_workspace);
        }
    }
    if let Some(plataformas) = miembro.get_mut("target").and_then(Item::as_table_like_mut) {
        for (_, plataforma) in plataformas.iter_mut() {
            let Some(plataforma) = plataforma.as_table_like_mut() else {
                continue;
            };
            for tabla in TABLAS_DE_DEPENDENCIAS {
                if let Some(propias) = plataforma.get_mut(tabla).and_then(Item::as_table_like_mut) {
                    cambiado |= heredar_dependencias(propias, dependencias, raiz_del_workspace);
                }
            }
        }
    }
    if miembro
        .get("lints")
        .and_then(Item::as_table_like)
        .is_some_and(pide_heredar)
    {
        if let Some(lints) = seccion.get("lints") {
            miembro["lints"] = lints.clone();
            cambiado = true;
        }
    }
    cambiado.then(|| miembro.to_string())
}

/// Si `tabla` es la de algo que se hereda: `workspace = true`.
fn pide_heredar(tabla: &dyn TableLike) -> bool {
    tabla
        .get(CLAVE_WORKSPACE)
        .and_then(Item::as_bool)
        .unwrap_or(false)
}

/// Si `item` es `{clave}.workspace = true` o `{ workspace = true, ... }`.
fn hereda(item: &Item) -> bool {
    item.as_table_like().is_some_and(pide_heredar)
}

/// Pone en `paquete` los valores heredados de `de_arriba`. Dice si cambió algo.
fn heredar_del_paquete(
    paquete: &mut dyn TableLike,
    de_arriba: Option<&dyn TableLike>,
    raiz: &Path,
) -> bool {
    let Some(de_arriba) = de_arriba else {
        return false;
    };
    let heredadas: Vec<String> = paquete
        .iter()
        .filter(|(_, item)| hereda(item))
        .map(|(clave, _)| clave.to_string())
        .collect();
    let mut cambiado = false;
    for clave in heredadas {
        let Some(valor) = de_arriba.get(&clave).and_then(Item::as_value) else {
            continue;
        };
        let valor = if RUTAS_DEL_PAQUETE.contains(&clave.as_str()) {
            desde_la_raiz(valor, raiz)
        } else {
            valor.clone()
        };
        paquete.insert(&clave, Item::Value(valor.decorated("", "")));
        cambiado = true;
    }
    cambiado
}

/// Una ruta de texto relativa a `raiz`, escrita desde ella; lo demás, igual.
fn desde_la_raiz(valor: &Value, raiz: &Path) -> Value {
    match valor.as_str() {
        Some(ruta) => Value::from(raiz.join(ruta).to_string_lossy().into_owned()),
        None => valor.clone(),
    }
}

/// Pone en `propias` las dependencias heredadas de `del_workspace`. Dice si cambió algo.
fn heredar_dependencias(
    propias: &mut dyn TableLike,
    del_workspace: Option<&dyn TableLike>,
    raiz: &Path,
) -> bool {
    let Some(del_workspace) = del_workspace else {
        return false;
    };
    let heredadas: Vec<String> = propias
        .iter()
        .filter(|(_, item)| hereda(item))
        .map(|(nombre, _)| nombre.to_string())
        .collect();
    let mut cambiado = false;
    for nombre in heredadas {
        let (Some(base), Some(propia)) = (
            del_workspace.get(&nombre),
            propias.get(&nombre).and_then(Item::as_table_like),
        ) else {
            continue;
        };
        let Some(junta) = juntar(base, propia, raiz) else {
            continue;
        };
        propias.insert(&nombre, Item::Value(Value::InlineTable(junta)));
        cambiado = true;
    }
    cambiado
}

/// La dependencia de `[workspace.dependencies]` (`base`, una versión o una tabla) con lo que añade
/// el miembro (`propia`, sin su `workspace = true`): las funcionalidades se suman y lo demás del
/// miembro manda. Un `path` de la base se escribe desde `raiz`.
fn juntar(base: &Item, propia: &dyn TableLike, raiz: &Path) -> Option<InlineTable> {
    let mut junta = InlineTable::new();
    match base.as_value()? {
        Value::String(version) => {
            junta.insert("version", Value::from(version.value().as_str()));
        }
        Value::InlineTable(tabla) => {
            for (clave, valor) in tabla.iter() {
                junta.insert(clave, valor.clone().decorated("", ""));
            }
        }
        _ => return None,
    }
    if let Some(ruta) = junta.get(CLAVE_PATH).cloned() {
        junta.insert(CLAVE_PATH, desde_la_raiz(&ruta, raiz));
    }
    for (clave, item) in propia.iter() {
        if clave == CLAVE_WORKSPACE {
            continue;
        }
        let Some(valor) = item.as_value() else {
            continue;
        };
        if clave == CLAVE_FEATURES {
            let mut todas = junta
                .get(CLAVE_FEATURES)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_else(Array::new);
            for funcionalidad in valor.as_array().into_iter().flatten() {
                todas.push(funcionalidad.clone().decorated("", ""));
            }
            junta.insert(CLAVE_FEATURES, Value::Array(todas));
        } else {
            junta.insert(clave, valor.clone().decorated("", ""));
        }
    }
    junta.fmt();
    Some(junta)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const WORKSPACE: &str = r#"[workspace]
members = ["proy"]

[workspace.package]
version = "1.2.3"
edition = "2021"
license-file = "LICENCIA"

[workspace.dependencies]
uno = "1.0"
dos = { version = "2.0", features = ["a"], default-features = false }
tres = { path = "crates/tres" }

[workspace.lints.rust]
unsafe_code = "forbid"
"#;

    const MIEMBRO: &str = r#"[package]
name = "proy"
version.workspace = true
edition = { workspace = true }
license-file.workspace = true

[dependencies]
uno.workspace = true
dos = { workspace = true, features = ["b"], optional = true }
propia = "0.1"

[target.'cfg(unix)'.dev-dependencies]
tres = { workspace = true }

[lints]
workspace = true
"#;

    /// Cada campo heredado se escribe con su valor del workspace, las funcionalidades se suman, las
    /// rutas salen de la raíz del workspace y lo que no se hereda no cambia.
    #[test]
    fn lo_heredado_se_escribe_en_la_copia() {
        let raiz = Path::new("/arriba");
        let resuelto = resolver(MIEMBRO, WORKSPACE, raiz).unwrap();
        let tabla: toml::Table = resuelto.parse().unwrap();
        let paquete = tabla["package"].as_table().unwrap();
        assert_eq!(paquete["version"].as_str(), Some("1.2.3"));
        assert_eq!(paquete["edition"].as_str(), Some("2021"));
        assert_eq!(
            paquete["license-file"].as_str(),
            Some(raiz.join("LICENCIA").to_string_lossy().as_ref())
        );
        let dependencias = tabla["dependencies"].as_table().unwrap();
        assert_eq!(dependencias["uno"]["version"].as_str(), Some("1.0"));
        let dos = dependencias["dos"].as_table().unwrap();
        assert_eq!(dos["version"].as_str(), Some("2.0"));
        assert_eq!(dos["default-features"].as_bool(), Some(false));
        assert_eq!(dos["optional"].as_bool(), Some(true));
        let funcionalidades: Vec<&str> = dos["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_eq!(funcionalidades, ["a", "b"]);
        assert!(!dos.contains_key("workspace"));
        assert_eq!(dependencias["propia"].as_str(), Some("0.1"));
        let tres = &tabla["target"]["cfg(unix)"]["dev-dependencies"]["tres"];
        assert_eq!(
            tres["path"].as_str(),
            Some(raiz.join("crates/tres").to_string_lossy().as_ref())
        );
        assert_eq!(
            tabla["lints"]["rust"]["unsafe_code"].as_str(),
            Some("forbid")
        );
        assert!(!resuelto.contains("workspace = true"), "{resuelto}");
        assert!(!resuelto.contains(".workspace"), "{resuelto}");
    }

    /// Lo que no hereda nada, o no se puede leer, se deja como está.
    #[test]
    fn sin_herencia_no_se_toca() {
        let raiz = Path::new("/arriba");
        assert_eq!(resolver("[package]\nname = \"a\"\n", WORKSPACE, raiz), None);
        assert_eq!(resolver(MIEMBRO, "[package]\nname = \"b\"\n", raiz), None);
        assert_eq!(resolver("no es toml [", WORKSPACE, raiz), None);
    }
}
