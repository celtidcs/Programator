//! Los topes de memoria que elige el usuario (`[motor] vram_maxima_mib`, `ram_maxima_mib` y
//! `reserva_ram_mib`), recortados a lo que tiene el equipo, y si la parte del modelo que va a la
//! RAM cabe en ellos.
//!
//! Lógica pura: la tarjeta y la RAM llegan medidas, y los textos para una persona se redactan en
//! `motor::mensajes`. Especificación de la 1.3.0, apartados 2.3 a 2.5.

use super::hardware::{Gpu, Ram};
use super::mensajes;
use crate::config::MotorConfig;
use crate::unidades::BYTES_POR_MIB;

/// El tope de RAM que vale en este equipo, en bytes: `ram_maxima_mib`, como mucho la RAM total
/// menos la reserva. `None` sin tope. Si la RAM no se pudo medir, el tope se aplica tal cual.
pub fn tope_de_ram(config: &MotorConfig, ram: Option<Ram>) -> Option<u64> {
    let pedido = config.ram_maxima_mib?.saturating_mul(BYTES_POR_MIB);
    Some(match ram {
        Some(ram) => pedido.min(maximo_de_ram(config, ram)),
        None => pedido,
    })
}

/// Lo más que se puede dar al modelo: la RAM total menos la reserva.
fn maximo_de_ram(config: &MotorConfig, ram: Ram) -> u64 {
    ram.total
        .saturating_sub(config.reserva_ram_mib.saturating_mul(BYTES_POR_MIB))
}

/// Los avisos de los topes al arrancar: los que se recortan y los que no se pueden comprobar.
pub fn avisos_de_los_topes(
    config: &MotorConfig,
    gpu: Option<&Gpu>,
    ram: Option<Ram>,
) -> Vec<String> {
    let mut avisos = Vec::new();
    if let Some(mib) = config.vram_maxima_mib {
        match gpu {
            Some(gpu) if mib.saturating_mul(BYTES_POR_MIB) > gpu.vram_total => avisos.push(
                mensajes::tope_de_vram_recortado(mib, gpu.vram_total / BYTES_POR_MIB),
            ),
            // Sin tarjeta medida, lo avisa ya el encaje (`aviso_tope_sin_tarjeta`).
            _ => {}
        }
    }
    if let Some(mib) = config.ram_maxima_mib {
        match ram {
            Some(ram) if mib.saturating_mul(BYTES_POR_MIB) > maximo_de_ram(config, ram) => avisos
                .push(mensajes::tope_de_ram_recortado(
                    mib,
                    ram.total / BYTES_POR_MIB,
                    config.reserva_ram_mib,
                )),
            Some(_) => {}
            None => avisos.push(mensajes::tope_de_ram_sin_medir(mib)),
        }
    }
    avisos
}

/// Si lo que va a la RAM cabe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VeredictoDeRam {
    Cabe,
    /// Cabe en lo que pide el usuario, pero no en lo disponible ahora: se carga y se avisa. Solo
    /// sin tope de RAM, como en la 1.2.0, que lo cargaba sin decir nada.
    CabeConAviso(String),
    /// Pasa del tope: no se carga, y el motivo da las cifras.
    NoCabe(String),
}

