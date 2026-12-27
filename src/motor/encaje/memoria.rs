//! La memoria que reserva cada capa al cargar el modelo: qué capas tienen caché KV, con cuántas
//! celdas y de qué tamaño, y el estado de las recurrentes. Aritmética pura sobre la cabecera y la
//! configuración, sin disco ni GPU.

use super::arquitecturas::{
    cabezas_kv, es_mla, intervalo_por_defecto, primera_capa_compartida, regla_recurrente,
    sin_memoria, trato_de_la_memoria, ventana_deslizante, ReglaRecurrente, SeleccionRecurrente,
    TratoDeLaMemoria, VentanaDeslizante,
};
use super::cache::{cache_de_una_capa, tipo_de_cache};
use super::estado::{claves_del_indexador, estado_recurrente};
use crate::config::{AtencionRapida, MotorConfig};
use crate::motor::gguf::{MetadatosModelo, PorCapa};
use crate::motor::mensajes;
use crate::motor::tipos_tensor::TipoTensor;
use crate::motor::ventana::ventana_de_cada_conversacion;

/// Tokens que se calculan de una vez por defecto (`n_ubatch`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/common/common.h#L486): Programator no pasa
/// `-ub`. Cuenta en el búfer de cálculo y en las celdas de la ventana deslizante.
pub(super) const MICROLOTE_POR_DEFECTO: u64 = 512;

/// Las celdas de la ventana deslizante se redondean a 256
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-kv-cache-iswa.cpp#L73).
const RELLENO_DE_LA_VENTANA_DESLIZANTE: u64 = 256;

/// Las celdas de cada conversación en una capa SWA: `GGML_PAD(min(size_base, n_swa + n_ubatch),
/// 256)`, con `size_base` las de una conversación en las demás capas
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-kv-cache-iswa.cpp#L73-L80). La
/// caché no es unificada (`kv_unified` es falso por defecto,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/common/common.h#L607), así que `n_swa` no se
/// multiplica por las conversaciones, y `swa_full` también es falso (#L606). `None` si desborda.
fn celdas_de_la_ventana(de_cada_conversacion: u64, ventana: u64) -> Option<u64> {
    let necesarias = ventana
        .saturating_add(MICROLOTE_POR_DEFECTO)
        .min(de_cada_conversacion);
    necesarias.checked_next_multiple_of(RELLENO_DE_LA_VENTANA_DESLIZANTE)
}

/// La primera capa MTP (de predicción de varios tokens), si el modelo tiene tronco y capas MTP.
/// Son las últimas `nextn_predict_layers` de `block_count`: llama.cpp b13368 llama `n_layer()` al
/// tronco, `n_layer_all - n_layer_nextn`
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.cpp#L362-L364, claves
/// leídas en https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1648-L1651).
/// Sin tronco, un fichero que es solo la cabeza MTP, llama.cpp no aparta nada
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L3593-L3595).
pub(super) fn primera_capa_mtp(metadatos: &MetadatosModelo) -> Option<usize> {
    tronco_y_bloques(metadatos).map(|(primera, _)| primera)
}

/// La primera capa MTP y el total de capas (`block_count`), si el modelo tiene tronco y capas MTP.
pub(super) fn tronco_y_bloques(metadatos: &MetadatosModelo) -> Option<(usize, usize)> {
    let bloques = metadatos.numero_capas?;
    let mtp = metadatos
        .capas_mtp
        .filter(|mtp| *mtp > 0 && *mtp < bloques)?;
    Some((
        usize::try_from(bloques - mtp).ok()?,
        usize::try_from(bloques).ok()?,
    ))
}

/// Las celdas de la caché de todo el contexto: las de la ventana de cada conversación, tal como
/// la redondea llama.cpp, por las conversaciones en paralelo. La caché es la del contexto entero,
/// no la del contexto por cada conversación. `None` si desborda.
fn celdas_de_la_cache(contexto: u64, paralelo: u64) -> Option<u64> {
    let secuencias = paralelo.max(1);
    ventana_de_cada_conversacion(contexto, secuencias)?.checked_mul(secuencias)
}

/// Si la capa `capa` tiene caché KV. Las MTP no la tienen sin borrador MTP: la caché del
/// contexto principal solo cubre el tronco
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L3593-L3601 y, en los
/// modelos híbridos, `il < n_layer()` en los filtros de #L3489-L3496). Las recurrentes tampoco:
/// las que diga `attention.recurrent_layers` o, si falta, todas menos una de cada
/// `full_attention_interval`; si también falta esa clave, cuenta el intervalo por defecto de la arquitectura
/// (`INTERVALO_DE_ATENCION_POR_DEFECTO`). Cada arquitectura lee esas dos claves en su
/// `src/models/<arquitectura>.cpp`, por ejemplo
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen35.cpp#L17-L23, y la carga
/// deja sin caché KV las capas recurrentes con los filtros
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L3489-L3496.
pub(super) fn tiene_cache(metadatos: &MetadatosModelo, capa: usize) -> bool {
    if primera_capa_mtp(metadatos).is_some_and(|primera| capa >= primera) {
        return false;
    }
    if let Some(recurrentes) = &metadatos.capas_recurrentes {
        return !recurrentes.get(capa).copied().unwrap_or(false);
    }
    let intervalo = metadatos
        .intervalo_de_atencion_completa
        .or_else(|| intervalo_por_defecto(metadatos.arquitectura.as_deref()));
    match intervalo {
        Some(intervalo) if intervalo > 0 => (capa as u64 + 1).is_multiple_of(intervalo),
        _ => true,
    }
}

