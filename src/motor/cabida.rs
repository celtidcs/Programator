//! Si un modelo cabe en la tarjeta lo bastante para trabajar con él.
//!
//! Lógica pura sobre el [`Encaje`]: no abre ficheros ni mide la tarjeta.

use std::num::NonZeroU32;

use super::encaje::{CapasPorLosPesos, Encaje};
use super::mensajes::CapasQueQuedarian;

/// Lo mínimo de las capas de un modelo que tiene que quedar en la tarjeta para que cuente como que
/// cabe: tres cuartos. Es un criterio de Programator, no una cifra medida. Lo que se midió, con
/// Devstral en una tarjeta de 16 GB, es lo que cuesta cada capa que se queda fuera: con 39 de sus
/// 40 capas en la tarjeta, 18,4 tokens por segundo, y con las 40, 23,0 (el README, en el entorno
/// de medida, y el historial de cambios de la 0.6.0). Por debajo de los tres cuartos, un encargo
/// de minutos pasa a ser de muchos minutos y ya no es usable.
pub const PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA: Proporcion = Proporcion {
    numerador: 3,
    // `new(4)` nunca es `None`; el `match` es solo porque una constante no puede usar `unwrap`.
    denominador: match NonZeroU32::new(4) {
        Some(cuatro) => cuatro,
        None => NonZeroU32::MIN,
    },
};

/// Una fracción de las capas del modelo. El denominador nunca es cero, y lo dice el tipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proporcion {
    pub numerador: u32,
    pub denominador: NonZeroU32,
}

impl Proporcion {
    /// Si `parte` de `total` llega a esta proporción. Sin desbordes: se compara en 64 bits.
    pub fn alcanzada(self, parte: u32, total: u32) -> bool {
        u64::from(parte) * u64::from(self.denominador.get())
            >= u64::from(total) * u64::from(self.numerador)
    }

    /// Cuántas capas de `total` hacen falta como mínimo, redondeando hacia arriba.
    pub fn minimo_de(self, total: u32) -> u32 {
        let necesarias = (u64::from(total) * u64::from(self.numerador))
            .div_ceil(u64::from(self.denominador.get()));
        u32::try_from(necesarias).unwrap_or(total)
    }
}

/// Cuánto de un modelo cabe en la tarjeta, visto para decidir si se puede trabajar con él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cabida {
    /// Entero, con la capa de salida.
    Entero,
    /// En parte, por encima de la proporción mínima.
    EnParte { en_tarjeta: u32, total: u32 },
    /// En parte, por debajo de la proporción mínima: sería demasiado lento.
    Insuficiente { en_tarjeta: u32, total: u32 },
    /// Ni una capa.
    Nada,
    /// Con un tope de RAM: lo que no cabe en la tarjeta cabe en el tope. Sin la regla de los tres
    /// cuartos: el usuario ha dicho cuánta RAM acepta gastar y, con ella, la lentitud.
    ConLaRam { en_tarjeta: u32, en_ram_mib: u64 },
    /// Con un tope de RAM: lo que no cabe en la tarjeta tampoco cabe en el tope.
    NoCabeEnLaRam { necesita_mib: u64, tope_mib: u64 },
    /// Un modelo de mezcla de expertos con los expertos de sus `expertos` primeras capas en la RAM
    /// y `en_tarjeta` de sus `total` capas en la tarjeta. Lo de la RAM cabe en ella.
    ConExpertosEnLaRam {
        en_tarjeta: u32,
        total: u32,
        expertos: u32,
        en_ram_mib: u64,
    },
    /// Ni con los expertos de sus `expertos` primeras capas en la RAM llega a la proporción mínima.
    InsuficienteConExpertos {
        en_tarjeta: u32,
        total: u32,
        expertos: u32,
    },
    /// No se pudo calcular, con el motivo.
    NoSeSabe(String),
    /// Con `capas_gpu = "auto"`, una arquitectura cuya memoria Programator no calcula y algo
    /// repartido a la CPU: `llama-server` no puede ajustar las capas y no hay cifra segura, así que
    /// hace falta un número en `capas_gpu`.
    NecesitaCapasFijas { arquitectura: String },
}

impl Cabida {
    /// Si se puede trabajar con el modelo en esta tarjeta.
    pub fn cabe(&self) -> bool {
        matches!(
            self,
            Cabida::Entero
                | Cabida::EnParte { .. }
                | Cabida::ConLaRam { .. }
                | Cabida::ConExpertosEnLaRam { .. }
        )
    }
}

/// La cabida que corresponde a un encaje.
pub fn cabida(encaje: &Encaje) -> Cabida {
    match encaje {
        Encaje::Completo { .. } => Cabida::Entero,
        Encaje::Parcial { en_gpu, total }
            if PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(*en_gpu, *total) =>
        {
            Cabida::EnParte {
                en_tarjeta: *en_gpu,
                total: *total,
            }
        }
        Encaje::Parcial { en_gpu, total } => Cabida::Insuficiente {
            en_tarjeta: *en_gpu,
            total: *total,
        },
        Encaje::NadaEnGpu => Cabida::Nada,
        Encaje::SinCalcularLaMemoria {
            arquitectura,
            por_los_pesos,
        } => cabida_por_los_pesos(arquitectura, *por_los_pesos),
        Encaje::NoCalculable { motivo } => Cabida::NoSeSabe(motivo.clone()),
    }
}

