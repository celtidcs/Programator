//! Las dependencias por ruta (`path = ...`) de la copia que están fuera del proyecto, dentro de su
//! workspace: dónde están y qué pueden leer de ellas las órdenes aisladas.
//!
//! La copia vive dentro del proyecto, en otra carpeta, así que una ruta relativa que sale del
//! proyecto (`path = "../tres"`) ya no apunta a su sitio: se escribe absoluta en la copia, desde
//! la carpeta del proyecto ([`con_rutas_de_fuera_absolutas`]). Las que quedan dentro del proyecto
//! no cambian, porque esos ficheros también están en la copia.
//!
//! Las órdenes aisladas no leen nada del proyecto fuera de la copia, así que cargo no encontraría
//! un miembro hermano del workspace. [`para_leer`] dice qué carpetas se les pueden dejar leer: las
//! de esas dependencias, también las de las dependencias de ellas, solo dentro de la raíz del
//! workspace (nunca la raíz misma), sin enlaces por el camino y nunca el proyecto ni algo que lo
//! contenga o que esté dentro de él, donde están el canal y las demás copias.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use toml_edit::{DocumentMut, Item, TableLike, Value};

use super::herencia::{CLAVE_PATH, TABLAS_DE_DEPENDENCIAS};
use crate::ficheros::LecturaAcotada;

/// El manifiesto de un paquete de cargo.
const MANIFIESTO: &str = "Cargo.toml";
/// La clave con que una dependencia se hereda del workspace.
const CLAVE_WORKSPACE: &str = "workspace";
/// Cuántas carpetas de dependencias se miran como mucho, contando las de las dependencias. Un
/// workspace real tiene decenas de miembros; el tope solo para un manifiesto hecho para no acabar.
pub const DEPENDENCIAS_MAXIMAS: usize = 256;
/// Lo más que se lee de un manifiesto de una dependencia: 1 MiB, cien veces el de un paquete
/// grande, para que un fichero enorme no se lea entero.
const TOPE_DEL_MANIFIESTO: u64 = 1024 * 1024;
/// Los caracteres que [`crate::banco::comprobacion::local`] toma por una `{VARIABLE}` en las rutas de
/// `lectura_del_codigo`: una carpeta que los lleve no se concede, porque se leería otra.
const CARACTERES_DE_VARIABLE: [char; 2] = ['{', '}'];

/// La ruta sin `.` ni `..`, resueltos sin mirar el disco.
pub fn normalizar(ruta: &Path) -> PathBuf {
    let mut limpia = PathBuf::new();
    for tramo in ruta.components() {
        match tramo {
            Component::CurDir => {}
            Component::ParentDir => {
                limpia.pop();
            }
            otro => limpia.push(otro.as_os_str()),
        }
    }
    limpia
}

/// Cada tabla de dependencias de `manifiesto`: las de la raíz y las de cada `[target.<plataforma>]`.
fn tablas_de_dependencias(manifiesto: &mut DocumentMut) -> Vec<&mut dyn TableLike> {
    let mut tablas: Vec<&mut dyn TableLike> = Vec::new();
    let raiz = manifiesto.as_table_mut();
    let (plataformas, resto): (Vec<_>, Vec<_>) = raiz
        .iter_mut()
        .partition(|(clave, _)| clave.get() == "target");
    for (clave, item) in resto {
        if TABLAS_DE_DEPENDENCIAS.contains(&clave.get()) {
            if let Some(tabla) = item.as_table_like_mut() {
                tablas.push(tabla);
            }
        }
    }
    for (_, item) in plataformas {
        let Some(plataformas) = item.as_table_like_mut() else {
            continue;
        };
        for (_, plataforma) in plataformas.iter_mut() {
            let Some(plataforma) = plataforma.as_table_like_mut() else {
                continue;
            };
            for (clave, item) in plataforma.iter_mut() {
                if TABLAS_DE_DEPENDENCIAS.contains(&clave.get()) {
                    if let Some(tabla) = item.as_table_like_mut() {
                        tablas.push(tabla);
                    }
                }
            }
        }
    }
    tablas
}

