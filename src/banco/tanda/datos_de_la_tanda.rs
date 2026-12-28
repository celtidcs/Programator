//! Lo que se guarda de una tanda para poder repetirla y compararla, compuesto sin tocar el disco
//! ni el motor: el nombre de su carpeta y sus datos a partir de lo que ya se midió.

use std::path::{Path, PathBuf};

use super::pasadas_pedidas::pasadas_del_banco;
use super::CARPETA_DE_RESULTADOS;
use crate::banco::config::ConfigBanco;
use crate::banco::lugar::LugarElegido;
use crate::banco::resultados::{AjustesDelMotor, DatosDeTanda};
use crate::config::Config;
use crate::motor::encaje::RepartoMedido;
use crate::motores::preparar::Carga;

/// Cómo se nombra la carpeta de una tanda delante del modelo: ordena por fecha al listarlas y no
/// lleva espacios ni dos puntos, que Windows no admite en un nombre de carpeta.
const FORMATO_DE_LA_CARPETA_DE_LA_TANDA: &str = "%Y-%m-%d-%H%M";

/// Lo que se midió del modelo y del motor antes de pasar los encargos.
pub(super) struct Medido<'a> {
    pub(super) modelo: String,
    pub(super) huella_sha256: String,
    /// Los bytes del modelo, con todas sus partes, si se han podido mirar.
    pub(super) tamano: Option<u64>,
    pub(super) compilacion_motor: String,
    /// Cuántos encargos tiene el banco.
    pub(super) encargos: usize,
    /// Lo que costó cargar el motor, si lo arrancó el banco.
    pub(super) carga: Option<&'a Carga>,
}

/// La carpeta de una tanda nueva: en la de resultados del banco, con la fecha delante del modelo.
pub(super) fn carpeta_de_la_tanda(
    carpeta_banco: &Path,
    ahora: &crate::calendario::FechaHoraLocal,
    nombre_modelo: &str,
) -> PathBuf {
    carpeta_banco.join(CARPETA_DE_RESULTADOS).join(format!(
        "{}-{nombre_modelo}",
        ahora.strftime(FORMATO_DE_LA_CARPETA_DE_LA_TANDA)
    ))
}

/// Los datos de la tanda con lo medido, la configuración del banco y el lugar donde se comprobará.
pub(super) fn datos_de_la_tanda(
    medido: Medido,
    version: &str,
    ahora: &crate::calendario::FechaHoraLocal,
    banco: &ConfigBanco,
    lugar: &LugarElegido,
    config: &Config,
) -> DatosDeTanda {
    let carga = medido.carga;
    let encargos = medido.encargos;
    DatosDeTanda {
        modelo: medido.modelo,
        huella_sha256: medido.huella_sha256,
        tamano: medido.tamano,
        compilacion_motor: medido.compilacion_motor,
        version_programator: version.to_string(),
        fecha: ahora
            .strftime(crate::protocolo::canal::FORMATO_DE_LA_MARCA_DE_TIEMPO)
            .to_string(),
        semillas: banco.semillas.clone(),
        temperatura: decimal_de_la_configuracion(banco.temperatura),
        margen_lineas: banco.margen_lineas,
        tiempo_maximo_encargo_segundos: banco.tiempo_maximo_encargo_segundos,
        pasadas_pedidas: Some(pasadas_del_banco(encargos, &banco.semillas)),
        pasadas_segun_el_banco: None,
        maquina_de_comprobacion: lugar.nombre(),
        capas_en_gpu: carga.and_then(|c| c.capas),
        reparto: reparto_de_la_carga(carga),
        vram_ocupada_mib: carga.and_then(|c| c.vram_mib),
        vram_calculada_mib: carga.and_then(|c| c.vram_calculada_mib),
        vram_libre_antes_mib: carga.and_then(|c| c.vram_libre_antes_mib),
        segundos_de_carga: carga.map(|c| c.duracion.as_secs_f64()),
        ajustes_del_motor: Some(ajustes_del_motor(config)),
        tarjeta: carga.and_then(|c| c.tarjeta.clone()),
        sistema_de_comprobacion: lugar.sistema(std::env::consts::OS),
        rastro_fuera: Vec::new(),
        aislamiento: lugar.aislamiento(),
    }
}

