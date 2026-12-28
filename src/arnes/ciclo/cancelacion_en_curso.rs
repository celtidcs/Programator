//! Si alguien ha cancelado el encargo que se está atendiendo.
//!
//! Una llamada al motor puede durar minutos, así que se pregunta en dos sitios: antes de cada
//! llamada, en el mismo punto que el plazo ([`super::Plazo`]), y durante ella. Durante la llamada
//! pregunta el motor, cada `[ciclo] mirar_cancelacion_cada_ms`, por la vigilancia que le pasa el
//! ciclo (`motor::Vigilancia`); si alguien canceló, o venció el plazo, corta la respuesta en curso
//! (`motor::escucha`). Quien atiende el encargo pone aquí la comprobación (en producción, releer
//! el buzón de quien lo encargó); el ciclo y el motor solo preguntan. Es una función, y no la
//! lectura del canal directamente, para que las pruebas digan cuándo llega la cancelación.

use std::sync::Arc;

/// La pregunta que el ciclo hace antes de cada llamada al motor.
#[derive(Clone)]
pub struct CancelacionEnCurso {
    pedida_por: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

impl CancelacionEnCurso {
    /// Una comprobación que devuelve quién canceló el encargo, si alguien lo hizo.
    pub fn con(pedida_por: impl Fn() -> Option<String> + Send + Sync + 'static) -> Self {
        Self {
            pedida_por: Arc::new(pedida_por),
        }
    }

    /// Quién ha pedido cancelar el encargo, si alguien lo ha pedido ya.
    pub fn pedida_por(&self) -> Option<String> {
        (self.pedida_por)()
    }
}

impl std::fmt::Debug for CancelacionEnCurso {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CancelacionEnCurso").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn devuelve_lo_que_diga_la_comprobacion() {
        assert_eq!(CancelacionEnCurso::con(|| None).pedida_por(), None);
        assert_eq!(
            CancelacionEnCurso::con(|| Some("Claude 1".to_string())).pedida_por(),
            Some("Claude 1".to_string())
        );
    }
}