/// El manifiesto con cada `path` relativo que, desde `proyecto`, sale de él escrito absoluto desde
/// `proyecto`. `None` si no hay ninguno o no se puede leer.
pub fn con_rutas_de_fuera_absolutas(manifiesto: &str, proyecto: &Path) -> Option<String> {
    let mut documento: DocumentMut = manifiesto.parse().ok()?;
    let mut cambiado = false;
    for tabla in tablas_de_dependencias(&mut documento) {
        for (_, dependencia) in tabla.iter_mut() {
            let Some(dependencia) = dependencia.as_table_like_mut() else {
                continue;
            };
            let Some(ruta) = dependencia.get(CLAVE_PATH).and_then(Item::as_str) else {
                continue;
            };
            let relativa = Path::new(ruta);
            // Con raíz, también una `/x` en Windows: no es relativa al proyecto.
            if relativa.has_root() {
                continue;
            }
            let resuelta = normalizar(&proyecto.join(relativa));
            if resuelta.starts_with(proyecto) {
                continue;
            }
            let valor = Value::from(resuelta.to_string_lossy().into_owned());
            dependencia.insert(CLAVE_PATH, Item::Value(valor));
            cambiado = true;
        }
    }
    cambiado.then(|| documento.to_string())
}

/// Lo que hace falta de una dependencia para seguir: su ruta y si se hereda del workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dependencia {
    /// `path = ...`, tal como viene.
    PorRuta(String),
    /// `{nombre}.workspace = true`.
    DelWorkspace(String),
}

/// Las dependencias por ruta y las heredadas de `manifiesto`, en todas sus tablas.
pub fn dependencias(manifiesto: &str) -> Vec<Dependencia> {
    let Ok(mut documento) = manifiesto.parse::<DocumentMut>() else {
        return Vec::new();
    };
    let mut halladas = Vec::new();
    for tabla in tablas_de_dependencias(&mut documento) {
        for (nombre, dependencia) in tabla.iter() {
            let Some(dependencia) = dependencia.as_table_like() else {
                continue;
            };
            if let Some(ruta) = dependencia.get(CLAVE_PATH).and_then(Item::as_str) {
                halladas.push(Dependencia::PorRuta(ruta.to_string()));
            } else if dependencia
                .get(CLAVE_WORKSPACE)
                .and_then(Item::as_bool)
                .unwrap_or(false)
            {
                halladas.push(Dependencia::DelWorkspace(nombre.to_string()));
            }
        }
    }
    halladas
}

/// Las rutas de `[workspace.dependencies]` de la raíz del workspace, por nombre, escritas desde
/// `raiz`.
pub fn rutas_del_workspace(manifiesto: &str, raiz: &Path) -> BTreeMap<String, PathBuf> {
    let Ok(documento) = manifiesto.parse::<DocumentMut>() else {
        return BTreeMap::new();
    };
    let Some(tabla) = documento
        .get(CLAVE_WORKSPACE)
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Item::as_table_like)
    else {
        return BTreeMap::new();
    };
    tabla
        .iter()
        .filter_map(|(nombre, dependencia)| {
            let ruta = dependencia.as_table_like()?.get(CLAVE_PATH)?.as_str()?;
            Some((nombre.to_string(), normalizar(&raiz.join(ruta))))
        })
        .collect()
}

/// Si `carpeta` se puede dejar leer: dentro de la raíz del `workspace` y no ella; ni es el
/// `proyecto`, ni lo contiene, ni está dentro de él; y no lleva caracteres de variable.
pub fn se_puede_leer(carpeta: &Path, workspace: &Path, proyecto: &Path) -> bool {
    carpeta != workspace
        && carpeta.starts_with(workspace)
        && !carpeta.starts_with(proyecto)
        && !proyecto.starts_with(carpeta)
        && !carpeta.to_string_lossy().contains(CARACTERES_DE_VARIABLE)
}

/// Si ningún tramo entre la raíz del `workspace` (sin contarla) y `carpeta`, ella incluida, es
/// un enlace o algo que no es una carpeta. Un enlace podría llevar la concesión fuera del
/// workspace.
fn sin_enlaces(carpeta: &Path, workspace: &Path) -> bool {
    let Ok(resto) = carpeta.strip_prefix(workspace) else {
        return false;
    };
    let mut camino = workspace.to_path_buf();
    for tramo in resto.components() {
        camino.push(tramo);
        match std::fs::symlink_metadata(&camino) {
            Ok(datos) if datos.is_dir() => {}
            _ => return false,
        }
    }
    true
}

