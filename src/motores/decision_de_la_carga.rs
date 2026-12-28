//! Qué se decide de un modelo con la memoria medida del equipo: si el ciclo atiende un encargo con
//! él, cómo se carga y qué se anota después de cargarlo.
//!
//! Aquí no se mide ni se lanza nada: la tarjeta y la RAM llegan juntas en [`Memorias`], y así se
//! prueba con equipos inventados que la decisión cuenta con las dos.

use super::preparar::Carga;
use crate::config::MotorConfig;
use crate::motor::encaje::{self, EnCpu, MedidaDelBanco, RepartoMedido, Resolucion};
use crate::motor::hardware::Memorias;
use crate::motor::mensajes::con_lo_que_va_a_la_ram;
use crate::motor::topes::{veredicto_de_ram, RamParaElModelo, VeredictoDeRam};
use crate::unidades::BYTES_POR_MIB;
use std::path::Path;
use std::time::Duration;

/// Por qué el ciclo no atendería un encargo con `modelo` en este equipo. El mismo criterio que la
/// lista de disponibles, la carga y el aviso del arranque.
pub(super) fn por_que_no_se_atiende(
    config: &MotorConfig,
    modelo: &Path,
    equipo: &Memorias,
) -> Option<String> {
    let ram = RamParaElModelo::nueva(config, equipo.ram);
    encaje::por_que_no_se_atiende(config, modelo, equipo.gpu.as_ref(), ram)
}

/// Una carga que se puede lanzar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CargaDecidida {
    pub(super) resolucion: Resolucion,
    /// El encaje con lo que va a la RAM, para contarlo al arrancar el motor.
    pub(super) aviso: String,
    /// Lo que se avisa antes si lo que va a la RAM no cabe bien en ella.
    pub(super) aviso_de_la_ram: Option<String>,
}

/// Con qué capas y qué reparto se carga `modelo` en este equipo. `Err` trae el motivo de no
/// cargarlo: no hay forma segura de decidir sus capas, o lo que va a la RAM pasa del tope.
pub(super) fn decidir_la_carga(
    config: &MotorConfig,
    modelo: &Path,
    medida: Option<&MedidaDelBanco>,
    equipo: &Memorias,
) -> Result<CargaDecidida, String> {
    let ram = RamParaElModelo::nueva(config, equipo.ram);
    let resolucion = encaje::resolver(config, modelo, equipo.gpu.as_ref(), medida, ram)?;
    // Con las capas que ajusta llama-server no hay cifra: la cota de los pesos ya la miró la
    // cabida del modelo antes de elegirlo.
    let en_ram = resolucion
        .capas
        .numero()
        .and_then(|capas| encaje::ram_calculada(config, modelo, capas, resolucion.en_cpu));
    let limite = ram.limite(resolucion.en_cpu.expertos);
    let aviso_de_la_ram = match veredicto_de_ram(en_ram, limite, equipo.ram) {
        VeredictoDeRam::NoCabe(motivo) => return Err(motivo),
        VeredictoDeRam::CabeConAviso(aviso) => Some(aviso),
        VeredictoDeRam::Cabe => None,
    };
    Ok(CargaDecidida {
        aviso: con_lo_que_va_a_la_ram(&resolucion.aviso, en_ram, &config.reparto),
        aviso_de_la_ram,
        resolucion,
    })
}

/// Lo medido al cargar un modelo en un motor propio, tal como sale del proceso y de la tarjeta.
pub(super) struct Cargado<'a> {
    pub(super) modelo: &'a Path,
    pub(super) capas: Option<u32>,
    pub(super) en_cpu: EnCpu,
    pub(super) vram_mib: Option<u64>,
    pub(super) vram_libre_antes: Option<u64>,
    pub(super) duracion: Duration,
    pub(super) tarjeta: Option<String>,
}

