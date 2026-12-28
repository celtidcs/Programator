//! El encaje de un modelo ya leído: con la cabecera y los pesos del GGUF en la mano, la
//! configuración y la memoria libre, calcula la caché KV de cada capa, lo que sube con la salida y
//! el búfer de cálculo, y decide el reparto. No abre ningún fichero: la lectura del GGUF la hace
//! quien llama.

use super::arquitecturas::{trato_de_la_memoria, TratoDeLaMemoria};
use super::en_cpu::{self, pesos_en_la_tarjeta, EnCpu};
use super::memoria::{cache_por_capa, tronco_y_bloques, MICROLOTE_POR_DEFECTO};
use super::reparto::{
    capas_en_la_tarjeta, coste_de_la_carga, coste_de_la_decision, decidir, Reservas,
};
use super::{CapasPorLosPesos, Encaje};
use crate::config::{CapasEnCpu, MotorConfig, RepartoDeMemoria};
use crate::motor::gguf::tensores::PesoDelModelo;
use crate::motor::gguf::{InformeGguf, MetadatosModelo};
use crate::unidades::BYTES_POR_MIB;

// Al reservar el búfer de cálculo, `llama-server` prepara un grafo de `min(n_ctx, n_ubatch)`
// tokens (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-context.cpp#L963) con
// `min(n_tokens, n_outputs_max)` salidas (misma fuente, L1021), y `n_outputs_max` vale `n_batch`,
// 2048 por defecto (L367), así que el grafo de reserva saca los logits de `MICROLOTE_POR_DEFECTO`
// tokens.

/// Bytes de cada logit: los logits son un tensor `f32` de `n_vocab` por salida
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-context.cpp#L2216,
/// `n_outputs*n_vocab*sizeof(float)`).
const BYTES_POR_LOGIT: u64 = 4;

/// Lo que sale del cálculo: la decisión, lo que costó tomarla y qué parte de las capas se deja en
/// la CPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Calculo {
    pub(super) encaje: Encaje,
    /// El coste en bytes que le costó a `decidir` tomar la decisión, `None` cuando no hubo pesos
    /// con los que calcular ninguno: `redactar_aviso` necesita esa cifra y no tiene acceso a los
    /// pesos ni a la caché.
    pub(super) coste: Option<u64>,
    pub(super) en_cpu: EnCpu,
}

/// Calcula la caché y decide. Cada dato que falte produce un `NoCalculable` con **ese** motivo
/// escrito, no uno genérico: quien lea el aviso tiene que saber qué arreglar.
///
/// Lo que va a la CPU se descuenta antes de decidir: la caché entera con `cache_en_cpu`, y de cada
/// capa los expertos o las FFN que digan `expertos_en_cpu` y `ffn_en_cpu`, con `"auto"` ya
/// resuelto.
pub(super) fn calcular_con_el_informe(
    config: &MotorConfig,
    informe: &InformeGguf,
    vram_libre: u64,
) -> Calculo {
    let informe = &informe_como_lo_carga_llama(informe);
    let arquitectura = informe.metadatos.arquitectura.as_deref();
    if trato_de_la_memoria(arquitectura) == TratoDeLaMemoria::SinCalcular {
        return solo_con_los_pesos(config, informe, vram_libre);
    }
    let cache = match cache_por_capa(config, &informe.metadatos, informe.pesos.por_capa.len()) {
        Ok(cache) => cache,
        Err(motivo) => {
            return Calculo {
                encaje: Encaje::NoCalculable { motivo },
                coste: None,
                en_cpu: EnCpu::sin_calcular(&config.reparto),
            }
        }
    };
    let reservas = reservas_de_la_tarjeta(config, informe, &cache);

    let margen = config.margen_vram_mib.saturating_mul(BYTES_POR_MIB);
    let decide = |pesos: &PesoDelModelo| decidir(pesos, &reservas, vram_libre, margen);
    let (en_cpu, pesos, encaje) = decidir_con_el_reparto(&config.reparto, &informe.pesos, decide);
    let coste = coste_de_la_decision(&encaje, &pesos, &reservas);
    Calculo {
        encaje,
        coste,
        en_cpu,
    }
}

