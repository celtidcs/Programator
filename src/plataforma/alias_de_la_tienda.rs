//! Los alias de la Tienda de Microsoft: lo que hay en `%LOCALAPPDATA%\Microsoft\WindowsApps` con
//! el nombre de un programa, como `python.exe`, `python3.exe` o `winget.exe`. Sin el Python de la
//! Tienda, ese `python.exe` no ejecuta Python, sino que dice cómo instalarlo, y cada vez que se
//! lanza sin integridad baja el instalador de aplicaciones deja un registro en su carpeta de
//! diagnóstico que no se borra (medido el 20/12/2026 en una máquina Windows 11 de pruebas: tres
//! `python3 --version` desde el bash de Git, tres ficheros más en
//! `Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState\DiagOutputDir`).
//!
//! Por eso nada de Programator lanza por nombre lo que resulta ser un alias: se busca el nombre en
//! las carpetas donde lo buscaría el sistema, sin ejecutar nada, y si lo primero que aparece está
//! en `WindowsApps`, no se lanza. Una ruta con carpeta, la que pone quien usa Programator en su
//! configuración, se respeta: así se usa el Python de la Tienda instalado de verdad.

use std::path::{Path, PathBuf};

/// La carpeta de los alias de ejecución de las aplicaciones de la Tienda, dentro de
/// `%LOCALAPPDATA%\Microsoft`: ahí estaban `python.exe`, `python3.exe` y `winget.exe` en una
/// máquina Windows 11 de pruebas (18/12/2026 y 21/12/2026). Lo que hace ese
/// atajo, en «Why does running python.exe open the Microsoft Store?»:
/// <https://learn.microsoft.com/windows/dev-environment/python>.
const CARPETA_DE_LOS_ALIAS_DE_LA_TIENDA: &str = "WindowsApps";

/// Con qué extensiones busca bash un programa por nombre en Windows (el bash de Git encuentra
/// `python3.exe` al pedir `python3`) y en los demás sistemas.
const EXTENSIONES_EN_WINDOWS: [&str; 2] = ["", ".exe"];
const EXTENSIONES_EN_LOS_DEMAS: [&str; 1] = [""];

/// La extensión que `Command` de Rust añade en Windows a un nombre sin carpeta que no lleva ningún
/// punto, y solo a ese: «If the file name does not contain an extension, .exe is appended. Note
/// that this rule only applies when searching paths.», con `has_extension` = el nombre contiene
/// un `.` (`resolve_exe`,
/// <https://github.com/rust-lang/rust/blob/master/library/std/src/sys/process/windows.rs>).
const EXTENSION_QUE_ANADE_COMMAND: &str = ".exe";

/// ¿Está `ruta` en la carpeta de los alias de la Tienda?
pub fn es_el_alias_de_la_tienda(ruta: &Path) -> bool {
    ruta.components().any(|tramo| {
        tramo
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(CARPETA_DE_LOS_ALIAS_DE_LA_TIENDA)
    })
}

/// Los nombres de fichero que prueba bash en cada carpeta para `nombre`: tal cual y, en Windows
/// (`en_windows`), también con `.exe`.
fn los_que_prueba_bash(nombre: &str, en_windows: bool) -> Vec<String> {
    let extensiones: &[&str] = if en_windows {
        &EXTENSIONES_EN_WINDOWS
    } else {
        &EXTENSIONES_EN_LOS_DEMAS
    };
    extensiones
        .iter()
        .map(|extension| format!("{nombre}{extension}"))
        .collect()
}

/// El único nombre de fichero que prueba `Command` de Rust en Windows en cada carpeta para un
/// nombre sin carpeta: con `.exe` si no lleva ningún punto y tal cual si lo lleva.
fn el_que_prueba_command_en_windows(nombre: &str) -> String {
    if nombre.contains('.') {
        nombre.to_owned()
    } else {
        format!("{nombre}{EXTENSION_QUE_ANADE_COMMAND}")
    }
}

/// Todos los ficheros que existen (`existe`) en `carpetas`, en su orden, con uno de los nombres
/// `candidatos`. No ejecuta nada.
fn todos_los_que_hay<'a>(
    candidatos: &'a [String],
    carpetas: &'a [PathBuf],
    existe: &'a dyn Fn(&Path) -> bool,
) -> impl Iterator<Item = PathBuf> + 'a {
    carpetas.iter().flat_map(move |carpeta| {
        candidatos
            .iter()
            .map(move |candidato| carpeta.join(candidato))
            .filter(move |ruta| existe(ruta))
    })
}

