//! La compilación de un `llama-server`: la pregunta con `--version` y saca de lo que contesta la
//! línea que la dice. El banco la guarda con cada tanda, y el arranque la usa para saber qué
//! reconoce el motor instalado y si se puede lanzar.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::motor::compilacion::NumeroDeCompilacion;
use crate::motor::mensajes::{le_falta_algo_al_sistema, SIN_ALGUNA_BIBLIOTECA};
use crate::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
use crate::plataforma::ejecutable_danado::{
    le_falta_un_trozo_de_un_fichero, le_faltan_bibliotecas, lo_que_falta_en_el_sistema,
    motivo_de_no_lanzarse,
};
use crate::plataforma::ejecutable_de_linux;

/// Lo que puede tardar `llama-server --version`. En el equipo de desarrollo (b10993 CUDA 12.4,
/// Windows) contesta en unos 150 ms, y la primera vez tras arrancar el equipo tardó 5,8 s.
/// Treinta segundos lo cubren con margen sin dejar colgado el banco. Es
/// un tope de seguridad, no un ajuste: por eso no está en el TOML.
const TIEMPO_MAXIMO_VERSION_MOTOR: Duration = Duration::from_secs(30);
/// Lo que se guarda como compilación del motor si no se puede preguntar.
pub const COMPILACION_DESCONOCIDA: &str = "desconocida";

/// Lo que se sabe de un `llama-server` después de preguntarle su versión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespuestaDelMotor {
    /// La línea con que la dice.
    Version(String),
    /// El sistema no lo puede lanzar o no le puede cargar una biblioteca; el motivo, en palabras.
    NoSeLanza(String),
    /// Se lanzó, pero no la dijo: tardó demasiado, se cayó o contestó otra cosa. No quiere decir que
    /// esté dañado.
    NoLaDice,
}

impl RespuestaDelMotor {
    /// El número de la compilación, si la línea lo trae.
    pub fn compilacion(&self) -> Option<NumeroDeCompilacion> {
        match self {
            Self::Version(linea) => NumeroDeCompilacion::de_la_version(linea),
            Self::NoSeLanza(_) | Self::NoLaDice => None,
        }
    }
}

/// El número de la compilación del motor `binario`; `None` si no contesta o no lo dice.
pub fn compilacion_instalada(binario: &Path) -> Option<NumeroDeCompilacion> {
    preguntar_la_version(binario).compilacion()
}

/// La compilación de `llama-server`, tal como la cuenta `--version`.
pub fn compilacion_del_motor(binario: Option<&Path>) -> String {
    match binario.map(preguntar_la_version) {
        Some(RespuestaDelMotor::Version(linea)) => linea,
        _ => COMPILACION_DESCONOCIDA.into(),
    }
}

/// Pregunta su versión al motor `binario`.
pub fn preguntar_la_version(binario: &Path) -> RespuestaDelMotor {
    lo_que_contesto(
        lanzar_solo_con(binario, "--version", TIEMPO_MAXIMO_VERSION_MOTOR),
        &como_se_lanza(binario),
    )
}

/// La ruta de `binario` con que se lanza: entera, porque se lanza desde su carpeta y una relativa se
/// buscaría a partir de ella.
fn como_se_lanza(binario: &Path) -> PathBuf {
    std::path::absolute(binario).unwrap_or_else(|_| binario.to_path_buf())
}

/// Lanza el motor `binario` solo con `opcion`, una de las que contestan y terminan. Uno que no se puede
/// lanzar no se lanza: en Linux contestaría `/bin/sh` por él.
pub(super) fn lanzar_solo_con(binario: &Path, opcion: &str, tope: Duration) -> DesenlaceDeOrden {
    if let Err(causa) = ejecutable_de_linux::comprobar(binario) {
        return DesenlaceDeOrden::NoSeLanzo(motivo_de_no_lanzarse(&causa));
    }
    let binario = como_se_lanza(binario);
    let directorio = binario.parent().unwrap_or_else(|| Path::new("."));
    ejecutar_con_tope(
        &binario.display().to_string(),
        &[opcion.to_string()],
        directorio,
        tope,
    )
}

/// Lo que dice de `programa`, el motor tal como se lanzó, cómo acabó `--version`. Uno que dijo su
/// versión empezó, termine con el código que termine.
fn lo_que_contesto(desenlace: DesenlaceDeOrden, programa: &Path) -> RespuestaDelMotor {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            codigo,
            salida,
            errores,
            ..
        } => match linea_de_la_version(&salida, &errores) {
            Some(linea) => RespuestaDelMotor::Version(linea),
            None if murio_por_sus_ficheros(codigo) => {
                RespuestaDelMotor::NoSeLanza(SIN_ALGUNA_BIBLIOTECA.into())
            }
            None => match lo_que_falta_en_el_sistema(&errores, programa) {
                Some(dicho) => RespuestaDelMotor::NoSeLanza(le_falta_algo_al_sistema(dicho)),
                None => RespuestaDelMotor::NoLaDice,
            },
        },
        DesenlaceDeOrden::NoSeLanzo(motivo) => RespuestaDelMotor::NoSeLanza(motivo),
        DesenlaceDeOrden::Agotada
        | DesenlaceDeOrden::Cortada(_)
        | DesenlaceDeOrden::NoSePudoEsperar(_)
        | DesenlaceDeOrden::SalidaIlegible(_) => RespuestaDelMotor::NoLaDice,
    }
}