/// Lo que va a la CPU, los pesos que quedan en la tarjeta y cuánto cabe con eso. Si ni con todos los
/// expertos en la CPU sube una capa, `"auto"` no mueve ninguno: la tarjeta no gana nada y la carga
/// es la misma que sin reparto.
fn decidir_con_el_reparto(
    reparto: &RepartoDeMemoria,
    pesos: &PesoDelModelo,
    decide: impl Fn(&PesoDelModelo) -> Encaje,
) -> (EnCpu, PesoDelModelo, Encaje) {
    let con = |reparto: &RepartoDeMemoria| {
        let en_cpu = en_cpu::resolver(reparto, pesos, &decide);
        let en_la_tarjeta = pesos_en_la_tarjeta(pesos, en_cpu);
        let encaje = decide(&en_la_tarjeta);
        (en_cpu, en_la_tarjeta, encaje)
    };
    let decidido = con(reparto);
    let de_balde = decidido.2 == Encaje::NadaEnGpu && decidido.0.expertos > 0;
    if !de_balde || reparto.expertos() != CapasEnCpu::Auto {
        return decidido;
    }
    con(&RepartoDeMemoria {
        expertos_en_cpu: Some(CapasEnCpu::Fijas(0)),
        ..reparto.clone()
    })
}

/// El encaje de un modelo cuya arquitectura reserva la memoria de una forma que Programator no
/// calcula: cuántas capas caben contando solo sus pesos y los de la salida, descontado el margen,
/// sin caché ni búfer de cálculo, que son los que no se saben. Lo que va a la CPU es lo fijado en
/// `[motor]`: `"auto"` necesita la memoria de cada capa y aquí no hay. Un modelo sin capas sigue
/// siendo `NoCalculable`.
fn solo_con_los_pesos(config: &MotorConfig, informe: &InformeGguf, vram_libre: u64) -> Calculo {
    let solo_pesos = Reservas {
        cache_por_capa: &[],
        salida: informe.pesos.bytes_de_la_salida(),
        calculo: 0,
    };
    let en_cpu = EnCpu::sin_calcular(&config.reparto);
    let pesos = pesos_en_la_tarjeta(&informe.pesos, en_cpu);
    let margen = config.margen_vram_mib.saturating_mul(BYTES_POR_MIB);
    let de_los_pesos = decidir(&pesos, &solo_pesos, vram_libre, margen);
    let coste = coste_de_la_decision(&de_los_pesos, &pesos, &solo_pesos);
    let por_los_pesos = match de_los_pesos {
        Encaje::Completo { total } => CapasPorLosPesos {
            en_gpu: total,
            total,
        },
        Encaje::Parcial { en_gpu, total } => CapasPorLosPesos { en_gpu, total },
        Encaje::NadaEnGpu => CapasPorLosPesos {
            en_gpu: 0,
            total: u32::try_from(pesos.por_capa.len()).unwrap_or(u32::MAX),
        },
        otro => {
            return Calculo {
                encaje: otro,
                coste: None,
                en_cpu,
            }
        }
    };
    Calculo {
        encaje: Encaje::SinCalcularLaMemoria {
            arquitectura: informe.metadatos.arquitectura.clone().unwrap_or_default(),
            por_los_pesos,
        },
        coste,
        en_cpu,
    }
}

/// Los bytes de tarjeta que el cálculo atribuye a una carga ya hecha: `capas` como se pasan a
/// `--n-gpu-layers`, y `en_cpu` en la CPU. Es la cifra con la que se compara lo que ocupó de
/// verdad. `None` si falta algún dato para calcularla.
pub(super) fn vram_de_la_carga(
    config: &MotorConfig,
    informe: &InformeGguf,
    capas: u32,
    en_cpu: EnCpu,
) -> Option<u64> {
    let informe = &informe_como_lo_carga_llama(informe);
    let cache = cache_por_capa(config, &informe.metadatos, informe.pesos.por_capa.len()).ok()?;
    let reservas = reservas_de_la_tarjeta(config, informe, &cache);
    let pesos = pesos_en_la_tarjeta(&informe.pesos, en_cpu);
    coste_de_la_carga(&pesos, &reservas, capas)
}