/// La cabida de un modelo cuya memoria no se calcula, con lo único que se sabe: las capas que
/// caben contando solo los pesos, que son las más que pueden caber. Si ni con eso llega a la
/// proporción mínima, no cabe como cualquier otro modelo; si llega, no se sabe, y en la duda se
/// intenta.
fn cabida_por_los_pesos(arquitectura: &str, por_los_pesos: CapasPorLosPesos) -> Cabida {
    let CapasPorLosPesos { en_gpu, total } = por_los_pesos;
    if en_gpu == 0 {
        return Cabida::Nada;
    }
    if PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(en_gpu, total) {
        return Cabida::NoSeSabe(super::mensajes::memoria_sin_calcular(arquitectura));
    }
    Cabida::Insuficiente {
        en_tarjeta: en_gpu,
        total,
    }
}

/// Si el fichero del modelo está en el disco. Lo mira quien llama: este módulo no abre ficheros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FicheroDelModelo {
    Esta,
    Falta,
}

/// Por qué no se puede trabajar con un modelo, si se sabe antes de lanzar el motor: falta su
/// fichero, o no cabe en la tarjeta. `None` si se puede, o si no se sabe (sin tarjeta medida, o
/// sin poder calcular el encaje): en la duda se intenta.
pub fn por_que_no_se_puede_usar(
    modelo: &std::path::Path,
    fichero: FicheroDelModelo,
    cabida: Option<&Cabida>,
) -> Option<String> {
    if fichero == FicheroDelModelo::Falta {
        return Some(super::mensajes::falta_el_fichero_del_modelo(modelo));
    }
    match cabida {
        Some(Cabida::Insuficiente { en_tarjeta, total }) => Some(motivo_no_cabe(
            modelo,
            Some(CapasQueQuedarian {
                en_tarjeta: *en_tarjeta,
                total: *total,
                minimo: PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(*total),
                expertos_en_la_ram: 0,
            }),
        )),
        Some(Cabida::InsuficienteConExpertos {
            en_tarjeta,
            total,
            expertos,
        }) => Some(motivo_no_cabe(
            modelo,
            Some(CapasQueQuedarian {
                en_tarjeta: *en_tarjeta,
                total: *total,
                minimo: PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(*total),
                expertos_en_la_ram: *expertos,
            }),
        )),
        Some(Cabida::Nada) => Some(motivo_no_cabe(modelo, None)),
        Some(Cabida::NoCabeEnLaRam {
            necesita_mib,
            tope_mib,
        }) => Some(super::mensajes::no_cabe_en_el_tope_de_ram(
            *necesita_mib,
            *tope_mib,
        )),
        Some(Cabida::NecesitaCapasFijas { arquitectura }) => {
            Some(super::mensajes::necesita_capas_fijas(arquitectura))
        }
        _ => None,
    }
}

