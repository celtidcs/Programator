//! La política del reparto de capas: cuántas caben en unos bytes de VRAM, cuánto cuesta lo
//! decidido y qué número se le pasa a `--n-gpu-layers`. Aritmética pura sobre los pesos ya medidos:
//! se prueba entera con números inventados, sin disco ni GPU delante.
//!
//! El convenio de `--n-gpu-layers` es el de llama.cpp (`load_tensors`,
//! https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1954-1979, igual en
//! b10993 y b12977): con `n` entre 1 y el número de capas, suben las `n - 1` últimas capas y la
//! de salida; con uno más que las capas, todas y la salida; con cero, nada. La salida sube siempre
//! que suba algo, así que una carga con capas en la tarjeta y la salida en la CPU no existe.

use super::Encaje;
use crate::motor::gguf::tensores::PesoDelModelo;
use crate::motor::mensajes;

/// Lo que ocupa la tarjeta además de los pesos de las capas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reservas<'a> {
    /// La caché KV de cada capa, indexada como `PesoDelModelo::por_capa`: cero en las capas sin
    /// caché (las recurrentes) y en todas si la caché va a la CPU. Una capa que no tenga entrada
    /// aquí no reserva caché.
    pub(super) cache_por_capa: &'a [u64],
    /// Los pesos que suben con la capa de salida.
    pub(super) salida: u64,
    /// El búfer de cálculo, que se reserva en cuanto sube algo.
    pub(super) calculo: u64,
}

/// Decide cuántas capas caben en `libre` bytes de VRAM, reservando `margen`.
///
/// El coste de `n` capas es la suma de las `n` **últimas**, con su caché, más la salida y el búfer
/// de cálculo, porque son las últimas las que `llama.cpp` sube a la GPU y la salida va con ellas.
/// Como el coste crece con `n`, basta con buscar el mayor que quepa; con cuarenta capas la búsqueda
/// lineal sobra y se lee mejor que una binaria.
pub(super) fn decidir(
    pesos: &PesoDelModelo,
    reservas: &Reservas,
    libre: u64,
    margen: u64,
) -> Encaje {
    let total = pesos.por_capa.len();
    if total == 0 {
        return Encaje::NoCalculable {
            motivo: mensajes::SIN_CAPAS.to_string(),
        };
    }
    let Ok(total_u32) = u32::try_from(total) else {
        return Encaje::NoCalculable {
            motivo: mensajes::capas_increibles(total),
        };
    };

    let disponible = libre.saturating_sub(margen);
    let cabe = |n: usize| coste_de_las_ultimas(pesos, reservas, n).is_some_and(|c| c <= disponible);

    if cabe(total) {
        return Encaje::Completo { total: total_u32 };
    }
    for n in (1..total).rev() {
        if cabe(n) {
            // `n < total` y `total` cabe en u32: la conversión no falla, pero no se trunca a ciegas.
            return Encaje::Parcial {
                en_gpu: u32::try_from(n).unwrap_or(total_u32),
                total: total_u32,
            };
        }
    }
    Encaje::NadaEnGpu
}

/// Bytes que cuestan las `n` últimas capas en la tarjeta, con su caché, la salida y el búfer de
/// cálculo. `None` si la suma desborda.
fn coste_de_las_ultimas(pesos: &PesoDelModelo, reservas: &Reservas, n: usize) -> Option<u64> {
    let desde = pesos.por_capa.len().checked_sub(n)?;
    let mut total = reservas.salida.checked_add(reservas.calculo)?;
    for (capa, peso) in pesos.por_capa.iter().enumerate().skip(desde) {
        let cache = reservas.cache_por_capa.get(capa).copied().unwrap_or(0);
        total = total.checked_add(*peso)?.checked_add(cache)?;
    }
    Some(total)
}

/// Cuántas capas repetidas suben a la tarjeta con `--n-gpu-layers capas` en un modelo de `total`.
pub(super) fn capas_en_la_tarjeta(capas: u32, total: u32) -> u32 {
    capas.saturating_sub(1).min(total)
}

