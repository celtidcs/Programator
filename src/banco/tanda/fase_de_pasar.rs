//! La fase 1 de una tanda con el motor de verdad: abre la carpeta de la tanda, mide el modelo,
//! carga el motor, pasa cada encargo con cada semilla guardándolo en disco en cuanto termina y
//! apaga el motor si lo arrancó. Cada paso es una función con nombre; el recorrido en sí está en
//! `recorrido`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::arnes_del_banco::ArnesDelBanco;
use super::carpeta_nueva::abrir_la_carpeta_de_la_tanda;
use super::datos_de_la_tanda::{datos_de_la_tanda, Medido};
use super::recorrido::{pasar_encargos, Recorrido};
use super::{Pasado, CARPETA_DE_TRABAJO};
use crate::banco::comprobacion::local::CARPETA_DE_COMPROBACION;
use crate::banco::config::ConfigBanco;
use crate::banco::ejecucion::Reloj;
use crate::banco::ficha::Encargo;
use crate::banco::lugar::{hay_codigo_que_comprobar, LugarElegido};
use crate::banco::mensajes;
use crate::banco::pasadas::{self, PasadaGuardada, PasadasDeTanda};
use crate::banco::resultados::DatosDeTanda;
use crate::config::{Config, Muestreo};
use crate::error::{Error, Resultado};
use crate::ficheros::crear_carpeta;
use crate::motor::carpeta_de_modelos::{bytes_del_modelo, huella_del_modelo};
use crate::motor::proceso::ServidorLocal;
use crate::motor::version_del_motor::compilacion_del_motor;
use crate::motores::preparar::{
    asegurar_motor_con_muestreo, cargar_midiendo, Carga, DesenlaceDeCarga,
};
use crate::terminal::Terminal;

/// Lo que deja la fase 1 para la fase 2.
pub(super) struct TandaPasada<'a> {
    pub(super) carpeta: PathBuf,
    pub(super) pasados: Vec<Pasado<'a>>,
    pub(super) datos: DatosDeTanda,
}

/// El banco ya leído y probado: su carpeta, su configuración, sus encargos y dónde se comprobará.
/// Los encargos llevan su propia vida, `'a`, porque la tanda pasada los sigue mirando.
#[derive(Clone, Copy)]
pub(super) struct BancoCargado<'b, 'a> {
    pub(super) carpeta: &'b Path,
    pub(super) config: &'b ConfigBanco,
    pub(super) encargos: &'a [Encargo],
    pub(super) lugar: &'b LugarElegido<'b>,
}