/// Si con `--n-gpu-layers capas` suben todas las capas del modelo a la tarjeta.
pub(super) fn suben_todas(informe: &InformeGguf, capas: u32) -> bool {
    let informe = informe_como_lo_carga_llama(informe);
    u32::try_from(informe.pesos.por_capa.len())
        .is_ok_and(|total| total > 0 && capas_en_la_tarjeta(capas, total) == total)
}

/// Los bytes que una carga con `--n-gpu-layers capas` y `en_cpu` en la CPU deja en la RAM: los
/// pesos que no van a la tarjeta (la entrada siempre; las capas que no suben, los expertos y las
/// FFN en la CPU, y la salida si no sube nada) más la caché de las capas que no están en la
/// tarjeta, o toda con `cache_en_cpu`. `None` si falta algún dato para calcularlo.
pub(super) fn ram_de_la_carga(
    config: &MotorConfig,
    informe: &InformeGguf,
    capas: u32,
    en_cpu: EnCpu,
) -> Option<u64> {
    let informe = &informe_como_lo_carga_llama(informe);
    let todos = &informe.pesos;
    let cache = cache_por_capa(config, &informe.metadatos, todos.por_capa.len()).ok()?;
    let total = u32::try_from(todos.por_capa.len()).ok()?;
    let suben = usize::try_from(capas_en_la_tarjeta(capas, total)).ok()?;
    let cache_en_ram = if config.reparto.cache_en_cpu {
        &cache[..]
    } else {
        &cache[..cache.len() - suben]
    };
    let cache_en_ram = cache_en_ram
        .iter()
        .try_fold(0u64, |suma, capa| suma.checked_add(*capa))?;
    pesos_en_la_ram(todos, capas, en_cpu)?.checked_add(cache_en_ram)
}

/// Los bytes de pesos que una carga con `--n-gpu-layers capas` y `en_cpu` en la CPU deja en la
/// RAM, sin caché: lo que se sabe aunque no se sepa la memoria que reserva la arquitectura. `None`
/// si la suma desborda.
pub(super) fn ram_de_los_pesos(informe: &InformeGguf, capas: u32, en_cpu: EnCpu) -> Option<u64> {
    pesos_en_la_ram(&informe_como_lo_carga_llama(informe).pesos, capas, en_cpu)
}

/// Los pesos que se quedan en la RAM: todos menos los que suben con `--n-gpu-layers capas`.
fn pesos_en_la_ram(todos: &PesoDelModelo, capas: u32, en_cpu: EnCpu) -> Option<u64> {
    let peso_entero = todos
        .por_capa
        .iter()
        .try_fold(todos.fuera_de_capa, |suma, peso| suma.checked_add(*peso))?;
    // Lo que deja de estar en la RAM al subir: los pesos de las capas y los propios de la salida.
    // La copia de `token_embd` que hace de salida sin `output.weight` no cuenta: el original
    // sigue en la entrada.
    let solo_pesos = Reservas {
        cache_por_capa: &[],
        salida: todos
            .fuera_de_capa
            .saturating_sub(todos.bytes_de_la_entrada()),
        calculo: 0,
    };
    let pesos = pesos_en_la_tarjeta(todos, en_cpu);
    let en_la_tarjeta = coste_de_la_carga(&pesos, &solo_pesos, capas)?;
    Some(peso_entero.saturating_sub(en_la_tarjeta))
}

