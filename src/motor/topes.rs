//! Los topes de memoria que elige el usuario (`[motor] vram_maxima_mib`, `ram_maxima_mib` y
//! `reserva_ram_mib`), recortados a lo que tiene el equipo, y si la parte del modelo que va a la
//! RAM cabe en ellos.
//!
//! Lógica pura: la tarjeta y la RAM llegan medidas, y los textos para una persona se redactan en
//! `motor::mensajes`.

use super::hardware::{Gpu, Ram};
use super::mensajes;
use crate::config::{CapasEnCpu, MotorConfig};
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

/// La RAM con la que se decide si un modelo se puede cargar: el tope del usuario y lo que el equipo
/// puede dar. Se usa en la lista de modelos, en el ciclo y al cargar, que tienen que coincidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RamParaElModelo {
    /// `ram_maxima_mib`, ya recortado ([`tope_de_ram`]), en bytes.
    tope: Option<u64>,
    /// La RAM total menos la reserva, en bytes. `None` si no se pudo medir.
    del_equipo: Option<u64>,
    /// `expertos_en_cpu`, el escrito o el de fábrica.
    expertos: CapasEnCpu,
    /// Si el `"auto"` de `expertos_en_cpu` está escrito en la configuración.
    auto_escrito: bool,
}

/// Hasta dónde puede llegar lo que un modelo deja en la RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimiteDeRam {
    /// No hay límite: sin tope y sin expertos en la RAM, como en la 1.2.0.
    Ninguno,
    /// El tope del usuario, en bytes.
    Tope(u64),
    /// Sin tope, pero con expertos en la RAM: lo que el equipo puede dar, en bytes. Pasarlo solo
    /// da un aviso: a estas alturas los expertos los escribió la persona, que `"auto"` no los manda
    /// si no caben ([`RamParaElModelo::por_que_no_caben`]).
    DelEquipo(u64),
    /// Lo mismo con `expertos_en_cpu = "auto"` escrito, que los manda aunque no quepan si sin
    /// moverlos el modelo no se cargaría. `None` si la RAM no se pudo medir.
    DelEquipoConAuto(Option<u64>),
}

/// Por qué los expertos que `"auto"` movería no caben en la RAM, o no se sabe si caben.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PorQueNoCaben {
    /// Con ellos, lo que va a la RAM pasa del tope del usuario.
    PasanDelTope { necesita_mib: u64, tope_mib: u64 },
    /// Con ellos, lo que va a la RAM pasa de lo que el equipo puede dar.
    PasanDeLaRam { necesita_mib: u64, maximo_mib: u64 },
    /// No hay tope y no se pudo medir la RAM.
    RamSinMedir { necesita_mib: u64 },
    /// No se pudo calcular cuánto iría a la RAM.
    SinCalcular,
}

/// Qué se hace con los expertos que `"auto"` movería y no caben en la RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpertosQueNoCaben {
    /// No se mueve ninguno: el modelo se carga con el reparto de capas enteras.
    NoSeMueven(PorQueNoCaben),
    /// Se mueven igual, con un aviso: el `"auto"` está escrito y sin moverlos no se cargaría.
    SeMueven(PorQueNoCaben),
}

impl RamParaElModelo {
    pub fn nueva(config: &MotorConfig, ram: Option<Ram>) -> Self {
        RamParaElModelo {
            tope: tope_de_ram(config, ram),
            del_equipo: ram.map(|ram| maximo_de_ram(config, ram)),
            expertos: config.reparto.expertos(),
            auto_escrito: config.reparto.auto_escrito(),
        }
    }

    /// El tope del usuario, ya recortado a lo que tiene el equipo, en bytes.
    pub fn tope(&self) -> Option<u64> {
        self.tope
    }

    /// Lo que puede ir a la RAM de un modelo de mezcla de expertos cuando no hay tope, en bytes.
    /// `None` si `expertos_en_cpu` no está en `"auto"` o si la RAM no se pudo medir.
    pub fn para_los_expertos(&self) -> Option<u64> {
        self.del_equipo
            .filter(|_| self.expertos == CapasEnCpu::Auto)
    }

