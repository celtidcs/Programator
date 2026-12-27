//! El enlazador de MSVC para el código aislado en el AppContainer de Windows.
//!
//! **Por qué.** rustc busca `link.exe` con `find_msvc_tools::find_tool`, y le pone al enlazador el
//! entorno que devuelve: «`let msvc_tool = find_msvc_tools::find_tool(sess.target.arch.desc(),
//! "link.exe");`» y, para cada variable de esa herramienta, «`cmd.env(k, v);`» (salvo `PATH`, que
//! añade a la suya), en `compiler/rustc_codegen_ssa/src/back/linker.rs`,
//! <https://github.com/rust-lang/rust/blob/master/compiler/rustc_codegen_ssa/src/back/linker.rs>.
//! `find_tool` encuentra Visual Studio por su configuración de instalación, en las carpetas de
//! `C:\ProgramData\Microsoft\VisualStudio`, que un usuario sin administrador no puede abrir al
//! AppContainer: dentro no encuentra nada y cargo falla con «linker `link.exe` not found».
//!
//! **Qué se hace.** Programator, fuera del contenedor, pregunta lo mismo a la misma biblioteca, y
//! le pasa a la orden aislada el entorno de una consola de desarrollador de Visual Studio: las
//! carpetas de las herramientas delante de `PATH`, `LIB` e `INCLUDE`, y `VCINSTALLDIR`. Con
//! `VCINSTALLDIR`, `find_tool` toma la herramienta de `PATH` sin buscar la instalación: «`VCINSTALLDIR`
//! is set from vcvarsall.bat (developer command prompt)» y, si está, «Fallback to simply using
//! the current environment» (`find_msvc_environment`, `src/find_tools.rs` de find-msvc-tools
//! 0.1.12, <https://github.com/rust-lang/cc-rs/tree/main/find-msvc-tools>). El enlazador lee
//! entonces las bibliotecas de `LIB`. Las carpetas de Visual Studio y del SDK de Windows están en
//! Program Files, que el AppContainer puede leer.
//!
//! Si la orden ya trae `VCINSTALLDIR` (se lanzó Programator desde una consola de desarrollador),
//! no se toca nada.

use std::path::Path;

/// La variable que deja una consola de desarrollador de Visual Studio y que hace que
/// `find_msvc_tools::find_tool` busque las herramientas en `PATH`.
pub const VARIABLE_DE_LA_CONSOLA_DE_VS: &str = "VCINSTALLDIR";
/// La variable de las carpetas de los programas.
pub const VARIABLE_PATH: &str = "PATH";
/// Las variables de listas de carpetas que el entorno de la herramienta trae además de `PATH`: las
/// bibliotecas del enlazador y las cabeceras del compilador de C (las tres que añade
/// `MsvcTool::into_tool` de find-msvc-tools 0.1.12).
pub const VARIABLES_DE_CARPETAS: [&str; 2] = ["LIB", "INCLUDE"];
/// El separador de las listas de carpetas en Windows.
pub const SEPARADOR_DE_CARPETAS: char = ';';
/// Cuántas carpetas hay entre `link.exe` y la carpeta `VC` de Visual Studio:
/// `VC\Tools\MSVC\<versión>\bin\Host<arquitectura>\<arquitectura>\link.exe`.
const NIVELES_HASTA_VC: usize = 7;
/// El nombre de la carpeta que `VCINSTALLDIR` señala en una consola de desarrollador.
const CARPETA_VC: &str = "VC";

/// Lo que necesita una orden aislada para enlazar con MSVC, medido fuera del contenedor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntornoDelEnlazador {
    /// El valor de `VCINSTALLDIR`.
    pub carpeta_vc: String,
    /// Las carpetas que van delante de `PATH`.
    pub path: Vec<String>,
    /// Las carpetas que van delante de cada variable de [`VARIABLES_DE_CARPETAS`].
    pub carpetas: Vec<(String, Vec<String>)>,
}