/// Lo que reserva la tarjeta además de los pesos de las capas: la caché de cada capa (ninguna con
/// `cache_en_cpu`), los pesos de la salida y el búfer de cálculo.
fn reservas_de_la_tarjeta<'a>(
    config: &MotorConfig,
    informe: &InformeGguf,
    cache: &'a [u64],
) -> Reservas<'a> {
    Reservas {
        cache_por_capa: if config.reparto.cache_en_cpu {
            &[]
        } else {
            cache
        },
        salida: informe.pesos.bytes_de_la_salida(),
        calculo: bufer_de_calculo(&informe.metadatos),
    }
}

/// Estimación del búfer de cálculo de la tarjeta: el tensor de logits del grafo de reserva. Que
/// sea su parte mayor en los modelos de vocabulario grande es una estimación, no una cifra de
/// llama.cpp: el tamaño real lo decide el reparto de memoria de ggml y no se puede calcular sin
/// construir el grafo. Sin vocabulario en la cabecera, cero.
fn bufer_de_calculo(metadatos: &MetadatosModelo) -> u64 {
    metadatos
        .vocabulario
        .unwrap_or(0)
        .saturating_mul(MICROLOTE_POR_DEFECTO)
        .saturating_mul(BYTES_POR_LOGIT)
}

/// El informe tal como lo carga `llama-server`, que Programator lanza sin borrador MTP: los pesos
/// de las capas MTP no se cargan (`TENSOR_SKIP` sin `load_mtp`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L4318-L4320, y el
/// cargador los descuenta,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model-loader.cpp#L1276-L1284),
/// pero cada capa de `block_count` sigue siendo un hueco de `--n-gpu-layers`
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1954-L1962). Así que
/// las capas MTP quedan en `por_capa` con cero bytes, también si el fichero no trae sus tensores,
/// y sus tensores salen de la lista. Sin capas MTP, el informe sale igual.
fn informe_como_lo_carga_llama(informe: &InformeGguf) -> InformeGguf {
    let mut llama = informe.clone();
    let Some((primera, bloques)) = tronco_y_bloques(&informe.metadatos) else {
        return llama;
    };
    let pesos = &mut llama.pesos;
    pesos
        .tensores
        .retain(|tensor| tensor.capa.is_none_or(|capa| capa < primera));
    if pesos.por_capa.len() < bloques {
        pesos.por_capa.resize(bloques, 0);
    }
    pesos.por_capa[primera..].fill(0);
    llama
}

#[cfg(test)]
mod pruebas {
    use super::super::memoria::{primera_capa_mtp, tiene_cache};
    use super::*;
    use crate::motor::gguf::tensores::TensorDelModelo;
    use crate::motor::gguf::{ClavesRecurrentes, PorCapa};