    /// El límite de una carga que deja en la RAM los expertos de `expertos` capas.
    pub fn limite(&self, expertos: u32) -> LimiteDeRam {
        match (self.tope, self.del_equipo) {
            (Some(tope), _) => LimiteDeRam::Tope(tope),
            (None, maximo) if expertos > 0 && self.auto_escrito => {
                LimiteDeRam::DelEquipoConAuto(maximo)
            }
            (None, Some(maximo)) if expertos > 0 => LimiteDeRam::DelEquipo(maximo),
            _ => LimiteDeRam::Ninguno,
        }
    }

    /// Por qué `"auto"` no puede dejar `en_ram` bytes en la RAM, contando los expertos. `None` si
    /// caben. Lo que no se sabe cuenta como que no: `"auto"` no llena la RAM a ciegas.
    pub fn por_que_no_caben(&self, en_ram: Option<u64>) -> Option<PorQueNoCaben> {
        let Some(en_ram) = en_ram else {
            return Some(PorQueNoCaben::SinCalcular);
        };
        match self.tope {
            Some(tope) => (en_ram > tope).then_some(PorQueNoCaben::PasanDelTope {
                necesita_mib: en_ram.div_ceil(BYTES_POR_MIB),
                tope_mib: tope / BYTES_POR_MIB,
            }),
            None => por_que_no_caben_en_el_equipo(en_ram, self.del_equipo),
        }
    }
}

/// Por qué `en_ram` bytes no caben en lo que el equipo puede dar (`maximo`, `None` si no se pudo
/// medir). `None` si caben.
fn por_que_no_caben_en_el_equipo(en_ram: u64, maximo: Option<u64>) -> Option<PorQueNoCaben> {
    let necesita_mib = en_ram.div_ceil(BYTES_POR_MIB);
    match maximo {
        Some(maximo) => (en_ram > maximo).then_some(PorQueNoCaben::PasanDeLaRam {
            necesita_mib,
            maximo_mib: maximo / BYTES_POR_MIB,
        }),
        None => Some(PorQueNoCaben::RamSinMedir { necesita_mib }),
    }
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
    /// Se carga y se avisa: no cabe en lo disponible ahora, o los expertos que escribió el usuario
    /// pasan de lo que el equipo puede dar. Solo sin tope de RAM, como en la 1.2.0, que lo cargaba
    /// sin decir nada.
    CabeConAviso(String),
    /// Pasa del tope: no se carga, y el motivo lo dice.
    NoCabe(String),
}

/// Lo que se decide con `en_ram` bytes del modelo y de su caché en la RAM. `None` en `en_ram` es
/// que no se pudo calcular: no se impide cargar por un cálculo que no se hizo.
pub fn veredicto_de_ram(
    en_ram: Option<u64>,
    limite: LimiteDeRam,
    ram: Option<Ram>,
) -> VeredictoDeRam {
    let Some(en_ram) = en_ram else {
        return VeredictoDeRam::Cabe;
    };
    match limite {
        LimiteDeRam::Tope(tope) if en_ram > tope => VeredictoDeRam::NoCabe(
            mensajes::no_cabe_en_el_tope_de_ram(en_ram / BYTES_POR_MIB, tope / BYTES_POR_MIB),
        ),
        LimiteDeRam::Tope(_) => VeredictoDeRam::Cabe,
        LimiteDeRam::DelEquipo(maximo) if en_ram > maximo => {
            VeredictoDeRam::CabeConAviso(mensajes::no_cabe_en_la_ram_del_equipo(
                en_ram.div_ceil(BYTES_POR_MIB),
                maximo / BYTES_POR_MIB,
            ))
        }
        LimiteDeRam::DelEquipoConAuto(maximo) => {
            match por_que_no_caben_en_el_equipo(en_ram, maximo) {
                Some(por_que) => {
                    VeredictoDeRam::CabeConAviso(mensajes::aviso_de_mover_sin_caber(por_que))
                }
                None => en_lo_disponible(en_ram, ram),
            }
        }
        LimiteDeRam::Ninguno | LimiteDeRam::DelEquipo(_) => en_lo_disponible(en_ram, ram),
    }
}

