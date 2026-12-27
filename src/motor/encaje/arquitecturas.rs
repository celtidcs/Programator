//! Lo que cada arquitectura hace distinto con su memoria en llama.cpp b13368: tablas constantes, una
//! fila por arquitectura (`general.architecture`) con la línea de la fuente de la que sale. Describen
//! el motor, no una preferencia del usuario: no van al TOML. Las citas cortas son rutas de
//! https://github.com/ggml-org/llama.cpp/blob/b13368/.

use crate::motor::gguf::{MetadatosModelo, PorCapa};

/// El `full_attention_interval` que toma llama.cpp b13368 cuando el GGUF no trae ni
/// `attention.recurrent_layers` ni `full_attention_interval`, por arquitectura
/// (`general.architecture`). Las demás arquitecturas no tienen valor por defecto: o no tienen capas
/// recurrentes por intervalo, o exigen la clave, como `clover_moe` y `zonos3`, que sin ella no
/// cargan (`src/models/clover-moe.cpp#L24` y `src/models/zonos3.cpp#L17`).
const INTERVALO_DE_ATENCION_POR_DEFECTO: [(&str, u64); 5] = [
    // https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen3next.cpp#L18
    ("qwen3next", 4),
    // https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen35.cpp#L18
    ("qwen35", 4),
    // https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen35moe.cpp#L21
    ("qwen35moe", 4),
    // https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen4exp.cpp#L155
    ("qwen4exp", 4),
    // https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/minimax-01.cpp#L13
    ("minimax-01", 8),
];

/// El intervalo por defecto de `arquitectura` en llama.cpp b13368; `None` si no tiene.
pub(super) fn intervalo_por_defecto(arquitectura: Option<&str>) -> Option<u64> {
    let arquitectura = arquitectura?;
    INTERVALO_DE_ATENCION_POR_DEFECTO
        .iter()
        .find(|(nombre, _)| *nombre == arquitectura)
        .map(|(_, intervalo)| *intervalo)
}

// --- Ventana deslizante (SWA) ---

/// Cuándo usa la arquitectura la ventana deslizante (`swa_type` distinto de `NONE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CondicionSwa {
    /// Siempre.
    Siempre,
    /// Solo si `attention.sliding_window` está y es mayor que cero.
    ConVentana,
    /// Salvo si `attention.sliding_window` está y vale cero (llama4).
    SalvoVentanaCero,
    /// Solo si el tronco tiene ese número de capas (exaone4, el de 32B).
    ConTroncoDe(u64),
}

/// Qué capas son SWA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatronSwa {
    /// La lista `attention.sliding_window_pattern`, obligatoria.
    Lista,
    /// `load_swa_pattern` (`src/llama-model.cpp#L4325-L4332`): la lista si está; si no, el periodo
    /// de la clave o el de fábrica, con `set_swa_pattern` (`src/llama-hparams.cpp#L8-L22`).
    Periodo { periodo: u64, densa_primero: bool },
    /// Las capas del tronco que no son recurrentes, las que tienen cabezas de KV (lfm2).
    NoRecurrentes,
}

/// La ventana, en tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VentanaSwa {
    /// La de `attention.sliding_window`, obligatoria.
    DeLaClave,
    /// La de la clave, o esta si falta.
    PorDefecto(u64),
    /// Esta, diga lo que diga la clave.
    Fija(u64),
}

#[derive(Debug, Clone, Copy)]
struct ReglaSwa {
    arquitectura: &'static str,
    condicion: CondicionSwa,
    patron: PatronSwa,
    ventana: VentanaSwa,
}

const fn swa(
    arquitectura: &'static str,
    condicion: CondicionSwa,
    patron: PatronSwa,
    ventana: VentanaSwa,
) -> ReglaSwa {
    ReglaSwa {
        arquitectura,
        condicion,
        patron,
        ventana,
    }
}

/// Periodo `n`: SWA salvo la última capa de cada `n`.
const fn periodo(periodo: u64) -> PatronSwa {
    PatronSwa::Periodo {
        periodo,
        densa_primero: false,
    }
}

/// Periodo `n`: SWA salvo la primera capa de cada `n`.
const fn densa_primero(periodo: u64) -> PatronSwa {
    PatronSwa::Periodo {
        periodo,
        densa_primero: true,
    }
}

use CondicionSwa::{ConTroncoDe, ConVentana, SalvoVentanaCero, Siempre};
use PatronSwa::{Lista, NoRecurrentes};
use VentanaSwa::{DeLaClave, Fija, PorDefecto};