/// Lo que quedó en la CPU, si se midió la carga.
fn reparto_de_la_carga(carga: Option<&Carga>) -> Option<RepartoMedido> {
    carga.map(|carga| carga.reparto.clone())
}

/// Un `f32` de la configuración como el `f64` que se escribiría a mano: 0.2, no 0.2000000029.
pub(super) fn decimal_de_la_configuracion(valor: f32) -> f64 {
    valor.to_string().parse().unwrap_or(f64::from(valor))
}

/// Lo de la configuración del motor que se guarda con la tanda para poder compararla.
fn ajustes_del_motor(config: &Config) -> AjustesDelMotor {
    AjustesDelMotor {
        contexto: config.motor.contexto,
        cache_kv: config.motor.cache_kv.clone(),
        paralelo: config.motor.paralelo,
        empezar_en_frio: config.motor.empezar_en_frio,
        top_k: config.muestreo.top_k,
        top_p: decimal_de_la_configuracion(config.muestreo.top_p),
        min_p: decimal_de_la_configuracion(config.muestreo.min_p),
        penalizacion_repeticion: decimal_de_la_configuracion(
            config.muestreo.penalizacion_repeticion,
        ),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// La tanda guarda lo que quedó en la CPU, también si no fue nada; sin carga medida, no se
    /// sabe.
    #[test]
    fn la_tanda_guarda_el_reparto_de_la_carga() {
        let carga = |reparto: &RepartoMedido| Carga {
            capas: Some(49),
            reparto: reparto.clone(),
            vram_mib: Some(8000),
            vram_calculada_mib: None,
            vram_libre_antes_mib: None,
            duracion: std::time::Duration::from_secs(1),
            tarjeta: None,
        };
        let con_reparto = RepartoMedido {
            expertos_en_cpu: 12,
            ffn_en_cpu: 3,
            ..Default::default()
        };
        for reparto in [con_reparto, RepartoMedido::default()] {
            assert_eq!(reparto_de_la_carga(Some(&carga(&reparto))), Some(reparto));
        }
        assert_eq!(reparto_de_la_carga(None), None);
    }

    /// Lo pedido son los encargos por las semillas: con una sola semilla no se distinguiría.
    #[test]
    fn la_tanda_guarda_una_pasada_pedida_por_encargo_y_semilla() {
        const ENCARGOS: usize = 3;
        let medido = Medido {
            modelo: "m".into(),
            huella_sha256: String::new(),
            tamano: Some(7),
            compilacion_motor: String::new(),
            encargos: ENCARGOS,
            carga: None,
        };
        let banco: ConfigBanco = toml::from_str("semillas = [7, 42]").unwrap();
        let config: Config = toml::from_str("[motor]\n").unwrap();
        let ahora = crate::calendario::en_la_zona_del_sistema(
            crate::calendario::dia(2026, 12, 28).at(9, 5, 0, 0),
        );

        let datos = datos_de_la_tanda(
            medido,
            "1.8.0",
            &ahora,
            &banco,
            &LugarElegido::Ninguno,
            &config,
        );

        assert_eq!(datos.pasadas_pedidas, Some(2 * ENCARGOS));
        assert_eq!(datos.tamano, Some(7));
    }

    #[test]
    fn la_temperatura_de_la_configuracion_se_guarda_como_se_escribio() {
        assert_eq!(decimal_de_la_configuracion(0.2), 0.2);
    }

    #[test]
    fn la_carpeta_de_la_tanda_va_en_resultados_con_la_fecha_delante_del_modelo() {
        let ahora = crate::calendario::en_la_zona_del_sistema(
            crate::calendario::dia(2026, 11, 23).at(9, 5, 0, 0),
        );

        let carpeta = carpeta_de_la_tanda(Path::new("banco"), &ahora, "Devstral");

        assert_eq!(
            carpeta,
            Path::new("banco")
                .join(CARPETA_DE_RESULTADOS)
                .join("2026-11-23-0905-Devstral")
        );
    }
}