    /// La configuración del motor con los valores de fábrica.
    fn motor_de_fabrica() -> MotorConfig {
        let config: crate::config::Config =
            toml::from_str("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        config.motor
    }

    /// Un modelo de juguete de `bloques` capas (`block_count`), `mtp` de ellas MTP al final, con un
    /// tensor de 100 bytes en cada capa que trae el fichero: todas, o solo las del tronco si
    /// `con_tensores_mtp` es falso. Fuera de las capas, 1 000 bytes de entrada y 50 de salida.
    fn informe_con_mtp(bloques: usize, mtp: Option<u64>, con_tensores_mtp: bool) -> InformeGguf {
        let en_el_fichero = match (mtp, con_tensores_mtp) {
            (Some(mtp), false) => bloques - mtp as usize,
            _ => bloques,
        };
        let mut tensores: Vec<TensorDelModelo> = (0..en_el_fichero)
            .map(|capa| TensorDelModelo {
                nombre: format!("blk.{capa}.attn_q.weight"),
                bytes: 100,
                capa: Some(capa),
            })
            .collect();
        tensores.push(TensorDelModelo {
            nombre: "token_embd.weight".into(),
            bytes: 1_000,
            capa: None,
        });
        tensores.push(TensorDelModelo {
            nombre: "output.weight".into(),
            bytes: 50,
            capa: None,
        });
        InformeGguf {
            metadatos: MetadatosModelo {
                arquitectura: Some("qwen35".into()),
                numero_capas: Some(bloques as u64),
                capas_mtp: mtp,
                longitud_embedding: Some(512),
                cabezas_atencion: Some(8),
                cabezas_atencion_kv: Some(PorCapa::Todas(8)),
                capas_recurrentes: Some(vec![false; bloques]),
                ..MetadatosModelo::default()
            },
            pesos: PesoDelModelo {
                tensores,
                por_capa: vec![100; en_el_fichero],
                fuera_de_capa: 1_050,
                inicio_datos: 0,
                fin_datos: 0,
            },
        }
    }

    fn config_pequena() -> MotorConfig {
        MotorConfig {
            contexto: 1_024,
            paralelo: 1,
            ..motor_de_fabrica()
        }
    }

    /// Las últimas `nextn_predict_layers` capas son MTP (`n_layer() = n_layer_all - n_layer_nextn`,
    /// `src/llama-hparams.cpp:362-364` de b13368). Sin borrador MTP, llama.cpp no carga sus pesos
    /// (`TENSOR_SKIP`, `src/llama-model.cpp:4318-4320` y `src/llama-model-loader.cpp:1276-1284`)
    /// ni les da caché (`src/llama-model.cpp:3489-3496` y `:3593-3601`), pero cuentan como hueco
    /// de `--n-gpu-layers` (`:1954-1962`).
    #[test]
    fn las_capas_mtp_no_tienen_cache_ni_pesos_pero_guardan_su_hueco() {
        let informe = informe_con_mtp(5, Some(1), true);
        assert_eq!(primera_capa_mtp(&informe.metadatos), Some(4));
        assert!(!tiene_cache(&informe.metadatos, 4));
        assert!((0..4).all(|capa| tiene_cache(&informe.metadatos, capa)));

        let llama = informe_como_lo_carga_llama(&informe);
        assert_eq!(llama.pesos.por_capa, vec![100, 100, 100, 100, 0]);
        assert!(llama.pesos.tensores.iter().all(|t| t.capa != Some(4)));
        assert_eq!(
            llama.pesos.tensores.len(),
            6,
            "cuatro capas, la entrada y la salida"
        );
        assert_eq!(llama.pesos.fuera_de_capa, 1_050);
        let cache = cache_por_capa(&config_pequena(), &llama.metadatos, 5).unwrap();
        assert!(cache[..4].iter().all(|bytes| *bytes > 0));
        assert_eq!(cache[4], 0);
    }

    /// Un fichero sin los tensores de sus capas MTP sigue teniendo esos huecos en `block_count`.
    #[test]
    fn un_fichero_sin_los_tensores_mtp_guarda_sus_huecos() {
        let llama = informe_como_lo_carga_llama(&informe_con_mtp(5, Some(1), false));
        assert_eq!(llama.pesos.por_capa, vec![100, 100, 100, 100, 0]);
    }

    /// Sin capas MTP, o sin tronco (un fichero que es solo la cabeza MTP), llama.cpp no aparta
    /// nada (`src/llama-model.cpp:3593-3595`).
    #[test]
    fn sin_mtp_o_sin_tronco_no_se_aparta_nada() {
        for mtp in [None, Some(0), Some(5)] {
            let informe = informe_con_mtp(5, mtp, true);
            assert_eq!(primera_capa_mtp(&informe.metadatos), None, "{mtp:?}");
            assert_eq!(informe_como_lo_carga_llama(&informe), informe, "{mtp:?}");
            assert!(tiene_cache(&informe.metadatos, 4), "{mtp:?}");
        }
    }

    /// Lo que ocupa en la tarjeta y en la RAM un modelo con una capa MTP es lo de su tronco.
    #[test]
    fn la_carga_de_un_modelo_con_mtp_es_la_de_su_tronco() {
        let config = config_pequena();
        let con_mtp = informe_con_mtp(5, Some(1), true);
        let tronco = informe_con_mtp(4, None, true);
        let en_cpu = EnCpu::sin_calcular(&config.reparto);
        assert_eq!(
            vram_de_la_carga(&config, &con_mtp, 99, en_cpu),
            vram_de_la_carga(&config, &tronco, 99, en_cpu)
        );
        assert_eq!(
            ram_de_la_carga(&config, &con_mtp, 0, en_cpu),
            ram_de_la_carga(&config, &tronco, 0, en_cpu)
        );
        let calculo = calcular_con_el_informe(&config, &con_mtp, u64::MAX / 4);
        assert_eq!(
            calculo.coste,
            calcular_con_el_informe(&config, &tronco, u64::MAX / 4).coste
        );
        assert_eq!(calculo.encaje, Encaje::Completo { total: 5 }, "su hueco");
    }

    /// Los tamaños por capa de la cabecera de Qwen4-35B-A3B en Q4_K_M (`general.file_type` 15), en
    /// MiB con una cifra decimal.
    const CAPAS_DE_QWEN4_EN_DECIMAS_DE_MIB: [u64; 40] = [
        5_427, 5_541, 5_427, 5_355, 5_427, 4_703, 4_703, 5_355, 4_703, 4_703, 5_427, 4_690, 4_703,
        5_427, 4_703, 4_690, 5_427, 4_703, 4_703, 5_355, 4_703, 4_703, 5_427, 4_690, 4_703, 5_427,
        4_703, 4_690, 5_427, 4_703, 4_703, 5_355, 4_703, 4_703, 5_427, 5_355, 5_427, 5_427, 5_427,
        5_355,
    ];

    /// Un informe con la geometría y los pesos de Qwen4-35B-A3B, sin fichero: es el modelo en el
    /// que el cálculo anterior pedía 17 612 MiB para una carga que no cabía.
    fn informe_de_qwen4() -> InformeGguf {
        let mut tensores: Vec<TensorDelModelo> = CAPAS_DE_QWEN4_EN_DECIMAS_DE_MIB
            .iter()
            .enumerate()
            .map(|(capa, decimas)| TensorDelModelo {
                nombre: format!("blk.{capa}.pesos"),
                bytes: decimas * BYTES_POR_MIB / 10,
                capa: Some(capa),
            })
            .collect();
        let fuera = [
            ("per_layer_token_embd.weight", 14_080_315_392),
            ("token_embd.weight", 286_064_640),
            ("output.weight", 417_177_600),
            ("output_hc_down.weight", 4_194_304),
            ("output_hc_up.weight", 4_194_304),
            ("output_hc_norm.weight", 32_768),
        ];
        tensores.extend(fuera.iter().map(|(nombre, bytes)| TensorDelModelo {
            nombre: nombre.to_string(),
            bytes: *bytes,
            capa: None,
        }));
        let por_capa: Vec<u64> = tensores
            .iter()
            .filter(|t| t.capa.is_some())
            .map(|t| t.bytes)
            .collect();
        let fuera_de_capa = fuera.iter().map(|(_, bytes)| bytes).sum();
        InformeGguf {
            metadatos: MetadatosModelo {
                arquitectura: Some("qwen4exp".into()),
                numero_capas: Some(40),
                longitud_embedding: Some(2_048),
                cabezas_atencion: Some(16),
                cabezas_atencion_kv: Some(PorCapa::Todas(2)),
                longitud_clave: Some(256),
                longitud_valor: Some(256),
                intervalo_de_atencion_completa: Some(4),
                vocabulario: Some(248_320),
                recurrente: ClavesRecurrentes {
                    nucleo_de_convolucion: Some(4),
                    dimension_interna: Some(4_096),
                    dimension_del_estado: Some(128),
                    grupos: Some(16),
                    clave_del_indexador: Some(128),
                    ratios_de_compresion: Some(PorCapa::Cada(
                        (0..40)
                            .map(|capa| if capa % 4 == 3 { 4 } else { 0 })
                            .collect(),
                    )),
                    capas_ple: Some(vec![1]),
                    ngrama_ple: Some(3),
                    cabezas_por_ngrama_ple: Some(8),
                    nucleo_ple: Some(4),
                    hiperconexiones: Some(4),
                    ..ClavesRecurrentes::default()
                },
                ..MetadatosModelo::default()
            },
            pesos: PesoDelModelo {
                tensores,
                por_capa,
                fuera_de_capa,
                inicio_datos: 0,
                fin_datos: 0,
            },
        }
    }

    fn config_de_qwen4() -> MotorConfig {
        MotorConfig {
            contexto: 32_768,
            paralelo: 1,
            cache_kv: "q8_0".into(),
            ..motor_de_fabrica()
        }
    }

    /// La memoria de Qwen4 a 32 768 en q8_0, calculada a mano: la caché KV, 34 MiB, solo
    /// en las 10 capas de atención, con la del indexador (8 912 896 bytes) al lado; las 30
    /// recurrentes guardan su estado, 2 195 456 bytes por conversación, y la capa 1 además la
    /// fila PLE, 294 912. Antes de la 1.7.0 la prueba esperaba 340 MiB en total: no contaba el
    /// estado ni el indexador, que llama.cpp b13368 reserva
    /// (`src/llama-memory-recurrent.cpp:107-148`, `src/llama-memory-hybrid-idx.cpp:51-71`).
    #[test]
    fn la_cache_de_qwen4_solo_esta_en_sus_capas_de_atencion() {
        let informe = informe_de_qwen4();
        let cache = cache_por_capa(&config_de_qwen4(), &informe.metadatos, 40).unwrap();
        let de_atencion = |capa: usize| capa % 4 == 3;
        for (capa, bytes) in cache.iter().enumerate() {
            let esperado = match capa {
                _ if de_atencion(capa) => 35_651_584 + 8_912_896,
                1 => 2_195_456 + 294_912,
                _ => 2_195_456,
            };
            assert_eq!(*bytes, esperado, "capa {capa}");
        }
        assert_eq!(cache.iter().sum::<u64>(), 511_803_392);
        let con_cuatro = MotorConfig {
            paralelo: 4,
            ..config_de_qwen4()
        };
        let con_cuatro = cache_por_capa(&con_cuatro, &informe.metadatos, 40).unwrap();
        assert!(
            (0..40)
                .filter(|capa| de_atencion(*capa))
                .all(|capa| con_cuatro[capa] == cache[capa]),
            "cuatro conversaciones se reparten la misma caché KV"
        );
        assert_eq!(
            con_cuatro[0],
            4 * 2_195_456,
            "pero cada una tiene su estado"
        );
        assert_eq!(con_cuatro[1], 4 * (2_195_456 + 294_912));
        assert_eq!(con_cuatro.iter().sum::<u64>(), 710_279_168);
    }

    /// Con `--n-gpu-layers 34` suben las capas 7 a 39 con su caché y su estado, la salida y el
    /// búfer de cálculo; la entrada, con sus 13 GiB de embeddings por capa, se queda en el equipo.
    /// La memoria de las capas, calculada a mano: 9 capas de atención con su
    /// indexador y 24 recurrentes (antes, 9 · 35 651 584, sin estado ni indexador).
    #[test]
    fn la_vram_de_qwen4_con_34_capas_se_descompone_en_sus_partes() {
        let informe = informe_de_qwen4();
        let config = config_de_qwen4();
        let capas: u64 = informe.pesos.por_capa[7..].iter().sum();
        let cache = 9 * (35_651_584 + 8_912_896) + 24 * 2_195_456;
        assert_eq!(cache, 453_771_264);
        let salida = 417_177_600 + 4_194_304 + 4_194_304 + 32_768;
        let calculo = 248_320 * 512 * 4;
        assert_eq!(informe.pesos.bytes_de_la_salida(), salida);
        assert_eq!(
            vram_de_la_carga(&config, &informe, 34, EnCpu::default()),
            Some(capas + cache + salida + calculo)
        );
        assert_eq!(
            vram_de_la_carga(&config, &informe, 0, EnCpu::default()),
            Some(0)
        );
    }

    /// Con unos 13,5 GiB libres y 1 GiB de margen, el reparto automático deja en la tarjeta menos
    /// capas de las que se cargaron en la medida que la desbordó (33, con `--n-gpu-layers 34`).
    /// Son exactamente 23: las capas 17 a 39 con su caché y su estado, la salida y el búfer de
    /// cálculo suman 12 763,4 MiB de los 12 800 que quedan; con la capa 16 serían 13 308,2 (antes
    /// de contar el estado y el indexador, 12 676,8 y 13 219,5). Sin la caché ni el búfer de
    /// cálculo, cabrían 24.
    #[test]
    fn con_la_memoria_de_la_medida_saturada_auto_sube_menos_capas_de_qwen4() {
        let informe = informe_de_qwen4();
        let config = MotorConfig {
            margen_vram_mib: 1_024,
            ..config_de_qwen4()
        };
        let calculo = calcular_con_el_informe(&config, &informe, 13_824 * BYTES_POR_MIB);
        match calculo.encaje {
            Encaje::Parcial { en_gpu, total } => {
                assert_eq!(total, 40);
                assert_eq!(en_gpu, 23);
            }
            otro => panic!("se esperaba un encaje parcial, y salió {otro:?}"),
        }
    }

    /// El caso de las pruebas manuales con una tarjeta de 16 GiB (16 376 MiB) y el margen de
    /// fábrica: con los 14 131 MiB que había libres caben 24 capas, que es lo que dijo el arranque;
    /// con la tarjeta entera, que es con lo que decide el ciclo, 29. Las dos cifras salen de la
    /// misma fórmula con distinta memoria, y 29 de 40 no llega a los tres cuartos: el ciclo lo
    /// rechaza.
    #[test]
    fn qwen4_en_16_gib_caben_24_con_la_libre_y_29_con_la_tarjeta_entera() {
        let informe = informe_de_qwen4();
        let config = MotorConfig {
            margen_vram_mib: 512,
            ..config_de_qwen4()
        };
        let con_la_libre = calcular_con_el_informe(&config, &informe, 14_131 * BYTES_POR_MIB);
        assert_eq!(
            con_la_libre.encaje,
            Encaje::Parcial {
                en_gpu: 24,
                total: 40
            }
        );
        let con_la_tarjeta = calcular_con_el_informe(&config, &informe, 16_376 * BYTES_POR_MIB);
        assert_eq!(
            con_la_tarjeta.encaje,
            Encaje::Parcial {
                en_gpu: 29,
                total: 40
            }
        );
        assert_eq!(
            crate::motor::cabida::cabida(&con_la_tarjeta.encaje),
            crate::motor::cabida::Cabida::Insuficiente {
                en_tarjeta: 29,
                total: 40
            }
        );
    }

    /// En la RAM quedan la entrada, las capas que no suben y la caché y el estado de esas capas:
    /// la caché y el indexador de la 3 y el estado de las otras seis, con la fila PLE de la 1
    /// (antes de la 1.7.0, solo los 35 651 584 de la caché de la 3).
    #[test]
    fn la_ram_de_qwen4_guarda_la_entrada_aunque_suba_todo() {
        let informe = informe_de_qwen4();
        let config = config_de_qwen4();
        let entrada = 14_080_315_392 + 286_064_640;
        assert_eq!(
            ram_de_la_carga(&config, &informe, 41, EnCpu::default()),
            Some(entrada)
        );
        let capas_fuera: u64 = informe.pesos.por_capa[..7].iter().sum();
        let memoria_fuera = 35_651_584 + 8_912_896 + 6 * 2_195_456 + 294_912;
        assert_eq!(memoria_fuera, 58_032_128);
        assert_eq!(
            ram_de_la_carga(&config, &informe, 34, EnCpu::default()),
            Some(entrada + capas_fuera + memoria_fuera),
            "las capas 0 a 6 y su memoria"
        );
    }
}
