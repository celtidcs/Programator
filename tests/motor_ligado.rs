//! El motor de Linux no sobrevive a Programator aunque a este lo maten con `kill -9`.
//!
//! Hace de Programator otro proceso de esta misma prueba (lo que hace `hace_de_programator`, con
//! la variable [`VARIABLE_DEL_PAPEL`]): pide el vigía como `main`, arranca un motor de mentira con
//! `ServidorLocal::arrancar` y se queda esperando. Esta prueba lo mata con `SIGKILL`, que no le deja
//! hacer nada, y mira que el motor muera.

#![cfg(target_os = "linux")]

use programator::config::Config;
use programator::motor::clave::ClaveDelMotor;
use programator::motor::encaje::{CapasPedidas, EnCpu};
use programator::motor::proceso::{Reparto, ServidorLocal};
use programator::registro_tecnico::RegistroNulo;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// La variable que convierte a este proceso de prueba en el Programator de mentira; su valor es la
/// carpeta donde deja el motor y donde el motor anota su pid.
const VARIABLE_DEL_PAPEL: &str = "PROGRAMATOR_PRUEBA_MOTOR_LIGADO";

/// Lo que vive el motor de mentira y el Programator de mentira si nadie los mata.
const VIDA: Duration = Duration::from_secs(300);

/// Lo que se espera, como mucho, a que el motor anote su pid o a que muera.
const PLAZO: Duration = Duration::from_secs(20);

/// El motor de mentira: anota su pid y se queda vivo. `exec` para que el pid anotado sea el del
/// proceso que lanzó Programator.
const MOTOR_DE_MENTIRA: &str = "#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid\"\nexec sleep 300\n";

/// Si el proceso existe y no es un zombi.
fn vive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let estado = stat[stat.rfind(')').map_or(0, |i| i + 1)..]
        .split_whitespace()
        .next();
    estado != Some("Z")
}

fn esperar(mut hasta: impl FnMut() -> bool) -> bool {
    let limite = Instant::now() + PLAZO;
    while !hasta() {
        if Instant::now() > limite {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

fn pid_del_motor(carpeta: &Path) -> Option<u32> {
    std::fs::read_to_string(carpeta.join("pid"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// El papel de Programator: solo hace algo cuando lo lanza la otra prueba.
#[test]
fn hace_de_programator() {
    let Some(carpeta) = std::env::var_os(VARIABLE_DEL_PAPEL).map(PathBuf::from) else {
        return;
    };
    programator::arbol_de_procesos::vigilar_las_ordenes_con(
        env!("CARGO_BIN_EXE_programator").into(),
    );
    let binario = carpeta.join("llama-server");
    std::fs::write(&binario, MOTOR_DE_MENTIRA).unwrap();
    let estado = Command::new("chmod").arg("755").arg(&binario).status();
    assert!(estado.unwrap().success());
    let config = Config::interpretar(
        "[motor]\nmodelo = \"m.gguf\"\n",
        &carpeta.join("programator.toml"),
    )
    .unwrap();
    let reparto = Reparto {
        capas_gpu: CapasPedidas::Fijas(0),
        en_cpu: EnCpu::default(),
        vram_libre_antes: None,
        capas_del_modelo: None,
    };
    let _motor = ServidorLocal::arrancar(
        &config.motor,
        &binario,
        Path::new("m.gguf"),
        reparto,
        &ClaveDelMotor::de_texto("clave"),
        Arc::new(RegistroNulo),
    )
    .unwrap();
    std::thread::sleep(VIDA);
}

#[test]
fn el_motor_muere_si_a_programator_lo_matan_de_golpe() {
    if std::env::var_os(VARIABLE_DEL_PAPEL).is_some() {
        return;
    }
    let carpeta = tempfile::tempdir().unwrap();
    let mut programator = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "hace_de_programator", "--test-threads", "1"])
        .env(VARIABLE_DEL_PAPEL, carpeta.path())
        .spawn()
        .unwrap();
    let anotado = esperar(|| pid_del_motor(carpeta.path()).is_some());
    let motor = pid_del_motor(carpeta.path());
    let _ = Command::new("kill")
        .args(["-9", &programator.id().to_string()])
        .status();
    let _ = programator.wait();
    assert!(anotado, "el motor de mentira no llegó a arrancar");
    let motor = motor.unwrap();

    let murio = esperar(|| !vive(motor));

    if !murio {
        let _ = Command::new("kill")
            .args(["-9", &motor.to_string()])
            .status();
    }
    assert!(murio, "el motor {motor} sobrevivió a Programator");
}