/// Bytes que reserva cada una de las `capas` capas del modelo para el contexto entero: su caché
/// KV, la del indexador si la tiene y el estado si es recurrente. `Err` trae el motivo, ya
/// redactado, de por qué no se pudo calcular.
pub(super) fn cache_por_capa(
    config: &MotorConfig,
    metadatos: &MetadatosModelo,
    capas: usize,
) -> Result<Vec<u64>, String> {
    let arquitectura = metadatos.arquitectura.as_deref();
    if trato_de_la_memoria(arquitectura) == TratoDeLaMemoria::SinCalcular {
        return Err(mensajes::memoria_sin_calcular(
            arquitectura.unwrap_or_default(),
        ));
    }
    let desbordado = || mensajes::CACHE_DESBORDADA.to_string();
    let (claves, valores) = tipos_de_la_cache(config)?;
    if sin_memoria(metadatos) {
        return Ok(vec![0; capas]);
    }
    let regla = regla_recurrente(arquitectura);
    // Un modelo solo recurrente no tiene caché KV ni tiene por qué declarar su atención.
    let solo_recurrente = regla.is_some_and(|regla| regla.seleccion == SeleccionRecurrente::Todas);
    let geometria = if solo_recurrente {
        None
    } else {
        Some(geometria_de_atencion(metadatos)?)
    };
    let secuencias = u64::from(config.paralelo).max(1);
    let de_cada_conversacion = ventana_de_cada_conversacion(u64::from(config.contexto), secuencias)
        .ok_or_else(desbordado)?;
    let tronco = primera_capa_mtp(metadatos).unwrap_or(capas);
    let con_kv: Vec<bool> = (0..capas)
        .map(|capa| tiene_cache_kv(metadatos, regla, capa))
        .collect();
    let kv = match geometria {
        None => vec![0; capas],
        Some(geometria) => FormaDeLaCache {
            config,
            metadatos,
            geometria,
            claves,
            valores,
            de_cada_conversacion,
            secuencias,
            tronco,
        }
        .cache_kv_por_capa(&con_kv)?,
    };
    let Some(regla) = regla else {
        return Ok(kv);
    };
    let recurrentes: Vec<bool> = (0..capas)
        .map(|capa| es_recurrente(metadatos, regla, capa, tronco))
        .collect();
    let estado = recurrentes
        .contains(&true)
        .then(|| estado_recurrente(metadatos, regla, secuencias))
        .transpose()?;
    let celdas =
        celdas_de_la_cache(u64::from(config.contexto), secuencias).ok_or_else(desbordado)?;
    // La caché del indexador, en cada capa de atención del tronco: solo claves, del tipo de las
    // claves, con las celdas de la caché completa
    // (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-memory-hybrid-idx.cpp#L51-L71).
    let indexador = regla
        .con_ple_e_indexador
        .then(|| claves_del_indexador(metadatos))
        .flatten()
        .map(|por_celda| cache_de_una_capa(celdas, por_celda, 0, claves, valores))
        .unwrap_or(Some(0))
        .ok_or_else(desbordado)?;
    (0..capas)
        .map(|capa| {
            let estado = match (&estado, recurrentes[capa]) {
                (Some(estado), true) => estado.de_la_capa(capa),
                _ => Some(0),
            };
            let indexador = if con_kv[capa] && capa < tronco {
                indexador
            } else {
                0
            };
            estado
                .and_then(|estado| estado.checked_add(kv[capa]))
                .and_then(|suma| suma.checked_add(indexador))
                .ok_or_else(desbordado)
        })
        .collect()
}

/// Si la capa `capa` tiene caché KV propia, según la regla de sus capas recurrentes y la caché
/// compartida. Una capa con caché y cero cabezas de KV reserva cero.
fn tiene_cache_kv(
    metadatos: &MetadatosModelo,
    regla: Option<&ReglaRecurrente>,
    capa: usize,
) -> bool {
    if primera_capa_compartida(metadatos).is_some_and(|desde| capa as u64 >= desde) {
        return false;
    }
    match regla.map(|regla| regla.seleccion) {
        Some(SeleccionRecurrente::Todas) => false,
        Some(SeleccionRecurrente::SinCabezasKv | SeleccionRecurrente::TodasConAtencion) => true,
        Some(SeleccionRecurrente::PorListaOIntervalo) | None => tiene_cache(metadatos, capa),
    }
}

