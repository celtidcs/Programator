//! El estado de las capas recurrentes: lo que llama.cpp b13368 reserva por cada una en
//! `llama_memory_recurrent`, dos tensores `r` y `s` en f32 de `n_embd_r()` y `n_embd_s()` por
//! `max(1, n_seq_max)` filas, más la fila de historia PLE donde la haya
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-memory-recurrent.cpp#L107-L148).
//! Programator arranca sin borrador, así que no hay filas de más para retroceder (`n_rs_seq = 0`,
//! https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-context.cpp#L192-L200).

use super::arquitecturas::{FormulaDelEstado, ReglaRecurrente};
use crate::motor::gguf::{MetadatosModelo, PorCapa};
use crate::motor::mensajes;

/// Bytes de cada valor del estado: `r` y `s` son f32
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L3450-L3451 y, en los
/// modelos híbridos, #L3526-L3527, #L3546-L3547 y #L3567-L3568).
const BYTES_DEL_ESTADO: u64 = 4;

/// `token_shift_count` cuando el GGUF de RWKV no lo dice
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.h#L163).
const DESPLAZAMIENTOS_DE_TOKEN_POR_DEFECTO: u64 = 2;

/// El estado que reserva cada capa recurrente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EstadoRecurrente {
    /// Bytes de `r` y `s` de una capa, con todas sus filas.
    por_capa: u64,
    /// Bytes de la fila PLE de una capa PLE, con todas sus filas.
    ple: u64,
    capas_ple: Vec<u64>,
}

impl EstadoRecurrente {
    /// Los bytes de estado de la capa `capa`, que es recurrente.
    pub(super) fn de_la_capa(&self, capa: usize) -> Option<u64> {
        let es_ple = self.capas_ple.contains(&(capa as u64));
        if es_ple {
            self.por_capa.checked_add(self.ple)
        } else {
            Some(self.por_capa)
        }
    }
}

/// El estado de las capas recurrentes de un modelo con la regla `regla` y `secuencias`
/// conversaciones. `Err` nombra la clave que le falta a la cabecera, si falta una que llama.cpp
/// exige.
pub(super) fn estado_recurrente(
    metadatos: &MetadatosModelo,
    regla: &ReglaRecurrente,
    secuencias: u64,
) -> Result<EstadoRecurrente, String> {
    let desbordado = || mensajes::CACHE_DESBORDADA.to_string();
    let (r, s) = dimensiones_del_estado(metadatos, regla.formula)?;
    let filas = secuencias
        .max(1)
        .checked_mul(BYTES_DEL_ESTADO)
        .ok_or_else(desbordado)?;
    let por_capa = r
        .checked_add(s)
        .and_then(|valores| valores.checked_mul(filas))
        .ok_or_else(desbordado)?;
    let (ple, capas_ple) = if regla.con_ple_e_indexador {
        let ple = historia_ple(metadatos)
            .and_then(|valores| valores.checked_mul(filas))
            .ok_or_else(desbordado)?;
        (
            ple,
            metadatos.recurrente.capas_ple.clone().unwrap_or_default(),
        )
    } else {
        (0, Vec::new())
    };
    Ok(EstadoRecurrente {
        por_capa,
        ple,
        capas_ple,
    })
}

