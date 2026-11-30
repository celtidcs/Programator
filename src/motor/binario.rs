//! El nombre con que se busca `llama-server` en el disco, según el sistema.
//!
//! **Por qué existe.** Hasta la 1.2.0, `[motor] binario` se usaba tal cual y el ejemplo traía
//! `herramientas/llama-server.exe`: en Linux, quien no cambiaba la clave a mano veía fallar el
//! arranque. Ahora la ruta sin extensión vale en los dos sistemas, porque se le añade la del
//! sistema, y una ruta de Windows que termina en `.exe` sigue funcionando en Linux si el motor está
//! sin la extensión.
//!
//! Lo que decide es puro y recibe la extensión y la pregunta de si un fichero existe, para
//! probarlo igual en cualquier sistema; [`ruta_del_motor`] le pasa las del sistema real.

use super::mensajes;
use crate::plataforma::EXTENSION_DE_LOS_EJECUTABLES;
use std::path::{Path, PathBuf};

/// La extensión de los ejecutables de Windows, sin el punto, tal como la da `Path::extension`.
const EXTENSION_DE_WINDOWS: &str = "exe";

/// Dónde se busca el motor y, si hubo que corregir la ruta del TOML, el aviso que lo cuenta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RutaDelMotor {
    /// La ruta que se lanza o, si no existe ninguna, la que nombra el error.
    pub ruta: PathBuf,
    /// Que conviene quitar el `.exe` del TOML porque en este sistema el motor no lo lleva.
    pub aviso: Option<String>,
}

/// La ruta del motor para este sistema, a partir de la del TOML ya resuelta contra la carpeta de
/// la configuración. Mira el disco para saber si existe la ruta con `.exe` o sin él.
pub fn ruta_del_motor(configurada: &Path) -> RutaDelMotor {
    resolver(configurada, EXTENSION_DE_LOS_EJECUTABLES, &|ruta: &Path| {
        ruta.is_file()
    })
}

/// La decisión pura: `extension` es la de los ejecutables del sistema, con su punto, o vacía; y
/// `existe` dice si hay un fichero en esa ruta.
///
/// - Sin extensión en la ruta, se le añade la del sistema.
/// - Con `.exe` en un sistema que no la usa, si esa ruta no existe y sin `.exe` sí, se usa la de
///   sin `.exe` y se avisa.
/// - Cualquier otra ruta se deja como está.
pub fn resolver(
    configurada: &Path,
    extension: &str,
    existe: &dyn Fn(&Path) -> bool,
) -> RutaDelMotor {
    let ruta = con_la_extension_del_sistema(configurada, extension);
    if !existe(&ruta) {
        if let Some(sin_exe) = sin_el_exe_de_otro_sistema(&ruta, extension) {
            if existe(&sin_exe) {
                let aviso = mensajes::motor_sin_exe(&ruta, &sin_exe);
                return RutaDelMotor {
                    ruta: sin_exe,
                    aviso: Some(aviso),
                };
            }
        }
    }
    RutaDelMotor { ruta, aviso: None }
}

/// La ruta con la extensión del sistema si no lleva ninguna; si lleva una, tal cual.
fn con_la_extension_del_sistema(configurada: &Path, extension: &str) -> PathBuf {
    if extension.is_empty() || configurada.extension().is_some() {
        return configurada.to_path_buf();
    }
    let mut nombre = configurada.as_os_str().to_os_string();
    nombre.push(extension);
    PathBuf::from(nombre)
}