impl EntornoDelEnlazador {
    /// El de `link.exe`, en `enlazador`, con las carpetas de cada variable de `variables`, sin las
    /// vacías ni las repetidas: `find_msvc_tools` devuelve la de `link.exe` dos veces y una vacía al
    /// final de `PATH`, `LIB` e `INCLUDE` (medido en una máquina Windows de pruebas con Build Tools
    /// 2022, 18/12/2026). Sin carpetas en `PATH`, ninguno: la orden no lo encontraría.
    pub fn nuevo(enlazador: &Path, variables: &[(String, Vec<String>)]) -> Option<Self> {
        let carpetas_de = |nombre: &str| {
            variables
                .iter()
                .find(|(variable, _)| variable.eq_ignore_ascii_case(nombre))
                .map(|(_, carpetas)| sin_vacias_ni_repetidas(carpetas.iter().map(String::as_str)))
                .unwrap_or_default()
        };
        let path = carpetas_de(VARIABLE_PATH);
        if path.is_empty() {
            return None;
        }
        let carpeta_vc = enlazador
            .ancestors()
            .nth(NIVELES_HASTA_VC)
            .filter(|carpeta| {
                carpeta
                    .file_name()
                    .is_some_and(|nombre| nombre == CARPETA_VC)
            })
            .or_else(|| enlazador.parent())?;
        Some(Self {
            carpeta_vc: carpeta_vc.display().to_string(),
            path,
            carpetas: VARIABLES_DE_CARPETAS
                .iter()
                .map(|nombre| (nombre.to_string(), carpetas_de(nombre)))
                .filter(|(_, carpetas)| !carpetas.is_empty())
                .collect(),
        })
    }
}

/// `entorno` con lo de `enlazador`: sus carpetas delante de las de `PATH` y de cada variable de
/// carpetas (sin repetir las que ya estaban), y `VCINSTALLDIR`. Si `entorno` ya trae
/// `VCINSTALLDIR`, tal cual. Los nombres de las variables no distinguen mayúsculas, como en
/// Windows.
pub fn con_el_enlazador(
    entorno: &[(String, String)],
    enlazador: &EntornoDelEnlazador,
) -> Vec<(String, String)> {
    let es = |clave: &str, nombre: &str| clave.eq_ignore_ascii_case(nombre);
    if entorno
        .iter()
        .any(|(clave, _)| es(clave, VARIABLE_DE_LA_CONSOLA_DE_VS))
    {
        return entorno.to_vec();
    }
    let mut con = entorno.to_vec();
    let listas = std::iter::once((VARIABLE_PATH.to_string(), enlazador.path.clone()))
        .chain(enlazador.carpetas.iter().cloned());
    for (nombre, delante) in listas {
        match con.iter_mut().find(|(clave, _)| es(clave, &nombre)) {
            Some((_, valor)) => *valor = delante_de(&delante, valor),
            None => con.push((nombre, delante_de(&delante, ""))),
        }
    }
    con.push((
        VARIABLE_DE_LA_CONSOLA_DE_VS.to_string(),
        enlazador.carpeta_vc.clone(),
    ));
    con
}

/// La lista `valor` con las carpetas de `delante` primero, salvo las que ya tenía, que se quedan
/// en su sitio; sin entradas vacías ni repetidas, de `delante` ni de `valor`: una vacía no nombra
/// ninguna carpeta (si alguien la toma como la actual no se ha medido).
fn delante_de(delante: &[String], valor: &str) -> String {
    let ya: Vec<&str> = valor.split(SEPARADOR_DE_CARPETAS).collect();
    let nuevas = delante
        .iter()
        .map(String::as_str)
        .filter(|carpeta| !ya.iter().any(|estaba| estaba.eq_ignore_ascii_case(carpeta)));
    sin_vacias_ni_repetidas(nuevas.chain(ya.iter().copied()))
        .join(&SEPARADOR_DE_CARPETAS.to_string())
}

/// Las `carpetas` en su orden, sin las vacías y sin repetir ninguna (sin distinguir mayúsculas, como
/// Windows).
fn sin_vacias_ni_repetidas<'a>(carpetas: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut unicas: Vec<String> = Vec::new();
    for carpeta in carpetas.filter(|carpeta| !carpeta.is_empty()) {
        if !unicas
            .iter()
            .any(|vista| vista.eq_ignore_ascii_case(carpeta))
        {
            unicas.push(carpeta.to_string());
        }
    }
    unicas
}

/// El entorno del enlazador de este equipo para su arquitectura, buscado una vez por proceso con
/// `find_msvc_tools` sin el `PATH`, el `LIB`, el `INCLUDE` ni la consola de Programator, para que
/// devuelva solo las carpetas de Visual Studio. `None` si no hay Visual Studio con `link.exe`.
#[cfg(windows)]
pub fn del_equipo() -> Option<&'static EntornoDelEnlazador> {
    static DEL_EQUIPO: std::sync::OnceLock<Option<EntornoDelEnlazador>> =
        std::sync::OnceLock::new();
    DEL_EQUIPO.get_or_init(buscar).as_ref()
}

