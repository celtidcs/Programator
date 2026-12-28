//! Si el motor ve alguna tarjeta, preguntándoselo con `--list-devices`.
//!
//! **Por qué existe.** La biblioteca de CUDA es un fichero aparte que `llama-server` carga al empezar,
//! y si no puede, sigue con el procesador sin decirlo: compilado para publicarse, calla el error
//! (<https://github.com/ggml-org/llama.cpp/blob/b13368/ggml/src/ggml-backend-reg.cpp#L578-L583>).
//! `--version` contesta igual y el modelo carga, pero todo va muy lento. `--list-devices` carga las
//! bibliotecas y escribe las tarjetas que ve o que no ve ninguna
//! (<https://github.com/ggml-org/llama.cpp/blob/b13368/common/arg.cpp#L1169-L1192>).

use std::path::Path;
use std::time::Duration;

use super::hardware::{es_de_nvidia, Gpu};
use super::mensajes::SIN_ALGUNA_BIBLIOTECA;
use super::proceso::{revisar_motor, MotorInstalado};
use super::version_del_motor::{lanzar_solo_con, murio_por_sus_ficheros};
use crate::orden_acotada::DesenlaceDeOrden;

/// La opción con que `llama-server` escribe las tarjetas que ve y termina.
const OPCION_DE_LAS_TARJETAS: &str = "--list-devices";

/// Lo que se espera la respuesta al arrancar. Es un aviso que ayuda, no algo que haga falta: si no llega
/// a tiempo se sigue sin él. Medido el 28/12/2026 en una máquina virtual de Windows sin tarjeta, con la
/// b13368 y la b10993 de CUDA 12.4: entre 0,11 y 0,17 s, salvo la primera vez que se leen sus
/// bibliotecas del disco. El caso que más tarda de los que hay que avisar es el de un Linux con la
/// biblioteca de NVIDIA y sin el módulo del núcleo cargado: de 4,9 a 5,1 s en nueve medidas del mismo
/// día, también en caliente, porque `libcuda` abre `/dev/nvidiactl` diez veces antes de rendirse. Es un
/// tope de seguridad, no un ajuste: por eso no está en el TOML.
const ESPERA_AL_ARRANCAR: Duration = Duration::from_secs(8);

/// Lo que se espera al comprobar un motor, que ya tarda lo que tarda en cargar un modelo. El de una
/// puesta al día está recién descomprimido, y esa primera vez tardó 22 y 25 s en la misma medida: con el
/// tope del arranque se daría por bueno sin saberlo.
const ESPERA_AL_COMPROBAR: Duration = Duration::from_secs(90);

/// La línea que encabeza la lista y la que va debajo si no hay ninguna tarjeta.
const CABECERA_DE_LA_LISTA: &str = "Available devices:";
const NINGUNA_TARJETA: &str = "(none)";

/// Si el motor `binario` trae la biblioteca de CUDA.
fn trae_cuda(binario: &Path) -> bool {
    revisar_motor(binario) == MotorInstalado::ListoConCuda
}

/// Lo que se sabe de un motor después de preguntarle qué tarjetas ve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LoQueVe {
    /// Dice que no ve ninguna.
    Ninguna,
    /// Murió al cargar una biblioteca dañada o sin encontrarla, así que tampoco cargará un modelo; el
    /// motivo, en palabras.
    NoSeLanza(String),
    /// Ve alguna, tardó demasiado, falló o contestó otra cosa: no hay nada que avisar.
    NadaQueDecir,
}

/// Pregunta al motor `binario`, al arrancar, qué tarjetas ve.
pub(super) fn lo_que_ve_al_arrancar(binario: &Path) -> LoQueVe {
    lo_que_ve_al_arrancar_con(binario, &lo_que_ve)
}

/// `preguntar` pregunta a un motor qué ve, esperando su respuesta como mucho lo que se le pasa.
fn lo_que_ve_al_arrancar_con(
    binario: &Path,
    preguntar: &dyn Fn(&Path, Duration) -> LoQueVe,
) -> LoQueVe {
    preguntar(binario, ESPERA_AL_ARRANCAR)
}

fn lo_que_ve(binario: &Path, espera: Duration) -> LoQueVe {
    lo_que_contesto(&lanzar_solo_con(binario, OPCION_DE_LAS_TARJETAS, espera))
}

/// Si el motor `binario` dice que no ve ninguna tarjeta. En la duda, no.
fn no_ve_ninguna(binario: &Path, espera: Duration) -> bool {
    lo_que_ve(binario, espera) == LoQueVe::Ninguna
}