/// Lo que costó esa carga, con el reparto con que se hizo y lo que el encaje calculaba para ella.
pub(super) fn anotar_la_carga(config: &MotorConfig, cargado: Cargado) -> Carga {
    let en_mib = |bytes: u64| bytes / BYTES_POR_MIB;
    let calculada = cargado
        .capas
        .and_then(|capas| encaje::vram_calculada(config, cargado.modelo, capas, cargado.en_cpu));
    Carga {
        capas: cargado.capas,
        reparto: RepartoMedido::de(config, cargado.en_cpu),
        vram_mib: cargado.vram_mib,
        vram_calculada_mib: calculada.map(en_mib),
        vram_libre_antes_mib: cargado.vram_libre_antes.map(en_mib),
        duracion: cargado.duracion,
        tarjeta: cargado.tarjeta,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::config::CapasEnCpu;
    use crate::motor::encaje::pruebas_de_expertos::{
        auto, config_con_expertos, gguf_de_expertos, ram, tarjeta,
    };

    const MIB: u64 = BYTES_POR_MIB;

    /// Un equipo con `vram` MiB de tarjeta y `mib` MiB de RAM.
    fn equipo(vram: u64, mib: u64) -> Memorias {
        Memorias {
            gpu: Some(tarjeta(vram * MIB)),
            ram: ram(mib),
        }
    }

    /// El ciclo mira la RAM medida: un modelo que solo cabe con sus expertos en ella se atiende si
    /// la hay, y si no se sabe cuánta hay, no.
    #[test]
    fn el_ciclo_atiende_un_modelo_de_expertos_si_caben_en_la_ram_medida() {
        let (_dir, modelo) = gguf_de_expertos();
        let config = auto();
        let con_ram = equipo(2, 64);
        assert_eq!(por_que_no_se_atiende(&config, &modelo, &con_ram), None);
        let sin_medir = Memorias {
            ram: None,
            ..con_ram
        };
        assert!(por_que_no_se_atiende(&config, &modelo, &sin_medir).is_some());
        assert!(por_que_no_se_atiende(&config, &modelo, &equipo(2, 8)).is_some());
    }

    /// La carga mueve los expertos que caben en la RAM medida y cuenta cuánto va a ella; si no
    /// caben, no mueve ninguno.
    #[test]
    fn la_carga_mueve_los_expertos_que_caben_en_la_ram_medida() {
        let (_dir, modelo) = gguf_de_expertos();
        let config = auto();
        let decidida =
            |equipo: &Memorias| decidir_la_carga(&config, &modelo, None, equipo).unwrap();
        let con_ram = decidida(&equipo(8, 64));
        assert_eq!(con_ram.resolucion.en_cpu.expertos, 2);
        assert!(con_ram.aviso.contains("en la RAM, 2 MiB"), "{con_ram:?}");
        assert_eq!(con_ram.aviso_de_la_ram, None);
        let sin_ram = decidida(&equipo(8, 6));
        assert_eq!(sin_ram.resolucion.en_cpu.expertos, 0);
    }

    /// Con `"auto"` escrito, un modelo que solo se carga con los expertos en la RAM se atiende y se
    /// carga aunque no quepan, y el aviso da las cifras. Si no se sabe cuánta RAM hay, también.
    #[test]
    fn con_auto_escrito_se_carga_lo_que_no_cabe_en_la_ram_y_se_avisa() {
        let (_dir, modelo) = gguf_de_expertos();
        let config = config_con_expertos(CapasEnCpu::Auto);
        let sin_medir = Memorias {
            ram: None,
            ..equipo(4, 6)
        };
        for (equipo, dice) in [
            (equipo(4, 6), "7 MiB en la RAM y este equipo puede dar 2"),
            (sin_medir, "7 MiB en la RAM y no se ha podido medir"),
        ] {
            assert_eq!(por_que_no_se_atiende(&config, &modelo, &equipo), None);
            let decidida = decidir_la_carga(&config, &modelo, None, &equipo).unwrap();
            assert!(decidida.resolucion.en_cpu.expertos > 0, "{decidida:?}");
            let aviso = decidida.aviso_de_la_ram.expect("no cabe y se avisa");
            assert!(aviso.contains(dice), "falta «{dice}»: {aviso}");
            assert!(por_que_no_se_atiende(&auto(), &modelo, &equipo).is_some());
        }
    }

    /// Un número escrito que no cabe en la RAM del equipo se carga con su aviso, y con un tope que
    /// pasa no se carga.
    #[test]
    fn la_carga_avisa_de_un_numero_de_expertos_que_no_cabe_en_la_ram() {
        let (_dir, modelo) = gguf_de_expertos();
        let mut config = config_con_expertos(CapasEnCpu::Fijas(5));
        // Con 8 MiB y 4 de reserva quedan 4, y hacen falta algo más de 5.
        let corto = decidir_la_carga(&config, &modelo, None, &equipo(12, 8)).unwrap();
        assert_eq!(corto.resolucion.en_cpu.expertos, 5);
        let aviso = corto.aviso_de_la_ram.expect("no cabe y se avisa");
        assert!(aviso.contains("expertos_en_cpu"), "{aviso}");
        let holgado = decidir_la_carga(&config, &modelo, None, &equipo(12, 64)).unwrap();
        assert_eq!(holgado.aviso_de_la_ram, None);
        config.ram_maxima_mib = Some(4);
        let motivo = decidir_la_carga(&config, &modelo, None, &equipo(12, 64)).unwrap_err();
        assert!(motivo.contains("ram_maxima_mib"), "{motivo}");
    }

    /// El banco guarda el reparto con que se cargó, no el de fábrica: sin él, la medida valdría
    /// después para una carga que ocupa otra cosa.
    #[test]
    fn lo_cargado_se_anota_con_su_reparto_y_lo_que_se_calculaba() {
        let (_dir, modelo) = gguf_de_expertos();
        let mut config = config_con_expertos(CapasEnCpu::Auto);
        config.reparto.cache_en_cpu = true;
        let carga = |en_cpu: EnCpu| {
            anotar_la_carga(
                &config,
                Cargado {
                    modelo: &modelo,
                    capas: Some(9),
                    en_cpu,
                    vram_mib: Some(7),
                    vram_libre_antes: Some(8 * MIB),
                    duracion: Duration::from_secs(3),
                    tarjeta: Some("inventada".into()),
                },
            )
        };
        let con_dos = carga(EnCpu {
            expertos: 2,
            ffn: 0,
        });
        assert_eq!(con_dos.reparto.expertos_en_cpu, 2);
        assert!(con_dos.reparto.cache_en_cpu);
        assert_eq!(con_dos.capas, Some(9));
        assert_eq!(con_dos.vram_mib, Some(7));
        assert_eq!(con_dos.vram_libre_antes_mib, Some(8));
        // Los expertos de cada capa pesan 1 MiB.
        let calculada = |carga: Carga| carga.vram_calculada_mib.unwrap();
        assert_eq!(calculada(carga(EnCpu::default())), calculada(con_dos) + 2);
    }
}