/// La fase 1: carga el motor, pasa cada encargo con cada semilla, lo guarda en disco y apaga el
/// motor si lo arrancó. `reloj` mide la carga del motor y el tiempo máximo de cada encargo.
pub(super) fn pasar_con_el_motor<'a>(
    config: &Config,
    el_banco: BancoCargado<'_, 'a>,
    version: &str,
    reloj: &mut dyn Reloj,
    terminal: &dyn Terminal,
) -> Resultado<TandaPasada<'a>> {
    let BancoCargado {
        carpeta: carpeta_banco,
        config: banco,
        encargos,
        lugar,
    } = el_banco;
    let config = &banco.para_la_tanda(config);
    let (ruta_modelo, nombre_modelo) = modelo_que_se_mide(config)?;

    let ahora = crate::calendario::ahora_local();
    let carpeta = abrir_la_carpeta_de_la_tanda(carpeta_banco, &ahora, &nombre_modelo)?;
    let trabajo = carpeta.join(CARPETA_DE_TRABAJO);
    crear_carpeta(&trabajo)?;
    contar_el_inicio(encargos, banco, lugar, &carpeta, terminal);

    let huella = huella_que_se_guarda(&ruta_modelo, terminal)?;
    let tamano = bytes_del_modelo(&ruta_modelo).ok();
    let binario = config.ruta_del_motor().map(|motor| motor.ruta);
    let compilacion = compilacion_del_motor(binario.as_deref());

    let tope = Duration::from_secs(banco.tiempo_maximo_encargo_segundos);
    let mut servidor = None;
    let carga = cargar_el_motor(
        config,
        &muestreo_de_la_semilla(config, banco, config.muestreo.semilla),
        &mut servidor,
        tope,
        reloj,
        terminal,
    )?;

    let datos = datos_de_la_tanda(
        Medido {
            modelo: nombre_modelo,
            huella_sha256: huella,
            tamano,
            compilacion_motor: compilacion,
            encargos: encargos.len(),
            carga: carga.as_ref(),
        },
        version,
        &ahora,
        banco,
        lugar,
        config,
    );
    // Lo de la GPU va a disco en cuanto se mide: si la fase 2 falla, no se pierde.
    let mut guardadas = PasadasDeTanda {
        tanda: datos.clone(),
        pasadas: Vec::new(),
    };
    pasadas::guardar(&guardadas, &carpeta)?;

    let arnes = ArnesDelBanco::de_la_config(config)?;
    let pasados = pasar_encargos(
        &Recorrido {
            encargos,
            semillas: &banco.semillas,
            carpeta_de_trabajo: &trabajo,
            // Lo que ya se espera a que cargue o, si es más, a que dé señales de vida.
            espera_del_motor: tope.max(Duration::from_secs(config.motor.tiempo_lectura_segundos)),
        },
        &arnes.preparacion(config, &banco.buzon_que_encarga, tope),
        &arnes.ajustes(config, terminal),
        &mut |semilla| {
            asegurar_motor_con_muestreo(
                config,
                &muestreo_de_la_semilla(config, banco, semilla),
                &mut servidor,
                terminal,
            )
        },
        reloj,
        &mut |linea| terminal.decir(&linea),
        &mut |pasado| {
            guardadas.pasadas.push(PasadaGuardada::de(pasado));
            pasadas::guardar(&guardadas, &carpeta)
        },
    )?;
    // Se apaga antes de las pruebas, si lo arrancó el banco: la tarjeta ya no hace falta.
    drop(servidor.take());

    Ok(TandaPasada {
        carpeta,
        pasados,
        datos,
    })
}

/// La ruta del modelo que mide la tanda y el nombre con que se guarda. Sin `motor.modelo` no hay
/// qué medir.
fn modelo_que_se_mide(config: &Config) -> Resultado<(PathBuf, String)> {
    let Some(modelo) = config.ruta_del_modelo() else {
        return Err(Error::ConfiguracionDelMotor(
            crate::banco::mensajes::banco_sin_modelo(),
        ));
    };
    let nombre_modelo = crate::motor::fichero_de_modelo::nombre_de_modelo(&modelo.ruta)
        .unwrap_or_else(|| modelo.ruta.display().to_string());
    Ok((modelo.ruta, nombre_modelo))
}

/// La huella con que la tanda y el registro conocen el modelo de `ruta`, el de [`modelo_que_se_mide`].
/// Avisa antes: con un modelo grande tarda.
fn huella_que_se_guarda(ruta: &Path, terminal: &dyn Terminal) -> Resultado<String> {
    terminal.avisar(&mensajes::mensaje_calculando_huella(ruta));
    huella_del_modelo(ruta)
}

/// El muestreo de la configuración con la semilla dada y la temperatura del banco.
fn muestreo_de_la_semilla(config: &Config, banco: &ConfigBanco, semilla: i64) -> Muestreo {
    Muestreo {
        semilla,
        temperatura: banco.temperatura,
        ..config.muestreo.clone()
    }
}

/// Cuenta en la terminal qué se va a pasar y dónde quedará.
fn contar_el_inicio(
    encargos: &[Encargo],
    banco: &ConfigBanco,
    lugar: &LugarElegido,
    carpeta: &Path,
    terminal: &dyn Terminal,
) {
    terminal.decir(&mensajes::mensaje_de_inicio(&mensajes::Inicio {
        encargos: encargos.len(),
        semillas: &banco.semillas,
        carpeta_de_comprobacion: lugar.para_contar(&carpeta.join(CARPETA_DE_COMPROBACION)),
        hay_codigo_que_comprobar: hay_codigo_que_comprobar(encargos),
        resultados: carpeta,
    }));
}