/// Las arquitecturas que usan ventana deslizante en llama.cpp b13368. Una arquitectura que no está
/// aquí no la usa: todas sus capas reservan el contexto entero. phi3 lee la clave pero tiene la
/// ventana desactivada (`src/models/phi3.cpp#L13-L24`).
const REGLAS_SWA: [ReglaSwa; 33] = [
    // src/models/afmoe.cpp#L11-L17
    swa("afmoe", ConVentana, periodo(4), DeLaClave),
    // src/models/beam.cpp#L20-L27
    swa("beam", Siempre, Lista, DeLaClave),
    // src/models/bienenelfe1.cpp#L10-L17
    swa("bienenelfe1", Siempre, Lista, DeLaClave),
    // src/models/cohere2.cpp#L4-L12
    swa("cohere2", Siempre, periodo(4), DeLaClave),
    // src/models/cohere2moe.cpp#L13-L28
    swa("cohere2moe", Siempre, densa_primero(4), DeLaClave),
    // src/models/domyn-edge.cpp#L5-L15
    swa("domynedge", Siempre, Lista, DeLaClave),
    // src/models/ergo.cpp#L20-L22
    swa("ergo", Siempre, periodo(4), DeLaClave),
    // src/models/exaone-moe.cpp#L4-L12
    swa("exaone-moe", Siempre, periodo(4), DeLaClave),
    // src/models/exaone4.cpp#L4-L15
    swa("exaone4", ConTroncoDe(64), periodo(4), PorDefecto(4_096)),
    // src/models/flint.cpp#L13-L16
    swa("flint", Siempre, Lista, DeLaClave),
    // src/models/gemma2.cpp#L4-L12
    swa("gemma2", Siempre, periodo(2), PorDefecto(4_096)),
    // src/models/gemma3.cpp#L4-L7
    swa("gemma3", ConVentana, periodo(6), DeLaClave),
    // src/models/gemma3n.cpp#L4-L16
    swa("gemma3n", Siempre, periodo(5), DeLaClave),
    // src/models/gemma4.cpp#L5-L22
    swa("gemma4", Siempre, Lista, DeLaClave),
    // src/models/openai-moe.cpp#L6-L9
    swa("gpt-oss", Siempre, periodo(2), DeLaClave),
    // src/models/granite-swa.cpp#L17-L19
    swa("granite_swa", Siempre, Lista, DeLaClave),
    // src/models/laguna.cpp#L34-L39
    swa("laguna", ConVentana, densa_primero(4), DeLaClave),
    // src/models/lfm2.cpp#L38-L42
    swa("lfm2", ConVentana, NoRecurrentes, DeLaClave),
    // src/models/lfm3.cpp#L13-L18
    swa("lfm3", Siempre, Lista, DeLaClave),
    // src/models/limite.cpp#L13-L15
    swa("limite", Siempre, periodo(4), DeLaClave),
    // src/models/llama4.cpp#L8-L19
    swa("llama4", SalvoVentanaCero, periodo(4), Fija(8_192)),
    // src/models/maion-coder.cpp#L13-L21
    swa("maion-coder", Siempre, Lista, DeLaClave),
    // src/models/maple.cpp#L4-L10
    swa("maple", Siempre, Lista, DeLaClave),
    // src/models/mellum.cpp#L6-L16
    swa("mellum", ConVentana, periodo(4), DeLaClave),
    // src/models/mimo2.cpp#L6-L12
    swa("mimo2", Siempre, Lista, DeLaClave),
    // src/models/muse-glimmer.cpp#L5-L13
    swa("muse-glimmer", Siempre, periodo(4), DeLaClave),
    // src/models/muse-spark.cpp#L6-L17
    swa("muse-spark", Siempre, Lista, DeLaClave),
    // src/models/olmo2.cpp#L22-L25
    swa("olmo2", ConVentana, periodo(4), DeLaClave),
    // src/models/plamo3.cpp#L5-L9
    swa("plamo3", ConVentana, periodo(8), DeLaClave),
    // src/models/ricursive.cpp#L19-L33
    swa("ricursive", Siempre, periodo(5), DeLaClave),
    // src/models/smallthinker.cpp#L4-L9
    swa("smallthinker", ConVentana, densa_primero(4), Fija(4_096)),
    // src/models/spark2-5.cpp#L5-L8
    swa("spark2_5", Siempre, Lista, DeLaClave),
    // src/models/step35.cpp#L6-L26
    swa("step35", Siempre, Lista, DeLaClave),
];

/// La ventana deslizante de un modelo: su tamaño y qué capas la usan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VentanaDeslizante {
    pub(super) ventana: u64,
    pub(super) capas: Vec<bool>,
}

impl VentanaDeslizante {
    pub(super) fn es_swa(&self, capa: usize) -> bool {
        self.capas.get(capa).copied().unwrap_or(false)
    }
}

/// La ventana deslizante con que llama.cpp b13368 carga el modelo, para `capas` capas de las que
/// las `tronco` primeras son del tronco (las MTP nunca son SWA por periodo). `None` si no usa
/// ventana, también si al GGUF le falta una clave que la arquitectura exige: llama.cpp no lo
/// cargaría, y sin ventana el cálculo sale de más.
pub(super) fn ventana_deslizante(
    metadatos: &MetadatosModelo,
    capas: usize,
    tronco: usize,
) -> Option<VentanaDeslizante> {
    let arquitectura = metadatos.arquitectura.as_deref()?;
    let regla = REGLAS_SWA
        .iter()
        .find(|regla| regla.arquitectura == arquitectura)?;
    let clave = metadatos.ventana_deslizante;
    let la_usa = match regla.condicion {
        Siempre => true,
        ConVentana => clave.is_some_and(|ventana| ventana > 0),
        SalvoVentanaCero => clave != Some(0),
        ConTroncoDe(capas_del_tronco) => tronco as u64 == capas_del_tronco,
    };
    if !la_usa {
        return None;
    }
    let ventana = match regla.ventana {
        DeLaClave => clave?,
        PorDefecto(por_defecto) => clave.unwrap_or(por_defecto),
        Fija(fija) => fija,
    };
    let capas = capas_swa(metadatos, regla.patron, capas, tronco)?;
    Some(VentanaDeslizante { ventana, capas })
}