/// Bytes de tarjeta de una carga con `--n-gpu-layers capas`: cero con cero, y si no, las capas que
/// suben con su caché, la salida y el búfer de cálculo. `None` si la suma desborda o el número de
/// capas no cabe en este sistema.
pub(super) fn coste_de_la_carga(
    pesos: &PesoDelModelo,
    reservas: &Reservas,
    capas: u32,
) -> Option<u64> {
    if capas == 0 {
        return Some(0);
    }
    let total = u32::try_from(pesos.por_capa.len()).ok()?;
    let en_la_tarjeta = usize::try_from(capas_en_la_tarjeta(capas, total)).ok()?;
    coste_de_las_ultimas(pesos, reservas, en_la_tarjeta)
}

/// Traduce la decisión al número que espera `--n-gpu-layers`: uno más que las capas que suben,
/// porque ese uno es la salida, que llama.cpp cuenta como una capa más.
pub(super) fn capas_para_llama(encaje: &Encaje, configuradas: u32) -> u32 {
    match encaje {
        Encaje::Completo { total } => total.saturating_add(1),
        Encaje::Parcial { en_gpu, .. } => en_gpu.saturating_add(1),
        Encaje::NadaEnGpu => 0,
        Encaje::SinCalcularLaMemoria { .. } | Encaje::NoCalculable { .. } => configuradas,
    }
}

/// El `--n-gpu-layers` más alto que cabe según el encaje, o `None` si caben todas (no hay que
/// bajar nada, se pida el número que se pida) o no se pudo calcular la memoria.
pub(super) fn capas_que_caben(encaje: &Encaje) -> Option<u32> {
    match encaje {
        Encaje::Completo { .. }
        | Encaje::SinCalcularLaMemoria { .. }
        | Encaje::NoCalculable { .. } => None,
        Encaje::Parcial { .. } | Encaje::NadaEnGpu => Some(capas_para_llama(encaje, 0)),
    }
}

/// Con una arquitectura cuya memoria no se calcula, el `--n-gpu-layers` más alto que cabe contando
/// solo los pesos y la salida: una cota, porque con la caché y el búfer de cálculo nunca caben más.
/// `None` si por los pesos caben todas, o con cualquier otro encaje (para esos está
/// [`capas_que_caben`]).
pub(super) fn capas_que_caben_por_los_pesos(encaje: &Encaje) -> Option<u32> {
    match encaje {
        Encaje::SinCalcularLaMemoria { por_los_pesos, .. } => {
            capas_que_caben(&super::encaje_de_los_pesos(*por_los_pesos))
        }
        _ => None,
    }
}