/// Si la capa `capa` guarda estado recurrente: solo las del tronco, `tronco` las primeras.
fn es_recurrente(
    metadatos: &MetadatosModelo,
    regla: &ReglaRecurrente,
    capa: usize,
    tronco: usize,
) -> bool {
    capa < tronco
        && match regla.seleccion {
            SeleccionRecurrente::Todas | SeleccionRecurrente::TodasConAtencion => true,
            SeleccionRecurrente::SinCabezasKv => cabezas_kv(metadatos, capa) == 0,
            SeleccionRecurrente::PorListaOIntervalo => !tiene_cache(metadatos, capa),
        }
}

/// Los tipos de la caché de las claves y de los valores.
fn tipos_de_la_cache(config: &MotorConfig) -> Result<(TipoTensor, TipoTensor), String> {
    let claves = tipo_de_cache(config.cache_k())
        .ok_or_else(|| mensajes::cache_desconocida(config.cache_k()))?;
    let valores = tipo_de_cache(config.cache_v())
        .ok_or_else(|| mensajes::cache_desconocida(config.cache_v()))?;
    Ok((claves, valores))
}

/// Lo que hace falta para la caché KV de cada capa.
struct FormaDeLaCache<'a> {
    config: &'a MotorConfig,
    metadatos: &'a MetadatosModelo,
    geometria: Geometria,
    claves: TipoTensor,
    valores: TipoTensor,
    /// Las celdas de cada conversación en las capas que no son SWA (`n_ctx_seq`).
    de_cada_conversacion: u64,
    secuencias: u64,
    tronco: usize,
}

impl FormaDeLaCache<'_> {
    /// La caché KV de cada capa; las de `con_kv` falso, cero.
    fn cache_kv_por_capa(&self, con_kv: &[bool]) -> Result<Vec<u64>, String> {
        let desbordado = || mensajes::CACHE_DESBORDADA.to_string();
        let (claves, valores) = (self.claves, self.valores);
        let geometria = &self.geometria;
        let capas = con_kv.len();
        let swa = ventana_deslizante(self.metadatos, capas, self.tronco);
        let celdas = celdas_de_la_cache(u64::from(self.config.contexto), self.secuencias)
            .ok_or_else(desbordado)?;
        let celdas_swa = match &swa {
            Some(swa) => celdas_de_la_ventana(self.de_cada_conversacion, swa.ventana)
                .and_then(|celdas| celdas.checked_mul(self.secuencias))
                .ok_or_else(desbordado)?,
            None => celdas,
        };
        let cabezas = Cabezas {
            geometria,
            swa: swa.as_ref(),
            clave_swa: self.metadatos.longitud_clave_swa,
            valor_swa: self.metadatos.longitud_valor_swa,
        };
        // MLA: sin caché V (`has_v = !is_mla`,
        // https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-kv-cache.cpp#L231).
        let sin_valores = es_mla(self.metadatos);
        let valores_de_la_capa_mayor = valores_traspuestos(self.config.atencion_rapida)
            .then(|| cabezas.valores_de_la_capa_mayor(capas))
            .flatten();

        (0..capas)
            .map(|capa| {
                if !con_kv[capa] {
                    return Ok(0);
                }
                let cabezas_kv = geometria
                    .cabezas_kv
                    .de_la_capa(capa)
                    .ok_or_else(|| mensajes::cabezas_kv_sin_la_capa(capa))?;
                let claves_por_celda = cabezas_kv.checked_mul(cabezas.de_clave(capa));
                let valores_por_celda = if sin_valores {
                    Some(0)
                } else {
                    valores_de_la_capa_mayor
                        .or_else(|| cabezas_kv.checked_mul(cabezas.de_valor(capa)))
                };
                let celdas = if cabezas.es_swa(capa) {
                    celdas_swa
                } else {
                    celdas
                };
                claves_por_celda
                    .zip(valores_por_celda)
                    .and_then(|(por_celda_k, por_celda_v)| {
                        cache_de_una_capa(celdas, por_celda_k, por_celda_v, claves, valores)
                    })
                    .ok_or_else(desbordado)
            })
            .collect()
    }
}

/// El tamaño de cada cabeza en cada capa: el de las capas SWA es el suyo si la cabecera lo dice
/// (`key_length_swa` y `value_length_swa`, que si faltan valen lo de las demás,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1797-L1800 y
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.cpp#L140-L154).
struct Cabezas<'a> {
    geometria: &'a Geometria,
    swa: Option<&'a VentanaDeslizante>,
    clave_swa: Option<u64>,
    valor_swa: Option<u64>,
}