fn motivo_no_cabe(modelo: &std::path::Path, capas: Option<CapasQueQuedarian>) -> String {
    let nombre = modelo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| modelo.display().to_string());
    super::mensajes::modelo_que_no_cabe(&nombre, capas)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_modelo_que_falta_o_no_cabe_no_se_puede_usar_y_en_la_duda_si() {
        const ESTA: FicheroDelModelo = FicheroDelModelo::Esta;
        let ruta = std::path::Path::new("modelos/m.gguf");
        assert!(
            por_que_no_se_puede_usar(ruta, FicheroDelModelo::Falta, None)
                .unwrap()
                .contains("falta el fichero")
        );
        assert!(por_que_no_se_puede_usar(ruta, ESTA, Some(&parcial(10, 40)))
            .unwrap()
            .contains("10 de sus 40"));
        assert!(por_que_no_se_puede_usar(ruta, ESTA, Some(&Cabida::Nada)).is_some());
        assert_eq!(
            por_que_no_se_puede_usar(ruta, ESTA, Some(&parcial(30, 40))),
            None
        );
        assert_eq!(
            por_que_no_se_puede_usar(ruta, ESTA, Some(&Cabida::Entero)),
            None
        );
        assert_eq!(
            por_que_no_se_puede_usar(ruta, ESTA, Some(&Cabida::NoSeSabe("x".into()))),
            None
        );
        assert_eq!(por_que_no_se_puede_usar(ruta, ESTA, None), None);
        let sin_ram = Cabida::NoCabeEnLaRam {
            necesita_mib: 9216,
            tope_mib: 8192,
        };
        assert!(por_que_no_se_puede_usar(ruta, ESTA, Some(&sin_ram))
            .unwrap()
            .contains("9216"));
        let con_ram = Cabida::ConLaRam {
            en_tarjeta: 10,
            en_ram_mib: 4096,
        };
        assert!(con_ram.cabe());
        assert_eq!(por_que_no_se_puede_usar(ruta, ESTA, Some(&con_ram)), None);
    }

    /// Visto con Qwen4: el arranque decía «caben 24» con la memoria libre y el rechazo «quedarían
    /// 29» sin decir que contaba con la tarjeta entera, ni qué hacer. Las dos salidas que existen
    /// están en `[motor]`: el tope de RAM, que quita la regla de los tres cuartos
    /// (`encaje::cabida_en_el_equipo`), y los expertos en la CPU.
    #[test]
    fn el_rechazo_dice_que_cuenta_la_tarjeta_entera_y_nombra_las_salidas() {
        let ruta = std::path::Path::new("modelos/Qwen4.gguf");
        let motivos = [
            por_que_no_se_puede_usar(ruta, FicheroDelModelo::Esta, Some(&parcial(29, 40))),
            por_que_no_se_puede_usar(ruta, FicheroDelModelo::Esta, Some(&Cabida::Nada)),
        ];
        for motivo in motivos {
            let motivo = motivo.unwrap();
            assert!(motivo.contains("«Qwen4.gguf»"), "{motivo}");
            assert!(motivo.contains("la tarjeta entera"), "{motivo}");
            assert!(motivo.contains("no con la memoria libre"), "{motivo}");
            assert!(motivo.contains("ram_maxima_mib"), "{motivo}");
            assert!(motivo.contains("expertos_en_cpu = \"auto\""), "{motivo}");
            assert!(motivo.contains("y en [motor] hay un número"), "{motivo}");
            assert!(motivo.contains("[motor]"), "{motivo}");
            assert!(!motivo.ends_with('.'), "va dentro de otra frase: {motivo}");
        }
        let insuficiente =
            por_que_no_se_puede_usar(ruta, FicheroDelModelo::Esta, Some(&parcial(29, 40))).unwrap();
        assert!(
            insuficiente.contains("29 de sus 40 capas"),
            "{insuficiente}"
        );
        assert!(insuficiente.contains("al menos 30"), "{insuficiente}");
    }

    fn parcial(en_gpu: u32, total: u32) -> Cabida {
        cabida(&Encaje::Parcial { en_gpu, total })
    }

    #[test]
    fn entero_y_desde_tres_cuartos_cabe_y_por_debajo_no() {
        assert_eq!(cabida(&Encaje::Completo { total: 40 }), Cabida::Entero);
        assert!(parcial(40, 40).cabe());
        assert!(parcial(30, 40).cabe());
        assert_eq!(
            parcial(29, 40),
            Cabida::Insuficiente {
                en_tarjeta: 29,
                total: 40
            }
        );
        assert!(!parcial(29, 40).cabe());
        assert!(!cabida(&Encaje::NadaEnGpu).cabe());
        assert!(!cabida(&Encaje::NoCalculable {
            motivo: "x".to_string()
        })
        .cabe());
    }

    fn sin_calcular(en_gpu: u32, total: u32) -> Cabida {
        cabida(&Encaje::SinCalcularLaMemoria {
            arquitectura: "kimi-linear".to_string(),
            por_los_pesos: CapasPorLosPesos { en_gpu, total },
        })
    }

    /// Con una arquitectura cuya memoria no se calcula, las capas que caben contando solo los
    /// pesos son las más que pueden caber: si ni con ellas llega a los tres cuartos, no cabe; si
    /// llega, no se sabe, y en la duda se intenta.
    #[test]
    fn sin_calcular_la_memoria_los_pesos_ponen_la_cota_de_los_tres_cuartos() {
        assert_eq!(sin_calcular(0, 40), Cabida::Nada);
        assert_eq!(
            sin_calcular(29, 40),
            Cabida::Insuficiente {
                en_tarjeta: 29,
                total: 40
            }
        );
        for en_gpu in [30, 40] {
            let Cabida::NoSeSabe(motivo) = sin_calcular(en_gpu, 40) else {
                panic!("con {en_gpu} de 40 no se sabe");
            };
            assert!(motivo.contains("«kimi-linear»"), "{motivo}");
        }
        let ruta = std::path::Path::new("modelos/m.gguf");
        let falta_un_numero = Cabida::NecesitaCapasFijas {
            arquitectura: "kimi-linear".to_string(),
        };
        assert!(!falta_un_numero.cabe());
        let motivo =
            por_que_no_se_puede_usar(ruta, FicheroDelModelo::Esta, Some(&falta_un_numero)).unwrap();
        assert!(motivo.contains("«kimi-linear»"), "{motivo}");
        assert!(motivo.contains("capas_gpu"), "{motivo}");
        assert!(!motivo.ends_with('.'), "va dentro de otra frase: {motivo}");
    }

    #[test]
    fn la_proporcion_redondea_hacia_arriba_y_no_desborda() {
        assert_eq!(PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(40), 30);
        assert_eq!(PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(41), 31);
        assert!(PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(u32::MAX, u32::MAX));
        assert!(!PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(30, 41));
        assert!(PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(31, 41));
    }
}
