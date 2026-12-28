//! Motor de pruebas: devuelve un guion fijo. Permite comprobar el protocolo y el arnés enteros sin
//! GPU, sin red y en milisegundos.

use super::proceso::EstadoServidor;
use super::{Consumo, Mensaje, Motor, Rechazo, Respuesta};
use crate::error::{Error, Resultado};
use std::collections::VecDeque;

pub struct MotorDoble {
    guion: VecDeque<Resultado<Respuesta>>,
    ultima: Vec<Mensaje>,
    salud: VecDeque<EstadoServidor>,
    salud_por_defecto: EstadoServidor,
    consumos: VecDeque<Option<Consumo>>,
    ultimo_consumo: Option<Consumo>,
    /// Lo que devuelve `contar_tokens`: por defecto `None`, un motor que no sabe contar.
    cuenta: Option<u32>,
    /// Si `contar_tokens` falla, como un servidor sin las rutas de la cuenta.
    cuenta_falla: bool,
    /// El rechazo HTTP que dice haber recibido cada respuesta fallida del guion.
    rechazo: Option<Rechazo>,
    ultimo_rechazo: Option<Rechazo>,
    /// Si dice que sigue escuchando aunque no esté disponible.
    escuchando: bool,
}

impl MotorDoble {
    pub fn con_guion(respuestas: Vec<Respuesta>) -> Self {
        Self {
            guion: respuestas.into_iter().map(Ok).collect(),
            ultima: Vec::new(),
            salud: VecDeque::new(),
            salud_por_defecto: EstadoServidor::Listo,
            consumos: VecDeque::new(),
            ultimo_consumo: None,
            cuenta: None,
            cuenta_falla: false,
            rechazo: None,
            ultimo_rechazo: None,
            escuchando: false,
        }
    }

    /// Permite especificar un guion con fallos (errores) intercalados o simulados.
    pub fn con_fallos(respuestas: Vec<Resultado<Respuesta>>) -> Self {
        Self {
            guion: respuestas.into(),
            ultima: Vec::new(),
            salud: VecDeque::new(),
            salud_por_defecto: EstadoServidor::Listo,
            consumos: VecDeque::new(),
            ultimo_consumo: None,
            cuenta: None,
            cuenta_falla: false,
            rechazo: None,
            ultimo_rechazo: None,
            escuchando: false,
        }
    }

    /// Fija la secuencia de respuestas de salud que devolverá `comprobar_salud`.
    pub fn con_salud(mut self, estados: Vec<EstadoServidor>) -> Self {
        self.salud = estados.into();
        self
    }

    /// Fija el estado de salud constante por defecto.
    pub fn con_salud_fija(mut self, estado: EstadoServidor) -> Self {
        self.salud_por_defecto = estado;
        self
    }

    /// Hace que siga escuchando en su puerto aunque su salud diga que no está disponible.
    pub fn sin_cerrarse(mut self) -> Self {
        self.escuchando = true;
        self
    }

    /// Fija el consumo que se da por cada respuesta, en orden. Agotada la lista, `None`.
    pub fn con_consumos(mut self, consumos: Vec<Option<Consumo>>) -> Self {
        self.consumos = consumos.into();
        self
    }

    /// Fija los tokens que dice ocupar cualquier conversación.
    pub fn con_cuenta(mut self, tokens: u32) -> Self {
        self.cuenta = Some(tokens);
        self
    }

    /// Hace que `contar_tokens` falle siempre.
    pub fn con_cuenta_fallida(mut self) -> Self {
        self.cuenta_falla = true;
        self
    }

    /// Hace que cada respuesta fallida del guion venga con este rechazo HTTP, como las de un
    /// `llama-server` que contesta con un código de error.
    pub fn con_rechazo(mut self, rechazo: Rechazo) -> Self {
        self.rechazo = Some(rechazo);
        self
    }

    /// La última conversación que recibió, para comprobar qué se le enseñó al modelo.
    pub fn ultima_conversacion(&self) -> &[Mensaje] {
        &self.ultima
    }
}

