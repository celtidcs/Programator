//! Programator con un ejecutable dañado en Windows, lanzado como lo lanza una persona: con el modo
//! de error por defecto, el que abre un cuadro dentro del propio lanzamiento y lo deja parado
//! (`plataforma::cuadros_de_error`).
#![cfg(windows)]

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use programator::banco::comprobacion::lanzador::{LanzadorConEntorno, LanzadorLocal};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::{solo_las_permitidas, DesenlaceDeOrden};
use windows_sys::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;

/// Lo que se espera a Programator. Sin cuadro tarda unos segundos; con él no termina nunca.
const PLAZO: Duration = Duration::from_secs(60);
/// Lo que se deja del ejecutable cortado: su cabecera entera no cabe.
const BYTES_DEL_CORTADO: usize = 300;

/// Un `llama-server.exe` cortado en `carpeta`, sacado del propio Programator.
fn ejecutable_cortado(carpeta: &Path) -> PathBuf {
    let sano = std::fs::read(env!("CARGO_BIN_EXE_programator")).unwrap();
    let ruta = carpeta.join("llama-server.exe");
    std::fs::write(&ruta, &sano[..BYTES_DEL_CORTADO]).unwrap();
    ruta
}

/// Lanza Programator con `argumentos` en `carpeta`, le manda un byte y devuelve lo que escribe. Si
/// no termina en [`PLAZO`], lo mata, y con él se cierra su cuadro.
fn lo_que_dice(carpeta: &Path, argumentos: &[&str]) -> String {
    lo_que_dice_el_de(
        Path::new(env!("CARGO_BIN_EXE_programator")),
        carpeta,
        argumentos,
    )
}