/// Si `codigo`, el de un motor lanzado con una opción que no carga ningún modelo, es de uno que murió por
/// sus bibliotecas: sin modelo, el fichero al que le falta un trozo es suyo.
pub(super) fn murio_por_sus_ficheros(codigo: Option<i32>) -> bool {
    le_faltan_bibliotecas(codigo) || le_falta_un_trozo_de_un_fichero(codigo)
}

/// Cómo empieza y acaba la línea con que el motor dice su versión, «version: %s (build %d, commit %s)»,
/// y antes «version: %d (%s)»
/// (<https://github.com/ggml-org/llama.cpp/blob/b13368/common/arg.cpp#L1442-L1447>).
const PRINCIPIO_DE_LA_VERSION: &str = "version: ";
const FINAL_DE_LA_VERSION: char = ')';

/// La línea de lo que contestó `--version`, por cualquiera de sus dos salidas, que dice la versión. Que
/// salga la palabra no basta: el cargador de Linux la usa para decir que falta algo.
fn linea_de_la_version(salida: &str, errores: &str) -> Option<String> {
    let la_dice = |linea: &&str| {
        linea
            .strip_prefix(PRINCIPIO_DE_LA_VERSION)
            .is_some_and(|resto| resto.contains(" (") && resto.ends_with(FINAL_DE_LA_VERSION))
    };
    format!("{salida}\n{errores}")
        .lines()
        .map(str::trim)
        .find(la_dice)
        .map(str::to_string)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn contesto(desenlace: DesenlaceDeOrden) -> RespuestaDelMotor {
        lo_que_contesto(desenlace, Path::new("m"))
    }

    #[test]
    fn la_compilacion_es_la_linea_que_dice_la_version_en_cualquiera_de_las_dos_salidas() {
        assert_eq!(
            linea_de_la_version("", "ggml_cuda_init: 1 GPU\n  version: 10993 (abc)  \n"),
            Some("version: 10993 (abc)".to_string())
        );
        assert_eq!(
            linea_de_la_version("version: 1 (x)\n", ""),
            Some("version: 1 (x)".to_string())
        );
        assert_eq!(linea_de_la_version("nada\n", "tampoco\n"), None);
        assert_eq!(compilacion_del_motor(None), COMPILACION_DESCONOCIDA);
    }

    /// Un error que nombra una versión no es la del motor, y el del cargador dice qué falta.
    #[test]
    fn lo_que_no_encuentra_el_cargador_no_es_la_version_del_motor() {
        let falta = "m: /lib/libc.so.6: version `GLIBC_2.99' not found (required by m)";
        for otra in [falta, "version: 10993", "unknown version: x"] {
            assert_eq!(linea_de_la_version(otra, otra), None, "{otra}");
        }
        for buena in [
            "version: 1.2.0-dev (build 13368, commit 7b923e60a)",
            "version: 0.4.1-dev (build 10993, commit 583926e3a)",
        ] {
            assert_eq!(linea_de_la_version(buena, "").as_deref(), Some(buena));
        }
        let mut desenlace = terminada(Some(1), "");
        if let DesenlaceDeOrden::Terminada { errores, .. } = &mut desenlace {
            *errores = falta.into();
        }
        let RespuestaDelMotor::NoSeLanza(motivo) = contesto(desenlace) else {
            panic!("no dice que no se lanza");
        };
        assert!(motivo.contains(falta), "{motivo}");
    }

    /// Una biblioteca cortada mata el motor con `SIGBUS`; otra señal no dice que esté dañado.
    #[test]
    #[cfg(target_os = "linux")]
    fn el_motor_con_una_biblioteca_cortada_no_se_puede_lanzar() {
        assert_eq!(
            contesto(terminada(Some(128 + 7), "")),
            RespuestaDelMotor::NoSeLanza(SIN_ALGUNA_BIBLIOTECA.into())
        );
        assert_eq!(
            contesto(terminada(Some(128 + 11), "")),
            RespuestaDelMotor::NoLaDice
        );
    }

    fn terminada(codigo: Option<i32>, salida: &str) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito: codigo == Some(0),
            codigo,
            estado: String::new(),
            salida: salida.into(),
            errores: String::new(),
        }
    }

    /// El código con que termina un programa al que el sistema no le carga una biblioteca.
    #[cfg(windows)]
    const DEL_CARGADOR: i32 = windows_sys::Win32::Foundation::STATUS_DLL_NOT_FOUND;
    #[cfg(not(windows))]
    const DEL_CARGADOR: i32 = 127;

    #[test]
    fn el_que_no_se_lanza_se_distingue_del_que_tarda_o_contesta_otra_cosa() {
        assert_eq!(
            contesto(DesenlaceDeOrden::NoSeLanzo("dañado".into())),
            RespuestaDelMotor::NoSeLanza("dañado".into())
        );
        assert_eq!(
            contesto(terminada(Some(DEL_CARGADOR), "")),
            RespuestaDelMotor::NoSeLanza(SIN_ALGUNA_BIBLIOTECA.into())
        );
        for desenlace in [
            DesenlaceDeOrden::Agotada,
            DesenlaceDeOrden::Cortada("x".into()),
            DesenlaceDeOrden::NoSePudoEsperar("x".into()),
            DesenlaceDeOrden::SalidaIlegible("x".into()),
            terminada(Some(0), "otra cosa"),
            terminada(Some(1), ""),
            terminada(None, ""),
        ] {
            assert_eq!(
                contesto(desenlace.clone()),
                RespuestaDelMotor::NoLaDice,
                "{desenlace:?}"
            );
        }
        // Si dijo su versión, empezó.
        assert_eq!(
            contesto(terminada(Some(DEL_CARGADOR), "version: 1 (x)")),
            RespuestaDelMotor::Version("version: 1 (x)".into())
        );
    }
}