impl Cabezas<'_> {
    fn es_swa(&self, capa: usize) -> bool {
        self.swa.is_some_and(|swa| swa.es_swa(capa))
    }

    fn de_clave(&self, capa: usize) -> u64 {
        match self.clave_swa {
            Some(clave) if self.es_swa(capa) => clave,
            _ => self.geometria.dim_clave,
        }
    }

    fn de_valor(&self, capa: usize) -> u64 {
        match self.valor_swa {
            Some(valor) if self.es_swa(capa) => valor,
            _ => self.geometria.dim_valor,
        }
    }

    /// Los valores por celda de la capa que más tiene, `n_embd_v_gqa_max`: con los valores
    /// traspuestos, cada capa reserva esos y no los suyos
    /// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-kv-cache.cpp#L210 y
    /// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.cpp#L199-L206, que mira
    /// todas las capas, tengan caché o no, cada una con su tamaño de cabeza). `None` si no hay
    /// ninguna capa.
    fn valores_de_la_capa_mayor(&self, capas: usize) -> Option<u64> {
        (0..capas)
            .filter_map(|capa| {
                let cabezas = self.geometria.cabezas_kv.de_la_capa(capa)?;
                Some(cabezas.saturating_mul(self.de_valor(capa)))
            })
            .max()
    }
}

