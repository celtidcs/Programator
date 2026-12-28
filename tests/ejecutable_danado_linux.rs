//! Un motor dañado o de otro procesador en Linux, lanzado como lo lanza el programa: a través de su
//! lanzador ligado, que acaba en `/bin/sh` cuando el núcleo no reconoce el fichero
//! (`plataforma::ejecutable_de_linux`). Las pruebas de la biblioteca lo lanzan sin él y no lo ven.

#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use programator::config::Config;
use programator::error::Error;
use programator::motor::clave::ClaveDelMotor;
use programator::motor::encaje::{CapasPedidas, EnCpu};
use programator::motor::proceso::{Reparto, ServidorLocal};
use programator::motor::version_del_motor::compilacion_instalada;
use programator::registro_tecnico::RegistroNulo;

/// Lo que se deja del ejecutable cortado: no caben todos sus segmentos.
const BYTES_DEL_CORTADO: usize = 300;
/// El byte bajo de `e_machine` y el valor de `EM_S390`, un procesador que no es el de ningún equipo
/// de pruebas (<https://man7.org/linux/man-pages/man5/elf.5.html>).
const SITIO_DEL_PROCESADOR: usize = 18;
const EM_S390: u8 = 22;

/// Un `llama-server` ejecutable con ese contenido, en su propia subcarpeta.
fn motor(carpeta: &Path, nombre: &str, contenido: &[u8]) -> PathBuf {
    let subcarpeta = carpeta.join(nombre);
    std::fs::create_dir(&subcarpeta).unwrap();
    std::fs::write(subcarpeta.join("m.gguf"), b"no es un gguf").unwrap();
    let ruta = subcarpeta.join("llama-server");
    std::fs::write(&ruta, contenido).unwrap();
    std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o755)).unwrap();
    ruta
}

/// Uno vacío, uno cortado, uno de texto y uno entero de otro procesador, sacados de Programator.
fn motores_danados(carpeta: &Path) -> Vec<PathBuf> {
    let sano = std::fs::read(env!("CARGO_BIN_EXE_programator")).unwrap();
    let mut de_otro_procesador = sano.clone();
    de_otro_procesador[SITIO_DEL_PROCESADOR] = EM_S390;
    vec![
        motor(carpeta, "vacio", b""),
        motor(carpeta, "cortado", &sano[..BYTES_DEL_CORTADO]),
        motor(carpeta, "texto", b"b100"),
        motor(carpeta, "de-otro-procesador", &de_otro_procesador),
    ]
}

/// Lo que escribe `--comprobar-motor` con ese motor.
fn lo_que_dice_la_comprobacion(binario: &Path) -> String {
    let salida = Command::new(env!("CARGO_BIN_EXE_programator"))
        .args(["--comprobar-motor", binario.to_str().unwrap(), "m.gguf"])
        .current_dir(binario.parent().unwrap())
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    )
}

/// `--comprobar-motor` dice que está dañado y cómo reponerlo, y no ofrece contárselo al autor.
#[test]
fn comprobar_un_motor_danado_dice_como_reponerlo() {
    let carpeta = tempfile::tempdir().unwrap();
    for danado in motores_danados(carpeta.path()) {
        let texto = lo_que_dice_la_comprobacion(&danado);
        assert!(texto.contains("dañado o incompleto"), "{danado:?}: {texto}");
        assert!(
            texto.contains("--rehacer --sin-modelo"),
            "{danado:?}: {texto}"
        );
        assert!(!texto.contains("issues/new"), "{danado:?}: {texto}");
        assert!(
            texto.contains("si es un guion, tiene que empezar por «#!»"),
            "{danado:?}: {texto}"
        );
    }
}

/// A un motor que no se puede lanzar no se le pregunta la versión: contestaría `/bin/sh` por él. Con
/// su `#!`, el mismo guion sí contesta.
#[test]
fn la_version_no_se_pregunta_a_lo_que_no_se_puede_lanzar() {
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );
    let carpeta = tempfile::tempdir().unwrap();
    let orden = "echo 'version: 0.4.1-dev (build 10993, commit 583926e3a)'\n";
    let sin_interprete = motor(carpeta.path(), "sin", orden.as_bytes());
    let con_interprete = motor(
        carpeta.path(),
        "con",
        format!("#!/bin/sh\n{orden}").as_bytes(),
    );
    assert_eq!(compilacion_instalada(&sin_interprete), None);
    assert!(compilacion_instalada(&con_interprete).is_some());
}

/// Un guion con su `#!` sigue valiendo como motor: este acepta las opciones.
#[test]
fn un_guion_con_su_interprete_vale_como_motor() {
    let carpeta = tempfile::tempdir().unwrap();
    let guion = motor(carpeta.path(), "guion", b"#!/bin/sh\nexit 0\n");
    let texto = lo_que_dice_la_comprobacion(&guion);
    assert!(!texto.contains("dañado o incompleto"), "{texto}");
    assert!(texto.contains("bien"), "{texto}");
}

/// El arranque del ciclo tampoco lanza uno dañado: antes salía como un motor que se cerró solo.
#[test]
fn arrancar_un_motor_danado_dice_que_lo_esta() {
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );
    let carpeta = tempfile::tempdir().unwrap();
    let config = Config::interpretar(
        "[motor]\nmodelo = \"m.gguf\"\n",
        &carpeta.path().join("programator.toml"),
    )
    .unwrap();
    for danado in motores_danados(carpeta.path()) {
        let fallo = ServidorLocal::arrancar(
            &config.motor,
            &danado,
            Path::new("m.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(0),
                en_cpu: EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("clave"),
            Arc::new(RegistroNulo),
        )
        .err();
        assert!(
            matches!(&fallo, Some(Error::MotorQueNoEmpieza(texto)) if texto.contains("dañado o incompleto")),
            "{danado:?}: {fallo:?}"
        );
    }
}