/// `n_embd_r()` y `n_embd_s()` de la fórmula, en valores por fila
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.cpp#L208-L273).
fn dimensiones_del_estado(
    metadatos: &MetadatosModelo,
    formula: FormulaDelEstado,
) -> Result<(u64, u64), String> {
    let claves = &metadatos.recurrente;
    let desbordado = || mensajes::CACHE_DESBORDADA.to_string();
    let embedding = || exigida(metadatos.longitud_embedding, "embedding_length");
    match formula {
        FormulaDelEstado::EspacioDeEstados { con_grupos } => {
            let convolucion = exigida(claves.nucleo_de_convolucion, "ssm.conv_kernel")?;
            let interna = exigida(claves.dimension_interna, "ssm.inner_size")?;
            let estado = exigida(claves.dimension_del_estado, "ssm.state_size")?;
            let grupos = if con_grupos {
                exigida(claves.grupos, "ssm.group_count")?
            } else {
                0
            };
            let canales = grupos
                .checked_mul(2)
                .and_then(|g| g.checked_mul(estado))
                .and_then(|g| g.checked_add(interna));
            let r = canales.and_then(|canales| canales.checked_mul(convolucion.saturating_sub(1)));
            let s = estado.checked_mul(interna);
            r.zip(s).ok_or_else(desbordado)
        }
        FormulaDelEstado::Rwkv => {
            let embedding = embedding()?;
            let cabeza = exigida(claves.cabeza_wkv, "wkv.head_size")?;
            let desplazamientos = claves
                .desplazamientos_de_token
                .unwrap_or(DESPLAZAMIENTOS_DE_TOKEN_POR_DEFECTO);
            desplazamientos
                .checked_mul(embedding)
                .zip(embedding.checked_mul(cabeza))
                .ok_or_else(desbordado)
        }
        FormulaDelEstado::ConvolucionCorta => {
            let embedding = embedding()?;
            let cache = exigida(claves.cache_de_convolucion_corta, "shortconv.l_cache")?;
            let r = embedding
                .checked_mul(cache.saturating_sub(1))
                .ok_or_else(desbordado)?;
            Ok((r, 0))
        }
        FormulaDelEstado::AtencionLineal => {
            let cabezas = exigida(metadatos.cabezas_atencion, "attention.head_count")?;
            let cabeza = match metadatos.longitud_clave {
                Some(cabeza) => cabeza,
                None => embedding()?.checked_div(cabezas).ok_or_else(desbordado)?,
            };
            let s = cabeza
                .checked_mul(cabeza)
                .and_then(|cuadrado| cuadrado.checked_mul(cabezas))
                .ok_or_else(desbordado)?;
            Ok((0, s))
        }
    }
}

/// `ple_conv_state()`: `(ple.conv_kernel - 1)·ple.ngram_size·hyper_connection.count·n_embd`, o
/// nada si el modelo no tiene PLE (`ple_n_heads = (ngram_size - 1)·heads_per_ngram` es cero)
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-hparams.cpp#L283-L290 y
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen4exp.cpp#L123-L127). `None` si
/// desborda.
fn historia_ple(metadatos: &MetadatosModelo) -> Option<u64> {
    let claves = &metadatos.recurrente;
    let ngrama = claves.ngrama_ple.unwrap_or(0);
    let cabezas = ngrama
        .saturating_sub(1)
        .checked_mul(claves.cabezas_por_ngrama_ple.unwrap_or(0))?;
    let nucleo = claves.nucleo_ple.unwrap_or(0);
    if cabezas == 0 || nucleo == 0 {
        return Some(0);
    }
    (nucleo - 1)
        .checked_mul(ngrama)?
        .checked_mul(claves.hiperconexiones.unwrap_or(0))?
        .checked_mul(metadatos.longitud_embedding.unwrap_or(0))
}

/// Las filas de la caché del indexador de qwen4exp: la clave cruda y la comprimida si alguna capa
/// comprime (`indexer_kpool_row`), una si no
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/models/qwen4exp.cpp#L64-L82 y
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-memory-hybrid-idx.cpp#L53-L56).
const FILAS_DEL_INDEXADOR_QUE_COMPRIME: u64 = 2;

/// Los valores por celda de la caché del indexador: una cabeza de `attention.indexer.key_length`
/// por sus filas, solo claves. `None` sin indexador.
pub(super) fn claves_del_indexador(metadatos: &MetadatosModelo) -> Option<u64> {
    let claves = &metadatos.recurrente;
    let cabeza = claves.clave_del_indexador.filter(|cabeza| *cabeza > 0)?;
    let comprime = match &claves.ratios_de_compresion {
        Some(PorCapa::Todas(ratio)) => *ratio > 0,
        Some(PorCapa::Cada(ratios)) => ratios.iter().any(|ratio| *ratio > 0),
        None => false,
    };
    let filas = if comprime {
        FILAS_DEL_INDEXADOR_QUE_COMPRIME
    } else {
        1
    };
    cabeza.checked_mul(filas)
}