/// Qué capas son SWA según `patron`; `None` si falta la lista que la arquitectura exige.
fn capas_swa(
    metadatos: &MetadatosModelo,
    patron: PatronSwa,
    capas: usize,
    tronco: usize,
) -> Option<Vec<bool>> {
    let de_la_lista = |lista: &[u64]| {
        (0..capas)
            .map(|capa| lista.get(capa).is_some_and(|valor| *valor != 0))
            .collect()
    };
    match (patron, &metadatos.patron_de_la_ventana) {
        (Lista | PatronSwa::Periodo { .. }, Some(PorCapa::Cada(lista))) => {
            Some(de_la_lista(lista.as_slice()))
        }
        (Lista, _) => None,
        (
            PatronSwa::Periodo {
                periodo,
                densa_primero,
            },
            patron,
        ) => {
            let periodo = match patron {
                Some(PorCapa::Todas(de_la_clave)) => *de_la_clave,
                _ => periodo,
            };
            Some(
                (0..capas)
                    .map(|capa| {
                        capa < tronco && es_swa_por_periodo(capa as u64, periodo, densa_primero)
                    })
                    .collect(),
            )
        }
        (NoRecurrentes, _) => Some(
            (0..capas)
                .map(|capa| capa < tronco && cabezas_kv(metadatos, capa) != 0)
                .collect(),
        ),
    }
}

/// Las cabezas de KV de la capa, cero si la cabecera no las dice.
pub(super) fn cabezas_kv(metadatos: &MetadatosModelo, capa: usize) -> u64 {
    metadatos
        .cabezas_atencion_kv
        .as_ref()
        .and_then(|cabezas| cabezas.de_la_capa(capa))
        .unwrap_or(0)
}

/// `set_swa_pattern` (`src/llama-hparams.cpp#L8-L17`): con periodo `n`, la capa es SWA salvo la
/// última de cada `n`, o salvo la primera con `densa_primero`; con periodo 0, todas.
fn es_swa_por_periodo(capa: u64, periodo: u64, densa_primero: bool) -> bool {
    if periodo == 0 {
        return true;
    }
    if densa_primero {
        !capa.is_multiple_of(periodo)
    } else {
        capa % periodo < periodo - 1
    }
}

// --- MLA ---

/// Las arquitecturas que llegan a la caché KV corriente con `is_mla`, leyendo `key_length_mla` y
/// `value_length_mla`: sin caché V (`src/llama-kv-cache.cpp#L231`,
/// `src/llama-hparams.cpp#L313-L317`). Las demás que leen esas claves, en su propio
/// `src/models/<arquitectura>.cpp` o en el de la arquitectura de la que heredan, tienen una caché
/// propia (`MEMORIA_SIN_CALCULAR`).
const ARQUITECTURAS_MLA: [&str; 3] = [
    // src/models/deepseek2.cpp#L28-L29
    "deepseek2",
    // Hereda la carga de deepseek2 sin cambiarla: src/models/models.h#L1754-L1756
    "mistral4",
    // src/models/xing4-0.cpp#L53-L54
    "xing4_0",
];

/// Si el modelo es MLA: de una arquitectura de `ARQUITECTURAS_MLA` con las dos claves distintas de
/// cero.
pub(super) fn es_mla(metadatos: &MetadatosModelo) -> bool {
    let de_la_tabla = metadatos
        .arquitectura
        .as_deref()
        .is_some_and(|arquitectura| ARQUITECTURAS_MLA.contains(&arquitectura));
    let distinta_de_cero = |clave: Option<u64>| clave.is_some_and(|valor| valor != 0);
    de_la_tabla
        && distinta_de_cero(metadatos.longitud_clave_mla)
        && distinta_de_cero(metadatos.longitud_valor_mla)
}

// --- Caché compartida ---

/// Desde qué capa reutilizan las capas la caché de otra (`n_layer_kv_from_start`): esas no reservan
/// la suya (`has_kv`, `src/llama-kv-cache.cpp#L166-L169`; `reuse`,
/// `src/llama-model.cpp#L3584-L3586`).
#[derive(Debug, Clone, Copy)]
enum CompartidaDesde {
    /// Desde esta capa, siempre.
    Capa(u64),
    /// Desde `block_count - attention.shared_kv_layers` (sin la clave, ninguna).
    LasUltimasDeLaClave,
}

const CACHE_COMPARTIDA: [(&str, CompartidaDesde); 2] = [
    // src/models/gemma3n.cpp#L7-L12
    ("gemma3n", CompartidaDesde::Capa(20)),
    // src/models/gemma4.cpp#L8-L17
    ("gemma4", CompartidaDesde::LasUltimasDeLaClave),
];

/// La primera capa que usa la caché de otra, o `None` si todas tienen la suya.
pub(super) fn primera_capa_compartida(metadatos: &MetadatosModelo) -> Option<u64> {
    let arquitectura = metadatos.arquitectura.as_deref()?;
    let (_, desde) = CACHE_COMPARTIDA
        .iter()
        .find(|(nombre, _)| *nombre == arquitectura)?;
    match desde {
        CompartidaDesde::Capa(capa) => Some(*capa),
        CompartidaDesde::LasUltimasDeLaClave => metadatos
            .numero_capas?
            .checked_sub(metadatos.capas_con_cache_compartida.unwrap_or(0)),
    }
}

// --- Capas recurrentes ---

/// Qué capas guardan estado recurrente y cuáles caché KV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SeleccionRecurrente {
    /// Todas las del tronco, y ninguna tiene caché KV (`llm_arch_is_recurrent`,
    /// `src/llama-arch.cpp#L1490-L1500`; memoria en `src/llama-model.cpp#L3446-L3457`).
    Todas,
    /// Las del tronco sin cabezas de KV (`n_head_kv(il) == 0`). La caché KV, con el filtro de
    /// fábrica de la memoria híbrida (`!is_recr`), en todas las demás, también las MTP
    /// (`src/llama-memory-hybrid.cpp#L48-L66`).
    SinCabezasKv,
    /// Las de `attention.recurrent_layers` o, si falta, todas menos una de cada
    /// `full_attention_interval`, solo en el tronco (`src/llama-model.cpp#L3489-L3496`).
    PorListaOIntervalo,
    /// Todas las del tronco, y todas tienen además caché KV (falcon-h1,
    /// `src/llama-model.cpp#L3478-L3480`).
    TodasConAtencion,
}

