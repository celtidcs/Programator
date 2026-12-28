//! El motor listo antes de cada encargo de la fase 1: relanzado si se cayó y libre de lo anterior.
//!
//! **Por qué se espera fuera del encargo.** Al cortar una respuesta, `llama-server` no suelta la
//! tarea hasta acabar el lote que está calculando, que en un equipo sin tarjeta son varios segundos.
//! Si el reloj del encargo siguiente ya corriera, pagaría lo que tardó en soltarse el anterior. Con
//! un motor que se cayó pasa igual: ni relanzarlo ni cargar el modelo es tiempo del encargo.

use std::time::Duration;

use crate::arnes::sesion::EstadoMotor;
use crate::banco::ejecucion::Recogida;
use crate::banco::mensajes;
use crate::error::{Error, Resultado};
use crate::motor::Motor;
use crate::motores::preparar::{esperar_hasta_disponible, LATIDO_DE_CARGA};
use crate::reloj::Reloj;

/// Cuántas veces seguidas puede no arrancar el motor antes de parar la tanda. Una suelta se
/// arregla volviéndolo a lanzar; a la tercera ya no es casualidad.
const ARRANQUES_FALLIDOS_QUE_PARAN: usize = 3;

/// Cuántos encargos seguidos puede tumbar el modelo, cada uno también al repetirlo, antes de parar
/// la tanda: con tantos, los que quedan irían igual y cada uno cuesta dos cargas del modelo.
const ENCARGOS_TUMBADOS_QUE_PARAN: usize = 3;

/// Lo que se lleva del motor de un encargo al siguiente.
pub(super) struct MotorDeLaTanda {
    /// Cuánto se espera como mucho a que cargue o a que suelte lo anterior.
    espera_maxima: Duration,
    /// El encargo anterior lo tumbó: `asegurar` lo dirá una vez, y eso no es un arranque fallido.
    acaba_de_caerse: bool,
    /// Los encargos que lo tumbaron dos veces desde el último que acabó sin caída.
    encargos_tumbados: usize,
}

impl MotorDeLaTanda {
    pub(super) fn nuevo(espera_maxima: Duration) -> Self {
        Self {
            espera_maxima,
            acaba_de_caerse: false,
            encargos_tumbados: 0,
        }
    }

    /// El motor cargado y libre. `asegurar` lo relanza si se cayó: da el fallo una vez y la
    /// llamada siguiente arranca otro. Es un fallo de la tanda que no arranque una y otra vez, que
    /// no se pueda por la configuración o que no quede libre en la espera máxima.
    pub(super) fn listo(
        &mut self,
        asegurar: &mut dyn FnMut() -> Resultado<EstadoMotor>,
        reloj: &mut dyn Reloj,
        avisar: &mut dyn FnMut(String),
    ) -> Resultado<Box<dyn Motor>> {
        let mut fallidos = 0;
        loop {
            let libre =
                esperar_hasta_disponible(self.espera_maxima, LATIDO_DE_CARGA, reloj, || {
                    Ok(motor_libre(asegurar()?))
                });
            match libre {
                Ok(Some(motor)) => return Ok(motor),
                Ok(None) => {
                    return Err(Error::Banco(mensajes::motor_que_no_queda_libre(
                        self.espera_maxima,
                    )))
                }
                // Relanzarlo daría lo mismo: lo tiene que corregir una persona.
                Err(fallo @ Error::ConfiguracionDelMotor(_)) => return Err(fallo),
                Err(fallo) => {
                    if !std::mem::take(&mut self.acaba_de_caerse) {
                        fallidos += 1;
                    }
                    if fallidos >= ARRANQUES_FALLIDOS_QUE_PARAN {
                        return Err(Error::Banco(mensajes::motor_que_no_arranca(
                            fallidos, &fallo,
                        )));
                    }
                    avisar(mensajes::motor_que_se_relanza(&fallo));
                }
            }
        }
    }

    /// Un intento de un encargo que acabó: se apunta si el motor se cayó con él.
    pub(super) fn tras_un_intento(&mut self, recogida: &Recogida) {
        self.acaba_de_caerse = !recogida.caidas.is_empty();
    }

    /// Un encargo terminado, ya guardado. Falla, y con ello para la tanda, si con él van demasiados
    /// seguidos que tumban el motor. Uno que acabó sin caída pone la cuenta a cero.
    pub(super) fn tras_el_encargo(&mut self, recogida: &Recogida) -> Resultado<()> {
        let Some(motivo) = recogida.tumba_el_motor() else {
            self.encargos_tumbados = 0;
            return Ok(());
        };
        self.encargos_tumbados += 1;
        if self.encargos_tumbados >= ENCARGOS_TUMBADOS_QUE_PARAN {
            return Err(Error::Banco(mensajes::motor_que_se_cae_siempre(
                self.encargos_tumbados,
                motivo,
            )));
        }
        Ok(())
    }
}

/// El motor, si está cargado y no sigue con lo anterior.
fn motor_libre(estado: EstadoMotor) -> Option<Box<dyn Motor>> {
    match estado {
        EstadoMotor::Disponible(mut motor) => (!motor.ocupado()).then_some(motor),
        EstadoMotor::Esperando => None,
    }
}
