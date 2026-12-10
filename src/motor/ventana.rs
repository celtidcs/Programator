//! Cómo reparte `llama-server` la ventana de contexto entre las conversaciones en paralelo. La usan
//! el cálculo de la caché, que reserva esas celdas, y la comprobación del motor, que mira que el
//! motor diga la misma ventana.

/// Múltiplo al que llama.cpp redondea hacia arriba el contexto y el de cada secuencia
/// (`llama_context`, https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-context.cpp#L395-L411).
pub const RELLENO_DE_LA_VENTANA: u64 = 256;

/// Las celdas de la ventana de cada conversación: llama.cpp redondea el contexto a
/// [`RELLENO_DE_LA_VENTANA`], lo divide entre las conversaciones y redondea otra vez lo de cada
/// una. Cero conversaciones cuentan como una. `None` si desborda.
pub fn ventana_de_cada_conversacion(contexto: u64, conversaciones: u64) -> Option<u64> {
    let redondeado = contexto.checked_next_multiple_of(RELLENO_DE_LA_VENTANA)?;
    (redondeado / conversaciones.max(1)).checked_next_multiple_of(RELLENO_DE_LA_VENTANA)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// llama.cpp redondea el contexto a 256 y la ventana de cada conversación otra vez a 256.
    #[test]
    fn la_ventana_de_cada_conversacion_se_redondea_a_256() {
        assert_eq!(ventana_de_cada_conversacion(32_768, 2), Some(16_384));
        assert_eq!(ventana_de_cada_conversacion(1_000, 2), Some(512));
        // 1 024 entre 3 son 341, que se redondea a 512.
        assert_eq!(ventana_de_cada_conversacion(1_000, 3), Some(512));
        assert_eq!(ventana_de_cada_conversacion(1_000, 1), Some(1_024));
        // El contexto se redondea antes de repartirlo: 513 pasa a 768, y 768 entre 2 son 384, que
        // se redondea a 512. Repartiendo 513 sin redondear, cada una tendría 256.
        assert_eq!(ventana_de_cada_conversacion(513, 2), Some(512));
        // 2 000 pasa a 2 048; entre 3, 682, que se redondea a 768.
        assert_eq!(ventana_de_cada_conversacion(2_000, 3), Some(768));
        assert_eq!(ventana_de_cada_conversacion(4_096, 0), Some(4_096));
        assert_eq!(ventana_de_cada_conversacion(u64::MAX, 1), None);
    }
}
