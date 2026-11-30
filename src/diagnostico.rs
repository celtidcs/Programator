//! Lo que Programator averigua de la máquina al arrancar: qué GPU hay, qué motor está instalado,
//! qué modelo y cuántas capas caben.
//!
//! **Es la contraparte impura de `informe`.** Aquí se mide, se abre el GGUF y se mira el disco;
//! allí solo se redacta el texto con lo que ya se sabe. Separarlos es lo que permite probar todos
//! los desenlaces del informe sin GPU, sin motor y sin modelo, y es la misma frontera que hay
//! entre `encaje/reparto.rs` —aritmética pura— y `encaje::resolver`, que orquesta.

use crate::config::Config;
use crate::informe::{
    linea_de_encaje, modelo_sin_pesar, ResumenModelo, ENCAJE_SIN_FICHERO, ENCAJE_SIN_MODELO,
};
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::mensajes::aviso_con_la_ram;
use crate::motor::proceso::MotorInstalado;
use crate::motor::topes::{avisos_de_los_topes, tope_de_ram, veredicto_de_ram, VeredictoDeRam};
use crate::motor::{encaje, gguf, hardware, proceso};
use crate::motores::preparar::medida_registrada;
use crate::terminal::Terminal;
use crate::unidades::BYTES_POR_MIB;
use std::path::Path;

/// Lo que se ha podido averiguar de la máquina, el motor y el modelo al arrancar, ya reunido pero
/// todavía sin componer en texto: `ejecutar` lo pasa a `componer_informe`.
pub struct DatosReunidos {
    pub gpu: Option<Gpu>,
    pub ram: Option<Ram>,
    /// El tope de RAM que vale, ya recortado a lo que tiene el equipo.
    pub tope_ram: Option<u64>,
    pub motor: MotorInstalado,
    pub modelo: ResumenModelo,
    /// El texto listo para la línea «Encaje:»: el aviso de `encaje::resolver` con las capas que
    /// de verdad se pedirán, o una explicación de por qué no hay nada que calcular si no hay
    /// modelo declarado.
    pub encaje: String,
    /// Las capas que de verdad se van a pedir a `llama-server` (`resolucion.capas`), para quien
    /// quiera registrar el historial de encaje sin tener que volver a calcularlas ni
    /// extraerlas del texto del aviso. `None` cuando no hay modelo declarado: no hay nada que
    /// registrar.
    pub capas_en_gpu: Option<u32>,
}

/// Reúne lo que se sabe de la máquina, el motor y el modelo. Cada dato que falte se convierte en
/// su desenlace correspondiente: **nada de esto aborta el arranque**, porque el canal se puede
/// sondear sin motor y el usuario puede colocar las piezas con el programa ya corriendo.
///
/// `describir_gpu()` se llama **una sola vez** aquí, y el mismo valor sirve para el informe y para
/// `encaje::resolver`: medirla dos veces arriesgaría dos respuestas distintas en el mismo arranque.
pub fn reunir_datos_de_arranque(config: &Config, terminal: &dyn Terminal) -> DatosReunidos {
    let gpu = hardware::describir_gpu();
    let ram = hardware::describir_ram();
    for aviso in avisos_de_los_topes(&config.motor, gpu.as_ref(), ram) {
        terminal.avisar(&aviso);
    }
    let tope_ram = tope_de_ram(&config.motor, ram);

    // El aviso de quitar el «.exe» sale aquí, una vez por arranque, y no cada vez que se lanza el
    // motor.
    let motor = match config.ruta_del_motor() {
        Some(ruta) => {
            if let Some(aviso) = &ruta.aviso {
                terminal.avisar(aviso);
            }
            proceso::revisar_motor(&ruta.ruta)
        }
        None => MotorInstalado::NoDeclarado,
    };

    let (modelo, encaje, capas_en_gpu) = match &config.motor.modelo {
        None => (
            ResumenModelo::NoDeclarado,
            ENCAJE_SIN_MODELO.to_string(),
            None,
        ),
        Some(cadena) => {
            let ruta_modelo = config.resolver(cadena);
            let modelo = resumir_modelo(&ruta_modelo);
            let medida =
                config
                    .motor
                    .nombre_del_modelo()
                    .zip(gpu.as_ref())
                    .and_then(|(nombre, gpu)| {
                        medida_registrada(config, &nombre, &gpu.nombre, terminal)
                    });
            if let ResumenModelo::Falta { .. } = modelo {
                return DatosReunidos {
                    gpu,
                    ram,
                    tope_ram,
                    motor,
                    modelo,
                    encaje: ENCAJE_SIN_FICHERO.to_string(),
                    capas_en_gpu: None,
                };
            }
            let resolucion =
                encaje::resolver(&config.motor, &ruta_modelo, gpu.as_ref(), medida.as_ref());
            let en_ram = encaje::ram_calculada(
                &config.motor,
                &ruta_modelo,
                resolucion.capas,
                resolucion.en_cpu,
            );
            let encaje =
                encaje_con_la_ram(resolucion.aviso, resolucion.capas, en_ram, tope_ram, ram);
            (modelo, encaje, Some(resolucion.capas))
        }
    };

    DatosReunidos {
        gpu,
        ram,
        tope_ram,
        motor,
        modelo,
        encaje,
        capas_en_gpu,
    }
}