/// Carga el motor midiendo lo que cuesta y lo cuenta. Devuelve la carga medida, o nada si el motor
/// ya estaba y no es de Programator; que no cargue dentro del tope es un fallo de la tanda.
fn cargar_el_motor(
    config: &Config,
    muestreo: &Muestreo,
    servidor: &mut Option<ServidorLocal>,
    tope: Duration,
    reloj: &mut dyn Reloj,
    terminal: &dyn Terminal,
) -> Resultado<Option<Carga>> {
    match cargar_midiendo(config, muestreo, servidor, tope, reloj, terminal)? {
        DesenlaceDeCarga::Listo(carga) => {
            contar_la_carga(&carga, terminal);
            Ok(Some(carga))
        }
        DesenlaceDeCarga::Ajeno => {
            terminal.decir(&mensajes::mensaje_motor_ajeno());
            Ok(None)
        }
        DesenlaceDeCarga::TiempoAgotado => Err(Error::Banco(mensajes::mensaje_carga_agotada(tope))),
    }
}

fn contar_la_carga(carga: &Carga, terminal: &dyn Terminal) {
    terminal.decir(&mensajes::mensaje_motor_cargado(
        carga.capas,
        &carga.reparto,
        carga.vram_mib,
        carga.duracion,
    ));
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::ficheros::huella_sha256;
    use crate::motor::encaje::RepartoMedido;
    use crate::motor::partes::huella_del_conjunto;
    use crate::terminal::TerminalDeMentira;

    #[test]
    fn al_cargar_se_cuenta_lo_que_se_quedo_en_la_ram() {
        let terminal = TerminalDeMentira::default();
        let carga = Carga {
            capas: Some(20),
            reparto: RepartoMedido {
                ffn_en_cpu: 3,
                ..Default::default()
            },
            vram_mib: None,
            vram_calculada_mib: None,
            vram_libre_antes_mib: None,
            duracion: Duration::from_secs(4),
            tarjeta: None,
        };
        contar_la_carga(&carga, &terminal);
        let (_, texto) = terminal.capturado().remove(0);
        assert!(texto.contains("la FFN de las 3 primeras capas"), "{texto}");
    }

    /// Las dos paran al no encontrar el modelo, con su carpeta ya abierta: así no hace falta motor. Da
    /// igual si cambia el minuto entre una y otra: tienen que quedar dos.
    #[test]
    fn dos_tandas_seguidas_abren_dos_carpetas() {
        let carpeta = tempfile::tempdir().unwrap();
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"no-esta.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let el_banco = BancoCargado {
            carpeta: carpeta.path(),
            config: &ConfigBanco::default(),
            encargos: &[],
            lugar: &LugarElegido::Ninguno,
        };
        for _ in 0..2 {
            let mut reloj = crate::reloj::RelojReal::desde_ahora();
            let terminal = TerminalDeMentira::default();
            assert!(pasar_con_el_motor(&config, el_banco, "0", &mut reloj, &terminal).is_err());
        }
        let resultados = carpeta.path().join(super::super::CARPETA_DE_RESULTADOS);
        assert_eq!(std::fs::read_dir(resultados).unwrap().count(), 2);
    }

    /// La tanda se guarda con el nombre y la huella del modelo, no con los de una de sus partes.
    #[test]
    fn de_un_partido_se_mide_el_modelo_y_no_una_parte() {
        let carpeta = tempfile::tempdir().unwrap();
        for parte in ["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"] {
            std::fs::write(carpeta.path().join(parte), parte).unwrap();
        }
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"p-00002-of-00002.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let (ruta, nombre) = modelo_que_se_mide(&config).unwrap();
        assert_eq!(ruta, carpeta.path().join("p-00001-of-00002.gguf"));
        assert_eq!(nombre, "p");

        let segunda = carpeta.path().join("p-00002-of-00002.gguf");
        let de_las_dos = [ruta.as_path(), segunda.as_path()].map(|f| huella_sha256(f).unwrap());
        assert_eq!(
            huella_que_se_guarda(&ruta, &TerminalDeMentira::default()).unwrap(),
            huella_del_conjunto(&de_las_dos)
        );
    }
}