/// El coste en bytes de la decisión ya tomada: lo mismo que comparó `decidir` contra `disponible`
/// para llegar a ese resultado, y no un cálculo nuevo. Separado de `decidir` porque esa función es
/// la política pura del reparto y no le hace falta este número para decidir nada; solo lo necesita el
/// aviso para poder decir cuánto pedía el intento que ganó.
pub(super) fn coste_de_la_decision(
    encaje: &Encaje,
    pesos: &PesoDelModelo,
    reservas: &Reservas,
) -> Option<u64> {
    match encaje {
        Encaje::Completo { total } => coste_de_las_ultimas(pesos, reservas, *total as usize),
        Encaje::Parcial { en_gpu, .. } => coste_de_las_ultimas(pesos, reservas, *en_gpu as usize),
        // Ninguna capa cupo, ni siquiera la última —la más barata de intentar, porque `decidir`
        // prueba de más capas a menos—: es la cifra del aviso «pide tanto y no había ni eso».
        Encaje::NadaEnGpu => coste_de_las_ultimas(pesos, reservas, 1),
        Encaje::SinCalcularLaMemoria { .. } | Encaje::NoCalculable { .. } => None,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Cuatro capas de 100 bytes cada una y 50 fuera de capa: números pequeños para que las cuentas se
    /// puedan hacer de cabeza al leer la prueba.
    fn pesos_de_juguete() -> PesoDelModelo {
        PesoDelModelo {
            tensores: Vec::new(),
            por_capa: vec![100, 100, 100, 100],
            fuera_de_capa: 50,
            inicio_datos: 0,
            fin_datos: 450,
        }
    }

    const CACHE_DE_JUGUETE: [u64; 4] = [10; 4];

    /// 10 bytes de caché por capa y los 50 de fuera de capa subiendo con la salida, sin búfer de
    /// cálculo: cada capa cuesta 110 y la salida 50.
    fn reservas_de_juguete() -> Reservas<'static> {
        Reservas {
            cache_por_capa: &CACHE_DE_JUGUETE,
            salida: 50,
            calculo: 0,
        }
    }

    fn decidir_juguete(libre: u64, margen: u64) -> Encaje {
        decidir(&pesos_de_juguete(), &reservas_de_juguete(), libre, margen)
    }

    #[test]
    fn cuando_sobra_vram_cabe_el_modelo_entero() {
        // 4 capas × (100 + 10) + 50 = 490.
        let encaje = decidir_juguete(10_000, 0);
        assert_eq!(encaje, Encaje::Completo { total: 4 });
        assert_eq!(
            capas_para_llama(&encaje, 99),
            5,
            "una más que las capas, que es lo que hace a llama.cpp subir también la salida"
        );
    }

    #[test]
    fn cuando_falta_poco_se_quedan_capas_en_cpu() {
        // 490 no cabe en 400; 3 capas son 3 × 110 + 50 de la salida = 380, que sí.
        let encaje = decidir_juguete(400, 0);
        assert_eq!(
            encaje,
            Encaje::Parcial {
                en_gpu: 3,
                total: 4
            }
        );
        assert_eq!(
            capas_para_llama(&encaje, 99),
            4,
            "tres capas y la salida: llama.cpp cuenta la salida como una capa más"
        );
    }

    /// Un reparto parcial deja siempre alguna capa fuera: con todas dentro es `Completo`. El aviso
    /// del arranque cuenta con ello y no tiene texto para un parcial sin capas fuera.
    #[test]
    fn un_reparto_parcial_nunca_tiene_todas_las_capas_en_la_tarjeta() {
        for libre in 0..=600 {
            if let Encaje::Parcial { en_gpu, total } = decidir_juguete(libre, 0) {
                assert!(
                    0 < en_gpu && en_gpu < total,
                    "con {libre} libres sale un parcial de {en_gpu} de {total}"
                );
            }
        }
    }

    #[test]
    fn cuando_no_cabe_ni_una_capa_no_se_descarga_ninguna() {
        let encaje = decidir_juguete(50, 0);
        assert_eq!(encaje, Encaje::NadaEnGpu);
        assert_eq!(capas_para_llama(&encaje, 99), 0);
    }

    #[test]
    fn el_margen_se_descuenta_de_lo_disponible() {
        // Con 490 de VRAM cabría entero; con 200 de margen quedan 290: dos capas y la salida, 270.
        let encaje = decidir_juguete(490, 200);
        assert_eq!(
            encaje,
            Encaje::Parcial {
                en_gpu: 2,
                total: 4
            }
        );
    }

    #[test]
    fn un_margen_mayor_que_la_vram_no_desborda() {
        let encaje = decidir_juguete(100, 100_000);
        assert_eq!(encaje, Encaje::NadaEnGpu, "saturating, no envoltura");
    }

    // Los dos casos de frontera: «cabe justo» y «cabe una capa menos que justo». Son los que
    // pinzan la comparación `<=` de `decidir`, donde viviría un `<` puesto por descuido: con un
    // margen de sobra o de menos, un `<` en vez de un `<=` no se nota, porque casi ningún número
    // real cae justo en la frontera.

    #[test]
    fn cuando_el_coste_exacto_iguala_lo_disponible_cabe_justo() {
        // El modelo entero pide 4 × (100 + 10) + 50 = 490. Con exactamente 490 libres y margen 0,
        // «cabe» tiene que seguir siendo cierto: es `coste <= disponible`, no `coste < disponible`.
        let encaje = decidir_juguete(490, 0);
        assert_eq!(
            encaje,
            Encaje::Completo { total: 4 },
            "490 libres tienen que bastar para un coste de 490 exactos"
        );
    }

    #[test]
    fn cuando_solo_las_tres_ultimas_igualan_lo_disponible_cabe_una_capa_menos_que_justo() {
        // El modelo entero (490) no cabe en 380. Las tres últimas capas con la salida piden
        // exactamente 3 × (100 + 10) + 50 = 380: la misma frontera de antes, pero un escalón más
        // abajo, en el bucle que prueba `total - 1` capas.
        let encaje = decidir_juguete(380, 0);
        assert_eq!(
            encaje,
            Encaje::Parcial {
                en_gpu: 3,
                total: 4
            },
            "380 libres tienen que bastar para las tres últimas capas y la salida, que piden 380"
        );
    }

    #[test]
    fn si_todas_las_capas_caben_pero_no_con_la_salida_sube_una_menos() {
        // Las cuatro capas piden 440 y la salida 50 más: con 440 libres no caben las dos cosas, y
        // llama.cpp no sube capas sin la salida (con `--n-gpu-layers 4` sube tres y la salida).
        // Caben tres capas y la salida, 380.
        let encaje = decidir_juguete(440, 0);
        assert_eq!(
            encaje,
            Encaje::Parcial {
                en_gpu: 3,
                total: 4
            }
        );
        assert_eq!(capas_para_llama(&encaje, 99), 4);
    }

    #[test]
    fn un_modelo_sin_capas_no_es_calculable() {
        let vacio = PesoDelModelo::default();
        let encaje = decidir(&vacio, &reservas_de_juguete(), 10_000, 0);
        assert!(matches!(encaje, Encaje::NoCalculable { .. }));
        assert_eq!(
            capas_para_llama(&encaje, 99),
            99,
            "sin cálculo se respeta lo configurado, que es lo que Programator hacía antes"
        );
    }

    #[test]
    fn se_descargan_las_ultimas_capas_que_son_las_que_llama_pone_en_gpu() {
        // Capas de peso desigual: las últimas son las caras. Si el cálculo sumara las primeras,
        // creería que caben tres.
        let pesos = PesoDelModelo {
            tensores: Vec::new(),
            por_capa: vec![10, 10, 1_000, 1_000],
            fuera_de_capa: 0,
            inicio_datos: 0,
            fin_datos: 2_020,
        };
        let sin_nada = Reservas {
            cache_por_capa: &[],
            salida: 0,
            calculo: 0,
        };
        let encaje = decidir(&pesos, &sin_nada, 1_500, 0);
        assert_eq!(
            encaje,
            Encaje::Parcial {
                en_gpu: 1,
                total: 4
            }
        );
    }

    /// La caché se cuenta en la capa que la lleva: en un modelo híbrido, las capas recurrentes no
    /// tienen, y da igual cuánta tengan las que se quedan en la CPU.
    #[test]
    fn la_cache_de_cada_capa_cuenta_solo_si_esa_capa_sube() {
        let pesos = pesos_de_juguete();
        let con_cache = |cache: &[u64]| {
            decidir(
                &pesos,
                &Reservas {
                    cache_por_capa: cache,
                    salida: 0,
                    calculo: 0,
                },
                350,
                0,
            )
        };
        // Tres capas son 300 de pesos; la caché de 100 solo cuenta si es de una de ellas.
        assert_eq!(
            con_cache(&[100, 0, 0, 0]),
            Encaje::Parcial {
                en_gpu: 3,
                total: 4
            }
        );
        assert_eq!(
            con_cache(&[0, 0, 0, 100]),
            Encaje::Parcial {
                en_gpu: 2,
                total: 4
            }
        );
    }

    /// El coste de cada `--n-gpu-layers`: con cero, nada; con uno, la salida y el búfer de cálculo
    /// sin ninguna capa; con más que las capas, todas.
    #[test]
    fn el_coste_de_una_carga_sigue_el_convenio_de_llama() {
        let pesos = pesos_de_juguete();
        let reservas = Reservas {
            calculo: 100,
            ..reservas_de_juguete()
        };
        let coste = |capas| coste_de_la_carga(&pesos, &reservas, capas);
        assert_eq!(coste(0), Some(0));
        assert_eq!(coste(1), Some(150), "la salida y el búfer, sin capas");
        assert_eq!(coste(2), Some(260), "una capa, la salida y el búfer");
        assert_eq!(coste(5), Some(590), "las cuatro y la salida");
        assert_eq!(coste(99), Some(590), "pasar de las capas no sube más");
        assert_eq!(capas_en_la_tarjeta(0, 4), 0);
        assert_eq!(capas_en_la_tarjeta(4, 4), 3);
        assert_eq!(capas_en_la_tarjeta(5, 4), 4);
    }

    /// Lo que cabe se dice en el número de `--n-gpu-layers`, que es lo que se compara con el que
    /// escribe la persona en el TOML.
    #[test]
    fn lo_que_cabe_se_dice_en_el_numero_de_llama() {
        let parcial = Encaje::Parcial {
            en_gpu: 2,
            total: 4,
        };
        assert_eq!(capas_que_caben(&parcial), Some(3));
        assert_eq!(capas_que_caben(&Encaje::NadaEnGpu), Some(0));
        assert_eq!(capas_que_caben(&Encaje::Completo { total: 4 }), None);
    }

    /// Sin calcular la memoria, lo que cabe por los pesos se dice en el mismo número: algunas
    /// capas, uno más que ellas; ninguna, cero; todas, sin cota. Con los demás encajes no hay
    /// cota por los pesos.
    #[test]
    fn lo_que_cabe_por_los_pesos_se_dice_en_el_numero_de_llama() {
        let sin_calcular = |en_gpu| Encaje::SinCalcularLaMemoria {
            arquitectura: "kimi-linear".into(),
            por_los_pesos: super::super::CapasPorLosPesos { en_gpu, total: 4 },
        };
        assert_eq!(capas_que_caben_por_los_pesos(&sin_calcular(2)), Some(3));
        assert_eq!(capas_que_caben_por_los_pesos(&sin_calcular(0)), Some(0));
        assert_eq!(capas_que_caben_por_los_pesos(&sin_calcular(4)), None);
        let parcial = Encaje::Parcial {
            en_gpu: 2,
            total: 4,
        };
        assert_eq!(capas_que_caben_por_los_pesos(&parcial), None);
        assert_eq!(capas_que_caben_por_los_pesos(&Encaje::NadaEnGpu), None);
    }

    #[test]
    fn el_caso_real_de_devstral_en_una_4070_ti_super() {
        // 40 capas de 350 MiB, 1,2 GiB fuera de capa, 85 MiB de caché por capa y 14,93 GiB de
        // presupuesto menos 1 GiB de margen. Comprueba que la decisión es parcial y razonable, no un
        // número exacto: los pesos reales los dará el GGUF cuando se descargue.
        let pesos = PesoDelModelo {
            tensores: Vec::new(),
            por_capa: vec![350 * 1024 * 1024; 40],
            fuera_de_capa: 1_200 * 1024 * 1024,
            inicio_datos: 0,
            fin_datos: 0,
        };
        let cache = vec![85 * 1024 * 1024; 40];
        let reservas = Reservas {
            cache_por_capa: &cache,
            salida: 1_200 * 1024 * 1024,
            calculo: 0,
        };
        let encaje = decidir(&pesos, &reservas, 16_035_872_768, 1024 * 1024 * 1024);
        match encaje {
            Encaje::Parcial { en_gpu, total } => {
                assert_eq!(total, 40);
                assert!(
                    (30..40).contains(&en_gpu),
                    "con estos números deben caber casi todas, pero no todas: {en_gpu}"
                );
            }
            otro => panic!("se esperaba un encaje parcial, y salió {otro:?}"),
        }
    }
}