impl Motor for MotorDoble {
    fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
        self.ultima = conversacion.to_vec();
        self.ultimo_consumo = self.consumos.pop_front().flatten();
        let respuesta = self.guion.pop_front().unwrap_or_else(|| {
            Err(Error::MotorSinRespuesta(
                "el guion del motor doble se agotó".to_string(),
            ))
        });
        self.ultimo_rechazo = if respuesta.is_err() {
            self.rechazo
        } else {
            None
        };
        respuesta
    }

    fn comprobar_salud(&mut self) -> EstadoServidor {
        self.salud.pop_front().unwrap_or(self.salud_por_defecto)
    }

    fn sigue_escuchando(&mut self) -> bool {
        self.escuchando
    }

    fn contar_tokens(
        &mut self,
        _conversacion: &[Mensaje],
        _: &crate::motor::Vigilancia,
    ) -> Resultado<Option<u32>> {
        if self.cuenta_falla {
            return Err(Error::MotorSinRespuesta(
                "el motor doble no sabe contar".to_string(),
            ));
        }
        Ok(self.cuenta)
    }

    fn ultimo_consumo(&self) -> Option<Consumo> {
        self.ultimo_consumo
    }

    fn ultimo_rechazo(&self) -> Option<Rechazo> {
        self.ultimo_rechazo
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::{Papel, SolicitudHerramienta};

    #[test]
    fn devuelve_el_guion_en_orden() {
        let mut motor = MotorDoble::con_guion(vec![
            Respuesta::Herramienta(SolicitudHerramienta {
                nombre: "leer_fichero".to_string(),
                argumentos: serde_json::json!({ "ruta": "src/main.rs" }),
            }),
            Respuesta::Texto("He leído el fichero.".to_string()),
        ]);
        let conversacion = vec![Mensaje {
            papel: Papel::Usuario,
            contenido: "Lee src/main.rs".to_string(),
            llamada: None,
        }];

        let primera = motor.responder(&conversacion).unwrap();
        let segunda = motor.responder(&conversacion).unwrap();

        assert!(matches!(primera, Respuesta::Herramienta(ref s) if s.nombre == "leer_fichero"));
        assert!(matches!(segunda, Respuesta::Texto(ref t) if t.contains("He leído")));
    }

    #[test]
    fn el_consumo_fijado_se_da_respuesta_a_respuesta() {
        let gasto = Consumo {
            tokens_generados: Some(5),
            ..Consumo::default()
        };
        let mut motor = MotorDoble::con_guion(vec![
            Respuesta::Texto("uno".to_string()),
            Respuesta::Texto("dos".to_string()),
        ])
        .con_consumos(vec![Some(gasto)]);

        assert_eq!(motor.ultimo_consumo(), None);
        motor.responder(&[]).unwrap();
        assert_eq!(motor.ultimo_consumo(), Some(gasto));
        motor.responder(&[]).unwrap();
        assert_eq!(motor.ultimo_consumo(), None);
    }

    #[test]
    fn un_guion_agotado_es_un_error_y_no_un_panico() {
        let mut motor = MotorDoble::con_guion(vec![]);

        let fallo = motor.responder(&[]).unwrap_err();

        assert!(matches!(fallo, crate::error::Error::MotorSinRespuesta(_)));
    }

    #[test]
    fn recuerda_la_ultima_conversacion_recibida() {
        let mut motor = MotorDoble::con_guion(vec![Respuesta::Texto("ok".to_string())]);

        motor
            .responder(&[Mensaje {
                papel: Papel::Sistema,
                contenido: "normas de la casa".to_string(),
                llamada: None,
            }])
            .unwrap();

        assert!(motor.ultima_conversacion()[0].contenido.contains("normas"));
    }

    #[test]
    fn un_guion_con_fallos_devuelve_errores_intercalados() {
        let mut motor = MotorDoble::con_fallos(vec![
            Err(Error::MotorSinRespuesta("fallo transitorio".into())),
            Ok(Respuesta::Texto("recuperado".into())),
        ]);

        let fallo = motor.responder(&[]).unwrap_err();
        assert!(matches!(fallo, Error::MotorSinRespuesta(ref m) if m.contains("transitorio")));

        let exito = motor.responder(&[]).unwrap();
        assert!(matches!(exito, Respuesta::Texto(ref t) if t == "recuperado"));
    }

    #[test]
    fn comprobar_salud_sigue_la_secuencia_y_usa_defecto() {
        let mut motor = MotorDoble::con_guion(vec![])
            .con_salud(vec![EstadoServidor::Listo, EstadoServidor::Cargando])
            .con_salud_fija(EstadoServidor::NoDisponible);

        assert_eq!(motor.comprobar_salud(), EstadoServidor::Listo);
        assert_eq!(motor.comprobar_salud(), EstadoServidor::Cargando);
        assert_eq!(motor.comprobar_salud(), EstadoServidor::NoDisponible);
        assert_eq!(motor.comprobar_salud(), EstadoServidor::NoDisponible);
    }
}