/// La misma ruta sin `.exe`, si termina en `.exe` y el sistema no usa esa extensión.
fn sin_el_exe_de_otro_sistema(ruta: &Path, extension: &str) -> Option<PathBuf> {
    let es_exe = ruta
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION_DE_WINDOWS));
    let el_sistema_usa_exe = extension
        .trim_start_matches('.')
        .eq_ignore_ascii_case(EXTENSION_DE_WINDOWS);
    (es_exe && !el_sistema_usa_exe).then(|| ruta.with_extension(""))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const EN_WINDOWS: &str = ".exe";
    const EN_LINUX: &str = "";

    fn nada_existe(_: &Path) -> bool {
        false
    }

    /// B1: sin extensión, en Windows se busca con `.exe`.
    #[test]
    fn sin_extension_en_windows_se_busca_con_exe() {
        let ruta = resolver(
            Path::new("herramientas/llama-server"),
            EN_WINDOWS,
            &nada_existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server.exe"));
        assert_eq!(ruta.aviso, None);
    }

    /// Sin extensión, en Linux se busca tal cual.
    #[test]
    fn sin_extension_en_linux_se_busca_tal_cual() {
        let ruta = resolver(
            Path::new("herramientas/llama-server"),
            EN_LINUX,
            &nada_existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server"));
        assert_eq!(ruta.aviso, None);
    }

    /// B2: en Linux, con `.exe` en el TOML y el motor sin él, se usa el de sin `.exe` y se avisa.
    #[test]
    fn en_linux_con_exe_inexistente_se_usa_el_de_sin_exe_y_se_avisa() {
        let existe = |ruta: &Path| ruta == Path::new("herramientas/llama-server");
        let ruta = resolver(
            Path::new("herramientas/llama-server.exe"),
            EN_LINUX,
            &existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server"));
        let aviso = ruta.aviso.unwrap_or_default();
        assert!(aviso.contains("herramientas/llama-server.exe"), "{aviso}");
        assert!(aviso.contains("«herramientas/llama-server»"), "{aviso}");
    }

    /// En Linux, si el `.exe` existe, se usa y no se avisa.
    #[test]
    fn en_linux_un_exe_que_existe_se_usa() {
        let existe = |ruta: &Path| ruta == Path::new("herramientas/llama-server.exe");
        let ruta = resolver(
            Path::new("herramientas/llama-server.exe"),
            EN_LINUX,
            &existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server.exe"));
        assert_eq!(ruta.aviso, None);
    }

    /// Si no existe ni con `.exe` ni sin él, se queda la del TOML, que es la que nombra el error.
    #[test]
    fn si_no_existe_ninguna_se_queda_la_del_toml() {
        let ruta = resolver(
            Path::new("herramientas/llama-server.exe"),
            EN_LINUX,
            &nada_existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server.exe"));
        assert_eq!(ruta.aviso, None);
    }

    /// En Windows, un `.exe` que falta no se cambia por el de sin `.exe`.
    #[test]
    fn en_windows_un_exe_que_falta_no_se_cambia() {
        let existe = |ruta: &Path| ruta == Path::new("herramientas/llama-server");
        let ruta = resolver(
            Path::new("herramientas/llama-server.exe"),
            EN_WINDOWS,
            &existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server.exe"));
        assert_eq!(ruta.aviso, None);
    }

    /// B3: una ruta con otra extensión no se toca, en ningún sistema.
    #[test]
    fn una_ruta_con_otra_extension_no_se_toca() {
        for extension in [EN_WINDOWS, EN_LINUX] {
            let ruta = resolver(Path::new("motor/llama-server.sh"), extension, &nada_existe);
            assert_eq!(ruta.ruta, PathBuf::from("motor/llama-server.sh"));
            assert_eq!(ruta.aviso, None);
        }
    }

    /// B4: el TOML de Windows de la 1.2.0 da en Windows la misma ruta que entonces.
    #[test]
    fn el_toml_de_windows_de_la_1_2_0_sigue_igual() {
        let existe = |ruta: &Path| ruta == Path::new("herramientas/llama-server.exe");
        let ruta = resolver(
            Path::new("herramientas/llama-server.exe"),
            EN_WINDOWS,
            &existe,
        );
        assert_eq!(ruta.ruta, PathBuf::from("herramientas/llama-server.exe"));
        assert_eq!(ruta.aviso, None);
    }

    /// Las mayúsculas de la extensión no cambian nada: `LLAMA-SERVER.EXE` es un `.exe`.
    #[test]
    fn la_extension_exe_se_reconoce_en_mayusculas() {
        let existe = |ruta: &Path| ruta == Path::new("h/LLAMA-SERVER");
        let ruta = resolver(Path::new("h/LLAMA-SERVER.EXE"), EN_LINUX, &existe);
        assert_eq!(ruta.ruta, PathBuf::from("h/LLAMA-SERVER"));
    }

    /// La extensión del sistema es la de la biblioteca estándar.
    #[test]
    fn la_extension_del_sistema_es_la_de_la_biblioteca_estandar() {
        assert_eq!(EXTENSION_DE_LOS_EJECUTABLES, std::env::consts::EXE_SUFFIX);
    }
}
