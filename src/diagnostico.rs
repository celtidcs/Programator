//! Lo que Programator averigua de la máquina al arrancar: qué GPU hay, qué motor está instalado,
//! qué modelo y cuántas capas caben.
//!
//! **Es la contraparte impura de `informe`.** Aquí se mide, se abre el GGUF y se mira el disco;
//! allí solo se redacta el texto con lo que ya se sabe. Separarlos es lo que permite probar todos
//! los desenlaces del informe sin GPU, sin motor y sin modelo, y es la misma frontera que hay
//! entre `encaje/reparto.rs` —aritmética pura— y `encaje::resolver`, que orquesta.

use crate::config::{Config, MotorConfig};
use crate::informe::{
    linea_de_encaje, modelo_sin_pesar, ResumenModelo, ENCAJE_DE_UN_INCOMPLETO, ENCAJE_SIN_FICHERO,
    ENCAJE_SIN_MODELO,
};
use crate::motor::carpeta_de_modelos::{
    bytes_del_modelo, como_se_llama, que_le_falta, texto_de_incompleto,
};
use crate::motor::compatibilidad::instalado;
use crate::motor::encaje::{CapasPedidas, EnCpu, MedidaDelBanco, Resolucion};
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::mensajes::{
    como_aviso_del_arranque, con_lo_que_va_a_la_ram, el_ciclo_no_atendera,
    encaje_que_el_ciclo_no_carga,
};
use crate::motor::proceso::MotorInstalado;
use crate::motor::topes::{
    avisos_de_los_topes, tope_de_ram, veredicto_de_ram, LimiteDeRam, RamParaElModelo,
    VeredictoDeRam,
};
use crate::motor::version_del_motor::{preguntar_la_version, RespuestaDelMotor};
use crate::motor::{encaje, gguf, hardware, proceso};
use crate::motores::preparar::medida_registrada;
use crate::terminal::Terminal;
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
    /// Lo que de esas capas se queda en la RAM, para el mismo historial.
    pub en_cpu: EnCpu,
}

/// Lo que contesta el motor configurado a `--version`; `None` sin motor configurado. Se pregunta una vez
/// por arranque y la respuesta se pasa a quien la necesita: uno que no contesta hace esperar.
pub fn preguntar_al_motor(config: &Config) -> Option<RespuestaDelMotor> {
    Some(preguntar_la_version(&config.ruta_del_motor()?.ruta))
}

/// Reúne lo que se sabe de la máquina, el motor y el modelo. Cada dato que falte se convierte en
/// su desenlace correspondiente: **nada de esto aborta el arranque**, porque el canal se puede
/// sondear sin motor y el usuario puede colocar las piezas con el programa ya corriendo.
///
/// `describir_gpu()` se llama **una sola vez** aquí, y el mismo valor sirve para el informe y para
/// `encaje::resolver`: medirla dos veces arriesgaría dos respuestas distintas en el mismo arranque.
///
/// `respuesta` es lo que contestó el motor ([`preguntar_al_motor`]).
pub fn reunir_datos_de_arranque(
    config: &Config,
    respuesta: Option<&RespuestaDelMotor>,
    terminal: &dyn Terminal,
) -> DatosReunidos {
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
            let sin_preguntar = RespuestaDelMotor::NoLaDice;
            proceso::revisar_con_su_respuesta(&ruta.ruta, respuesta.unwrap_or(&sin_preguntar))
        }
        None => MotorInstalado::NoDeclarado,
    };
    let compilacion = respuesta.and_then(RespuestaDelMotor::compilacion);

    let (modelo, encaje, resolucion) = match config.ruta_del_modelo() {
        None => (
            ResumenModelo::NoDeclarado,
            ENCAJE_SIN_MODELO.to_string(),
            None,
        ),
        Some(localizado) => {
            if let Some(aviso) = &localizado.aviso {
                terminal.avisar(&como_aviso_del_arranque(aviso));
            }
            let ruta_modelo = localizado.ruta;
            let modelo = resumir_modelo(&ruta_modelo);
            let medida = gpu
                .as_ref()
                .and_then(|gpu| medida_registrada(config, &ruta_modelo, &gpu.nombre, terminal));
            let sin_calcular = match &modelo {
                ResumenModelo::Falta { .. } => Some(ENCAJE_SIN_FICHERO),
                ResumenModelo::Incompleto(juego) => {
                    terminal.avisar(&el_ciclo_no_atendera(&texto_de_incompleto(juego)));
                    Some(ENCAJE_DE_UN_INCOMPLETO)
                }
                _ => None,
            };
            if let Some(encaje) = sin_calcular {
                return DatosReunidos {
                    gpu,
                    ram,
                    tope_ram,
                    motor,
                    modelo,
                    encaje: encaje.to_string(),
                    capas_en_gpu: None,
                    en_cpu: EnCpu::default(),
                };
            }
            if let Some(aviso) = instalado::aviso_para_la_compilacion(|| compilacion, &ruta_modelo)
            {
                terminal.avisar(&como_aviso_del_arranque(&aviso));
            }
            let memoria = MemoriaDelEquipo {
                gpu: gpu.as_ref(),
                ram,
            };
            let (encaje, resolucion) = encaje_del_modelo(
                &config.motor,
                &ruta_modelo,
                memoria,
                medida.as_ref(),
                terminal,
            );
            (modelo, encaje, resolucion)
        }
    };

    DatosReunidos {
        gpu,
        ram,
        tope_ram,
        motor,
        modelo,
        encaje,
        capas_en_gpu: resolucion.as_ref().and_then(|r| r.capas.numero()),
        en_cpu: resolucion.map(|r| r.en_cpu).unwrap_or_default(),
    }
}