/// Lo que busca [`del_equipo`].
#[cfg(windows)]
fn buscar() -> Option<EntornoDelEnlazador> {
    /// El nombre del enlazador de MSVC.
    const ENLAZADOR: &str = "link.exe";
    let herramienta =
        find_msvc_tools::find_tool_with_env(std::env::consts::ARCH, ENLAZADOR, &SinLaConsola)?;
    let variables: Vec<(String, Vec<String>)> = herramienta
        .env()
        .into_iter()
        .map(|(nombre, valor)| {
            (
                nombre.to_string_lossy().into_owned(),
                std::env::split_paths(valor)
                    .map(|carpeta| carpeta.display().to_string())
                    .collect(),
            )
        })
        .collect();
    EntornoDelEnlazador::nuevo(herramienta.path(), &variables)
}

/// Las variables del proceso, salvo las listas de carpetas y las de una consola de desarrollador:
/// así `find_tool` busca la instalación y devuelve solo sus carpetas.
#[cfg(windows)]
struct SinLaConsola;

#[cfg(windows)]
impl find_msvc_tools::EnvGetter for SinLaConsola {
    fn get_env(&self, nombre: &'static str) -> Option<find_msvc_tools::Env> {
        /// Las que no se le dan: las listas que devuelve y las que la harían mirar `PATH`.
        const QUITADAS: [&str; 6] = [
            VARIABLE_PATH,
            "LIB",
            "INCLUDE",
            VARIABLE_DE_LA_CONSOLA_DE_VS,
            "VSTEL_MSBuildProjectFullPath",
            "VSCMD_ARG_TGT_ARCH",
        ];
        if QUITADAS
            .iter()
            .any(|quitada| quitada.eq_ignore_ascii_case(nombre))
        {
            return None;
        }
        std::env::var_os(nombre).map(find_msvc_tools::Env::Owned)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Lo que da la instalación de prueba: `link.exe` y sus listas de carpetas.
    const ENLAZADOR: &str = r"C:\VS\VC\Tools\MSVC\14.50\bin\Hostx64\x64\link.exe";

    fn variables() -> Vec<(String, Vec<String>)> {
        vec![
            (
                "PATH".into(),
                vec![r"C:\VS\VC\Tools\MSVC\14.50\bin\Hostx64\x64".into()],
            ),
            (
                "LIB".into(),
                vec![r"C:\VS\lib".into(), r"C:\Kits\um".into()],
            ),
            ("INCLUDE".into(), vec![r"C:\VS\include".into()]),
        ]
    }

    /// El de la instalación de prueba, con su carpeta `VC` puesta a mano: fuera de Windows, la
    /// barra invertida no separa carpetas.
    fn de_vs() -> EntornoDelEnlazador {
        EntornoDelEnlazador {
            carpeta_vc: r"C:\VS\VC".into(),
            ..EntornoDelEnlazador::nuevo(Path::new(ENLAZADOR), &variables()).unwrap()
        }
    }

    /// Las listas de carpetas salen de las variables, sin las vacías.
    #[test]
    fn las_carpetas_salen_de_las_variables() {
        let entorno = EntornoDelEnlazador::nuevo(Path::new(ENLAZADOR), &variables()).unwrap();
        assert_eq!(entorno.path, variables()[0].1);
        assert_eq!(
            entorno.carpetas,
            [
                ("LIB".to_string(), variables()[1].1.clone()),
                ("INCLUDE".to_string(), variables()[2].1.clone()),
            ]
        );
    }

    /// La carpeta `VC` sale de la ruta de `link.exe`; sin ella, la carpeta del enlazador.
    #[cfg(windows)]
    #[test]
    fn la_carpeta_vc_sale_de_la_ruta_del_enlazador() {
        let entorno = EntornoDelEnlazador::nuevo(Path::new(ENLAZADOR), &variables()).unwrap();
        assert_eq!(entorno.carpeta_vc, r"C:\VS\VC");
        let suelto = EntornoDelEnlazador::nuevo(
            Path::new(r"C:\herramientas\link.exe"),
            &[("Path".into(), vec![r"C:\herramientas".into()])],
        )
        .unwrap();
        assert_eq!(suelto.carpeta_vc, r"C:\herramientas");
        assert!(EntornoDelEnlazador::nuevo(Path::new(r"C:\x\link.exe"), &[]).is_none());
    }

    /// Las carpetas van delante de las de la orden, sin repetir, en la variable que ya tenía
    /// aunque se escriba distinto, y se añade `VCINSTALLDIR`.
    #[test]
    fn el_entorno_de_la_orden_lleva_las_carpetas_delante_y_la_consola() {
        let entorno = vec![
            ("Path".to_string(), r"C:\Windows;C:\VS\lib".to_string()),
            ("LIB".to_string(), r"C:\VS\lib;C:\otra".to_string()),
            ("CARGO_HOME".to_string(), r"C:\c".to_string()),
        ];

        let con = con_el_enlazador(&entorno, &de_vs());

        assert_eq!(
            con,
            [
                (
                    "Path".to_string(),
                    r"C:\VS\VC\Tools\MSVC\14.50\bin\Hostx64\x64;C:\Windows;C:\VS\lib".to_string()
                ),
                (
                    "LIB".to_string(),
                    r"C:\Kits\um;C:\VS\lib;C:\otra".to_string()
                ),
                ("CARGO_HOME".to_string(), r"C:\c".to_string()),
                ("INCLUDE".to_string(), r"C:\VS\include".to_string()),
                ("VCINSTALLDIR".to_string(), r"C:\VS\VC".to_string()),
            ]
        );
    }

    /// Lo que devuelve `find_msvc_tools`, con la carpeta de `link.exe` dos veces y una vacía al
    /// final, y un `PATH` de la orden con vacías y repetidas: la orden no recibe ninguna vacía ni
    /// repetida.
    #[test]
    fn la_orden_no_recibe_carpetas_vacias_ni_repetidas() {
        let bin = r"C:\VS\VC\Tools\MSVC\14.50\bin\Hostx64\x64";
        let variables = vec![
            (
                "PATH".to_string(),
                vec![bin.to_string(), bin.to_string(), String::new()],
            ),
            (
                "LIB".to_string(),
                vec![r"C:\VS\lib".to_string(), String::new()],
            ),
            ("INCLUDE".to_string(), vec![String::new()]),
        ];
        let del_equipo = EntornoDelEnlazador {
            carpeta_vc: r"C:\VS\VC".into(),
            ..EntornoDelEnlazador::nuevo(Path::new(ENLAZADOR), &variables).unwrap()
        };
        assert_eq!(del_equipo.path, [bin]);
        assert_eq!(
            del_equipo.carpetas,
            [("LIB".to_string(), vec![r"C:\VS\lib".to_string()])]
        );
        let entorno = vec![(
            "PATH".to_string(),
            r"C:\Windows;;C:\Windows;c:\windows;".to_string(),
        )];

        let con = con_el_enlazador(&entorno, &del_equipo);

        let path = &con[0].1;
        assert_eq!(path, &format!(r"{bin};C:\Windows"));
        assert_eq!(con[1], ("LIB".to_string(), r"C:\VS\lib".to_string()));
        assert!(
            !con.iter().any(|(nombre, _)| nombre == "INCLUDE"),
            "{con:?}"
        );
    }

    /// Varias carpetas nuevas van todas delante y en el orden en que las dio `find_msvc_tools`:
    /// el `link.exe` de Visual Studio se encuentra antes que cualquier otro del `PATH` de la orden.
    #[test]
    fn varias_carpetas_nuevas_van_delante_y_en_su_orden() {
        let variables = vec![
            (
                "PATH".to_string(),
                vec![r"C:\VS\bin".to_string(), r"C:\VS\otro".to_string()],
            ),
            (
                "LIB".to_string(),
                vec![r"C:\VS\lib".to_string(), r"C:\Kits\um".to_string()],
            ),
        ];
        let del_equipo = EntornoDelEnlazador {
            carpeta_vc: r"C:\VS\VC".into(),
            ..EntornoDelEnlazador::nuevo(Path::new(ENLAZADOR), &variables).unwrap()
        };
        let entorno = vec![(
            "Path".to_string(),
            r"C:\Program Files\Git\usr\bin;C:\Windows".to_string(),
        )];

        let con = con_el_enlazador(&entorno, &del_equipo);

        assert_eq!(
            con[0].1,
            r"C:\VS\bin;C:\VS\otro;C:\Program Files\Git\usr\bin;C:\Windows"
        );
        assert_eq!(
            con[1],
            ("LIB".to_string(), r"C:\VS\lib;C:\Kits\um".to_string())
        );
    }

    /// Desde una consola de desarrollador, la orden ya trae su entorno: no se toca.
    #[test]
    fn desde_una_consola_de_desarrollador_no_se_toca() {
        let entorno = vec![
            ("VCINSTALLDIR".to_string(), r"C:\Otro\VC".to_string()),
            ("PATH".to_string(), r"C:\Windows".to_string()),
        ];

        assert_eq!(con_el_enlazador(&entorno, &de_vs()), entorno);
    }
}