/// Lo que dice del motor cómo acabó `--list-devices`. `--version` no carga la biblioteca de CUDA: si
/// está cortada, donde se nota es aquí.
fn lo_que_contesto(desenlace: &DesenlaceDeOrden) -> LoQueVe {
    match desenlace {
        DesenlaceDeOrden::Terminada { codigo, .. } if murio_por_sus_ficheros(*codigo) => {
            LoQueVe::NoSeLanza(SIN_ALGUNA_BIBLIOTECA.into())
        }
        otro if dice_que_ninguna(otro) => LoQueVe::Ninguna,
        _ => LoQueVe::NadaQueDecir,
    }
}

/// Si lo que contestó es la lista vacía, y terminó bien.
fn dice_que_ninguna(desenlace: &DesenlaceDeOrden) -> bool {
    let DesenlaceDeOrden::Terminada {
        exito: true,
        salida,
        ..
    } = desenlace
    else {
        return false;
    };
    let mut tras_la_cabecera = salida
        .lines()
        .map(str::trim)
        .skip_while(|linea| *linea != CABECERA_DE_LA_LISTA)
        .skip(1)
        .filter(|linea| !linea.is_empty());
    tras_la_cabecera.next() == Some(NINGUNA_TARJETA)
}

/// Si en el equipo de la tarjeta `gpu`, de NVIDIA, el motor `binario` trae CUDA y no la ve. Sin una
/// tarjeta de NVIDIA no hay nada que echar en falta, y no se le pregunta.
pub fn no_ve_la_del_equipo(gpu: Option<&Gpu>, binario: &Path) -> bool {
    no_ve_la_del_equipo_con(gpu, binario, &no_ve_ninguna)
}

/// Si un motor dice que no ve ninguna tarjeta, esperando su respuesta como mucho lo que se le pasa.
type NoVeNinguna<'a> = &'a dyn Fn(&Path, Duration) -> bool;

fn no_ve_la_del_equipo_con(gpu: Option<&Gpu>, binario: &Path, no_ve_ninguna: NoVeNinguna) -> bool {
    gpu.is_some_and(es_de_nvidia)
        && trae_cuda(binario)
        && no_ve_ninguna(binario, ESPERA_AL_COMPROBAR)
}

/// Si poner el motor `nuevo` en vez de `actual` dejaría de usar la tarjeta `gpu`: el nuevo no la ve y
/// el de ahora, que también trae CUDA, no dice que no la vea.
pub fn se_perderia_la_tarjeta(gpu: Option<&Gpu>, nuevo: &Path, actual: &Path) -> bool {
    se_perderia_la_tarjeta_con(gpu, nuevo, actual, &no_ve_ninguna)
}

fn se_perderia_la_tarjeta_con(
    gpu: Option<&Gpu>,
    nuevo: &Path,
    actual: &Path,
    no_ve_ninguna: NoVeNinguna,
) -> bool {
    no_ve_la_del_equipo_con(gpu, nuevo, no_ve_ninguna)
        && trae_cuda(actual)
        && !no_ve_ninguna(actual, ESPERA_AL_COMPROBAR)
}

