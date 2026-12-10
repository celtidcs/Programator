//! El encaje de un modelo ya leído: con la cabecera y los pesos del GGUF en la mano, la
//! configuración y la memoria libre, calcula la caché KV de cada capa, lo que sube con la salida y
//! el búfer de cálculo, y decide el reparto. No abre ningún fichero: la lectura del GGUF la hace
//! quien llama.

use super::cache::{cache_de_una_capa, tipo_de_cache};
use super::en_cpu::{self, pesos_en_la_tarjeta, EnCpu};
use super::reparto::{
    capas_en_la_tarjeta, coste_de_la_carga, coste_de_la_decision, decidir, Reservas,
};
use super::Encaje;
use crate::config::MotorConfig;
use crate::motor::gguf::tensores::PesoDelModelo;
use crate::motor::gguf::{InformeGguf, MetadatosModelo, PorCapa};
use crate::motor::mensajes;
use crate::motor::ventana::ventana_de_cada_conversacion;
use crate::unidades::BYTES_POR_MIB;

/// Tokens que se calculan de una vez por defecto (`n_ubatch`,
/// https://github.com/ggml-org/llama.cpp/blob/b12977/common/common.h#L481). Al reservar el búfer
/// de cálculo, `llama-server` prepara un grafo de `min(n_ctx, n_ubatch)` tokens
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-context.cpp#L783) con
/// `min(n_tokens, n_outputs_max)` salidas (misma fuente, L831), y `n_outputs_max` vale `n_batch`,
/// 2048 por defecto (L323), así que el grafo de reserva saca los logits de 512 tokens.
const MICROLOTE_POR_DEFECTO: u64 = 512;

/// Bytes de cada logit: los logits son un tensor `f32` de `n_vocab` por salida
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-context.cpp#L2001,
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
    let en_cpu = en_cpu::resolver(&config.reparto, &informe.pesos, decide);
    let pesos = pesos_en_la_tarjeta(&informe.pesos, en_cpu);
    let encaje = decide(&pesos);
    let coste = coste_de_la_decision(&encaje, &pesos, &reservas);
    Calculo {
        encaje,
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
    let cache = cache_por_capa(config, &informe.metadatos, informe.pesos.por_capa.len()).ok()?;
    let reservas = reservas_de_la_tarjeta(config, informe, &cache);
    let pesos = pesos_en_la_tarjeta(&informe.pesos, en_cpu);
    coste_de_la_carga(&pesos, &reservas, capas)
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
    let todos = &informe.pesos;
    let cache = cache_por_capa(config, &informe.metadatos, todos.por_capa.len()).ok()?;
    let total = u32::try_from(todos.por_capa.len()).ok()?;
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
    let suben = usize::try_from(capas_en_la_tarjeta(capas, total)).ok()?;
    let cache_en_ram = if config.reparto.cache_en_cpu {
        &cache[..]
    } else {
        &cache[..cache.len() - suben]
    };
    let cache_en_ram = cache_en_ram
        .iter()
        .try_fold(0u64, |suma, capa| suma.checked_add(*capa))?;
    peso_entero
        .saturating_sub(en_la_tarjeta)
        .checked_add(cache_en_ram)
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

/// Las celdas de la caché de todo el contexto: las de la ventana de cada conversación, tal como
/// la redondea llama.cpp, por las conversaciones en paralelo. La caché es la del contexto entero,
/// no la del contexto por cada conversación. `None` si desborda.
fn celdas_de_la_cache(contexto: u64, paralelo: u64) -> Option<u64> {
    let secuencias = paralelo.max(1);
    ventana_de_cada_conversacion(contexto, secuencias)?.checked_mul(secuencias)
}

/// Si la capa `capa` tiene caché KV. Las recurrentes no la tienen: las que diga
/// `attention.recurrent_layers` o, si falta, todas menos una de cada `full_attention_interval`
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-model.cpp#L3444-L3451).
fn tiene_cache(metadatos: &MetadatosModelo, capa: usize) -> bool {
    if let Some(recurrentes) = &metadatos.capas_recurrentes {
        return !recurrentes.get(capa).copied().unwrap_or(false);
    }
    match metadatos.intervalo_de_atencion_completa {
        Some(intervalo) if intervalo > 0 => (capa as u64 + 1).is_multiple_of(intervalo),
        _ => true,
    }
}

/// Bytes de caché KV de cada una de las `capas` capas del modelo, para el contexto entero. `Err`
/// trae el motivo, ya redactado, de por qué no se pudo calcular.
fn cache_por_capa(
    config: &MotorConfig,
    metadatos: &MetadatosModelo,
    capas: usize,
) -> Result<Vec<u64>, String> {
    let claves = tipo_de_cache(config.cache_k())
        .ok_or_else(|| mensajes::cache_desconocida(config.cache_k()))?;
    let valores = tipo_de_cache(config.cache_v())
        .ok_or_else(|| mensajes::cache_desconocida(config.cache_v()))?;
    let geometria = geometria_de_atencion(metadatos)?;
    let celdas = celdas_de_la_cache(u64::from(config.contexto), u64::from(config.paralelo))
        .ok_or_else(|| mensajes::CACHE_DESBORDADA.to_string())?;

    (0..capas)
        .map(|capa| {
            if !tiene_cache(metadatos, capa) {
                return Ok(0);
            }
            let cabezas_kv = geometria
                .cabezas_kv
                .de_la_capa(capa)
                .ok_or_else(|| mensajes::cabezas_kv_sin_la_capa(capa))?;
            cache_de_una_capa(
                celdas,
                cabezas_kv,
                geometria.dim_clave,
                geometria.dim_valor,
                claves,
                valores,
            )
            .ok_or_else(|| mensajes::CACHE_DESBORDADA.to_string())
        })
        .collect()
}

/// La forma de la atención de cada capa, tal como la reserva la caché.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Geometria {
    cabezas_kv: PorCapa,
    dim_clave: u64,
    dim_valor: u64,
}