/// Lo que cabe en el equipo se carga aunque ahora no haya bastante RAM libre, con un aviso.
fn en_lo_disponible(en_ram: u64, ram: Option<Ram>) -> VeredictoDeRam {
    match ram {
        Some(ram) if en_ram > ram.disponible => {
            VeredictoDeRam::CabeConAviso(mensajes::no_cabe_en_la_ram_disponible(
                en_ram / BYTES_POR_MIB,
                ram.disponible / BYTES_POR_MIB,
            ))
        }
        _ => VeredictoDeRam::Cabe,
    }
}

#[cfg(test)]
impl RamParaElModelo {
    /// Solo con un tope, en bytes, y la RAM sin medir.
    pub(crate) fn solo_con_tope(tope: Option<u64>) -> Self {
        RamParaElModelo {
            tope,
            del_equipo: None,
            expertos: CapasEnCpu::Fijas(0),
            auto_escrito: false,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const GIB: u64 = 1024 * BYTES_POR_MIB;

    /// El veredicto con un tope o sin ninguno, sin expertos en la RAM.
    fn veredicto_de_ram(
        en_ram: Option<u64>,
        tope: Option<u64>,
        ram: Option<Ram>,
    ) -> VeredictoDeRam {
        super::veredicto_de_ram(en_ram, RamParaElModelo::solo_con_tope(tope).limite(0), ram)
    }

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

    /// `"auto"` sin escribir: el de fábrica.
    const DE_FABRICA: Option<CapasEnCpu> = None;

    fn para_el_modelo(
        tope: Option<u64>,
        expertos: Option<CapasEnCpu>,
        ram: Option<Ram>,
    ) -> RamParaElModelo {
        let mut config = config(None, tope);
        config.reparto.expertos_en_cpu = expertos;
        RamParaElModelo::nueva(&config, ram)
    }

    /// Sin tope, los expertos que van a la RAM tienen que caber en la total menos la reserva; sin
    /// expertos en ella no hay límite, y con tope manda el tope.
    #[test]
    fn el_limite_sin_tope_es_la_ram_del_equipo_solo_si_van_expertos() {
        let auto = DE_FABRICA;
        for (total, maximo) in [(8, 4), (16, 12), (64, 60)] {
            let del_equipo = para_el_modelo(None, auto, Some(ram(total, total)));
            assert_eq!(del_equipo.limite(0), LimiteDeRam::Ninguno);
            assert_eq!(del_equipo.limite(3), LimiteDeRam::DelEquipo(maximo * GIB));
            assert_eq!(del_equipo.para_los_expertos(), Some(maximo * GIB));
        }
        let con_tope = para_el_modelo(Some(2048), auto, Some(ram(16, 16)));
        assert_eq!(con_tope.limite(0), LimiteDeRam::Tope(2 * GIB));
        assert_eq!(con_tope.limite(3), LimiteDeRam::Tope(2 * GIB));
    }

    /// `"auto"` solo manda expertos a la RAM si se sabe que caben: en el tope o, sin él, en la del
    /// equipo, al byte.
    #[test]
    fn auto_no_manda_a_la_ram_lo_que_no_se_sabe_que_cabe() {
        let auto = DE_FABRICA;
        let del_equipo = para_el_modelo(None, auto, Some(ram(16, 16)));
        assert_eq!(del_equipo.por_que_no_caben(Some(12 * GIB)), None);
        assert_eq!(
            del_equipo.por_que_no_caben(Some(12 * GIB + 1)),
            Some(PorQueNoCaben::PasanDeLaRam {
                necesita_mib: 12_289,
                maximo_mib: 12_288
            })
        );
        assert_eq!(
            del_equipo.por_que_no_caben(None),
            Some(PorQueNoCaben::SinCalcular)
        );
        let con_tope = para_el_modelo(Some(2048), auto, None);
        assert_eq!(con_tope.por_que_no_caben(Some(2 * GIB)), None);
        assert_eq!(
            con_tope.por_que_no_caben(Some(2 * GIB + 1)),
            Some(PorQueNoCaben::PasanDelTope {
                necesita_mib: 2049,
                tope_mib: 2048
            })
        );
        assert_eq!(
            para_el_modelo(None, auto, None).por_que_no_caben(Some(1)),
            Some(PorQueNoCaben::RamSinMedir { necesita_mib: 1 })
        );
    }

    /// Con `"auto"` escrito el límite lo dice aparte, medida o no la RAM: pasarlo se avisa, con las
    /// cifras, y no impide cargar. El tope sigue mandando.
    #[test]
    fn con_auto_escrito_pasar_de_la_ram_del_equipo_se_avisa() {
        let escrito = Some(CapasEnCpu::Auto);
        let decide = |tope: Option<u64>, en_ram: u64, ram: Option<Ram>| {
            let limite = para_el_modelo(tope, escrito, ram).limite(3);
            super::veredicto_de_ram(Some(en_ram), limite, ram)
        };
        assert_eq!(
            decide(None, 12 * GIB, Some(ram(16, 16))),
            VeredictoDeRam::Cabe
        );
        for (equipo, dice) in [
            (Some(ram(16, 16)), ["12289", "puede dar 12288"]),
            (None, ["12289", "no se ha podido medir"]),
        ] {
            let VeredictoDeRam::CabeConAviso(aviso) = decide(None, 12 * GIB + 1, equipo) else {
                panic!("se esperaba CabeConAviso con {equipo:?}");
            };
            for dice in dice {
                assert!(aviso.contains(dice), "falta «{dice}»: {aviso}");
            }
            assert!(matches!(
                decide(Some(1024), 12 * GIB + 1, equipo),
                VeredictoDeRam::NoCabe(_)
            ));
        }
        let sin_expertos = para_el_modelo(None, escrito, None).limite(0);
        assert_eq!(sin_expertos, LimiteDeRam::Ninguno);
    }

    /// Sin medir la RAM no hay límite, tampoco para un número escrito.
    #[test]
    fn sin_medir_la_ram_no_hay_limite() {
        let auto = para_el_modelo(None, DE_FABRICA, None);
        assert_eq!(auto.limite(0), LimiteDeRam::Ninguno);
        assert_eq!(auto.para_los_expertos(), None);
        let escrito = para_el_modelo(None, Some(CapasEnCpu::Fijas(3)), None);
        assert_eq!(escrito.limite(3), LimiteDeRam::Ninguno);
        let medida = para_el_modelo(None, Some(CapasEnCpu::Fijas(3)), Some(ram(16, 16)));
        assert_eq!(medida.limite(3), LimiteDeRam::DelEquipo(12 * GIB));
        assert_eq!(
            medida.para_los_expertos(),
            None,
            "con un número escrito, lo que vaya a la RAM lo dice ese número"
        );
    }

    /// Con un número de expertos escrito y sin tope: se carga siempre, y se avisa si lo de la RAM
    /// pasa de la del equipo o de la que hay libre ahora.
    #[test]
    fn los_expertos_escritos_que_no_caben_en_la_ram_del_equipo_se_avisan() {
        let veredicto = |en_ram: u64, disponible: u64| {
            let ram = Some(ram(16, disponible));
            let limite = para_el_modelo(None, Some(CapasEnCpu::Fijas(3)), ram).limite(3);
            super::veredicto_de_ram(Some(en_ram), limite, ram)
        };
        assert_eq!(veredicto(12 * GIB, 14), VeredictoDeRam::Cabe);
        assert!(matches!(
            veredicto(12 * GIB, 8),
            VeredictoDeRam::CabeConAviso(_)
        ));
        let VeredictoDeRam::CabeConAviso(aviso) = veredicto(12 * GIB + 1, 16) else {
            panic!("se esperaba CabeConAviso");
        };
        assert!(
            aviso.contains("12289") && aviso.contains("12288"),
            "{aviso}"
        );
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