/// Motores de mentira, también para las pruebas de la instalación.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use std::path::{Path, PathBuf};

    /// Lo que contesta b13368 sin tarjeta y con una.
    pub(crate) const SIN_TARJETA: [&str; 2] = ["Available devices:", "  (none)"];
    pub(crate) const CON_TARJETA: [&str; 2] = [
        "Available devices:",
        "  CUDA0: NVIDIA GeForce RTX 3060 [12288 MiB, 11000 MiB free]",
    ];

    /// Un motor en su subcarpeta de `carpeta`, con una biblioteca de CUDA al lado, que dice su versión y
    /// contesta `lista` a `--list-devices`. Apunta en `veces.txt` cada opción con que se le lanza.
    pub(crate) fn motor_con_cuda(carpeta: &Path, nombre: &str, lista: [&str; 2]) -> PathBuf {
        let version = "version: 0.4.1-dev (build 10993, commit 583926e3a)";
        let carpeta = carpeta.join(nombre);
        std::fs::create_dir(&carpeta).unwrap();
        std::fs::write(carpeta.join("ggml-cuda.dll"), b"x").unwrap();
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            format!(
                "@echo %1>>\"%~dp0veces.txt\"\r\n@if \"%1\"==\"--version\" goto version\r\n\
                 @echo {}\r\n@echo {}\r\n@exit /b 0\r\n:version\r\n@echo {version}\r\n",
                lista[0], lista[1]
            ),
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!(
                "#!/bin/sh\necho \"$1\" >> veces.txt\n\
                 if [ \"$1\" = --version ]; then echo '{version}'; exit 0; fi\n\
                 echo '{}'\necho '{}'\n",
                lista[0], lista[1]
            ),
        );
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// Las opciones con que se ha lanzado un motor de [`motor_con_cuda`].
    pub(crate) fn lanzado_con(motor: &Path) -> Vec<String> {
        std::fs::read_to_string(motor.with_file_name("veces.txt"))
            .unwrap_or_default()
            .lines()
            .map(|linea| linea.trim().to_string())
            .collect()
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::{lanzado_con, motor_con_cuda, CON_TARJETA, SIN_TARJETA};
    use super::*;

    fn terminada(exito: bool, salida: &str) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito,
            codigo: Some(i32::from(!exito)),
            estado: String::new(),
            salida: salida.into(),
            errores: String::new(),
        }
    }

    fn tarjeta(nombre: &str) -> Gpu {
        Gpu {
            nombre: nombre.into(),
            vram_total: 1,
            vram_libre: 1,
        }
    }

    #[test]
    fn solo_la_lista_vacia_con_salida_buena_dice_que_no_ve_ninguna() {
        assert!(dice_que_ninguna(&terminada(
            true,
            "otra línea\r\nAvailable devices:\r\n  (none)\r\n"
        )));
        for otra in [
            terminada(false, "Available devices:\n  (none)\n"),
            terminada(
                true,
                "Available devices:\n  CUDA0: NVIDIA (none) (1 MiB, 1 MiB free)\n",
            ),
            terminada(true, "Available devices:\n"),
            terminada(true, "(none)\n"),
            terminada(true, ""),
            DesenlaceDeOrden::Agotada,
            DesenlaceDeOrden::NoSeLanzo("x".into()),
        ] {
            assert!(!dice_que_ninguna(&otra), "{otra:?}");
        }
    }

    /// Uno que muere al cargar la biblioteca de CUDA no se puede lanzar, aunque diga su versión; de uno
    /// que falla por otra cosa no se dice nada.
    #[test]
    fn el_que_muere_por_su_biblioteca_de_cuda_no_se_puede_lanzar() {
        #[cfg(windows)]
        let por_sus_ficheros = [
            windows_sys::Win32::Foundation::STATUS_DLL_NOT_FOUND,
            windows_sys::Win32::Foundation::STATUS_INVALID_FILE_FOR_SECTION,
        ];
        // 128 más el número de SIGBUS, y el código del cargador.
        #[cfg(not(windows))]
        let por_sus_ficheros = [128 + 7, 127];
        let muerto = |con: i32| DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(con),
            estado: String::new(),
            salida: String::new(),
            errores: String::new(),
        };
        for codigo in por_sus_ficheros {
            assert_eq!(
                lo_que_contesto(&muerto(codigo)),
                LoQueVe::NoSeLanza(SIN_ALGUNA_BIBLIOTECA.into()),
                "{codigo}"
            );
        }
        assert_eq!(lo_que_contesto(&muerto(1)), LoQueVe::NadaQueDecir);
        assert_eq!(
            lo_que_contesto(&DesenlaceDeOrden::Agotada),
            LoQueVe::NadaQueDecir
        );
    }

    #[test]
    fn sin_biblioteca_de_cuda_no_se_le_pregunta() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_con_cuda(carpeta.path(), "a", SIN_TARJETA);
        let nvidia = tarjeta("NVIDIA GeForce RTX 3060");
        assert!(no_ve_la_del_equipo(Some(&nvidia), &motor));
        assert_eq!(lanzado_con(&motor), ["--list-devices"]);
        std::fs::remove_file(motor.with_file_name("ggml-cuda.dll")).unwrap();
        assert!(!no_ve_la_del_equipo(Some(&nvidia), &motor));
        assert_eq!(lanzado_con(&motor).len(), 1);
    }

    #[test]
    fn la_del_equipo_solo_se_echa_en_falta_si_es_de_nvidia() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_con_cuda(carpeta.path(), "a", SIN_TARJETA);
        for otra in [None, Some(tarjeta("AMD Radeon RX 7800 XT"))] {
            assert!(!no_ve_la_del_equipo(otra.as_ref(), &motor), "{otra:?}");
        }
        assert_eq!(lanzado_con(&motor), [""; 0]);
        let nvidia = tarjeta("NVIDIA GeForce RTX 3060");
        assert!(no_ve_la_del_equipo(Some(&nvidia), &motor));
    }

    /// Un motor recién descomprimido tarda en contestar la primera vez: la puesta al día lo espera y el
    /// arranque no. Al arrancar se espera al que no encuentra el módulo de NVIDIA.
    #[test]
    fn al_comprobar_se_espera_mas_que_al_arrancar() {
        const PRIMERA_VEZ: Duration = Duration::from_secs(25);
        const SIN_EL_MODULO: Duration = Duration::from_millis(5_100);
        const { assert!(ESPERA_AL_ARRANCAR.as_millis() > SIN_EL_MODULO.as_millis()) };
        const { assert!(ESPERA_AL_ARRANCAR.as_secs() < PRIMERA_VEZ.as_secs()) };
        const { assert!(ESPERA_AL_COMPROBAR.as_secs() > 2 * PRIMERA_VEZ.as_secs()) };
    }

    /// El arranque no espera lo de una comprobación: con un motor que no contesta habría que esperar
    /// minuto y medio.
    #[test]
    fn al_arrancar_se_espera_lo_del_arranque() {
        let esperas = std::cell::RefCell::new(Vec::new());
        let motor = Path::new("llama-server");
        let visto = lo_que_ve_al_arrancar_con(motor, &|binario, espera| {
            esperas.borrow_mut().push((binario.to_path_buf(), espera));
            LoQueVe::Ninguna
        });
        assert_eq!(visto, LoQueVe::Ninguna);
        assert_eq!(
            esperas.into_inner(),
            [(motor.to_path_buf(), ESPERA_AL_ARRANCAR)]
        );
    }

    /// Uno que no contesta a tiempo no da ningún aviso, ni hace esperar más que el tope.
    #[test]
    fn al_que_tarda_no_se_le_espera_mas_que_el_tope() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_con_cuda(carpeta.path(), "a", SIN_TARJETA);
        assert!(no_ve_ninguna(&motor, ESPERA_AL_COMPROBAR));
        // Contesta lo mismo y no termina nunca. Uno que terminara podría hacerlo antes de que se mirase
        // el tope por primera vez, y su respuesta, que ya está, se aprovecha.
        #[cfg(windows)]
        let guion = format!(
            "@echo {}\r\n@echo {}\r\n:otra\r\n@ping -n 60 127.0.0.1 >nul\r\n@goto otra\r\n",
            SIN_TARJETA[0], SIN_TARJETA[1]
        );
        #[cfg(not(windows))]
        let guion = format!(
            "#!/bin/sh\necho '{}'\necho '{}'\nwhile :; do sleep 60; done\n",
            SIN_TARJETA[0], SIN_TARJETA[1]
        );
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&motor, &guion);
        let inicio = std::time::Instant::now();
        assert!(!no_ve_ninguna(&motor, Duration::ZERO));
        assert!(inicio.elapsed() < ESPERA_AL_COMPROBAR);
    }

    /// Un motor nuevo que no ve la tarjeta no sustituye a uno que sí; si el de ahora tampoco la ve, no es
    /// cosa del nuevo.
    #[test]
    fn se_pierde_la_tarjeta_si_solo_deja_de_verla_el_nuevo() {
        let carpeta = tempfile::tempdir().unwrap();
        let ciego = motor_con_cuda(carpeta.path(), "ciego", SIN_TARJETA);
        let sano = motor_con_cuda(carpeta.path(), "sano", CON_TARJETA);
        let nvidia = tarjeta("NVIDIA GeForce RTX 3060");
        let gpu = Some(&nvidia);
        assert!(se_perderia_la_tarjeta(gpu, &ciego, &sano));
        assert!(!se_perderia_la_tarjeta(gpu, &ciego, &ciego));
        assert!(!se_perderia_la_tarjeta(gpu, &sano, &ciego));
        assert!(!se_perderia_la_tarjeta(None, &ciego, &sano));
        std::fs::remove_file(sano.with_file_name("ggml-cuda.dll")).unwrap();
        assert!(!se_perderia_la_tarjeta(gpu, &ciego, &sano));
    }

    /// Las dos preguntas de la puesta al día esperan lo de comprobar, no lo del arranque: al motor nuevo y
    /// al de ahora.
    #[test]
    fn al_comprobar_se_espera_al_que_tarda_en_contestar() {
        let carpeta = tempfile::tempdir().unwrap();
        let nuevo = motor_con_cuda(carpeta.path(), "nuevo", SIN_TARJETA);
        let actual = motor_con_cuda(carpeta.path(), "actual", SIN_TARJETA);
        let nvidia = tarjeta("NVIDIA GeForce RTX 3060");
        let esperas = std::cell::RefCell::new(Vec::new());
        let no_ve_ninguna = |motor: &Path, espera: Duration| {
            esperas.borrow_mut().push((motor.to_path_buf(), espera));
            true
        };
        assert!(!se_perderia_la_tarjeta_con(
            Some(&nvidia),
            &nuevo,
            &actual,
            &no_ve_ninguna
        ));
        assert_eq!(
            esperas.into_inner(),
            [(nuevo, ESPERA_AL_COMPROBAR), (actual, ESPERA_AL_COMPROBAR)]
        );
    }
}
