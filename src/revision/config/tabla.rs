//! Los valores de fábrica de la tabla de modelos.
//!
//! Las licencias son identificadores de la tabla de Hugging Face
//! (https://huggingface.co/docs/hub/repositories-licenses, leída el 28/11/2026) o, para
//! `license: other`, el `license_name` tal cual. Las que no se pudieron comprobar con su texto
//! oficial no están en ninguna lista: salen con el aviso de «sin clasificar».

use serde::Deserialize;
use std::collections::BTreeMap;

/// Las organizaciones que publican sus propios modelos y los cuantizadores conocidos, elegidas el
/// 28/11/2026.
pub(super) const PROCEDENCIAS: [&str; 14] = [
    "mistralai",
    "Qwen",
    "google",
    "meta-llama",
    "microsoft",
    "deepseek-ai",
    "ibm-granite",
    "nvidia",
    "zai-org",
    "openai",
    "ggml-org",
    "unsloth",
    "bartowski",
    "lmstudio-community",
];

/// Los `pipeline_tag` de los modelos que generan texto. `any-to-any` es como se publica Gemma 4.
pub(super) const TAREAS_ADMITIDAS: [&str; 3] =
    ["text-generation", "image-text-to-text", "any-to-any"];

/// Las etiquetas de los que no generan texto: hacen falta porque muchos GGUF no llevan
/// `pipeline_tag` (un modelo de incrustaciones lo delataba solo su `feature-extraction`).
pub(super) const ETIQUETAS_EXCLUIDAS: [&str; 6] = [
    "feature-extraction",
    "sentence-similarity",
    "embedding",
    "automatic-speech-recognition",
    "text-to-speech",
    "text-to-image",
];

/// Las de código abierto de la tabla de Hugging Face.
pub(super) const LICENCIAS_LIBRES: [&str; 37] = [
    "apache-2.0",
    "mit",
    "bsd",
    "bsd-2-clause",
    "bsd-3-clause",
    "bsd-3-clause-clear",
    "isc",
    "zlib",
    "bsl-1.0",
    "unlicense",
    "wtfpl",
    "postgresql",
    "ncsa",
    "ms-pl",
    "afl-3.0",
    "artistic-2.0",
    "ecl-2.0",
    "osl-3.0",
    "mpl-2.0",
    "epl-1.0",
    "epl-2.0",
    "eupl-1.1",
    "eupl-1.2",
    "gpl",
    "gpl-2.0",
    "gpl-3.0",
    "lgpl",
    "lgpl-2.1",
    "lgpl-3.0",
    "agpl-3.0",
    "cc0-1.0",
    "cc-by-2.0",
    "cc-by-2.5",
    "cc-by-3.0",
    "cc-by-4.0",
    "cc-by-sa-3.0",
    "cc-by-sa-4.0",
];

/// Las que ponen condiciones de uso: las comunitarias de Meta; Gemma, cuyos términos remiten a una
/// política de usos prohibidos (sección 3.2 de https://ai.google.dev/gemma/terms, la página de
/// Google, que el 19/12/2026 redirigía con un 301 a https://gemma.ai/resources/terms/); la familia
/// RAIL; la que no deja publicar derivados, y la de NVIDIA, comercial con condiciones
/// (https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/).
pub(super) const LICENCIAS_CON_CONDICIONES: [&str; 16] = [
    "llama2",
    "llama3",
    "llama3.1",
    "llama3.2",
    "llama3.3",
    "llama4",
    "gemma",
    "grok2-community",
    "openrail",
    "openrail++",
    "bigscience-openrail-m",
    "creativeml-openrail-m",
    "bigcode-openrail-m",
    "bigscience-bloom-rail-1.0",
    "cc-by-nd-4.0",
    "nvidia-open-model-license",
];

/// Las no comerciales y las de investigación de la tabla, y `mrl`: «You shall only use the
/// Mistral Models […] for Research Purposes» (https://mistral.ai/licenses/MRL-0.1.md, 3.2).
pub(super) const LICENCIAS_EXCLUIDAS: [&str; 14] = [
    "cc-by-nc-2.0",
    "cc-by-nc-3.0",
    "cc-by-nc-4.0",
    "cc-by-nc-nd-3.0",
    "cc-by-nc-nd-4.0",
    "cc-by-nc-sa-2.0",
    "cc-by-nc-sa-3.0",
    "cc-by-nc-sa-4.0",
    "fair-noncommercial-research-license",
    "deepfloyd-if-license",
    "h-research",
    "intel-research",
    "apple-amlr",
    "mrl",
];

/// En qué destaca un modelo, según sus etiquetas de Hugging Face.
pub(super) const DESTACA_EN: [(&str, &str); 10] = [
    ("code", "código"),
    ("coder", "código"),
    ("coding", "código"),
    ("reasoning", "razonamiento"),
    ("thinking", "razonamiento"),
    ("math", "matemáticas"),
    ("agent", "agentes"),
    ("tool-use", "agentes"),
    ("moe", "mezcla de expertos (más rápido con parte en la RAM)"),
    (
        "mixture-of-experts",
        "mezcla de expertos (más rápido con parte en la RAM)",
    ),
];

/// Cuántos modelos se piden por procedencia, los de más likes: con catorce procedencias, la tabla
/// queda muy por debajo de las 500 peticiones cada 5 minutos que admite Hugging Face sin cuenta
/// (https://huggingface.co/docs/hub/rate-limits).
pub(super) const MODELOS_POR_PROCEDENCIA: u32 = 15;
/// El tope de `modelos_por_procedencia`: lo más que la API da en una página.
pub const MODELOS_POR_PROCEDENCIA_MAXIMO: u32 = 100;
/// Cuántos días vale una tabla guardada antes de refrescarla.
pub(super) const REFRESCAR_TABLA_CADA_DIAS: u32 = 7;

/// Cada cuánto se recuerda la tabla al usuario y a quien ordena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Periodo {
    Semana,
    #[default]
    Mes,
    Nunca,
}

pub(super) fn texto(lista: &[&str]) -> Vec<String> {
    lista.iter().map(|s| s.to_string()).collect()
}

pub(super) fn destaca_en() -> BTreeMap<String, String> {
    DESTACA_EN
        .iter()
        .map(|(etiqueta, texto)| (etiqueta.to_string(), texto.to_string()))
        .collect()
}
