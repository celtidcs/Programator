//! Si se baja un fichero que el motor instalado no carga: quién puede decir que sí y qué se hace.
//!
//! La decisión es pura: recibe lo que no carga y quién decide, y dice si se pregunta o se niega.
//! La pregunta y la lectura de la respuesta las hace quien llama (la orden de la terminal), y aquí
//! solo se dice si lo que contestó es un sí.

use super::mensajes;
use super::motor_del_equipo::NoLoCarga;

/// Las respuestas que cuentan como un sí explícito, sin distinguir mayúsculas ni los espacios de
/// los lados. Cualquier otra, también la vacía, es un no: bajar decenas de gigabytes que el motor
/// no carga solo se hace si la persona lo pide.
const RESPUESTAS_QUE_SON_UN_SI: [&str; 3] = ["sí", "si", "s"];

/// Quién decide si se baja un fichero que el motor instalado no carga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuienDecide {
    /// Una persona en una terminal: se le pregunta.
    Persona,
    /// La entrada no es una terminal: nadie puede contestar.
    Nadie,
    /// La revisión autónoma: no baja nada que el motor no cargue.
    LaRevision,
}

/// Qué se hace con un fichero que el motor instalado no carga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnteLoQueNoCarga {
    /// Se pregunta a la persona con este texto, y solo se sigue con un sí.
    Preguntar(String),
    /// No se baja, por este motivo.
    Negarse(String),
}

/// Lo que se hace con `fichero`, que el motor instalado no carga, según quién decide.
pub fn ante_lo_que_no_carga(
    fichero: &str,
    no_carga: &NoLoCarga,
    quien: QuienDecide,
) -> AnteLoQueNoCarga {
    let aviso = &no_carga.aviso;
    match quien {
        QuienDecide::Persona => {
            AnteLoQueNoCarga::Preguntar(mensajes::pregunta_antes_de_bajar(fichero, aviso))
        }
        QuienDecide::Nadie => {
            AnteLoQueNoCarga::Negarse(mensajes::no_se_baja_sin_terminal(fichero, aviso))
        }
        QuienDecide::LaRevision => {
            AnteLoQueNoCarga::Negarse(mensajes::la_revision_no_lo_baja(fichero, aviso))
        }
    }
}

/// Si `respuesta` es un sí explícito.
pub fn es_un_si(respuesta: &str) -> bool {
    let respuesta = respuesta.trim().to_lowercase();
    RESPUESTAS_QUE_SON_UN_SI.contains(&respuesta.as_str())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::motor_del_equipo::pruebas_apoyo::motor_b1;

    fn no_carga() -> NoLoCarga {
        motor_b1()
            .lo_que_no_carga(Some("qwen4exp"), Some("qwen4"))
            .unwrap()
    }

    #[test]
    fn a_una_persona_se_le_pregunta_con_lo_que_falta() {
        let AnteLoQueNoCarga::Preguntar(pregunta) =
            ante_lo_que_no_carga("q.gguf", &no_carga(), QuienDecide::Persona)
        else {
            panic!("a una persona se le pregunta");
        };
        for parte in ["«q.gguf»", "«qwen4»", "la b2", "«sí»"] {
            assert!(pregunta.contains(parte), "{parte}: {pregunta}");
        }
    }

    #[test]
    fn sin_terminal_se_niega_y_dice_que_hacer() {
        let AnteLoQueNoCarga::Negarse(motivo) =
            ante_lo_que_no_carga("q.gguf", &no_carga(), QuienDecide::Nadie)
        else {
            panic!("sin terminal no se pregunta");
        };
        for parte in [
            "«q.gguf»",
            "«qwen4»",
            "no es una terminal",
            "desde una terminal",
        ] {
            assert!(motivo.contains(parte), "{parte}: {motivo}");
        }
    }

    #[test]
    fn la_revision_no_lo_baja_y_lo_anota_como_no_evaluado() {
        let AnteLoQueNoCarga::Negarse(motivo) =
            ante_lo_que_no_carga("q.gguf", &no_carga(), QuienDecide::LaRevision)
        else {
            panic!("la revisión no pregunta");
        };
        assert!(motivo.contains("no evaluado"), "{motivo}");
        assert!(motivo.contains("«qwen4»"), "{motivo}");
    }

    #[test]
    fn solo_un_si_explicito_es_un_si() {
        for si in ["sí", "Sí", " si\n", "S", "SÍ"] {
            assert!(es_un_si(si), "{si:?}");
        }
        for no in ["", "\n", "no", "n", "sip", "yes", "sí, pero no", "s í"] {
            assert!(!es_un_si(no), "{no:?}");
        }
    }
}