/// Lo que hay con un nombre en unas carpetas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConElNombre {
    /// Nada.
    Nada,
    /// Solo alias de la Tienda: el primero.
    SoloElAlias(PathBuf),
    /// Un programa de verdad, lo primero que aparece.
    ElPrimero(PathBuf),
    /// Un programa de verdad, detrás de un alias de la Tienda que aparece antes.
    DetrasDelAlias(PathBuf),
}

/// Lo que hay con el nombre `nombre` en `carpetas`, en su orden, como lo busca bash, saltando los
/// alias de la Tienda: si delante de un programa de verdad hay un alias, el programa se usa igual,
/// sin configurar nada.
pub fn con_el_nombre(
    nombre: &str,
    carpetas: &[PathBuf],
    en_windows: bool,
    existe: &dyn Fn(&Path) -> bool,
) -> ConElNombre {
    con_alguno_de(&los_que_prueba_bash(nombre, en_windows), carpetas, existe)
}

/// Lo que hay en `carpetas` con alguno de los nombres `candidatos`, saltando los alias.
fn con_alguno_de(
    candidatos: &[String],
    carpetas: &[PathBuf],
    existe: &dyn Fn(&Path) -> bool,
) -> ConElNombre {
    let mut primer_alias = None;
    for ruta in todos_los_que_hay(candidatos, carpetas, existe) {
        if !es_el_alias_de_la_tienda(&ruta) {
            return match primer_alias {
                None => ConElNombre::ElPrimero(ruta),
                Some(_) => ConElNombre::DetrasDelAlias(ruta),
            };
        }
        primer_alias.get_or_insert(ruta);
    }
    primer_alias.map_or(ConElNombre::Nada, ConElNombre::SoloElAlias)
}

/// Qué lanzar en lugar de `programa`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueLanzar {
    /// `programa`, tal cual: no lleva a ningún alias.
    ElMismo,
    /// El programa de verdad que hay detrás del alias, por su ruta completa.
    Otro(PathBuf),
    /// Nada: solo está el alias.
    Nada,
}

/// Qué lanzar para `programa`. Solo en Windows (`en_windows`) y solo si es un nombre sin carpeta
/// se busca en `carpetas`, con el mismo nombre de fichero que probaría `Command` de Rust: si lo
/// primero que aparece es un alias de la Tienda, el programa de verdad que haya detrás, o nada si
/// no hay ninguno.
pub fn que_lanzar(
    programa: &str,
    carpetas: &[PathBuf],
    en_windows: bool,
    existe: &dyn Fn(&Path) -> bool,
) -> QueLanzar {
    if !en_windows || Path::new(programa).components().count() != 1 {
        return QueLanzar::ElMismo;
    }
    let candidatos = [el_que_prueba_command_en_windows(programa)];
    match con_alguno_de(&candidatos, carpetas, existe) {
        ConElNombre::Nada | ConElNombre::ElPrimero(_) => QueLanzar::ElMismo,
        ConElNombre::DetrasDelAlias(ruta) => QueLanzar::Otro(ruta),
        ConElNombre::SoloElAlias(_) => QueLanzar::Nada,
    }
}

/// ¿Hay un programa en `ruta`? En Windows, un punto de análisis que `metadata` no puede seguir (un
/// enlace roto, o un alias de la Tienda en un Windows donde no lo abra) se mira sin seguirlo. En la
/// máquina Windows 11 de pruebas, `metadata` sí abre el alias de la Tienda (medido el 21/12/2026:
/// sin esta segunda mirada, la prueba del arranque con el alias sigue igual).
pub fn existe_un_programa(ruta: &Path) -> bool {
    match std::fs::metadata(ruta) {
        Ok(datos) => datos.is_file(),
        Err(_) => {
            cfg!(windows) && std::fs::symlink_metadata(ruta).is_ok_and(|datos| !datos.is_dir())
        }
    }
}