/// De qué fórmula sale el estado de cada capa (`n_embd_r` y `n_embd_s`,
/// `src/llama-hparams.cpp#L208-L273`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FormulaDelEstado {
    /// Mamba y las redes de espacio de estados: `(d_conv - 1)·(d_inner + 2·n_group·d_state)` y
    /// `d_state·d_inner`. `con_grupos` dice si la arquitectura lee `ssm.group_count`.
    EspacioDeEstados { con_grupos: bool },
    /// RWKV: `token_shift_count·n_embd` y `n_embd·wkv.head_size`.
    Rwkv,
    /// Convolución corta (lfm2): `n_embd·(l_cache - 1)`, y ningún estado `s`.
    ConvolucionCorta,
    /// Atención lineal de MiniMax-01: ninguna convolución y `n_head·head_dim²`, con la cabeza de las
    /// claves (`n_embd_head_la`, `src/models/minimax-01.cpp#L8-L9`).
    AtencionLineal,
}

/// La regla de una arquitectura con capas recurrentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReglaRecurrente {
    pub(super) arquitectura: &'static str,
    pub(super) seleccion: SeleccionRecurrente,
    pub(super) formula: FormulaDelEstado,
    /// La fila de historia de la convolución PLE y la caché del indexador, de qwen4exp
    /// (`src/models/qwen4exp.cpp#L46-L127`, `src/llama-model.cpp#L3497-L3502`).
    pub(super) con_ple_e_indexador: bool,
}

const fn recurrente(
    arquitectura: &'static str,
    seleccion: SeleccionRecurrente,
    formula: FormulaDelEstado,
) -> ReglaRecurrente {
    ReglaRecurrente {
        arquitectura,
        seleccion,
        formula,
        con_ple_e_indexador: false,
    }
}

const SIN_GRUPOS: FormulaDelEstado = FormulaDelEstado::EspacioDeEstados { con_grupos: false };
const CON_GRUPOS: FormulaDelEstado = FormulaDelEstado::EspacioDeEstados { con_grupos: true };

use FormulaDelEstado::{AtencionLineal, ConvolucionCorta, Rwkv};
use SeleccionRecurrente::{PorListaOIntervalo, SinCabezasKv, Todas, TodasConAtencion};

/// Las arquitecturas con capas recurrentes cuya memoria calcula Programator.
const REGLAS_RECURRENTES: [ReglaRecurrente; 22] = [
    // src/models/mamba.cpp#L4-L7
    recurrente("mamba", Todas, SIN_GRUPOS),
    // src/models/mamba2.cpp#L4-L8
    recurrente("mamba2", Todas, CON_GRUPOS),
    // src/models/rwkv6.cpp#L6-L10
    recurrente("rwkv6", Todas, Rwkv),
    // src/models/rwkv6qwen2.cpp#L6-L10
    recurrente("rwkv6qwen2", Todas, Rwkv),
    // src/models/rwkv7.cpp#L6-L11
    recurrente("rwkv7", Todas, Rwkv),
    // src/models/arwkv7.cpp#L6-L11
    recurrente("arwkv7", Todas, Rwkv),
    // src/models/jamba.cpp#L4-L12
    recurrente("jamba", SinCabezasKv, SIN_GRUPOS),
    // src/models/granite-hybrid.cpp#L10-L24
    recurrente("granitehybrid", SinCabezasKv, CON_GRUPOS),
    // src/models/plamo2.cpp#L8-L19
    recurrente("plamo2", SinCabezasKv, CON_GRUPOS),
    // src/models/lfm2.cpp#L11-L15
    recurrente("lfm2", SinCabezasKv, ConvolucionCorta),
    // src/models/lfm2moe.cpp#L6-L13
    recurrente("lfm2moe", SinCabezasKv, ConvolucionCorta),
    // src/models/lfm3.cpp#L5-L9
    recurrente("lfm3", SinCabezasKv, ConvolucionCorta),
    // De más (`MEMORIA_DE_MAS`): llama.cpp solo da estado a las capas sin cabezas de KV y sin FFN,
    // y caché KV a las que no tienen FFN (src/models/nemotron-h.cpp#L6-L15,
    // src/llama-model.cpp#L3481-L3488); Programator no lee la FFN de cada capa.
    recurrente("nemotron_h", SinCabezasKv, CON_GRUPOS),
    // La misma carga que nemotron_h (src/models/models.h#L1903).
    recurrente("nemotron_h_moe", SinCabezasKv, CON_GRUPOS),
    // src/models/qwen3next.cpp#L10-L21
    recurrente("qwen3next", PorListaOIntervalo, CON_GRUPOS),
    // src/models/qwen35.cpp#L9-L21
    recurrente("qwen35", PorListaOIntervalo, CON_GRUPOS),
    // src/models/qwen35moe.cpp#L12-L24
    recurrente("qwen35moe", PorListaOIntervalo, CON_GRUPOS),
    // src/models/qwen4exp.cpp#L34-L44 y #L151-L158
    ReglaRecurrente {
        con_ple_e_indexador: true,
        ..recurrente("qwen4exp", PorListaOIntervalo, CON_GRUPOS)
    },
    // src/models/clover-moe.cpp#L16-L29
    recurrente("clover_moe", PorListaOIntervalo, CON_GRUPOS),
    // src/models/zonos3.cpp#L9-L22
    recurrente("zonos3", PorListaOIntervalo, CON_GRUPOS),
    // src/models/minimax-01.cpp#L8-L16
    recurrente("minimax-01", PorListaOIntervalo, AtencionLineal),
    // src/models/falcon-h1.cpp#L8-L14
    recurrente("falcon-h1", TodasConAtencion, CON_GRUPOS),
];