/// La geometría de atención que declara la cabecera. El tamaño de cada cabeza es
/// `attention.key_length` y `attention.value_length` si están, y la que falte, `embedding_length`
/// entre `attention.head_count`, cada una por su lado, como en llama.cpp
/// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-model.cpp#L1747-L1751).
///
/// Separadas en comprobaciones una a una y no en una desestructuración conjunta: un único texto
/// para todas las claves no le dice al usuario cuál de ellas falta, y esa es la única pista que
/// tiene para saber qué mirar en el GGUF.
fn geometria_de_atencion(metadatos: &MetadatosModelo) -> Result<Geometria, String> {
    let embedding = metadatos
        .longitud_embedding
        .ok_or_else(|| mensajes::falta_en_la_cabecera("embedding_length"))?;
    let cabezas = metadatos
        .cabezas_atencion
        .ok_or_else(|| mensajes::falta_en_la_cabecera("attention.head_count"))?;
    let cabezas_kv = metadatos
        .cabezas_atencion_kv
        .clone()
        .ok_or_else(|| mensajes::falta_en_la_cabecera("attention.head_count_kv"))?;
    if cabezas == 0 {
        return Err(mensajes::CERO_CABEZAS.to_string());
    }
    let por_defecto = embedding / cabezas;
    let dim_clave = metadatos.longitud_clave.unwrap_or(por_defecto);
    Ok(Geometria {
        cabezas_kv,
        dim_clave,
        dim_valor: metadatos.longitud_valor.unwrap_or(por_defecto),
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::gguf::tensores::TensorDelModelo;

    /// La configuración del motor con los valores de fábrica.
    fn motor_de_fabrica() -> MotorConfig {
        let config: crate::config::Config =
            toml::from_str("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        config.motor
    }

    /// La clave que falta se nombra, y se nombra la primera que falta en el orden de la cabecera.
    #[test]
    fn la_geometria_nombra_la_primera_clave_que_falta() {
        let mut metadatos = MetadatosModelo::default();
        assert_eq!(
            geometria_de_atencion(&metadatos),
            Err(mensajes::falta_en_la_cabecera("embedding_length"))
        );
        metadatos.longitud_embedding = Some(512);
        assert_eq!(
            geometria_de_atencion(&metadatos),
            Err(mensajes::falta_en_la_cabecera("attention.head_count"))
        );
        metadatos.cabezas_atencion = Some(0);
        assert_eq!(
            geometria_de_atencion(&metadatos),
            Err(mensajes::falta_en_la_cabecera("attention.head_count_kv"))
        );
        metadatos.cabezas_atencion_kv = Some(PorCapa::Todas(2));
        assert_eq!(
            geometria_de_atencion(&metadatos),
            Err(mensajes::CERO_CABEZAS.to_string())
        );
        metadatos.cabezas_atencion = Some(8);
        assert_eq!(
            geometria_de_atencion(&metadatos),
            Ok(Geometria {
                cabezas_kv: PorCapa::Todas(2),
                dim_clave: 64,
                dim_valor: 64,
            })
        );
    }

    /// `key_length` y `value_length` mandan sobre `embedding_length / head_count`, cada una por su
    /// lado: la que falta es la calculada.
    #[test]
    fn el_tamano_de_cabeza_declarado_manda_sobre_el_calculado() {
        let mut metadatos = MetadatosModelo {
            longitud_embedding: Some(2_048),
            cabezas_atencion: Some(16),
            cabezas_atencion_kv: Some(PorCapa::Todas(2)),
            longitud_clave: Some(256),
            ..MetadatosModelo::default()
        };
        // Sin `value_length`, el valor es `embedding_length / head_count` (2 048 / 16 = 128), como
        // en llama.cpp; no hereda `key_length`.
        let geometria = geometria_de_atencion(&metadatos).unwrap();
        assert_eq!((geometria.dim_clave, geometria.dim_valor), (256, 128));
        metadatos.longitud_valor = Some(192);
        let geometria = geometria_de_atencion(&metadatos).unwrap();
        assert_eq!((geometria.dim_clave, geometria.dim_valor), (256, 192));
        // Sin `key_length`, la clave es también la calculada, aunque el valor esté declarado.
        metadatos.longitud_clave = None;
        let geometria = geometria_de_atencion(&metadatos).unwrap();
        assert_eq!((geometria.dim_clave, geometria.dim_valor), (128, 192));
    }

    /// El contexto se redondea a 256, se reparte entre las conversaciones y lo de cada una se
    /// redondea otra vez: la caché es la del contexto, no la del contexto por cada conversación.
    #[test]
    fn las_celdas_son_las_del_contexto_redondeado_no_las_de_cada_conversacion() {
        assert_eq!(celdas_de_la_cache(32_768, 1), Some(32_768));
        assert_eq!(celdas_de_la_cache(32_768, 4), Some(32_768));
        assert_eq!(celdas_de_la_cache(1_000, 1), Some(1_024));
        // 1 024 entre 3 son 341, que se redondea a 512 por secuencia: 1 536 en total.
        assert_eq!(celdas_de_la_cache(1_000, 3), Some(1_536));
        assert_eq!(celdas_de_la_cache(32_768, 0), Some(32_768));
        assert_eq!(celdas_de_la_cache(u64::MAX, 1), None);
    }

    /// Con `recurrent_layers` mandan sus valores; si falta, una de cada `full_attention_interval`
    /// tiene caché; sin ninguna de las dos, todas.
    #[test]
    fn las_capas_recurrentes_no_tienen_cache() {
        let mut metadatos = MetadatosModelo {
            intervalo_de_atencion_completa: Some(4),
            ..MetadatosModelo::default()
        };
        let con_cache =
            |m: &MetadatosModelo| (0..8).filter(|i| tiene_cache(m, *i)).collect::<Vec<_>>();
        assert_eq!(con_cache(&metadatos), vec![3, 7]);
        metadatos.capas_recurrentes = Some(vec![false, true, true, true, false, true, true, true]);
        assert_eq!(
            con_cache(&metadatos),
            vec![0, 4],
            "la lista manda sobre el intervalo"
        );
        assert_eq!(
            con_cache(&MetadatosModelo::default()),
            (0..8).collect::<Vec<_>>()
        );
    }

    /// Cabezas de KV por capa: una capa con cero no reserva caché, y una lista que no llega a todas
    /// las capas no se adivina.
    #[test]
    fn las_cabezas_de_kv_por_capa_dan_la_cache_de_cada_una() {
        let config = MotorConfig {
            contexto: 1_024,
            ..motor_de_fabrica()
        };
        let mut metadatos = MetadatosModelo {
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Cada(vec![0, 8, 0])),
            ..MetadatosModelo::default()
        };
        let cache = cache_por_capa(&config, &metadatos, 3).unwrap();
        assert_eq!(cache[0], 0);
        assert_eq!(cache[2], 0);
        assert!(cache[1] > 0);
        metadatos.cabezas_atencion_kv = Some(PorCapa::Cada(vec![8, 8]));
        assert_eq!(
            cache_por_capa(&config, &metadatos, 3),
            Err(mensajes::cabezas_kv_sin_la_capa(2))
        );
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

    /// La caché de Qwen4 a 32 768 en q8_0: 34 MiB en cada una de las 10 capas de atención y nada
    /// en las 30 recurrentes; 340 MiB el modelo entero, no 1 360 ni 5 440.
    #[test]
    fn la_cache_de_qwen4_solo_esta_en_sus_capas_de_atencion() {
        let informe = informe_de_qwen4();
        let cache = cache_por_capa(&config_de_qwen4(), &informe.metadatos, 40).unwrap();
        let con_cache: Vec<usize> = (0..40).filter(|i| cache[*i] > 0).collect();
        assert_eq!(con_cache, vec![3, 7, 11, 15, 19, 23, 27, 31, 35, 39]);
        assert!(con_cache.iter().all(|i| cache[*i] == 35_651_584));
        assert_eq!(cache.iter().sum::<u64>(), 340 * BYTES_POR_MIB);
        let con_cuatro = MotorConfig {
            paralelo: 4,
            ..config_de_qwen4()
        };
        assert_eq!(
            cache_por_capa(&con_cuatro, &informe.metadatos, 40).unwrap(),
            cache,
            "cuatro conversaciones se reparten el mismo contexto"
        );
    }

    /// Con `--n-gpu-layers 34` suben las capas 7 a 39 con su caché, la salida y el búfer de
    /// cálculo; la entrada, con sus 13 GiB de embeddings por capa, se queda en el equipo.
    #[test]
    fn la_vram_de_qwen4_con_34_capas_se_descompone_en_sus_partes() {
        let informe = informe_de_qwen4();
        let config = config_de_qwen4();
        let capas: u64 = informe.pesos.por_capa[7..].iter().sum();
        let cache = 9 * 35_651_584;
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
    /// Son exactamente 23: las capas 17 a 39 con su caché, la salida y el búfer de cálculo suman
    /// 12 676,8 MiB de los 12 800 que quedan; con la capa 16 serían 13 219,5. Sin la caché ni el
    /// búfer de cálculo, cabrían 24.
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

    /// En la RAM quedan la entrada, las capas que no suben y la caché de esas capas.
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
        assert_eq!(
            ram_de_la_carga(&config, &informe, 34, EnCpu::default()),
            Some(entrada + capas_fuera + 35_651_584),
            "las capas 0 a 6 y la caché de la 3"
        );
    }
}