/// Como [`lo_que_dice`], con el Programator que hay en `programa`.
fn lo_que_dice_el_de(programa: &Path, carpeta: &Path, argumentos: &[&str]) -> String {
    let mut hijo = Command::new(programa)
        .args(argumentos)
        .current_dir(carpeta)
        .creation_flags(CREATE_DEFAULT_ERROR_MODE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // La señal que espera el ayudante del aislamiento antes de lanzar. Quien no la espera puede
    // haber cerrado ya su entrada.
    let _ = hijo.stdin.take().unwrap().write_all(&[1]);
    let limite = Instant::now() + PLAZO;
    let mut a_tiempo = true;
    while hijo.try_wait().unwrap().is_none() {
        if Instant::now() >= limite {
            a_tiempo = false;
            hijo.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let salida = hijo.wait_with_output().unwrap();
    let texto = format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
    assert!(a_tiempo, "{argumentos:?} se quedó colgado: {texto}");
    texto
}

/// El ayudante del aislamiento lanza la orden por su cuenta, sin pasar por la biblioteca.
#[test]
fn el_ayudante_no_se_queda_colgado_con_un_ejecutable_danado() {
    let carpeta = tempfile::tempdir().unwrap();
    let danado = ejecutable_cortado(carpeta.path());
    let danado = danado.to_str().unwrap();
    let texto = lo_que_dice(
        carpeta.path(),
        &["--lanzar-aislado", "--solo-job", "1", "--", danado],
    );
    assert!(texto.contains("llama-server.exe"), "{texto}");
    assert!(texto.contains("dañado o incompleto"), "{texto}");
}

/// En el AppContainer de su carpeta, como lanza el banco, un ejecutable dañado se cuenta igual que
/// fuera de él, sin el texto de Windows.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn dentro_del_contenedor_un_ejecutable_danado_se_dice_igual_que_fuera() {
    let carpeta = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let danado = ejecutable_cortado(carpeta.path());
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        // Si no hubiera contenedor, no se lanzaría sin él: fallaría la prueba.
        exigir_aislamiento_completo: true,
        ..ComprobacionLocal::default()
    };
    let entorno = solo_las_permitidas(std::env::vars(), &config.variables_heredadas);
    let mut lanzador =
        LanzadorLocal::para(&config).con_el_ayudante(env!("CARGO_BIN_EXE_programator").into());
    lanzador.preparar_carpeta(carpeta.path()).unwrap();
    let orden = [danado.to_str().unwrap().to_string()];

    let desenlace = lanzador.lanzar(&orden, carpeta.path(), &entorno, PLAZO);

    let DesenlaceDeOrden::Terminada { exito, errores, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(!exito, "{desenlace:?}");
    assert!(errores.contains("llama-server.exe"), "{desenlace:?}");
    assert!(errores.contains("dañado o incompleto"), "{desenlace:?}");
    assert!(!errores.contains("Win32"), "{desenlace:?}");
}

/// `--comprobar-motor` dice que el motor está dañado y cómo reponerlo, y no ofrece contárselo al
/// autor.
#[test]
fn comprobar_un_motor_danado_dice_como_reponerlo() {
    let carpeta = tempfile::tempdir().unwrap();
    let danado = ejecutable_cortado(carpeta.path());
    std::fs::write(carpeta.path().join("m.gguf"), b"no es un gguf").unwrap();
    let texto = lo_que_dice(
        carpeta.path(),
        &["--comprobar-motor", danado.to_str().unwrap(), "m.gguf"],
    );
    assert!(texto.contains("dañado o incompleto"), "{texto}");
    assert!(texto.contains("-Rehacer -SinModelo"), "{texto}");
    assert!(!texto.contains("issues/new"), "{texto}");
}

/// Un motor con una biblioteca de CUDA al lado que dice que no ve ninguna tarjeta: el diagnóstico lo
/// dice, y con una tarjeta a la vista del motor no dice nada.
#[test]
fn el_diagnostico_dice_que_el_motor_no_ve_ninguna_tarjeta() {
    let raiz = tempfile::tempdir().unwrap();
    let programa = raiz.path().join("programator.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    std::fs::write(raiz.path().join("ggml-cuda.dll"), b"").unwrap();
    std::fs::write(
        raiz.path().join("programator.toml"),
        "[motor]\nbinario = \"motor.cmd\"\nmodelo = \"m.gguf\"\n\
         [actualizaciones]\ncomprobar = false\nmotor = \"nunca\"\n",
    )
    .unwrap();
    for (dispositivo, no_la_ve) in [("  (none)", true), ("  CUDA0: NVIDIA T400", false)] {
        std::fs::write(
            raiz.path().join("motor.cmd"),
            format!(
                "@if \"%1\"==\"--version\" goto version\r\n@echo Available devices:\r\n\
                 @echo {dispositivo}\r\n@exit /b 0\r\n\
                 :version\r\n@echo version: 0.4.1-dev (build 10993, commit 583926e3a)\r\n"
            ),
        )
        .unwrap();
        let texto = lo_que_dice_el_de(&programa, raiz.path(), &["--diagnostico"]);
        assert!(texto.contains("llama-server con CUDA"), "{texto}");
        assert_eq!(texto.contains("no ve ninguna tarjeta"), no_la_ve, "{texto}");
    }

    // Dice su versión y muere al cargar la biblioteca de CUDA.
    std::fs::write(
        raiz.path().join("motor.cmd"),
        format!(
            "@if not \"%1\"==\"--version\" exit {}\r\n\
             @echo version: 0.4.1-dev (build 10993, commit 583926e3a)\r\n",
            windows_sys::Win32::Foundation::STATUS_DLL_NOT_FOUND
        ),
    )
    .unwrap();
    let texto = lo_que_dice_el_de(&programa, raiz.path(), &["--diagnostico"]);
    assert!(texto.contains("NO SE PUEDE LANZAR"), "{texto}");
    assert!(texto.contains("falta alguna de las bibliotecas"), "{texto}");
}

/// Un ejecutable de ARM64 sacado de `sano`: el sitio de la cabecera PE está en el byte 0x3C, y el
/// procesador, detrás de su firma de cuatro bytes; 0xAA64 es `IMAGE_FILE_MACHINE_ARM64`
/// (<https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>).
fn de_arm64(sano: &[u8]) -> Vec<u8> {
    const SITIO_DE_LA_CABECERA: usize = 0x3C;
    const FIRMA: usize = 4;
    const ARM64: u16 = 0xAA64;
    let sitio: [u8; 4] = sano[SITIO_DE_LA_CABECERA..][..4].try_into().unwrap();
    let procesador = usize::try_from(u32::from_le_bytes(sitio)).unwrap() + FIRMA;
    let mut otro = sano.to_vec();
    otro[procesador..][..2].copy_from_slice(&ARM64.to_le_bytes());
    otro
}

/// `--diagnostico` dice que un motor dañado, o con una biblioteca dañada, no se puede lanzar, con su
/// ruta y el motivo; de uno que se lanza, aunque conteste otra cosa, dice lo de siempre.
///
/// El motor sano es el propio Programator, que en Windows usa `VCRUNTIME140.dll`: la que hay junto al
/// ejecutable va antes que la del sistema
/// (<https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order>).
#[test]
fn el_diagnostico_dice_que_el_motor_no_se_puede_lanzar() {
    const BIBLIOTECA: &str = "VCRUNTIME140.dll";
    const DEL_EJECUTABLE: &str = "dañado o incompleto";
    const DE_UNA_BIBLIOTECA: &str = "falta alguna de las bibliotecas";
    let raiz = tempfile::tempdir().unwrap();
    let programa = raiz.path().join("programator.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_programator"), &programa).unwrap();
    let sano = std::fs::read(&programa).unwrap();
    let cortado = sano[..BYTES_DEL_CORTADO].to_vec();

    type Caso<'a> = (&'a str, &'a str, Vec<u8>, Option<Vec<u8>>, Option<&'a str>);
    let casos: [Caso; 7] = [
        ("vacio", "exe", Vec::new(), None, Some(DEL_EJECUTABLE)),
        (
            "cortado",
            "exe",
            cortado.clone(),
            None,
            Some(DEL_EJECUTABLE),
        ),
        ("arm64", "exe", de_arm64(&sano), None, Some(DEL_EJECUTABLE)),
        (
            "dll-vacia",
            "exe",
            sano.clone(),
            Some(Vec::new()),
            Some(DE_UNA_BIBLIOTECA),
        ),
        (
            "dll-cortada",
            "exe",
            sano.clone(),
            Some(cortado),
            Some(DE_UNA_BIBLIOTECA),
        ),
        ("sano", "exe", sano, None, None),
        ("raro", "cmd", b"@exit /b 3\r\n".to_vec(), None, None),
    ];
    for (nombre, extension, motor, biblioteca, motivo) in casos {
        let carpeta = raiz.path().join(nombre);
        std::fs::create_dir(&carpeta).unwrap();
        let fichero = format!("llama-server.{extension}");
        std::fs::write(carpeta.join(&fichero), motor).unwrap();
        if let Some(contenido) = biblioteca {
            std::fs::write(carpeta.join(BIBLIOTECA), contenido).unwrap();
        }
        // Sin consultar la red: la prueba solo mira el motor.
        std::fs::write(
            raiz.path().join("programator.toml"),
            format!(
                "[motor]\nbinario = \"{nombre}/{fichero}\"\nmodelo = \"m.gguf\"\n\
                 [actualizaciones]\ncomprobar = false\nmotor = \"nunca\"\n"
            ),
        )
        .unwrap();

        let texto = lo_que_dice_el_de(&programa, raiz.path(), &["--diagnostico"]);

        assert_eq!(
            texto.contains("SIN CUDA"),
            motivo.is_none(),
            "{nombre}: {texto}"
        );
        let linea = texto.lines().find(|l| l.contains("NO SE PUEDE LANZAR"));
        assert_eq!(linea.is_some(), motivo.is_some(), "{nombre}: {texto}");
        if let (Some(linea), Some(motivo)) = (linea, motivo) {
            assert!(linea.contains(&fichero), "{nombre}: {texto}");
            assert!(texto.contains(motivo), "{nombre}: {texto}");
        }
    }
}