/// La regla de las capas recurrentes de `arquitectura`, si las tiene.
pub(super) fn regla_recurrente(arquitectura: Option<&str>) -> Option<&'static ReglaRecurrente> {
    let arquitectura = arquitectura?;
    REGLAS_RECURRENTES
        .iter()
        .find(|regla| regla.arquitectura == arquitectura)
}

// --- Lo que Programator no calcula ---

/// Las arquitecturas cuya memoria llama.cpp b13368 reserva de una forma que Programator no
/// reproduce y de la que no tiene cota segura: antes que una cifra que se quede corta, el cálculo
/// solo cuenta las capas que caben por los pesos (`Encaje::SinCalcularLaMemoria`), y con
/// `capas_gpu = "auto"` las ajusta `llama-server`.
const MEMORIA_SIN_CALCULAR: [&str; 24] = [
    // Caché MSA: src/llama-model.cpp#L3102
    "minimax-m3",
    // Cachés DSA: src/llama-model.cpp#L3124-L3125, #L3177, #L3269
    "glm-dsa",
    "deepseek32",
    "mistral-large4",
    "hy_v4",
    // Memoria híbrida con indexador propio: src/llama-model.cpp#L3203
    "glm5-next",
    // Cachés DSA con ventana: src/llama-model.cpp#L3311-L3312
    "dots3note",
    "hy_v4_flash",
    // Cachés dsv4: src/llama-model.cpp#L3363-L3364
    "deepseek41",
    "deepseek4",
    // src/llama-model.cpp#L3407
    "dflash",
    // Lee la caché del modelo principal: src/llama-model.cpp#L3606
    "gemma4-assistant",
    // Estado KDA (n_embd_head_kda): src/llama-hparams.cpp#L229 y #L257
    "kimi-linear",
    "bailingmoe3",
    "kimi-k3",
    "kimi-k31",
    "raon1",
    // Convolución por canales (n_sconv_channels): src/llama-hparams.cpp#L214
    "inkling2",
    "inkling2_loop",
    // Capas CCA (n_cca_qk): src/llama-hparams.cpp#L224 y #L252
    "zaya1",
    // Capas físicas recorridas en varias pasadas, cada una con su hueco de caché y de
    // `--n-gpu-layers`, que comparten los pesos de otra capa: src/models/metis16.cpp#L34-L44 y
    // #L164, src/models/hrm-text.cpp#L23-L31 y #L60-L75, src/models/nanbeige.cpp#L19-L32 y
    // #L66-L73
    "metis16",
    "hrm_text",
    "nanbeige",
    // Una capa de enrutado que el motor añade al final al cargar, con su propia caché, que también
    // cuenta en `--n-gpu-layers` y desplaza el reparto de las demás: src/models/granite-switch.cpp
    // #L56-L71, src/llama-kv-cache.cpp#L102, src/llama-model.cpp#L1954 y #L3593-L3595
    "graniteswitch",
];

// --- Lo que no reserva memoria ---

/// Las arquitecturas para las que llama.cpp b13368 no crea ninguna memoria, ni caché KV ni estado
/// recurrente: leen la entrada entera de una vez y no guardan nada entre pasadas
/// (src/llama-model.cpp#L3079-L3101).
const SIN_MEMORIA: [&str; 20] = [
    "bert",
    "jina-bert-v2",
    "jina-bert-v3",
    "nomic-bert",
    "nomic-bert-moe",
    "neo-bert",
    "eurobert",
    "wavtokenizer-dec",
    "modern-bert",
    "gemma-embedding",
    "gemma-embedding2",
    "dream",
    "llada",
    "llada-moe",
    "rnd1",
    "clef",
    "clef-omni",
    "clef2",
    "kokoro",
    "tiny-voca",
];

/// lfm2 no crea memoria con atención no causal y cabeza de decisión
/// (src/llama-model.cpp#L3069-L3071); con cabeza de decisión y atención causal, llama.cpp no lo
/// carga (src/models/lfm2.cpp#L29-L33).
const LFM2: &str = "lfm2";

/// lfm3 no crea memoria con la atención no causal (src/llama-model.cpp#L3072-L3074).
const LFM3: &str = "lfm3";

/// Si llama.cpp no reserva ninguna memoria para el modelo: ni caché ni estado en ninguna capa.
pub(super) fn sin_memoria(metadatos: &MetadatosModelo) -> bool {
    // llama.cpp toma la atención por causal si la cabecera no dice nada
    // (src/llama-hparams.h#L285).
    let no_causal = metadatos.atencion_causal == Some(false);
    match metadatos.arquitectura.as_deref() {
        Some(LFM2) => no_causal && metadatos.capas_de_decision.is_some_and(|capas| capas > 0),
        Some(LFM3) => no_causal,
        Some(nombre) => SIN_MEMORIA.contains(&nombre),
        None => false,
    }
}

/// Las arquitecturas cuya memoria Programator calcula de más, a sabiendas (ver nemotron_h en
/// `REGLAS_RECURRENTES`).
const MEMORIA_DE_MAS: [&str; 2] = ["nemotron_h", "nemotron_h_moe"];

/// Cómo calcula Programator la memoria de una arquitectura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TratoDeLaMemoria {
    /// Como llama.cpp b13368.
    Exacto,
    /// De más: el cálculo pide más memoria de la que reserva el motor.
    DeMas,
    /// Sin calcular: el encaje no da cifra.
    SinCalcular,
}