/// Las carpetas de las dependencias por ruta que las órdenes aisladas de la copia pueden leer, a
/// partir del manifiesto de la copia (`de_la_copia`, con las rutas de fuera ya absolutas), y la
/// raíz del workspace (`workspace`, la carpeta, y su manifiesto) del `proyecto`. Una dependencia
/// que no se puede leer ([`se_puede_leer`]) o con un enlace por el camino no se da, ni se siguen
/// las suyas; cargo dirá lo que falte.
pub fn para_leer(
    de_la_copia: &str,
    proyecto: &Path,
    (workspace, del_workspace): (&Path, &str),
) -> Vec<PathBuf> {
    let del_workspace = rutas_del_workspace(del_workspace, workspace);
    let resolver = |dependencia: &Dependencia, desde: &Path| match dependencia {
        Dependencia::PorRuta(ruta) => Some(normalizar(&desde.join(ruta))),
        Dependencia::DelWorkspace(nombre) => del_workspace.get(nombre).cloned(),
    };
    let mut pendientes: Vec<PathBuf> = dependencias(de_la_copia)
        .iter()
        .filter_map(|dependencia| match dependencia {
            // Las relativas de la copia están dentro del proyecto, y por tanto en la copia.
            Dependencia::PorRuta(ruta) if !Path::new(ruta).has_root() => None,
            otra => resolver(otra, proyecto),
        })
        .collect();
    let mut dadas: Vec<PathBuf> = Vec::new();
    while let Some(carpeta) = pendientes.pop() {
        if dadas.len() >= DEPENDENCIAS_MAXIMAS || dadas.contains(&carpeta) {
            continue;
        }
        if !se_puede_leer(&carpeta, workspace, proyecto) || !sin_enlaces(&carpeta, workspace) {
            continue;
        }
        let manifiesto = carpeta.join(MANIFIESTO);
        let texto = match crate::ficheros::leer_sin_seguir_enlaces(&manifiesto, TOPE_DEL_MANIFIESTO)
        {
            Ok(LecturaAcotada::Texto(texto)) => texto,
            _ => String::new(),
        };
        pendientes.extend(
            dependencias(&texto)
                .iter()
                .filter_map(|dependencia| resolver(dependencia, &carpeta)),
        );
        dadas.push(carpeta);
    }
    dadas.sort();
    dadas
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn normalizar_quita_los_puntos() {
        assert_eq!(
            normalizar(Path::new("/a/b/../c/./d")),
            PathBuf::from("/a/c/d")
        );
    }

    /// Solo la ruta que sale del proyecto se escribe absoluta; la de dentro y las absolutas, no.
    #[test]
    fn las_rutas_de_fuera_se_escriben_absolutas() {
        let proyecto = Path::new("/ws/proy");
        let manifiesto = "[package]\nname = \"proy\"\n\n[dependencies]\n\
                          tres = { path = \"../tres\" }\ndentro = { path = \"crates/d\" }\n\
                          abs = { path = \"/otra\" }\n\n[target.'cfg(unix)'.dev-dependencies]\n\
                          cuatro = { path = \"../cuatro\", version = \"1\" }\n";
        let nuevo = con_rutas_de_fuera_absolutas(manifiesto, proyecto).unwrap();
        let tabla: toml::Table = nuevo.parse().unwrap();
        let deps = tabla["dependencies"].as_table().unwrap();
        assert_eq!(
            deps["tres"]["path"].as_str(),
            Some(normalizar(Path::new("/ws/tres")).to_string_lossy().as_ref())
        );
        assert_eq!(deps["dentro"]["path"].as_str(), Some("crates/d"));
        assert_eq!(deps["abs"]["path"].as_str(), Some("/otra"));
        let cuatro = &tabla["target"]["cfg(unix)"]["dev-dependencies"]["cuatro"];
        assert_eq!(
            cuatro["path"].as_str(),
            Some(
                normalizar(Path::new("/ws/cuatro"))
                    .to_string_lossy()
                    .as_ref()
            )
        );
        assert_eq!(cuatro["version"].as_str(), Some("1"));
        assert_eq!(
            con_rutas_de_fuera_absolutas("[dependencies]\na = \"1\"\n", proyecto),
            None
        );
    }

    /// Nunca la raíz del workspace, ni fuera de ella, ni el proyecto, ni lo que lo contiene o está
    /// dentro de él.
    #[test]
    fn solo_se_lee_lo_de_dentro_del_workspace_y_fuera_del_proyecto() {
        let ws = Path::new("/ws");
        let proy = Path::new("/ws/proy");
        assert!(se_puede_leer(Path::new("/ws/tres"), ws, proy));
        assert!(se_puede_leer(Path::new("/ws/crates/tres"), ws, proy));
        assert!(!se_puede_leer(ws, ws, proy));
        assert!(!se_puede_leer(Path::new("/otra"), ws, proy));
        assert!(!se_puede_leer(proy, ws, proy));
        assert!(!se_puede_leer(Path::new("/ws/proy/sub"), ws, proy));
        assert!(!se_puede_leer(Path::new("/ws/a/{HOME}"), ws, proy));
        let hondo = Path::new("/ws/grupo/proy");
        assert!(!se_puede_leer(Path::new("/ws/grupo"), ws, hondo));
    }

    /// Con carpetas de verdad: la dependencia y la de ella se dan; un miembro que no es
    /// dependencia, uno fuera del workspace y uno tras un enlace, no.
    #[test]
    fn para_leer_sigue_las_dependencias_sin_salir_ni_seguir_enlaces() {
        let raiz = tempfile::tempdir().unwrap();
        let ws = raiz.path().join("ws");
        let proy = ws.join("proy");
        for carpeta in ["proy", "tres", "cuatro", "otro", "comun"] {
            std::fs::create_dir_all(ws.join(carpeta)).unwrap();
        }
        let fuera = raiz.path().join("fuera");
        std::fs::create_dir_all(&fuera).unwrap();
        std::fs::write(
            ws.join("tres").join(MANIFIESTO),
            "[dependencies]\ncuatro = { path = \"../cuatro\" }\nfuera = { path = \"../../fuera\" }\n\
             comun.workspace = true\n",
        )
        .unwrap();
        let del_workspace = "[workspace]\nmembers = []\n[workspace.dependencies]\n\
                             comun = { path = \"comun\" }\n";
        let de_la_copia = format!(
            "[dependencies]\ntres = {{ path = {:?} }}\nenlace = {{ path = {:?} }}\n\
             interna = {{ path = \"crates/x\" }}\n",
            ws.join("tres").display().to_string(),
            ws.join("enlace").display().to_string(),
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(&fuera, ws.join("enlace")).unwrap();

        let dadas = para_leer(&de_la_copia, &proy, (&ws, del_workspace));

        let mut esperadas = vec![ws.join("comun"), ws.join("cuatro"), ws.join("tres")];
        esperadas.sort();
        assert_eq!(dadas, esperadas);
    }

    /// Una dependencia por ruta absoluta a la raíz del workspace, al proyecto o a algo dentro de
    /// él no se da: con la raíz, las órdenes leerían todo el workspace, canal incluido.
    #[test]
    fn para_leer_no_da_la_raiz_del_workspace_ni_el_proyecto() {
        let raiz = tempfile::tempdir().unwrap();
        let ws = raiz.path().join("ws");
        let proy = ws.join("proy");
        std::fs::create_dir_all(proy.join("sub")).unwrap();
        std::fs::create_dir_all(ws.join("tres")).unwrap();
        let de_la_copia = format!(
            "[dependencies]\nraiz = {{ path = {:?} }}\npropio = {{ path = {:?} }}\n\
             dentro = {{ path = {:?} }}\ntres = {{ path = {:?} }}\n",
            ws.display().to_string(),
            proy.display().to_string(),
            proy.join("sub").display().to_string(),
            ws.join("tres").display().to_string(),
        );

        let dadas = para_leer(&de_la_copia, &proy, (&ws, "[workspace]\n"));

        assert_eq!(dadas, [ws.join("tres")]);
    }

    /// Con más dependencias que [`DEPENDENCIAS_MAXIMAS`], se dan solo esas.
    #[test]
    fn para_leer_no_pasa_del_maximo_de_dependencias() {
        let raiz = tempfile::tempdir().unwrap();
        let ws = raiz.path().join("ws");
        let proy = ws.join("proy");
        std::fs::create_dir_all(&proy).unwrap();
        let mut de_la_copia = String::from("[dependencies]\n");
        for numero in 0..DEPENDENCIAS_MAXIMAS + 10 {
            let carpeta = ws.join(format!("d{numero}"));
            std::fs::create_dir_all(&carpeta).unwrap();
            de_la_copia.push_str(&format!(
                "d{numero} = {{ path = {:?} }}\n",
                carpeta.display().to_string()
            ));
        }

        let dadas = para_leer(&de_la_copia, &proy, (&ws, "[workspace]\n"));

        assert_eq!(dadas.len(), DEPENDENCIAS_MAXIMAS);
    }

    /// Las dependencias se leen de todas las tablas, con su forma.
    #[test]
    fn las_dependencias_salen_de_todas_las_tablas() {
        let manifiesto = "[dependencies]\na = { path = \"../a\" }\nb.workspace = true\nc = \"1\"\n\
                          [build-dependencies]\nd = { path = \"../d\" }\n";
        assert_eq!(
            dependencias(manifiesto),
            [
                Dependencia::PorRuta("../a".into()),
                Dependencia::DelWorkspace("b".into()),
                Dependencia::PorRuta("../d".into()),
            ]
        );
    }
}
