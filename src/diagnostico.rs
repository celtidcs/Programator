//! Lo que Programator averigua de la máquina al arrancar: qué GPU hay, qué motor está instalado,
//! qué modelo y cuántas capas caben.
//!
//! **Es la contraparte impura de `informe`.** Aquí se mide, se abre el GGUF y se mira el disco;
//! allí solo se redacta el texto con lo que ya se sabe. Separarlos es lo que permite probar todos
//! los desenlaces del informe sin GPU, sin motor y sin modelo, y es la misma frontera que hay
//! entre `encaje/reparto.rs` —aritmética pura— y `encaje::resolver`, que orquesta.

use crate::config::{Config, MotorConfig};
use crate::informe::{
    linea_de_encaje, modelo_sin_pesar, ResumenModelo, ENCAJE_SIN_FICHERO, ENCAJE_SIN_MODELO,
};
use crate::motor::compatibilidad::instalado;
use crate::motor::encaje::{CapasPedidas, MedidaDelBanco};
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::mensajes::{
    aviso_con_la_ram, como_aviso_del_arranque, el_ciclo_no_atendera, encaje_que_el_ciclo_no_carga,
};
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
            if let Some(aviso) = config
                .ruta_del_motor()
                .and_then(|motor| instalado::aviso_antes_de_lanzar(&motor.ruta, &ruta_modelo))
            {
                terminal.avisar(&como_aviso_del_arranque(&aviso));
            }
            let memoria = MemoriaDelEquipo {
                gpu: gpu.as_ref(),
                ram,
                tope_ram,
            };
            let (encaje, capas) = encaje_del_modelo(
                &config.motor,
                &ruta_modelo,
                memoria,
                medida.as_ref(),
                terminal,
            );
            (modelo, encaje, capas.and_then(CapasPedidas::numero))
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

/// Lo medido de la memoria del equipo que pesa en el encaje: la tarjeta, la RAM y el tope de RAM
/// ya recortado.
#[derive(Clone, Copy)]
struct MemoriaDelEquipo<'a> {
    gpu: Option<&'a Gpu>,
    ram: Option<Ram>,
    tope_ram: Option<u64>,
}

/// La línea «Encaje:» de un modelo cuyo fichero está, y las capas que se pedirían (`None` si no
/// se cargaría con ninguna). Si el ciclo no lo atendería, con la misma decisión que toma antes de
/// cargarlo, lo avisa ya por `terminal`, y la línea no promete ninguna carga.
fn encaje_del_modelo(
    config: &MotorConfig,
    ruta_modelo: &Path,
    memoria: MemoriaDelEquipo,
    medida: Option<&MedidaDelBanco>,
    terminal: &dyn Terminal,
) -> (String, Option<CapasPedidas>) {
    let resolucion = match encaje::resolver(config, ruta_modelo, memoria.gpu, medida) {
        Ok(resolucion) => resolucion,
        Err(motivo) => {
            terminal.avisar(&el_ciclo_no_atendera(&motivo));
            return (encaje_que_el_ciclo_no_carga(&motivo), None);
        }
    };
    let en_ram = resolucion
        .capas
        .numero()
        .and_then(|capas| encaje::ram_calculada(config, ruta_modelo, capas, resolucion.en_cpu));
    let no_se_atiende =
        encaje::por_que_no_se_atiende(config, ruta_modelo, memoria.gpu, memoria.tope_ram);
    let encaje = match no_se_atiende {
        Some(motivo) => {
            terminal.avisar(&el_ciclo_no_atendera(&motivo));
            encaje_que_el_ciclo_no_carga(&con_lo_de_la_ram(resolucion.aviso, en_ram))
        }
        None => encaje_con_la_ram(
            resolucion.aviso,
            resolucion.capas,
            en_ram,
            memoria.tope_ram,
            memoria.ram,
        ),
    };
    (encaje, Some(resolucion.capas))
}

/// El aviso del encaje con lo que va a la RAM, si va algo.
fn con_lo_de_la_ram(aviso: String, en_ram: Option<u64>) -> String {
    match en_ram {
        Some(bytes) if bytes > 0 => aviso_con_la_ram(&aviso, bytes / BYTES_POR_MIB),
        _ => aviso,
    }
}