/// Lo que se decide con `en_ram` bytes del modelo y de su caché en la RAM. `None` en `en_ram` es
/// que no se pudo calcular: no se impide cargar por un cálculo que no se hizo.
pub fn veredicto_de_ram(
    en_ram: Option<u64>,
    tope: Option<u64>,
    ram: Option<Ram>,
) -> VeredictoDeRam {
    let Some(en_ram) = en_ram else {
        return VeredictoDeRam::Cabe;
    };
    match tope {
        Some(tope) if en_ram > tope => VeredictoDeRam::NoCabe(mensajes::no_cabe_en_el_tope_de_ram(
            en_ram / BYTES_POR_MIB,
            tope / BYTES_POR_MIB,
        )),
        Some(_) => VeredictoDeRam::Cabe,
        None => match ram {
            Some(ram) if en_ram > ram.disponible => {
                VeredictoDeRam::CabeConAviso(mensajes::no_cabe_en_la_ram_disponible(
                    en_ram / BYTES_POR_MIB,
                    ram.disponible / BYTES_POR_MIB,
                ))
            }
            _ => VeredictoDeRam::Cabe,
        },
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const GIB: u64 = 1024 * BYTES_POR_MIB;

    fn config(vram: Option<u64>, ram: Option<u64>) -> MotorConfig {
        let mut config: MotorConfig = toml::from_str("").unwrap();
        config.vram_maxima_mib = vram;
        config.ram_maxima_mib = ram;
        config
    }

    fn ram(total_gib: u64, disponible_gib: u64) -> Ram {
        Ram {
            total: total_gib * GIB,
            disponible: disponible_gib * GIB,
        }
    }

    fn gpu(total_gib: u64) -> Gpu {
        Gpu {
            nombre: "tarjeta".into(),
            vram_total: total_gib * GIB,
            vram_libre: total_gib * GIB,
        }
    }

    #[test]
    fn a6_el_tope_de_ram_se_recorta_a_la_total_menos_la_reserva_con_aviso() {
        let c = config(None, Some(64 * 1024));
        assert_eq!(tope_de_ram(&c, Some(ram(32, 20))), Some(28 * GIB));
        let avisos = avisos_de_los_topes(&c, None, Some(ram(32, 20)));
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(
            avisos[0].contains("65536")
                && avisos[0].contains("32768")
                && avisos[0].contains("4096"),
            "{avisos:?}"
        );
    }

    #[test]
    fn a6_el_tope_de_vram_mayor_que_la_tarjeta_se_avisa() {
        let c = config(Some(32 * 1024), None);
        let avisos = avisos_de_los_topes(&c, Some(&gpu(16)), None);
        assert_eq!(avisos.len(), 1);
        assert!(
            avisos[0].contains("32768") && avisos[0].contains("16384"),
            "{avisos:?}"
        );
        assert!(avisos_de_los_topes(&config(Some(8192), None), Some(&gpu(16)), None).is_empty());
    }

    #[test]
    fn sin_medir_el_tope_se_aplica_tal_cual_y_se_avisa() {
        let c = config(Some(8192), Some(1024));
        assert_eq!(tope_de_ram(&c, None), Some(1024 * BYTES_POR_MIB));
        let avisos = avisos_de_los_topes(&c, None, None);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("1024"), "{avisos:?}");
    }

    #[test]
    fn a3_sin_claves_nuevas_no_hay_tope_ni_avisos() {
        let c = config(None, None);
        assert_eq!(tope_de_ram(&c, Some(ram(32, 20))), None);
        assert!(avisos_de_los_topes(&c, Some(&gpu(16)), Some(ram(32, 20))).is_empty());
    }

    #[test]
    fn a4_con_tope_cero_nada_puede_ir_a_la_ram() {
        assert!(matches!(
            veredicto_de_ram(Some(GIB), Some(0), Some(ram(32, 20))),
            VeredictoDeRam::NoCabe(_)
        ));
        assert_eq!(
            veredicto_de_ram(Some(0), Some(0), Some(ram(32, 20))),
            VeredictoDeRam::Cabe
        );
    }

    #[test]
    fn a5_con_tope_cabe_lo_que_no_lo_pasa_y_el_rechazo_da_las_cifras() {
        assert_eq!(
            veredicto_de_ram(Some(8 * GIB), Some(8 * GIB), Some(ram(32, 4))),
            VeredictoDeRam::Cabe
        );
        let VeredictoDeRam::NoCabe(motivo) =
            veredicto_de_ram(Some(9 * GIB), Some(8 * GIB), Some(ram(32, 20)))
        else {
            panic!("se esperaba NoCabe");
        };
        assert!(
            motivo.contains("9216") && motivo.contains("8192"),
            "{motivo}"
        );
    }

    #[test]
    fn a3_sin_tope_se_carga_y_solo_se_avisa_si_no_cabe_en_la_disponible() {
        assert_eq!(
            veredicto_de_ram(Some(8 * GIB), None, Some(ram(32, 20))),
            VeredictoDeRam::Cabe
        );
        assert!(matches!(
            veredicto_de_ram(Some(8 * GIB), None, Some(ram(32, 4))),
            VeredictoDeRam::CabeConAviso(_)
        ));
        assert_eq!(veredicto_de_ram(None, Some(0), None), VeredictoDeRam::Cabe);
    }
}