/// La línea «Encaje:» con lo que va a la RAM y, si no cabe, por qué. Si no cabe en el tope no se
/// carga, así que no dice cuántas capas se pedirán (en las pruebas manuales: «no se carga…; se
/// pedirán 18 capas»).
fn encaje_con_la_ram(
    aviso: String,
    capas: u32,
    en_ram: Option<u64>,
    tope_ram: Option<u64>,
    ram: Option<Ram>,
) -> String {
    let aviso = match en_ram {
        Some(bytes) if bytes > 0 => aviso_con_la_ram(&aviso, bytes / BYTES_POR_MIB),
        _ => aviso,
    };
    match veredicto_de_ram(en_ram, tope_ram, ram) {
        VeredictoDeRam::Cabe => linea_de_encaje(aviso, capas),
        VeredictoDeRam::CabeConAviso(motivo) => {
            linea_de_encaje(format!("{aviso}; {motivo}"), capas)
        }
        VeredictoDeRam::NoCabe(motivo) => format!("{aviso}; {motivo}"),
    }
}

/// Pesa y describe el modelo configurado, sin abortar si falta o si no se puede leer.
fn resumir_modelo(ruta: &Path) -> ResumenModelo {
    let nombre = ruta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ruta.display().to_string());

    if !ruta.is_file() {
        return ResumenModelo::Falta {
            ruta: ruta.to_path_buf(),
        };
    }

    match gguf::leer_modelo(ruta) {
        Ok(informe) => {
            // El tamaño en disco no sale de la cabecera del GGUF: `leer_modelo` no llega a leer
            // los pesos, así que se pregunta al sistema de ficheros aparte. Si esa pregunta
            // falla, el modelo pasa a `Ilegible`: un dato que no se sabe no puede aparecer como
            // si pesara 0,0 GiB.
            match std::fs::metadata(ruta) {
                Ok(metadatos_fichero) => ResumenModelo::Pesado {
                    nombre,
                    capas: informe.metadatos.numero_capas,
                    bytes: metadatos_fichero.len(),
                },
                Err(causa) => ResumenModelo::Ilegible {
                    nombre,
                    causa: modelo_sin_pesar(&causa),
                },
            }
        }
        Err(fallo) => ResumenModelo::Ilegible {
            nombre,
            causa: fallo.to_string(),
        },
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Sin modelo, la línea «Encaje:» no habla de 99 capas.
    #[test]
    fn sin_el_fichero_del_modelo_el_encaje_no_habla_de_capas() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta,
            "[motor]\nmodelo = \"modelos/no-existe.gguf\"\ncapas_gpu = \"auto\"\n",
        )
        .unwrap();
        let config = Config::cargar(&ruta).unwrap();

        let datos =
            reunir_datos_de_arranque(&config, &crate::terminal::TerminalDeMentira::default());

        assert_eq!(datos.encaje, ENCAJE_SIN_FICHERO);
        assert!(!datos.encaje.contains("capas"), "{}", datos.encaje);
        assert_eq!(datos.capas_en_gpu, None);
    }

    const GIB: u64 = 1 << 30;

    /// Visto en las pruebas manuales: si no cabe en el tope de RAM no se carga, y la línea no dice cuántas
    /// capas se pedirán. Si cabe, sí.
    #[test]
    fn si_no_cabe_en_el_tope_de_ram_el_encaje_no_promete_capas() {
        let ram = Some(Ram {
            total: 32 * GIB,
            disponible: 20 * GIB,
        });
        let no_cabe = encaje_con_la_ram("caben 18 de 40".into(), 18, Some(9 * GIB), Some(0), ram);
        assert!(no_cabe.contains("no se carga"), "{no_cabe}");
        assert!(!no_cabe.contains("se pedirán"), "{no_cabe}");

        let cabe = encaje_con_la_ram(
            "caben 18 de 40".into(),
            18,
            Some(9 * GIB),
            Some(10 * GIB),
            ram,
        );
        assert!(cabe.ends_with("se pedirán 18 capas"), "{cabe}");
    }
}