/// Si llama.cpp guarda los valores de la caché traspuestos: sin atención rápida
/// (`v_trans = !cparams.flash_attn`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L3662). Con `auto` decide
/// el motor; se cuenta como activada, que es lo que elige en una tarjeta que la admite.
fn valores_traspuestos(atencion_rapida: AtencionRapida) -> bool {
    matches!(atencion_rapida, AtencionRapida::Desactivada)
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
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1773-L1777).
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

    /// La configuración del motor con los valores de fábrica.
    fn motor_de_fabrica() -> MotorConfig {
        let config: crate::config::Config =
            toml::from_str("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        config.motor
    }

    fn config_pequena() -> MotorConfig {
        MotorConfig {
            contexto: 1_024,
            paralelo: 1,
            ..motor_de_fabrica()
        }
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

    /// Claves y valores, cada uno con su tamaño de cabeza: `n_embd_k_gqa` y `n_embd_v_gqa`
    /// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-kv-cache.cpp#L209-L234).
    #[test]
    fn claves_y_valores_con_su_propio_tamano_de_cabeza() {
        let metadatos = MetadatosModelo {
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(1)),
            longitud_clave: Some(256),
            longitud_valor: Some(128),
            ..MetadatosModelo::default()
        };
        let config = MotorConfig {
            cache_kv: "f16".into(),
            ..config_pequena()
        };
        // 1 024 celdas en f16: 256 de clave son 512 KiB y 128 de valor, 256 KiB.
        assert_eq!(
            cache_por_capa(&config, &metadatos, 1).unwrap(),
            vec![524_288 + 262_144]
        );
    }

    /// Sin atención rápida, llama.cpp guarda los valores traspuestos y cada capa reserva los de la
    /// capa mayor (`n_embd_v_gqa_max`, `src/llama-kv-cache.cpp:210` y
    /// `src/llama-hparams.cpp:199-206` de b13368); las claves siguen siendo las de cada capa.
    #[test]
    fn sin_atencion_rapida_los_valores_ocupan_los_de_la_capa_mayor() {
        let metadatos = MetadatosModelo {
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Cada(vec![0, 8, 0])),
            ..MetadatosModelo::default()
        };
        // 1 024 celdas × 8 cabezas × 64 en f16: 1 MiB de claves y 1 MiB de valores.
        let un_mib = 1_048_576;
        let rapida = MotorConfig {
            cache_kv: "f16".into(),
            ..config_pequena()
        };
        assert_eq!(
            cache_por_capa(&rapida, &metadatos, 3).unwrap(),
            vec![0, 2 * un_mib, 0]
        );
        let sin_rapida = MotorConfig {
            atencion_rapida: crate::config::AtencionRapida::Desactivada,
            ..rapida
        };
        assert_eq!(
            cache_por_capa(&sin_rapida, &metadatos, 3).unwrap(),
            vec![un_mib, 2 * un_mib, un_mib]
        );
    }

    /// Las capas con caché de las 16 primeras de un modelo de `arquitectura` con esos metadatos.
    fn capas_con_cache(arquitectura: &str, metadatos: MetadatosModelo) -> Vec<usize> {
        let metadatos = MetadatosModelo {
            arquitectura: Some(arquitectura.into()),
            ..metadatos
        };
        (0..16).filter(|i| tiene_cache(&metadatos, *i)).collect()
    }

    /// Sin ninguna de las dos claves, las arquitecturas que en llama.cpp b13368 toman un intervalo
    /// por defecto lo usan: 4 en las Qwen híbridas y 8 en MiniMax-01. Los valores van escritos
    /// aquí, no leídos de la tabla, para que un cambio en ella se note.
    #[test]
    fn una_arquitectura_con_intervalo_de_fabrica_lo_usa_sin_las_claves() {
        let cada_cuatro = vec![3, 7, 11, 15];
        for arquitectura in ["qwen3next", "qwen35", "qwen35moe", "qwen4exp"] {
            assert_eq!(
                capas_con_cache(arquitectura, MetadatosModelo::default()),
                cada_cuatro,
                "{arquitectura}"
            );
        }
        assert_eq!(
            capas_con_cache("minimax-01", MetadatosModelo::default()),
            vec![7, 15]
        );
    }

    /// Una arquitectura sin intervalo por defecto en llama.cpp b13368 tiene caché en todas las
    /// capas si faltan las dos claves: las que no tienen capas recurrentes y las que exigen la
    /// clave (`clover_moe`, `zonos3`), que sin ella no cargan.
    #[test]
    fn una_arquitectura_sin_intervalo_de_fabrica_tiene_cache_en_todas() {
        for arquitectura in [
            "llama",
            "mistral3",
            "clover_moe",
            "zonos3",
            "qwen3",
            "minimax-m2",
        ] {
            assert_eq!(
                capas_con_cache(arquitectura, MetadatosModelo::default()),
                (0..16).collect::<Vec<_>>(),
                "{arquitectura}"
            );
        }
    }

    /// Las claves del GGUF mandan sobre el intervalo por defecto de la arquitectura.
    #[test]
    fn la_clave_presente_manda_sobre_el_intervalo_de_fabrica() {
        let con_intervalo = MetadatosModelo {
            intervalo_de_atencion_completa: Some(2),
            ..MetadatosModelo::default()
        };
        assert_eq!(
            capas_con_cache("qwen35", con_intervalo.clone()),
            vec![1, 3, 5, 7, 9, 11, 13, 15]
        );
        assert_eq!(
            capas_con_cache("minimax-01", con_intervalo),
            vec![1, 3, 5, 7, 9, 11, 13, 15]
        );
        let mut recurrentes = vec![true; 16];
        recurrentes[0] = false;
        let con_lista = MetadatosModelo {
            capas_recurrentes: Some(recurrentes),
            ..MetadatosModelo::default()
        };
        assert_eq!(capas_con_cache("qwen4exp", con_lista), vec![0]);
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

    // --- Cifras calculadas a mano con los metadatos de cabeceras reales, publicadas en Hugging
    // Face, y la fórmula de llama.cpp b13368. ---

    /// 32 768 de contexto, `paralelo` conversaciones y caché q8_0, con atención rápida.
    fn config_de_las_cifras(paralelo: u32) -> MotorConfig {
        MotorConfig {
            contexto: 32_768,
            paralelo,
            cache_kv: "q8_0".into(),
            ..motor_de_fabrica()
        }
    }

    /// La caché de las últimas `capas_gpu - 1` capas, las que suben con `--n-gpu-layers`.
    fn en_la_tarjeta(cache: &[u64], capas_gpu: usize) -> u64 {
        cache[cache.len() - (capas_gpu - 1)..].iter().sum()
    }

    /// Una lista de 0 y 1, con 0 en las capas `densas`.
    fn patron_sin(capas: usize, densas: &[usize]) -> Option<PorCapa> {
        Some(PorCapa::Cada(
            (0..capas)
                .map(|capa| u64::from(!densas.contains(&capa)))
                .collect(),
        ))
    }

    /// `ggml-org/gemma-3-4b-it-GGUF`, `gemma-3-4b-it-Q4_K_M.gguf`.
    fn gemma3() -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some("gemma3".into()),
            numero_capas: Some(34),
            longitud_embedding: Some(2_560),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(4)),
            longitud_clave: Some(256),
            longitud_valor: Some(256),
            ventana_deslizante: Some(1_024),
            ..MetadatosModelo::default()
        }
    }

    /// SWA: con una ventana de 1 024, las capas SWA reservan `PAD(1 024 + 512, 256)` = 1 536
    /// celdas por conversación y las densas (5, 11, 17, 23 y 29, patrón 6), las 32 768.
    #[test]
    fn la_cache_de_gemma_3_es_la_de_su_ventana() {
        let cache = cache_por_capa(&config_de_las_cifras(1), &gemma3(), 34).unwrap();
        for (capa, bytes) in cache.iter().enumerate() {
            let esperado = if capa % 6 == 5 { 71_303_168 } else { 3_342_336 };
            assert_eq!(*bytes, esperado, "capa {capa}");
        }
        assert_eq!(cache.iter().sum::<u64>(), 453_443_584);
        assert_eq!(en_la_tarjeta(&cache, 20), 267_386_880);

        let con_dos = cache_por_capa(&config_de_las_cifras(2), &gemma3(), 34).unwrap();
        assert_eq!(con_dos[0], 6_684_672, "la ventana es de cada conversación");
        assert_eq!(con_dos[5], 71_303_168);
        assert_eq!(con_dos.iter().sum::<u64>(), 550_371_328);
        assert_eq!(en_la_tarjeta(&con_dos, 20), 320_864_256);
    }

    /// Sin la clave de la ventana, gemma3 no la usa (`src/models/gemma3.cpp:4-11`): todas las
    /// capas reservan el contexto entero, como antes de la 1.7.0.
    #[test]
    fn gemma_3_sin_ventana_reserva_el_contexto_en_todas() {
        let sin_ventana = MetadatosModelo {
            ventana_deslizante: None,
            ..gemma3()
        };
        let cache = cache_por_capa(&config_de_las_cifras(1), &sin_ventana, 34).unwrap();
        assert!(cache.iter().all(|bytes| *bytes == 71_303_168));
        assert_eq!(cache.iter().sum::<u64>(), 2_424_307_712);
    }

    /// Una ventana mayor que el contexto de cada conversación no da más celdas que el contexto.
    #[test]
    fn la_ventana_no_pasa_del_contexto() {
        assert_eq!(celdas_de_la_ventana(32_768, 1_024), Some(1_536));
        assert_eq!(
            celdas_de_la_ventana(32_768, 1_000),
            Some(1_536),
            "redondeada a 256"
        );
        assert_eq!(celdas_de_la_ventana(1_024, 4_096), Some(1_024));
        assert_eq!(celdas_de_la_ventana(32_768, u64::MAX), Some(32_768));
    }

    /// `ggml-org/gemma-3n-E4B-it-GGUF`, `gemma-3n-E4B-it-Q8_0.gguf`.
    fn gemma3n() -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some("gemma3n".into()),
            numero_capas: Some(35),
            longitud_embedding: Some(2_048),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(2)),
            longitud_clave: Some(256),
            longitud_valor: Some(256),
            ventana_deslizante: Some(512),
            patron_de_la_ventana: patron_sin(35, &[4, 9, 14, 19, 24, 29, 34]),
            ..MetadatosModelo::default()
        }
    }

    /// Caché compartida: en Gemma 3n las capas desde la 20 usan la caché de otra y no reservan la
    /// suya; las SWA, `PAD(512 + 512, 256)` = 1 024 celdas.
    #[test]
    fn gemma_3n_no_reserva_cache_en_las_capas_que_la_comparten() {
        let cache = cache_por_capa(&config_de_las_cifras(1), &gemma3n(), 35).unwrap();
        for (capa, bytes) in cache.iter().enumerate() {
            let esperado = match capa {
                20.. => 0,
                4 | 9 | 14 | 19 => 35_651_584,
                _ => 1_114_112,
            };
            assert_eq!(*bytes, esperado, "capa {capa}");
        }
        assert_eq!(cache.iter().sum::<u64>(), 160_432_128);
        assert_eq!(en_la_tarjeta(&cache, 20), 38_993_920);
    }

    /// `ggml-org/gemma-4-E4B-it-GGUF`, `gemma-4-E4B-it-Q4_0.gguf`: cabezas de 512 en las capas
    /// densas y de 256 en las SWA, y las 18 últimas capas comparten la caché.
    fn gemma4() -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some("gemma4".into()),
            numero_capas: Some(42),
            longitud_embedding: Some(2_560),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(2)),
            longitud_clave: Some(512),
            longitud_valor: Some(512),
            longitud_clave_swa: Some(256),
            longitud_valor_swa: Some(256),
            ventana_deslizante: Some(512),
            patron_de_la_ventana: patron_sin(42, &[5, 11, 17, 23, 29, 35, 41]),
            capas_con_cache_compartida: Some(18),
            ..MetadatosModelo::default()
        }
    }

    /// Gemma 4: caché propia hasta la capa 23, cabeza de 256 en las SWA. Sin atención rápida, los
    /// valores de cada capa son los de la mayor (2·512), también en las SWA.
    #[test]
    fn gemma_4_comparte_la_cache_y_usa_su_cabeza_swa() {
        let cache = cache_por_capa(&config_de_las_cifras(1), &gemma4(), 42).unwrap();
        for (capa, bytes) in cache.iter().enumerate() {
            let esperado = match capa {
                24.. => 0,
                5 | 11 | 17 | 23 => 71_303_168,
                _ => 1_114_112,
            };
            assert_eq!(*bytes, esperado, "capa {capa}");
        }
        assert_eq!(cache.iter().sum::<u64>(), 307_494_912);
        assert_eq!(en_la_tarjeta(&cache, 30), 152_633_344);

        let sin_rapida = MotorConfig {
            atencion_rapida: AtencionRapida::Desactivada,
            ..config_de_las_cifras(1)
        };
        let cache = cache_por_capa(&sin_rapida, &gemma4(), 42).unwrap();
        assert_eq!(cache[0], 1_671_168);
        assert_eq!(cache[5], 71_303_168);
        assert_eq!(cache.iter().sum::<u64>(), 318_636_032);
        assert_eq!(en_la_tarjeta(&cache, 30), 157_646_848);

        // Si la cabeza de valores de las SWA fuera la mayor (2·1 024), la capa mayor sería una SWA
        // y la densa 5 reservaría esos valores: 32 768 celdas de 1 024 claves y 2 048 valores.
        let valor_swa_mayor = MetadatosModelo {
            longitud_valor_swa: Some(1_024),
            ..gemma4()
        };
        let cache = cache_por_capa(&sin_rapida, &valor_swa_mayor, 42).unwrap();
        assert_eq!(cache[5], 35_651_584 + 71_303_168);
    }

    /// Sin `shared_kv_layers`, Gemma 4 no comparte ninguna capa.
    #[test]
    fn gemma_4_sin_la_clave_no_comparte() {
        let sin_compartir = MetadatosModelo {
            capas_con_cache_compartida: None,
            ..gemma4()
        };
        let cache = cache_por_capa(&config_de_las_cifras(1), &sin_compartir, 42).unwrap();
        assert_eq!(cache[41], 71_303_168);
        assert_eq!(cache[40], 1_114_112);
    }

    /// `mradermacher/DeepSeek-V2-Lite-sft-commonsense15k-GGUF`, en Q3_K_M.
    fn deepseek_v2_lite() -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some("deepseek2".into()),
            numero_capas: Some(27),
            longitud_embedding: Some(2_048),
            cabezas_atencion: Some(16),
            cabezas_atencion_kv: Some(PorCapa::Todas(1)),
            longitud_clave: Some(576),
            longitud_valor: Some(512),
            longitud_clave_mla: Some(192),
            longitud_valor_mla: Some(128),
            ..MetadatosModelo::default()
        }
    }

    /// MLA: solo claves, 576 por celda.
    #[test]
    fn la_cache_de_deepseek_v2_lite_no_tiene_valores() {
        let cache = cache_por_capa(&config_de_las_cifras(1), &deepseek_v2_lite(), 27).unwrap();
        assert!(cache.iter().all(|bytes| *bytes == 20_054_016));
        assert_eq!(cache.iter().sum::<u64>(), 541_458_432);
        assert_eq!(en_la_tarjeta(&cache, 14), 260_702_208);

        // Un GGUF anterior a las claves MLA guarda claves y valores, como antes.
        let sin_mla = MetadatosModelo {
            longitud_clave_mla: None,
            ..deepseek_v2_lite()
        };
        let cache = cache_por_capa(&config_de_las_cifras(1), &sin_mla, 27).unwrap();
        assert_eq!(cache.iter().sum::<u64>(), 1_022_754_816);
    }

    /// `unsloth/Mistral-Small-4-119B-2603-GGUF`: mistral4 hereda la carga de deepseek2 y es MLA,
    /// solo claves de 320 por celda. Sin MLA contaría 576 (claves y valores), casi el doble.
    #[test]
    fn la_cache_de_mistral_small_4_no_tiene_valores() {
        let mistral4 = MetadatosModelo {
            arquitectura: Some("mistral4".into()),
            numero_capas: Some(36),
            longitud_embedding: Some(4_096),
            cabezas_atencion: Some(32),
            cabezas_atencion_kv: Some(PorCapa::Todas(1)),
            longitud_clave: Some(320),
            longitud_valor: Some(256),
            longitud_clave_mla: Some(128),
            longitud_valor_mla: Some(128),
            ..MetadatosModelo::default()
        };
        let cache = cache_por_capa(&config_de_las_cifras(1), &mistral4, 36).unwrap();
        assert!(cache.iter().all(|bytes| *bytes == 11_141_120));
        assert_eq!(cache.iter().sum::<u64>(), 401_080_320);
    }

    /// Las arquitecturas para las que llama.cpp no crea memoria no reservan caché en ninguna capa,
    /// aunque su cabecera traiga las cabezas de atención.
    #[test]
    fn sin_memoria_ninguna_capa_reserva_cache() {
        for arquitectura in ["clef", "clef2", "bert"] {
            let sin = MetadatosModelo {
                arquitectura: Some(arquitectura.into()),
                ..deepseek_v2_lite()
            };
            let cache = cache_por_capa(&config_de_las_cifras(1), &sin, 27).unwrap();
            assert_eq!(cache, vec![0; 27], "{arquitectura}");
        }
        let no_causal = MetadatosModelo {
            arquitectura: Some("lfm3".into()),
            atencion_causal: Some(false),
            ..deepseek_v2_lite()
        };
        assert_eq!(
            cache_por_capa(&config_de_las_cifras(1), &no_causal, 27).unwrap(),
            vec![0; 27]
        );
    }

    /// Una arquitectura que llama.cpp no trata como MLA guarda los valores aunque traiga las claves.
    #[test]
    fn las_claves_mla_solo_cuentan_en_su_arquitectura() {
        let otra = MetadatosModelo {
            arquitectura: Some("deepseek".into()),
            ..deepseek_v2_lite()
        };
        let cache = cache_por_capa(&config_de_las_cifras(1), &otra, 27).unwrap();
        assert_eq!(cache[0], 37_879_808);
    }

    /// Una arquitectura cuya memoria Programator no sabe calcular no da cifra.
    #[test]
    fn la_memoria_que_no_se_sabe_calcular_no_da_cifra() {
        let kimi = MetadatosModelo {
            arquitectura: Some("kimi-linear".into()),
            ..deepseek_v2_lite()
        };
        assert_eq!(
            cache_por_capa(&config_de_las_cifras(1), &kimi, 27),
            Err(mensajes::memoria_sin_calcular("kimi-linear"))
        );
    }

    /// Un modelo solo recurrente (mamba) no tiene caché KV ni necesita su geometría: solo el
    /// estado de cada capa del tronco.
    #[test]
    fn un_modelo_solo_recurrente_solo_guarda_estado() {
        let metadatos = MetadatosModelo {
            arquitectura: Some("mamba".into()),
            numero_capas: Some(4),
            recurrente: crate::motor::gguf::ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(1_536),
                dimension_del_estado: Some(16),
                ..Default::default()
            },
            ..MetadatosModelo::default()
        };
        // r = 3·1 536 = 4 608 y s = 16·1 536 = 24 576 valores f32, por 2 conversaciones.
        let cache = cache_por_capa(&config_de_las_cifras(2), &metadatos, 4).unwrap();
        assert_eq!(cache, vec![(4_608 + 24_576) * 4 * 2; 4]);
    }

    /// En los híbridos por cabezas (jamba y demás), las capas sin cabezas de KV guardan estado y
    /// las demás, caché.
    #[test]
    fn un_hibrido_por_cabezas_guarda_estado_donde_no_hay_cabezas() {
        let metadatos = MetadatosModelo {
            arquitectura: Some("jamba".into()),
            numero_capas: Some(4),
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Cada(vec![0, 0, 0, 8])),
            recurrente: crate::motor::gguf::ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(1_024),
                dimension_del_estado: Some(16),
                grupos: Some(8),
                ..Default::default()
            },
            ..MetadatosModelo::default()
        };
        let config = MotorConfig {
            cache_kv: "f16".into(),
            ..config_pequena()
        };
        // Jamba no lee los grupos: r = 3·1 024, s = 16·1 024. La capa 3: 1 024 celdas de 512 + 512 en f16.
        let cache = cache_por_capa(&config, &metadatos, 4).unwrap();
        assert_eq!(cache[..3], [(3_072 + 16_384) * 4; 3]);
        assert_eq!(cache[3], 2 * 1_048_576);

        // Con una capa MTP sin cabezas de KV, al final: no es recurrente ni reserva caché.
        let con_mtp = MetadatosModelo {
            numero_capas: Some(5),
            capas_mtp: Some(1),
            cabezas_atencion_kv: Some(PorCapa::Cada(vec![0, 0, 0, 8, 0])),
            ..metadatos
        };
        let cache = cache_por_capa(&config, &con_mtp, 5).unwrap();
        assert_eq!(cache[..3], [(3_072 + 16_384) * 4; 3]);
        assert_eq!(cache[3..], [2 * 1_048_576, 0]);
    }

    /// Las capas recurrentes por intervalo (qwen35) guardan estado; la de atención, caché. Ni la fila
    /// PLE ni la caché del indexador son de qwen35, aunque la cabecera traiga sus claves.
    #[test]
    fn el_indexador_y_la_fila_ple_solo_son_de_qwen4exp() {
        let metadatos = MetadatosModelo {
            arquitectura: Some("qwen35".into()),
            numero_capas: Some(4),
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(8)),
            recurrente: crate::motor::gguf::ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(1_024),
                dimension_del_estado: Some(16),
                grupos: Some(8),
                clave_del_indexador: Some(128),
                ratios_de_compresion: Some(PorCapa::Todas(4)),
                capas_ple: Some(vec![0]),
                ngrama_ple: Some(3),
                cabezas_por_ngrama_ple: Some(8),
                nucleo_ple: Some(4),
                hiperconexiones: Some(4),
                ..Default::default()
            },
            ..MetadatosModelo::default()
        };
        let config = MotorConfig {
            cache_kv: "f16".into(),
            ..config_pequena()
        };
        // r = 3·(1 024 + 2·8·16) = 3 840, s = 16·1 024 = 16 384.
        let cache = cache_por_capa(&config, &metadatos, 4).unwrap();
        assert_eq!(cache, vec![80_896, 80_896, 80_896, 2 * 1_048_576]);
    }

    /// falcon-h1: todas las capas guardan estado y caché.
    #[test]
    fn falcon_h1_guarda_estado_y_cache_en_todas() {
        let metadatos = MetadatosModelo {
            arquitectura: Some("falcon-h1".into()),
            numero_capas: Some(2),
            longitud_embedding: Some(512),
            cabezas_atencion: Some(8),
            cabezas_atencion_kv: Some(PorCapa::Todas(8)),
            recurrente: crate::motor::gguf::ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(1_024),
                dimension_del_estado: Some(16),
                grupos: Some(1),
                ..Default::default()
            },
            ..MetadatosModelo::default()
        };
        let config = MotorConfig {
            cache_kv: "f16".into(),
            ..config_pequena()
        };
        // r = 3·(1 024 + 2·16) = 3 168, s = 16 384.
        let cache = cache_por_capa(&config, &metadatos, 2).unwrap();
        assert_eq!(cache, vec![2 * 1_048_576 + (3_168 + 16_384) * 4; 2]);
    }
}