/// La clave exigida, o el texto que dice que falta.
fn exigida(valor: Option<u64>, clave: &str) -> Result<u64, String> {
    valor.ok_or_else(|| mensajes::falta_en_la_cabecera(clave))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::encaje::arquitecturas::regla_recurrente;
    use crate::motor::gguf::ClavesRecurrentes;

    fn regla(arquitectura: &str) -> &'static ReglaRecurrente {
        regla_recurrente(Some(arquitectura)).unwrap()
    }

    /// Las claves de la cabecera de Qwen4-35B-A3B.
    fn claves_de_qwen4() -> MetadatosModelo {
        MetadatosModelo {
            arquitectura: Some("qwen4exp".into()),
            longitud_embedding: Some(2_048),
            recurrente: ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(4_096),
                dimension_del_estado: Some(128),
                grupos: Some(16),
                clave_del_indexador: Some(128),
                ratios_de_compresion: Some(PorCapa::Cada(vec![0, 0, 0, 4])),
                capas_ple: Some(vec![1]),
                ngrama_ple: Some(3),
                cabezas_por_ngrama_ple: Some(8),
                nucleo_ple: Some(4),
                hiperconexiones: Some(4),
                ..ClavesRecurrentes::default()
            },
            ..MetadatosModelo::default()
        }
    }

    /// Qwen4: `r` = 3·(4 096 + 2·16·128) = 24 576 y `s` = 128·4 096 = 524 288 valores, en f32:
    /// 2 195 456 bytes por conversación; la capa PLE suma 3·3·4·2 048 = 73 728 valores.
    #[test]
    fn el_estado_de_qwen4_es_el_de_llama_cpp() {
        let estado = estado_recurrente(&claves_de_qwen4(), regla("qwen4exp"), 1).unwrap();
        assert_eq!(estado.de_la_capa(0), Some(2_195_456));
        assert_eq!(estado.de_la_capa(1), Some(2_195_456 + 294_912));
        let con_cuatro = estado_recurrente(&claves_de_qwen4(), regla("qwen4exp"), 4).unwrap();
        assert_eq!(con_cuatro.de_la_capa(2), Some(4 * 2_195_456));
        assert_eq!(con_cuatro.de_la_capa(1), Some(4 * (2_195_456 + 294_912)));
        let ninguna = estado_recurrente(&claves_de_qwen4(), regla("qwen4exp"), 0).unwrap();
        assert_eq!(ninguna.de_la_capa(0), Some(2_195_456), "al menos una fila");
    }

    /// Sin PLE (ngrama 1, cero cabezas, o sin núcleo) no hay fila PLE, y solo qwen4exp la tiene.
    #[test]
    fn sin_ple_no_hay_fila_ple() {
        let cambios: [fn(&mut ClavesRecurrentes); 3] = [
            |c| c.ngrama_ple = Some(1),
            |c| c.cabezas_por_ngrama_ple = None,
            |c| c.nucleo_ple = Some(0),
        ];
        for cambio in cambios {
            let mut metadatos = claves_de_qwen4();
            cambio(&mut metadatos.recurrente);
            let estado = estado_recurrente(&metadatos, regla("qwen4exp"), 1).unwrap();
            assert_eq!(estado.de_la_capa(1), Some(2_195_456));
        }
        let metadatos = MetadatosModelo {
            arquitectura: Some("qwen35".into()),
            ..claves_de_qwen4()
        };
        let estado = estado_recurrente(&metadatos, regla("qwen35"), 1).unwrap();
        assert_eq!(estado.de_la_capa(1), Some(2_195_456));
    }

    /// Mamba no lee `ssm.group_count`: sus grupos no cuentan aunque el fichero los traiga.
    #[test]
    fn mamba_no_cuenta_grupos_y_mamba2_si() {
        let metadatos = claves_de_qwen4();
        let mamba = estado_recurrente(&metadatos, regla("mamba"), 1).unwrap();
        // r = 3·4 096 = 12 288, s = 524 288.
        assert_eq!(mamba.de_la_capa(0), Some((12_288 + 524_288) * 4));
        let mamba2 = estado_recurrente(&metadatos, regla("mamba2"), 1).unwrap();
        assert_eq!(mamba2.de_la_capa(0), Some(2_195_456));
    }

    /// RWKV: `token_shift_count·n_embd` y `n_embd·head_size`, con 2 desplazamientos por defecto.
    #[test]
    fn el_estado_de_rwkv_sale_de_su_cabeza() {
        let mut metadatos = MetadatosModelo {
            longitud_embedding: Some(2_048),
            recurrente: ClavesRecurrentes {
                cabeza_wkv: Some(64),
                ..ClavesRecurrentes::default()
            },
            ..MetadatosModelo::default()
        };
        let estado = estado_recurrente(&metadatos, regla("rwkv6"), 1).unwrap();
        assert_eq!(estado.de_la_capa(0), Some((2 * 2_048 + 2_048 * 64) * 4));
        metadatos.recurrente.desplazamientos_de_token = Some(1);
        let estado = estado_recurrente(&metadatos, regla("rwkv7"), 1).unwrap();
        assert_eq!(estado.de_la_capa(0), Some((2_048 + 2_048 * 64) * 4));
    }

    /// Convolución corta: `n_embd·(l_cache - 1)` y nada de `s`.
    #[test]
    fn el_estado_de_lfm2_es_su_convolucion() {
        let metadatos = MetadatosModelo {
            longitud_embedding: Some(1_024),
            recurrente: ClavesRecurrentes {
                cache_de_convolucion_corta: Some(3),
                dimension_interna: Some(4_096),
                dimension_del_estado: Some(128),
                ..ClavesRecurrentes::default()
            },
            ..MetadatosModelo::default()
        };
        let estado = estado_recurrente(&metadatos, regla("lfm2"), 2).unwrap();
        assert_eq!(estado.de_la_capa(0), Some(1_024 * 2 * 4 * 2));
    }

    /// MiniMax-01: `n_head·cabeza²` con la cabeza de las claves, o `n_embd / n_head`.
    #[test]
    fn el_estado_de_minimax_01_es_su_atencion_lineal() {
        let mut metadatos = MetadatosModelo {
            longitud_embedding: Some(6_144),
            cabezas_atencion: Some(64),
            longitud_clave: Some(128),
            recurrente: ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                ..ClavesRecurrentes::default()
            },
            ..MetadatosModelo::default()
        };
        let regla = regla("minimax-01");
        let estado = estado_recurrente(&metadatos, regla, 1).unwrap();
        assert_eq!(estado.de_la_capa(0), Some(128 * 128 * 64 * 4));
        metadatos.longitud_clave = None;
        let estado = estado_recurrente(&metadatos, regla, 1).unwrap();
        assert_eq!(estado.de_la_capa(0), Some(96 * 96 * 64 * 4));
    }

    /// Una clave que llama.cpp exige y falta se nombra.
    #[test]
    fn la_clave_que_falta_se_nombra() {
        let mut metadatos = claves_de_qwen4();
        metadatos.recurrente.grupos = None;
        assert_eq!(
            estado_recurrente(&metadatos, regla("qwen4exp"), 1),
            Err(mensajes::falta_en_la_cabecera("ssm.group_count"))
        );
        metadatos.recurrente.dimension_del_estado = None;
        assert_eq!(
            estado_recurrente(&metadatos, regla("mamba"), 1),
            Err(mensajes::falta_en_la_cabecera("ssm.state_size"))
        );
        assert_eq!(
            estado_recurrente(&metadatos, regla("rwkv6"), 1),
            Err(mensajes::falta_en_la_cabecera("wkv.head_size"))
        );
        assert_eq!(
            estado_recurrente(&metadatos, regla("lfm2"), 1),
            Err(mensajes::falta_en_la_cabecera("shortconv.l_cache"))
        );
        assert_eq!(
            estado_recurrente(&metadatos, regla("minimax-01"), 1),
            Err(mensajes::falta_en_la_cabecera("attention.head_count"))
        );
    }

    /// El indexador de Qwen4 guarda dos filas de 128 si alguna capa comprime, y una si ninguna.
    #[test]
    fn el_indexador_guarda_la_clave_cruda_y_la_comprimida() {
        let mut metadatos = claves_de_qwen4();
        assert_eq!(claves_del_indexador(&metadatos), Some(256));
        metadatos.recurrente.ratios_de_compresion = Some(PorCapa::Todas(0));
        assert_eq!(claves_del_indexador(&metadatos), Some(128));
        metadatos.recurrente.ratios_de_compresion = Some(PorCapa::Todas(4));
        assert_eq!(claves_del_indexador(&metadatos), Some(256));
        metadatos.recurrente.ratios_de_compresion = None;
        assert_eq!(claves_del_indexador(&metadatos), Some(128));
        // La fila comprimida existe en cuanto el ratio pasa de 0
        // (`src/llama-memory-hybrid-idx.cpp#L56`), también con el de 1, aunque llama-server
        // rechace luego ese modelo (`src/models/qwen4exp.cpp#L77-L80`): la cuenta no se corta
        // en otra cifra.
        for ratios in [PorCapa::Todas(1), PorCapa::Cada(vec![0, 1])] {
            metadatos.recurrente.ratios_de_compresion = Some(ratios);
            assert_eq!(claves_del_indexador(&metadatos), Some(256));
        }
        metadatos.recurrente.clave_del_indexador = Some(0);
        assert_eq!(claves_del_indexador(&metadatos), None);
    }
}