/// La línea «Encaje:» con lo que va a la RAM y, si no cabe, por qué. Si no cabe en el tope no se
/// carga, así que no dice cuántas capas se pedirán (en las pruebas manuales: «no se carga…; se
/// pedirán 18 capas»). El aviso de que la RAM disponible no llega es una frase entera, y va
/// después de las capas (en las pruebas manuales: «… ram_maxima_mib.; se pedirán 25 capas»).
fn encaje_con_la_ram(
    aviso: String,
    capas: CapasPedidas,
    en_ram: Option<u64>,
    tope_ram: Option<u64>,
    ram: Option<Ram>,
) -> String {
    let aviso = con_lo_de_la_ram(aviso, en_ram);
    match veredicto_de_ram(en_ram, tope_ram, ram) {
        VeredictoDeRam::Cabe => linea_de_encaje(aviso, capas),
        VeredictoDeRam::CabeConAviso(motivo) => {
            format!("{}. {motivo}", linea_de_encaje(aviso, capas))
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

    /// El diagnóstico avisa de un modelo más nuevo que el motor instalado, con lo que no reconoce.
    #[test]
    fn avisa_del_modelo_mas_nuevo_que_el_motor() {
        use crate::motor::compatibilidad::instalado::pruebas_apoyo::{
            modelo, motor_anterior_a_qwen4,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_anterior_a_qwen4(carpeta.path());
        let (_d, gguf) = modelo("qwen4exp", "qwen4");
        let ruta = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta,
            format!(
                "[motor]\nbinario = {:?}\nmodelo = {:?}\n",
                motor.display().to_string(),
                gguf.display().to_string()
            ),
        )
        .unwrap();
        let config = Config::cargar(&ruta).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();

        reunir_datos_de_arranque(&config, &terminal);

        let avisos = terminal.avisos();
        assert!(avisos.iter().any(|a| a.contains("«qwen4»")), "{avisos:?}");
        // Visto en las pruebas manuales: salía en minúscula y sin el icono de los demás avisos.
        assert!(
            avisos
                .iter()
                .any(|a| a.starts_with("⚠️ Este modelo es más nuevo que tu motor (b10993)")),
            "{avisos:?}"
        );
    }

    /// El modelo de juguete (cuatro capas de 1 MiB) con contexto 512 y sin margen, en una
    /// configuración cargada del TOML como la del usuario.
    fn config_del_juguete(ruta: &Path) -> (tempfile::TempDir, Config) {
        let carpeta = tempfile::tempdir().unwrap();
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(
            &toml,
            format!(
                "[motor]\nmodelo = {:?}\ncontexto = 512\nmargen_vram_mib = 0\n",
                ruta.display().to_string()
            ),
        )
        .unwrap();
        let config = Config::cargar(&toml).unwrap();
        (carpeta, config)
    }

    /// Visto con Qwen4 en una tarjeta de 16 GiB: el arranque decía «se pedirán 25 capas» y el ciclo
    /// rechazaba después todos los encargos. Con 2,75 MiB de tarjeta caben dos de las cuatro capas
    /// del juguete, por debajo de los tres cuartos: el arranque avisa ya, con el motivo del ciclo,
    /// y la línea no promete capas.
    #[test]
    fn si_el_ciclo_no_atenderia_el_modelo_el_arranque_lo_avisa() {
        use crate::motor::gguf::pruebas_apoyo::gguf_de_juguete;
        let (_d, gguf) = gguf_de_juguete();
        let (_c, config) = config_del_juguete(&gguf);
        let tarjeta = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 11 * 256 * 1024,
            vram_libre: 11 * 256 * 1024,
        };
        let memoria = MemoriaDelEquipo {
            gpu: Some(&tarjeta),
            ram: None,
            tope_ram: None,
        };
        let terminal = crate::terminal::TerminalDeMentira::default();

        let (encaje, _) = encaje_del_modelo(&config.motor, &gguf, memoria, None, &terminal);

        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].starts_with("⛔ "), "{avisos:?}");
        assert!(avisos[0].contains("no atenderá"), "{avisos:?}");
        assert!(avisos[0].contains("2 de sus 4 capas"), "{avisos:?}");
        assert!(!encaje.contains("se pedirán"), "{encaje}");
        assert!(encaje.contains("no cargará"), "{encaje}");

        // Con un tope de RAM en el que cabe lo que no va a la tarjeta, el ciclo sí lo atiende: ni
        // aviso ni línea sin carga.
        let terminal = crate::terminal::TerminalDeMentira::default();
        let con_tope = MemoriaDelEquipo {
            tope_ram: Some(3 * 1024 * 1024),
            ..memoria
        };
        let (encaje, capas) = encaje_del_modelo(&config.motor, &gguf, con_tope, None, &terminal);
        assert!(terminal.avisos().is_empty(), "{:?}", terminal.avisos());
        let capas = capas.unwrap().numero().unwrap();
        assert!(
            encaje.ends_with(&format!("se pedirán {capas} capas")),
            "{encaje}"
        );

        // Sin tarjeta medida no se sabe: en la duda se intenta, como en el ciclo.
        let terminal = crate::terminal::TerminalDeMentira::default();
        let sin_tarjeta = MemoriaDelEquipo {
            gpu: None,
            ..memoria
        };
        encaje_del_modelo(&config.motor, &gguf, sin_tarjeta, None, &terminal);
        assert!(terminal.avisos().is_empty(), "{:?}", terminal.avisos());
    }

    /// Con `capas_gpu = "auto"`, una arquitectura cuya memoria no se calcula y algo fijado en la
    /// CPU, no se carga con ninguna cifra: el arranque lo avisa una vez, la línea no promete capas
    /// y no hay capas que contar.
    #[test]
    fn sin_cifra_de_capas_el_arranque_lo_avisa_y_no_promete_capas() {
        use crate::motor::gguf::pruebas_apoyo::gguf_de_juguete_de;
        let (_d, gguf) = gguf_de_juguete_de("kimi-linear");
        let (_c, mut config) = config_del_juguete(&gguf);
        config.motor.reparto.expertos_en_cpu = crate::config::CapasEnCpu::Fijas(1);
        let tarjeta = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 1 << 30,
            vram_libre: 1 << 30,
        };
        let memoria = MemoriaDelEquipo {
            gpu: Some(&tarjeta),
            ram: None,
            tope_ram: None,
        };
        let terminal = crate::terminal::TerminalDeMentira::default();

        let (encaje, capas) = encaje_del_modelo(&config.motor, &gguf, memoria, None, &terminal);

        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("escribe en capas_gpu"), "{avisos:?}");
        assert!(encaje.contains("no cargará"), "{encaje}");
        assert!(!encaje.contains("se pedirán"), "{encaje}");
        assert_eq!(capas, None);
    }

    /// Visto en las pruebas manuales: «… pon un tope con ram_maxima_mib.; se pedirán 25 capas».
    /// El aviso de la RAM es una frase entera y va detrás de las capas, no en medio con «;».
    #[test]
    fn el_aviso_de_la_ram_disponible_cierra_la_linea_sin_punto_y_coma() {
        let ram = Some(Ram {
            total: 32 * GIB,
            disponible: 4 * GIB,
        });
        let linea = encaje_con_la_ram(
            "caben 24 de 40 capas".into(),
            CapasPedidas::Fijas(25),
            Some(9 * GIB),
            None,
            ram,
        );
        assert!(!linea.contains(".;"), "{linea}");
        assert!(!linea.contains("; Este"), "{linea}");
        assert!(
            linea.contains("se pedirán 25 capas. Este modelo deja 9216 MiB en la RAM"),
            "{linea}"
        );
        assert!(linea.ends_with("ram_maxima_mib."), "{linea}");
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
        let no_cabe = encaje_con_la_ram(
            "caben 18 de 40".into(),
            CapasPedidas::Fijas(18),
            Some(9 * GIB),
            Some(0),
            ram,
        );
        assert!(no_cabe.contains("no se carga"), "{no_cabe}");
        assert!(!no_cabe.contains("se pedirán"), "{no_cabe}");

        let cabe = encaje_con_la_ram(
            "caben 18 de 40".into(),
            CapasPedidas::Fijas(18),
            Some(9 * GIB),
            Some(10 * GIB),
            ram,
        );
        assert!(cabe.ends_with("se pedirán 18 capas"), "{cabe}");
    }
}
