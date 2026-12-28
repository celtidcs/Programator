//! Con qué reparto cargó el banco el modelo que midió: lo que quedó en la CPU y el tipo de cada
//! caché. Se guarda con la tanda y con la entrada del registro, porque la VRAM medida solo vale para
//! una carga con el mismo reparto.

use serde::{Deserialize, Serialize};

use super::EnCpu;
use crate::config::MotorConfig;

/// Lo que se quedó en la CPU en una carga medida. Lo que no se guardó, y las medidas anteriores a
/// la 1.8.0, que no lo guardan, valen como nada en la CPU, que es lo que hacían los valores de
/// fábrica de entonces.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepartoMedido {
    /// Las primeras capas cuyos expertos estaban en la RAM, con `"auto"` ya resuelto.
    pub expertos_en_cpu: u32,
    /// Las primeras capas cuya FFN estaba en la RAM, con `"auto"` ya resuelto.
    pub ffn_en_cpu: u32,
    pub cache_en_cpu: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tensores_en_cpu: Vec<String>,
    /// El tipo de la caché de claves, solo si no es el de `cache_kv`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_k: Option<String>,
    /// El tipo de la caché de valores, solo si no es el de `cache_kv`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_v: Option<String>,
}

impl RepartoMedido {
    /// El reparto de una carga con `config` y con `en_cpu`, lo que resolvió el encaje.
    pub fn de(config: &MotorConfig, en_cpu: EnCpu) -> Self {
        let distinta = |cache: &str| {
            (!cache.eq_ignore_ascii_case(&config.cache_kv)).then(|| cache.to_string())
        };
        RepartoMedido {
            expertos_en_cpu: en_cpu.expertos,
            ffn_en_cpu: en_cpu.ffn,
            cache_en_cpu: config.reparto.cache_en_cpu,
            tensores_en_cpu: config.reparto.tensores_en_cpu.clone(),
            cache_k: distinta(config.cache_k()),
            cache_v: distinta(config.cache_v()),
        }
    }

    /// Si una carga con `config` y `en_cpu` se reparte igual que esta, que se midió con `cache_kv`.
    pub(super) fn es_el_de(&self, cache_kv: &str, config: &MotorConfig, en_cpu: EnCpu) -> bool {
        let misma_cache = |medida: &Option<String>, ahora: &str| {
            medida
                .as_deref()
                .unwrap_or(cache_kv)
                .eq_ignore_ascii_case(ahora)
        };
        self.expertos_en_cpu == en_cpu.expertos
            && self.ffn_en_cpu == en_cpu.ffn
            && self.cache_en_cpu == config.reparto.cache_en_cpu
            && self.tensores_en_cpu == config.reparto.tensores_en_cpu
            && misma_cache(&self.cache_k, config.cache_k())
            && misma_cache(&self.cache_v, config.cache_v())
    }
}