/// Cómo calcula Programator la memoria de `arquitectura` (el nombre de `general.architecture`). Una
/// arquitectura que no está en ninguna tabla reserva la caché corriente, que es la que se calcula.
pub fn trato_de_la_memoria(arquitectura: Option<&str>) -> TratoDeLaMemoria {
    match arquitectura {
        Some(nombre) if MEMORIA_SIN_CALCULAR.contains(&nombre) => TratoDeLaMemoria::SinCalcular,
        Some(nombre) if MEMORIA_DE_MAS.contains(&nombre) => TratoDeLaMemoria::DeMas,
        _ => TratoDeLaMemoria::Exacto,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// La lista de capas SWA de un patrón escrito con una letra por capa: `S` SWA, `d` densa.
    fn capas(patron: &str) -> Vec<bool> {
        patron.chars().map(|letra| letra == 'S').collect()
    }

    /// Lo esperado, escrito `ventana:patrón` (el patrón en letras) o `-` si no hay ventana.
    fn esperado(texto: &str) -> Option<VentanaDeslizante> {
        let (ventana, patron) = texto.split_once(':')?;
        Some(VentanaDeslizante {
            ventana: ventana.parse().unwrap(),
            capas: capas(patron),
        })
    }

    const P2: &str = "SdSdSdSd";
    const P4: &str = "SSSdSSSd";
    const D4: &str = "dSSSdSSS";
    const P5: &str = "SSSSdSSS";
    const P6: &str = "SSSSSdSS";
    const P8: &str = "SSSSSSSd";
    /// La lista del GGUF en los escenarios con lista.
    const LISTA: &str = "SddSSddS";
    /// Las capas con cabezas de KV del modelo de prueba (lfm2).
    const NO_RECURRENTES: &str = "dSdSSSSS";

    /// Un modelo de 8 capas de `arquitectura`, con o sin la clave de la ventana y la lista.
    fn modelo(arquitectura: &str, ventana: Option<u64>, con_lista: bool) -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some(arquitectura.into()),
            ventana_deslizante: ventana,
            patron_de_la_ventana: con_lista
                .then(|| PorCapa::Cada(capas(LISTA).into_iter().map(u64::from).collect())),
            cabezas_atencion_kv: Some(PorCapa::Cada(vec![0, 8, 0, 8, 8, 8, 8, 8])),
            ..MetadatosModelo::default()
        }
    }

    /// Cada fila de `REGLAS_SWA` en seis escenarios: ventana 1 000, sin clave y ventana 0, sin
    /// lista y con ella. Los valores esperados van escritos a mano desde la fuente de b13368, no
    /// sacados de la tabla.
    #[test]
    fn cada_arquitectura_usa_la_ventana_como_llama_cpp() {
        let l = |ventana: &str| format!("{ventana}:{LISTA}");
        let filas: Vec<(&str, [String; 6])> = vec![
            (
                "afmoe",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "beam",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "bienenelfe1",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "cohere2",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    format!("0:{P4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "cohere2moe",
                [
                    format!("1000:{D4}"),
                    "-".into(),
                    format!("0:{D4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "domynedge",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "ergo",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    format!("0:{P4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "exaone-moe",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    format!("0:{P4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "exaone4",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "flint",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "gemma2",
                [
                    format!("1000:{P2}"),
                    format!("4096:{P2}"),
                    format!("0:{P2}"),
                    l("1000"),
                    l("4096"),
                    l("0"),
                ],
            ),
            (
                "gemma3",
                [
                    format!("1000:{P6}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "gemma3n",
                [
                    format!("1000:{P5}"),
                    "-".into(),
                    format!("0:{P5}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "gemma4",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "gpt-oss",
                [
                    format!("1000:{P2}"),
                    "-".into(),
                    format!("0:{P2}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "granite_swa",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "laguna",
                [
                    format!("1000:{D4}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "lfm2",
                [
                    format!("1000:{NO_RECURRENTES}"),
                    "-".into(),
                    "-".into(),
                    format!("1000:{NO_RECURRENTES}"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "lfm3",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "limite",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    format!("0:{P4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "llama4",
                [
                    format!("8192:{P4}"),
                    format!("8192:{P4}"),
                    "-".into(),
                    l("8192"),
                    l("8192"),
                    "-".into(),
                ],
            ),
            (
                "maion-coder",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "maple",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "mellum",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "mimo2",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "muse-glimmer",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    format!("0:{P4}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "muse-spark",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "olmo2",
                [
                    format!("1000:{P4}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "plamo3",
                [
                    format!("1000:{P8}"),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "ricursive",
                [
                    format!("1000:{P5}"),
                    "-".into(),
                    format!("0:{P5}"),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "smallthinker",
                [
                    format!("4096:{D4}"),
                    "-".into(),
                    "-".into(),
                    l("4096"),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "spark2_5",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "step35",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    l("1000"),
                    "-".into(),
                    l("0"),
                ],
            ),
            (
                "phi3",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                ],
            ),
            (
                "llama",
                [
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                    "-".into(),
                ],
            ),
        ];
        assert_eq!(filas.len(), REGLAS_SWA.len() + 2, "una fila por regla");
        let escenarios = [
            (Some(1_000), false),
            (None, false),
            (Some(0), false),
            (Some(1_000), true),
            (None, true),
            (Some(0), true),
        ];
        for (arquitectura, esperados) in &filas {
            for ((ventana, con_lista), esperado_texto) in escenarios.iter().zip(esperados) {
                assert_eq!(
                    ventana_deslizante(&modelo(arquitectura, *ventana, *con_lista), 8, 8),
                    esperado(esperado_texto),
                    "{arquitectura} con ventana {ventana:?} y lista {con_lista}"
                );
            }
        }
    }

    /// exaone4 usa la ventana solo con un tronco de 64 capas, con 4 096 si falta la clave.
    #[test]
    fn exaone4_solo_usa_la_ventana_con_64_capas() {
        let modelo = modelo("exaone4", None, false);
        let ventana = ventana_deslizante(&modelo, 64, 64).unwrap();
        assert_eq!(ventana.ventana, 4_096);
        assert_eq!(ventana.capas[..8], capas(P4)[..]);
        assert!(
            ventana_deslizante(&modelo, 65, 64).is_some(),
            "cuenta el tronco"
        );
        assert_eq!(ventana_deslizante(&modelo, 64, 63), None, "no las capas");
        assert_eq!(
            ventana_deslizante(&modelo, 65, 65),
            None,
            "solo con 64: `n_layer() == 64`, no a partir de 64"
        );
    }

    /// Las arquitecturas que usan la ventana solo con la clave la usan con cualquier ventana
    /// mayor que cero, también con la de un token (`n_swa > 0`, `src/models/gemma3.cpp#L5`).
    #[test]
    fn con_la_clave_basta_una_ventana_de_un_token() {
        for arquitectura in ["gemma3", "afmoe", "olmo2"] {
            let ventana = ventana_deslizante(&modelo(arquitectura, Some(1), false), 8, 8);
            assert_eq!(
                ventana.map(|ventana| ventana.ventana),
                Some(1),
                "{arquitectura}"
            );
        }
    }

    /// El periodo de la clave manda sobre el de fábrica; con 0, todas son SWA; las capas MTP,
    /// después del tronco, nunca lo son.
    #[test]
    fn el_periodo_sale_de_la_clave_y_no_llega_a_las_mtp() {
        let mut gemma3 = modelo("gemma3", Some(1_000), false);
        gemma3.patron_de_la_ventana = Some(PorCapa::Todas(2));
        assert_eq!(ventana_deslizante(&gemma3, 8, 8).unwrap().capas, capas(P2));
        gemma3.patron_de_la_ventana = Some(PorCapa::Todas(0));
        assert_eq!(
            ventana_deslizante(&gemma3, 8, 8).unwrap().capas,
            capas("SSSSSSSS")
        );
        assert_eq!(
            ventana_deslizante(&gemma3, 8, 6).unwrap().capas,
            capas("SSSSSSdd")
        );
        let lfm2 = modelo("lfm2", Some(1_000), false);
        assert_eq!(
            ventana_deslizante(&lfm2, 8, 6).unwrap().capas,
            capas("dSdSSSdd")
        );
    }

    /// Solo deepseek2 y xing4_0 son MLA, y solo con las dos claves distintas de cero.
    #[test]
    fn solo_las_arquitecturas_mla_con_sus_claves_son_mla() {
        let mla = |arquitectura: &str, clave: Option<u64>, valor: Option<u64>| {
            es_mla(&MetadatosModelo {
                arquitectura: Some(arquitectura.into()),
                longitud_clave_mla: clave,
                longitud_valor_mla: valor,
                ..MetadatosModelo::default()
            })
        };
        assert!(mla("deepseek2", Some(192), Some(128)));
        assert!(mla("xing4_0", Some(192), Some(128)));
        assert!(
            mla("mistral4", Some(128), Some(128)),
            "hereda la carga de deepseek2"
        );
        assert!(!mla("deepseek2", Some(192), None));
        assert!(!mla("deepseek2", None, Some(128)));
        assert!(!mla("deepseek2", Some(0), Some(128)));
        assert!(!mla("deepseek2", Some(192), Some(0)));
        for otra in ["deepseek", "deepseek32", "glm-dsa", "llama"] {
            assert!(!mla(otra, Some(192), Some(128)), "{otra}");
        }
    }

    /// gemma3n comparte desde la capa 20; gemma4, desde `block_count - shared_kv_layers`.
    #[test]
    fn la_cache_compartida_empieza_donde_dice_cada_arquitectura() {
        let con = |arquitectura: &str, bloques: Option<u64>, compartidas: Option<u64>| {
            primera_capa_compartida(&MetadatosModelo {
                arquitectura: Some(arquitectura.into()),
                numero_capas: bloques,
                capas_con_cache_compartida: compartidas,
                ..MetadatosModelo::default()
            })
        };
        assert_eq!(con("gemma3n", Some(35), Some(15)), Some(20));
        assert_eq!(con("gemma3n", None, None), Some(20));
        assert_eq!(con("gemma4", Some(42), Some(18)), Some(24));
        assert_eq!(con("gemma4", Some(42), None), Some(42));
        assert_eq!(con("gemma4", None, Some(18)), None);
        assert_eq!(con("gemma3", Some(34), Some(18)), None);
    }

    /// La regla recurrente de cada arquitectura, escrita aparte de la tabla desde la fuente de
    /// b13368: qué capas y qué fórmula.
    #[test]
    fn cada_arquitectura_recurrente_tiene_su_regla() {
        let filas = [
            ("mamba", Todas, SIN_GRUPOS),
            ("mamba2", Todas, CON_GRUPOS),
            ("rwkv6", Todas, Rwkv),
            ("rwkv6qwen2", Todas, Rwkv),
            ("rwkv7", Todas, Rwkv),
            ("arwkv7", Todas, Rwkv),
            ("jamba", SinCabezasKv, SIN_GRUPOS),
            ("granitehybrid", SinCabezasKv, CON_GRUPOS),
            ("plamo2", SinCabezasKv, CON_GRUPOS),
            ("lfm2", SinCabezasKv, ConvolucionCorta),
            ("lfm2moe", SinCabezasKv, ConvolucionCorta),
            ("lfm3", SinCabezasKv, ConvolucionCorta),
            ("nemotron_h", SinCabezasKv, CON_GRUPOS),
            ("nemotron_h_moe", SinCabezasKv, CON_GRUPOS),
            ("qwen3next", PorListaOIntervalo, CON_GRUPOS),
            ("qwen35", PorListaOIntervalo, CON_GRUPOS),
            ("qwen35moe", PorListaOIntervalo, CON_GRUPOS),
            ("qwen4exp", PorListaOIntervalo, CON_GRUPOS),
            ("clover_moe", PorListaOIntervalo, CON_GRUPOS),
            ("zonos3", PorListaOIntervalo, CON_GRUPOS),
            ("minimax-01", PorListaOIntervalo, AtencionLineal),
            ("falcon-h1", TodasConAtencion, CON_GRUPOS),
        ];
        assert_eq!(filas.len(), REGLAS_RECURRENTES.len());
        for (arquitectura, seleccion, formula) in filas {
            let regla = regla_recurrente(Some(arquitectura)).unwrap();
            assert_eq!(
                (regla.seleccion, regla.formula, regla.con_ple_e_indexador),
                (seleccion, formula, arquitectura == "qwen4exp"),
                "{arquitectura}"
            );
        }
        for sin_capas_recurrentes in ["llama", "gemma3", "deepseek2", "kimi-linear"] {
            assert_eq!(regla_recurrente(Some(sin_capas_recurrentes)), None);
        }
        assert_eq!(regla_recurrente(None), None);
    }

    /// Las arquitecturas para las que llama.cpp no crea memoria, una a una; lfm2 y lfm3 solo con
    /// su condición, y las demás sí la tienen.
    #[test]
    fn solo_las_arquitecturas_sin_memoria_no_la_reservan() {
        let sin = [
            "bert",
            "jina-bert-v2",
            "jina-bert-v3",
            "nomic-bert",
            "nomic-bert-moe",
            "neo-bert",
            "eurobert",
            "wavtokenizer-dec",
            "modern-bert",
            "gemma-embedding",
            "gemma-embedding2",
            "dream",
            "llada",
            "llada-moe",
            "rnd1",
            "clef",
            "clef-omni",
            "clef2",
            "kokoro",
            "tiny-voca",
        ];
        assert_eq!(sin.len(), SIN_MEMORIA.len());
        let metadatos =
            |arquitectura: &str, causal: Option<bool>, decision: Option<u64>| MetadatosModelo {
                arquitectura: Some(arquitectura.into()),
                atencion_causal: causal,
                capas_de_decision: decision,
                ..MetadatosModelo::default()
            };
        for arquitectura in sin {
            assert!(
                sin_memoria(&metadatos(arquitectura, None, None)),
                "{arquitectura}"
            );
        }
        for con in ["llama", "gemma3", "qwen4exp", "moshi", "bert-x"] {
            assert!(!sin_memoria(&metadatos(con, Some(false), Some(2))), "{con}");
        }
        assert!(!sin_memoria(&MetadatosModelo::default()));

        assert!(sin_memoria(&metadatos("lfm2", Some(false), Some(2))));
        assert!(sin_memoria(&metadatos("lfm2", Some(false), Some(1))));
        assert!(!sin_memoria(&metadatos("lfm2", Some(false), Some(0))));
        assert!(!sin_memoria(&metadatos("lfm2", Some(false), None)));
        assert!(!sin_memoria(&metadatos("lfm2", None, Some(2))));
        assert!(!sin_memoria(&metadatos("lfm2", Some(true), Some(2))));
        assert!(sin_memoria(&metadatos("lfm3", Some(false), None)));
        assert!(!sin_memoria(&metadatos("lfm3", Some(true), None)));
        assert!(!sin_memoria(&metadatos("lfm3", None, None)));
    }

    /// Las arquitecturas sin calcular y las de más, una a una; las demás, exactas.
    #[test]
    fn el_trato_de_cada_arquitectura_es_el_suyo() {
        let sin_calcular = [
            "minimax-m3",
            "glm-dsa",
            "deepseek32",
            "mistral-large4",
            "hy_v4",
            "glm5-next",
            "dots3note",
            "hy_v4_flash",
            "deepseek41",
            "deepseek4",
            "dflash",
            "gemma4-assistant",
            "kimi-linear",
            "bailingmoe3",
            "kimi-k3",
            "kimi-k31",
            "raon1",
            "inkling2",
            "inkling2_loop",
            "zaya1",
            "metis16",
            "hrm_text",
            "nanbeige",
            "graniteswitch",
        ];
        assert_eq!(sin_calcular.len(), MEMORIA_SIN_CALCULAR.len());
        for arquitectura in sin_calcular {
            assert_eq!(
                trato_de_la_memoria(Some(arquitectura)),
                TratoDeLaMemoria::SinCalcular,
                "{arquitectura}"
            );
        }
        for arquitectura in ["nemotron_h", "nemotron_h_moe"] {
            assert_eq!(
                trato_de_la_memoria(Some(arquitectura)),
                TratoDeLaMemoria::DeMas,
                "{arquitectura}"
            );
        }
        for arquitectura in [
            "llama",
            "gemma3",
            "deepseek2",
            "mistral4",
            "qwen4exp",
            "mamba",
        ] {
            assert_eq!(
                trato_de_la_memoria(Some(arquitectura)),
                TratoDeLaMemoria::Exacto,
                "{arquitectura}"
            );
        }
        assert_eq!(trato_de_la_memoria(None), TratoDeLaMemoria::Exacto);
    }
}