/// Por qué no se lanzó `programa`: en el PATH solo estaba su alias de la Tienda. Sin la ruta del
/// alias, que lleva la carpeta del usuario de Windows: este texto puede llegar al modelo (una
/// comprobación que no se pudo lanzar) y al canal (una orden de `preparar:`).
pub fn mensaje_no_se_lanza_el_alias(programa: &str) -> String {
    format!(
        "{programa}: en el PATH solo está el alias de WindowsApps de {programa}, de la Tienda de \
         Microsoft, y Programator no lo usa. Instala el programa o, si es el de la Tienda \
         instalado, pon en la configuración la ruta completa del ejecutable."
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::collections::BTreeSet;

    fn existe_en(ficheros: &[&str]) -> impl Fn(&Path) -> bool {
        let ficheros: BTreeSet<PathBuf> = ficheros.iter().map(PathBuf::from).collect();
        move |ruta: &Path| ficheros.contains(ruta)
    }

    const ALIAS: &str = "/u/AppData/Local/Microsoft/WindowsApps";

    /// El alias de la Tienda es lo que esté en una carpeta `WindowsApps`, con mayúsculas o sin
    /// ellas; nada más.
    #[test]
    fn el_alias_es_lo_de_windowsapps() {
        assert!(es_el_alias_de_la_tienda(Path::new(
            "D:/perfil/AppData/Local/Microsoft/WindowsApps/python3.exe"
        )));
        assert!(es_el_alias_de_la_tienda(Path::new("/x/windowsapps/python")));
        assert!(!es_el_alias_de_la_tienda(Path::new(
            "C:/Python313/python.exe"
        )));
        assert!(!es_el_alias_de_la_tienda(Path::new(
            "/usr/bin/WindowsAppsNo/python3"
        )));
    }

    /// Se queda con el primer programa de verdad, con `.exe` solo en Windows, y dice si delante
    /// hay un alias o si solo hay alias.
    #[test]
    fn con_el_nombre_salta_los_alias() {
        let carpetas = [PathBuf::from(ALIAS), PathBuf::from("/p")];
        let existe = existe_en(&[
            format!("{ALIAS}/python3.exe").as_str(),
            format!("{ALIAS}/python.exe").as_str(),
            "/p/python.exe",
            "/p/python3",
            "/p/lua",
        ]);
        assert_eq!(
            con_el_nombre("python3", &carpetas, true, &existe),
            ConElNombre::DetrasDelAlias(PathBuf::from("/p/python3"))
        );
        assert_eq!(
            con_el_nombre("python", &carpetas, true, &existe),
            ConElNombre::DetrasDelAlias(PathBuf::from("/p/python.exe"))
        );
        assert_eq!(
            con_el_nombre("lua", &carpetas, true, &existe),
            ConElNombre::ElPrimero(PathBuf::from("/p/lua"))
        );
        assert_eq!(
            con_el_nombre("python", &carpetas, false, &existe),
            ConElNombre::Nada
        );
        assert_eq!(
            con_el_nombre("python", &carpetas[..1], true, &existe),
            ConElNombre::SoloElAlias(PathBuf::from(format!("{ALIAS}/python.exe")))
        );
        assert_eq!(
            con_el_nombre("node", &carpetas, true, &existe),
            ConElNombre::Nada
        );
    }

    /// Un nombre que lleva al alias no se lanza en Windows si no hay otro; si hay uno de verdad
    /// detrás, se lanza ese por su ruta. Un programa de verdad delante, una ruta con carpeta
    /// (aunque sea del alias) y cualquier cosa fuera de Windows se lanzan tal cual.
    #[test]
    fn que_lanzar_en_cada_caso() {
        let solo_alias = [PathBuf::from(ALIAS)];
        let de_verdad_antes = [PathBuf::from("/p"), PathBuf::from(ALIAS)];
        let de_verdad_despues = [PathBuf::from(ALIAS), PathBuf::from("/p")];
        let existe = existe_en(&[format!("{ALIAS}/python.exe").as_str(), "/p/python.exe"]);
        let ruta_del_alias = format!("{ALIAS}/python.exe");

        assert_eq!(
            que_lanzar("python", &solo_alias, true, &existe),
            QueLanzar::Nada
        );
        assert_eq!(
            que_lanzar("python", &de_verdad_despues, true, &existe),
            QueLanzar::Otro(PathBuf::from("/p/python.exe"))
        );
        assert_eq!(
            que_lanzar("python", &de_verdad_antes, true, &existe),
            QueLanzar::ElMismo
        );
        assert_eq!(
            que_lanzar(&ruta_del_alias, &solo_alias, true, &existe),
            QueLanzar::ElMismo
        );
        let sin_extension = existe_en(&[format!("{ALIAS}/python").as_str()]);
        assert_eq!(
            que_lanzar("python", &solo_alias, false, &sin_extension),
            QueLanzar::ElMismo
        );
        assert_eq!(
            que_lanzar("python", &solo_alias, false, &existe),
            QueLanzar::ElMismo
        );
        assert_eq!(
            que_lanzar("lua", &solo_alias, true, &existe),
            QueLanzar::ElMismo
        );
    }

    /// Un punto de análisis que no se puede seguir cuenta como programa en Windows: aquí, un enlace
    /// simbólico a un fichero que no existe, con el que `metadata` falla. Una carpeta, no. Crear el
    /// enlace pide el privilegio de enlaces simbólicos, que tiene la sesión de la máquina Windows de
    /// pruebas (va elevada).
    #[cfg(windows)]
    #[test]
    fn un_punto_de_analisis_que_no_se_sigue_cuenta() {
        let carpeta = tempfile::tempdir().unwrap();
        let enlace = carpeta.path().join("python.exe");
        std::os::windows::fs::symlink_file(carpeta.path().join("no-existe.exe"), &enlace)
            .expect("esta prueba necesita poder crear enlaces simbólicos");

        assert!(std::fs::metadata(&enlace).is_err());
        assert!(existe_un_programa(&enlace));
        assert!(!existe_un_programa(carpeta.path()));
        assert!(!existe_un_programa(&carpeta.path().join("tampoco.exe")));
    }

    /// Con un nombre sin carpeta, en Windows se prueba en cada carpeta el mismo fichero que
    /// `Command` de Rust: con `.exe` si el nombre no lleva punto y tal cual si lo lleva. Un alias
    /// que Rust no lanzaría con ese nombre no cuenta, y se lanza el nombre tal cual (el error, si
    /// lo hay, es el de un programa que no está). Un `python3` sin extensión delante del alias, como
    /// los guiones de pyenv-win, tampoco cuenta: `Command` buscaría `python3.exe` y llegaría al alias.
    #[test]
    fn que_lanzar_prueba_lo_mismo_que_command() {
        let solo_alias = [PathBuf::from(ALIAS)];
        let con_punto = existe_en(&[format!("{ALIAS}/python3.12.exe").as_str()]);
        assert_eq!(
            que_lanzar("python3.12", &solo_alias, true, &con_punto),
            QueLanzar::ElMismo
        );
        let con_punto_tal_cual = existe_en(&[format!("{ALIAS}/python3.12").as_str()]);
        assert_eq!(
            que_lanzar("python3.12", &solo_alias, true, &con_punto_tal_cual),
            QueLanzar::Nada
        );
        let sin_extension = existe_en(&[format!("{ALIAS}/python").as_str()]);
        assert_eq!(
            que_lanzar("python", &solo_alias, true, &sin_extension),
            QueLanzar::ElMismo
        );
        let guion_delante = [PathBuf::from("/pyenv/shims"), PathBuf::from(ALIAS)];
        let guion_y_alias = existe_en(&[
            "/pyenv/shims/python3",
            format!("{ALIAS}/python3.exe").as_str(),
        ]);
        assert_eq!(
            que_lanzar("python3", &guion_delante, true, &guion_y_alias),
            QueLanzar::Nada
        );
        let con_exe_puesto = existe_en(&[format!("{ALIAS}/python.exe").as_str()]);
        assert_eq!(
            que_lanzar("python.exe", &solo_alias, true, &con_exe_puesto),
            QueLanzar::Nada
        );
    }

    /// El texto nombra el programa y su alias de WindowsApps y dice qué hacer, sin ninguna ruta.
    #[test]
    fn el_texto_dice_cual_y_que_hacer() {
        let texto = mensaje_no_se_lanza_el_alias("python");
        assert!(texto.starts_with("python: "), "{texto}");
        assert!(texto.contains("alias de WindowsApps de python"), "{texto}");
        assert!(texto.contains("ruta completa"), "{texto}");
        assert!(!texto.contains('/') && !texto.contains('\\'), "{texto}");
    }
}