/// Lo medido de la memoria del equipo que pesa en el encaje: la tarjeta y la RAM.
#[derive(Clone, Copy)]
struct MemoriaDelEquipo<'a> {
    gpu: Option<&'a Gpu>,
    ram: Option<Ram>,
}

/// La línea «Encaje:» de un modelo cuyo fichero está, y cómo se repartiría (`None` si no se
/// cargaría de ninguna manera). Si el ciclo no lo atendería, con la misma decisión que toma antes de
/// cargarlo, lo avisa ya por `terminal`, y la línea no promete ninguna carga.
fn encaje_del_modelo(
    config: &MotorConfig,
    ruta_modelo: &Path,
    memoria: MemoriaDelEquipo,
    medida: Option<&MedidaDelBanco>,
    terminal: &dyn Terminal,
) -> (String, Option<Resolucion>) {
    let ram = RamParaElModelo::nueva(config, memoria.ram);
    let resolucion = match encaje::resolver(config, ruta_modelo, memoria.gpu, medida, ram) {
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
    let no_se_atiende = encaje::por_que_no_se_atiende(config, ruta_modelo, memoria.gpu, ram);
    let aviso = con_lo_que_va_a_la_ram(&resolucion.aviso, en_ram, &config.reparto);
    let encaje = match no_se_atiende {
        Some(motivo) => {
            terminal.avisar(&el_ciclo_no_atendera(&motivo));
            encaje_que_el_ciclo_no_carga(&aviso)
        }
        None => encaje_con_la_ram(
            aviso,
            resolucion.capas,
            en_ram,
            ram.limite(resolucion.en_cpu.expertos),
            memoria.ram,
        ),
    };
    (encaje, Some(resolucion))
}

/// La línea «Encaje:» con el aviso, que ya dice lo que va a la RAM, y, si no cabe, por qué. Si no
/// cabe en el tope no se carga, así que no dice cuántas capas se pedirán (en las pruebas manuales:
/// «no se carga…; se pedirán 18 capas»). El aviso de que la RAM disponible no llega es una frase
/// entera, y va después de las capas (en las pruebas manuales: «… ram_maxima_mib.; se pedirán 25
/// capas»).
fn encaje_con_la_ram(
    aviso: String,
    capas: CapasPedidas,
    en_ram: Option<u64>,
    limite: LimiteDeRam,
    ram: Option<Ram>,
) -> String {
    match veredicto_de_ram(en_ram, limite, ram) {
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
        .map(|n| como_se_llama(&n.to_string_lossy()))
        .unwrap_or_else(|| ruta.display().to_string());

    if let Some(incompleto) = que_le_falta(ruta) {
        return ResumenModelo::Incompleto(incompleto);
    }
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
            match bytes_del_modelo(ruta) {
                Ok(bytes) => ResumenModelo::Pesado {
                    nombre,
                    capas: informe.metadatos.numero_capas,
                    bytes,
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
    use crate::unidades::BYTES_POR_MIB;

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

        let datos = reunir_datos_de_arranque(
            &config,
            None,
            &crate::terminal::TerminalDeMentira::default(),
        );

        assert_eq!(datos.encaje, ENCAJE_SIN_FICHERO);
        assert!(!datos.encaje.contains("capas"), "{}", datos.encaje);
        assert_eq!(datos.capas_en_gpu, None);
    }

    /// Con la respuesta que ya se tiene, no se le vuelve a preguntar la versión.
    #[test]
    fn al_motor_no_se_le_pregunta_la_version_dos_veces() {
        use crate::motor::tarjeta_del_motor::pruebas_apoyo::{
            lanzado_con, motor_con_cuda, CON_TARJETA,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_con_cuda(carpeta.path(), "motor", CON_TARJETA);
        let ruta = carpeta.path().join("programator.toml");
        let escrito = format!(
            "[motor]\nbinario = {:?}\nmodelo = \"m.gguf\"\n",
            motor.display().to_string()
        );
        std::fs::write(&ruta, escrito).unwrap();
        let config = Config::cargar(&ruta).unwrap();

        let respuesta = preguntar_al_motor(&config);
        assert!(matches!(respuesta, Some(RespuestaDelMotor::Version(_))));
        let terminal = crate::terminal::TerminalDeMentira::default();
        let datos = reunir_datos_de_arranque(&config, respuesta.as_ref(), &terminal);
        assert_eq!(datos.motor, MotorInstalado::ListoConCuda);
        assert_eq!(lanzado_con(&motor), ["--version", "--list-devices"]);
    }

    /// Escribe el modelo de juguete en dos partes y devuelve la configuración que lo nombra así.
    fn con_el_juguete_partido(escrito: &str) -> (tempfile::TempDir, Config) {
        use crate::motor::gguf::pruebas_apoyo::{
            escribir_partes, partir, TensorPrueba, ValorPrueba,
        };
        let pares = [
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("llama.block_count", ValorPrueba::U32(2)),
            ("llama.embedding_length", ValorPrueba::U32(512)),
            ("llama.attention.head_count", ValorPrueba::U32(8)),
        ];
        let tensores = ["blk.0.attn_q.weight", "blk.1.attn_q.weight"].map(|nombre| TensorPrueba {
            nombre: nombre.to_string(),
            dimensiones: vec![1024],
            tipo: 0,
        });
        let (carpeta, _) = escribir_partes(&partir(&pares, &tensores, &[1, 1]));
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(&toml, format!("[motor]\nmodelo = \"{escrito}\"\n")).unwrap();
        let config = Config::cargar(&toml).unwrap();
        (carpeta, config)
    }

    /// Lo que se queda en la CPU llega a quien escribe el historial de encaje.
    #[test]
    fn lo_que_va_a_la_ram_sale_en_los_datos_del_arranque() {
        let (carpeta, _) = con_el_juguete_partido("modelo");
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(
            &toml,
            "[motor]\nmodelo = \"modelo\"\ncapas_gpu = 2\nffn_en_cpu = 1\n",
        )
        .unwrap();
        let config = Config::cargar(&toml).unwrap();
        let datos = reunir_datos_de_arranque(
            &config,
            None,
            &crate::terminal::TerminalDeMentira::default(),
        );
        assert_eq!(
            datos.en_cpu,
            EnCpu {
                expertos: 0,
                ffn: 1
            }
        );
    }

    #[test]
    fn de_un_partido_se_cuenta_el_nombre_y_el_peso_de_todas_sus_partes() {
        let (carpeta, config) = con_el_juguete_partido("modelo-00002-of-00002.gguf");
        let partes = ["modelo-00001-of-00002.gguf", "modelo-00002-of-00002.gguf"];
        let en_disco = partes
            .iter()
            .map(|parte| carpeta.path().join(parte).metadata().unwrap().len())
            .sum();

        let datos = reunir_datos_de_arranque(
            &config,
            None,
            &crate::terminal::TerminalDeMentira::default(),
        );

        assert_eq!(
            datos.modelo,
            ResumenModelo::Pesado {
                nombre: "modelo (partido en 2 ficheros)".to_string(),
                capas: Some(2),
                bytes: en_disco,
            }
        );
    }

    #[test]
    fn de_un_partido_incompleto_se_dice_que_falta_y_que_no_se_atendera() {
        let (carpeta, config) = con_el_juguete_partido("modelo");
        std::fs::remove_file(carpeta.path().join("modelo-00002-of-00002.gguf")).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();

        let datos = reunir_datos_de_arranque(&config, None, &terminal);

        assert!(matches!(datos.modelo, ResumenModelo::Incompleto(_)));
        assert_eq!(datos.encaje, ENCAJE_DE_UN_INCOMPLETO);
        assert_eq!(datos.capas_en_gpu, None);
        let avisos = terminal.avisos();
        assert!(
            avisos
                .iter()
                .any(|a| a.starts_with('⛔') && a.contains("falta la parte 2 de 2")),
            "{avisos:?}"
        );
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

        let respuesta = preguntar_al_motor(&config);
        reunir_datos_de_arranque(&config, respuesta.as_ref(), &terminal);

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
        let mut con_tope = config.motor.clone();
        con_tope.ram_maxima_mib = Some(3);
        let (encaje, resolucion) = encaje_del_modelo(&con_tope, &gguf, memoria, None, &terminal);
        assert!(terminal.avisos().is_empty(), "{:?}", terminal.avisos());
        let capas = resolucion.unwrap().capas.numero().unwrap();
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

    /// La línea «Encaje:» y la lista de disponibles dicen lo mismo de un modelo de expertos: las
    /// capas de la tarjeta, los expertos de la RAM y sus MiB. Si no caben en la RAM, se carga sin
    /// moverlos y la línea dice por qué.
    #[test]
    fn el_encaje_de_un_modelo_de_expertos_dice_que_va_a_cada_memoria() {
        use crate::motor::encaje::pruebas_de_expertos::{
            config_con_expertos, gguf_de_expertos, ram, tarjeta,
        };
        use crate::motor::mensajes::expertos_de_las_primeras;
        let (_d, gguf) = gguf_de_expertos();
        let config = config_con_expertos(crate::config::CapasEnCpu::Auto);
        let ocho_mib = tarjeta(8 * BYTES_POR_MIB);
        let encaje_con = |mib: u64| {
            let terminal = crate::terminal::TerminalDeMentira::default();
            let memoria = MemoriaDelEquipo {
                gpu: Some(&ocho_mib),
                ram: ram(mib),
            };
            let (encaje, _) = encaje_del_modelo(&config, &gguf, memoria, None, &terminal);
            (encaje, terminal.avisos())
        };

        let (encaje, avisos) = encaje_con(64);
        assert!(avisos.is_empty(), "{avisos:?}");
        for dice in [
            "sus 8 capas caben".to_string(),
            expertos_de_las_primeras(2),
            "en la RAM, 2 MiB".to_string(),
            "se pedirán 9 capas".to_string(),
        ] {
            assert!(encaje.contains(&dice), "falta «{dice}»: {encaje}");
        }

        let (encaje, avisos) = encaje_con(6);
        assert!(avisos.is_empty(), "{avisos:?}");
        for dice in [
            "caben 6 de 8 capas",
            "no se mueven expertos",
            "se pedirán 7 capas",
        ] {
            assert!(encaje.contains(dice), "falta «{dice}»: {encaje}");
        }
    }

    /// Con `"auto"` escrito, lo que solo se carga con los expertos en la RAM se carga aunque no
    /// quepan: la línea promete esas capas y dice las cifras.
    #[test]
    fn el_encaje_avisa_de_los_expertos_que_auto_escrito_mueve_sin_caber() {
        use crate::motor::encaje::pruebas_de_expertos::{
            config_con_expertos, gguf_de_expertos, ram, tarjeta,
        };
        let (_d, gguf) = gguf_de_expertos();
        let config = config_con_expertos(crate::config::CapasEnCpu::Auto);
        let cuatro_mib = tarjeta(4 * BYTES_POR_MIB);
        let terminal = crate::terminal::TerminalDeMentira::default();
        let memoria = MemoriaDelEquipo {
            gpu: Some(&cuatro_mib),
            ram: ram(6),
        };
        let (encaje, _) = encaje_del_modelo(&config, &gguf, memoria, None, &terminal);
        assert!(terminal.avisos().is_empty(), "{:?}", terminal.avisos());
        for dice in [
            "se pedirán 9 capas. Los expertos se mueven",
            "este equipo puede dar 2",
        ] {
            assert!(encaje.contains(dice), "falta «{dice}»: {encaje}");
        }
    }

    /// El arranque avisa, igual que la carga, de un número de expertos escrito que no cabe en la
    /// RAM del equipo.
    #[test]
    fn el_encaje_avisa_de_un_numero_de_expertos_que_no_cabe_en_la_ram() {
        use crate::motor::encaje::pruebas_de_expertos::{
            config_con_expertos, gguf_de_expertos, ram, tarjeta,
        };
        let (_d, gguf) = gguf_de_expertos();
        let config = config_con_expertos(crate::config::CapasEnCpu::Fijas(5));
        let doce_mib = tarjeta(12 * BYTES_POR_MIB);
        let encaje_con = |mib: u64| {
            let terminal = crate::terminal::TerminalDeMentira::default();
            let memoria = MemoriaDelEquipo {
                gpu: Some(&doce_mib),
                ram: ram(mib),
            };
            encaje_del_modelo(&config, &gguf, memoria, None, &terminal).0
        };
        // Con 8 MiB y 4 de reserva quedan 4, y hacen falta algo más de 5.
        const EL_AVISO: &str = "Con los expertos que dice expertos_en_cpu";
        assert!(encaje_con(8).contains(EL_AVISO), "{}", encaje_con(8));
        assert!(!encaje_con(64).contains(EL_AVISO), "{}", encaje_con(64));
    }

    /// Con `capas_gpu = "auto"`, una arquitectura cuya memoria no se calcula y algo fijado en la
    /// CPU, no se carga con ninguna cifra: el arranque lo avisa una vez, la línea no promete capas
    /// y no hay capas que contar.
    #[test]
    fn sin_cifra_de_capas_el_arranque_lo_avisa_y_no_promete_capas() {
        use crate::motor::gguf::pruebas_apoyo::gguf_de_juguete_de;
        let (_d, gguf) = gguf_de_juguete_de("kimi-linear");
        let (_c, mut config) = config_del_juguete(&gguf);
        config.motor.reparto.expertos_en_cpu = Some(crate::config::CapasEnCpu::Fijas(1));
        let tarjeta = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 1 << 30,
            vram_libre: 1 << 30,
        };
        let memoria = MemoriaDelEquipo {
            gpu: Some(&tarjeta),
            ram: None,
        };
        let terminal = crate::terminal::TerminalDeMentira::default();

        let (encaje, resolucion) =
            encaje_del_modelo(&config.motor, &gguf, memoria, None, &terminal);

        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("escribe en capas_gpu"), "{avisos:?}");
        assert!(encaje.contains("no cargará"), "{encaje}");
        assert!(!encaje.contains("se pedirán"), "{encaje}");
        assert_eq!(resolucion, None);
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
            LimiteDeRam::Ninguno,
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
            LimiteDeRam::Tope(0),
            ram,
        );
        assert!(no_cabe.contains("no se carga"), "{no_cabe}");
        assert!(!no_cabe.contains("se pedirán"), "{no_cabe}");

        let cabe = encaje_con_la_ram(
            "caben 18 de 40".into(),
            CapasPedidas::Fijas(18),
            Some(9 * GIB),
            LimiteDeRam::Tope(10 * GIB),
            ram,
        );
        assert!(cabe.ends_with("se pedirán 18 capas"), "{cabe}");
    }
}
