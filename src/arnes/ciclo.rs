//! El ciclo de un encargo: solicitar, conceder o denegar, y parar cuando toca.
//!
//! Los límites no son sugerencias al modelo: son condiciones del arnés. La Regla de los Dos Intentos
//! y el registro obligatorio en parada dejan de depender de que el modelo se acuerde de ellos.

use super::herramientas::{Decision, Repertorio};
use crate::error::Error;
use crate::motor::proceso::EstadoServidor;
use crate::motor::{
    Llamada, Mensaje, MotivoParaCortar, Motor, Papel, Respuesta, SolicitudHerramienta, Vigilancia,
};
use crate::registro_tecnico::eventos::MotivoDelCorte;
use crate::registro_tecnico::fallo::{BloqueDeFallo, EstadoDelFallo};
use crate::registro_tecnico::EventoTecnico;
use crate::reloj::{Reloj, RelojReal};

mod cancelacion_en_curso;
mod mensajes;
pub(crate) use mensajes::lista_entre_comillas;
mod plazo;
mod reintentos;
mod repeticiones;
pub use cancelacion_en_curso::CancelacionEnCurso;
use mensajes::estado_entrega_propuestas;
pub use plazo::Plazo;
pub use reintentos::{evaluar_reintento, DecisionReintento};
pub use repeticiones::HistorialRepeticiones;

/// Cómo terminó un encargo.
#[derive(Debug)]
pub enum Desenlace {
    /// El modelo entregó un cuerpo para publicar.
    Publicado(String),
    /// El modelo terminó de hablar sin entregar nada: ni propuestas ni `publicar`.
    SinEntrega(String),
    /// El modelo escribió propuestas en este encargo y cerró con texto sin llamar a `publicar`.
    /// No es lo mismo que `SinEntrega`: decir que «no invocó herramientas de entrega» cuando hay
    /// propuestas en disco es el arnés contando mal lo que hizo.
    SinPublicar {
        texto: String,
        propuestas: Vec<String>,
    },
    /// El motor cortó la respuesta del modelo antes de que terminara: se acabó el contexto o el
    /// tope de tokens. Lleva lo que llegó a escribir y las propuestas que dejó en este encargo.
    Cortado {
        texto: String,
        propuestas: Vec<String>,
    },
    /// El arnés cortó el ciclo. El motivo se publica tal cual.
    Abortado(String),
    /// Se acabó el plazo del encargo antes de que el modelo cerrara. El motivo, que nombra lo que
    /// quedó en disco, se publica tal cual.
    FueraDePlazo(String),
    /// Quien lo encargó lo canceló mientras se atendía. Lleva quién y las propuestas que el
    /// encargo ya había dejado, que siguen en disco.
    Cancelado {
        a_peticion_de: String,
        propuestas: Vec<String>,
        /// Si se canceló antes de la primera llamada al motor: el encargo no llegó a empezar
        /// (uso real del 26/11, un encargo de la cola cancelado mientras se atendía otro).
        sin_empezar: bool,
    },
}

/// Topes que impone el arnés.
#[derive(Debug, Clone)]
pub struct Limites {
    pub max_herramientas: u32,
    pub max_denegaciones_seguidas: u32,
    pub max_repeticiones_recordadas: usize,
    pub max_reintentos_motor: u32,
    pub espera_reintento_motor: std::time::Duration,
    /// A partir de cuándo no se vuelve a llamar al motor y se corta la respuesta en curso. Lo pone
    /// el banco, con su tiempo máximo por encargo; en uso normal va vacío.
    pub plazo: Option<Plazo>,
    /// Si el encargo en curso se ha cancelado. Lo pone la sesión para cada encargo; el banco y las
    /// pruebas lo dejan vacío.
    pub cancelacion: Option<CancelacionEnCurso>,
    /// Cada cuánto se miran la cancelación y el plazo mientras el motor responde
    /// (`[ciclo] mirar_cancelacion_cada_ms`).
    pub mirar_cancelacion_cada: std::time::Duration,
    /// El registro técnico de la sesión: reintentos, rechazos, herramientas y el bloque de un
    /// fallo. Lo pone la sesión; los demás llevan el nulo.
    pub registro: std::sync::Arc<dyn crate::registro_tecnico::RegistroTecnico>,
    /// Lo que se sabe del encargo en curso para el bloque de un fallo y para anotar un corte: su
    /// huella, lo que ocupaba la conversación al enviarla y la ventana de una conversación. Lo pone
    /// la sesión para cada encargo; el banco y las pruebas lo dejan vacío.
    pub estado_del_encargo: EstadoDelFallo,
}

/// El nombre de una herramienta tal como lo declara el repertorio, que es fijo; el que escribe el
/// modelo puede ser cualquier cosa y no se anota.
fn nombre_del_repertorio(pedido: &str) -> &'static str {
    crate::arnes::ficha::buscar(pedido).map_or(HERRAMIENTA_DESCONOCIDA, |ficha| ficha.nombre)
}

/// Lo que se anota en vez del nombre de una herramienta que no está en el repertorio.
const HERRAMIENTA_DESCONOCIDA: &str = "desconocida";

/// Solo para las pruebas: los límites de fábrica, pero sin esperar entre reintentos al motor, para
/// que las pruebas no duerman. En uso real los límites salen siempre de [`Limites::de_la_config`].
#[cfg(test)]
impl Default for Limites {
    fn default() -> Self {
        Self {
            max_herramientas: crate::config::max_herramientas_por_defecto(),
            max_denegaciones_seguidas: crate::config::max_denegaciones_seguidas_por_defecto(),
            max_repeticiones_recordadas: crate::config::max_repeticiones_recordadas_por_defecto(),
            max_reintentos_motor: crate::config::max_reintentos_motor_por_defecto(),
            espera_reintento_motor: std::time::Duration::from_millis(0),
            plazo: None,
            cancelacion: None,
            mirar_cancelacion_cada: std::time::Duration::from_millis(
                crate::config::MIRAR_CANCELACION_POR_DEFECTO_MS,
            ),
            registro: std::sync::Arc::clone(crate::registro_tecnico::nulo()),
            estado_del_encargo: EstadoDelFallo::default(),
        }
    }
}

impl Limites {
    /// Por qué hay que cortar ya el encargo, si hay que hacerlo: lo han cancelado o se le acabó el
    /// tiempo.
    pub(crate) fn por_que_cortar(&self) -> Option<MotivoParaCortar> {
        if let Some(a_peticion_de) = self
            .cancelacion
            .as_ref()
            .and_then(CancelacionEnCurso::pedida_por)
        {
            return Some(MotivoParaCortar::Cancelado(a_peticion_de));
        }
        let vencido = self.plazo.as_ref().is_some_and(Plazo::vencido);
        vencido.then_some(MotivoParaCortar::FueraDePlazo)
    }

    /// Los límites tal como los fija `[ciclo]` de la configuración.
    pub fn de_la_config(ciclo: &crate::config::Ciclo) -> Self {
        Self {
            max_herramientas: ciclo.max_herramientas_por_encargo,
            max_denegaciones_seguidas: ciclo.max_denegaciones_seguidas,
            max_repeticiones_recordadas: ciclo.max_repeticiones_recordadas,
            max_reintentos_motor: ciclo.max_reintentos_motor,
            espera_reintento_motor: std::time::Duration::from_secs(
                ciclo.espera_reintento_motor_segundos,
            ),
            plazo: None,
            cancelacion: None,
            mirar_cancelacion_cada: std::time::Duration::from_millis(
                ciclo.mirar_cancelacion_cada_ms,
            ),
            registro: std::sync::Arc::clone(crate::registro_tecnico::nulo()),
            estado_del_encargo: EstadoDelFallo::default(),
        }
    }
}

/// La etiqueta con que el arnés anotaba en el historial, hasta el 12/11/2026, cada llamada ya
/// resuelta. El historial ya no la usa: las llamadas van enteras, como llamadas de verdad. Se
/// sigue vigilando porque un modelo que la aprendió puede seguir escribiéndola como texto en vez de
/// llamar a la herramienta (visto en uso real).
const PREFIJO_ETIQUETA_SOLICITUD: &str = "[solicito ";

/// Cuántos caracteres lleva el identificador de una llamada. La plantilla de chat de los modelos
/// Mistral, que es la de Devstral, exige identificadores alfanuméricos de exactamente nueve.
const LONGITUD_ID_LLAMADA: usize = 9;
/// El principio fijo del identificador; el resto es el número de la llamada en el encargo.
const PREFIJO_ID_LLAMADA: &str = "ll";

/// La llamada tal como queda en el historial, con un identificador propio del arnés.
///
/// El identificador lo pone el arnés y no el servidor: así es el mismo en cada ejecución, y no
/// depende de que el servidor mande uno ni de cómo lo forme.
fn llamada_hecha(contador: &mut u32, solicitud: &SolicitudHerramienta) -> Llamada {
    *contador += 1;
    let ancho = LONGITUD_ID_LLAMADA - PREFIJO_ID_LLAMADA.len();
    Llamada {
        id: format!("{PREFIJO_ID_LLAMADA}{:0ancho$}", *contador),
        nombre: solicitud.nombre.clone(),
        argumentos: solicitud.argumentos.clone(),
    }
}

/// Ejecuta un encargo de principio a fin, con el reloj de verdad para las esperas entre
/// reintentos al motor.
pub fn atender_encargo(
    motor: &mut dyn Motor,
    repertorio: &mut Repertorio,
    conversacion_inicial: Vec<Mensaje>,
    limites: &Limites,
) -> Desenlace {
    atender_encargo_con_reloj(
        motor,
        repertorio,
        conversacion_inicial,
        limites,
        &mut RelojReal::desde_ahora(),
    )
}

/// Como [`atender_encargo`], con el reloj que espera entre reintentos al motor: las pruebas le
/// pasan uno de mentira para comprobar la espera sin esperar.
pub fn atender_encargo_con_reloj(
    motor: &mut dyn Motor,
    repertorio: &mut Repertorio,
    conversacion_inicial: Vec<Mensaje>,
    limites: &Limites,
    reloj: &mut dyn Reloj,
) -> Desenlace {
    let mut en_curso = EnCurso::nuevo(repertorio, conversacion_inicial, limites, reloj);
    loop {
        let respuesta = match en_curso.pedir_respuesta(motor) {
            Ok(respuesta) => respuesta,
            Err(desenlace) => return desenlace,
        };
        let desenlace = match respuesta {
            Respuesta::Texto(texto) => en_curso.atender_texto(texto),
            Respuesta::Cortada(texto) => Some(en_curso.atender_cortada(texto)),
            Respuesta::Herramienta(solicitud) => en_curso.atender_herramienta(solicitud),
        };
        if let Some(desenlace) = desenlace {
            return desenlace;
        }
    }
}

/// Lo que el ciclo cuenta mientras dura un encargo, para saber cuándo cortarlo.
#[derive(Default)]
struct Cuentas {
    /// Solicitudes que gastaron cupo (las repetidas no lo gastan).
    usadas: u32,
    /// Denegaciones seguidas de la misma herramienta.
    denegaciones_seguidas: u32,
    ultima_denegada: Option<String>,
    /// Veces seguidas que el modelo escribió una etiqueta como texto en vez de llamar.
    etiquetas_como_texto: u32,
    /// Llamadas que quedan en el historial, para numerar su identificador.
    llamadas_hechas: u32,
    /// Veces que se ha llamado al motor en este encargo, contando los reintentos.
    llamadas_al_motor: u32,
}

impl Cuentas {
    /// Una llamada que salió bien, concedida o repetida: el modelo ni insiste en una denegada ni
    /// escribe etiquetas, así que esas dos cuentas vuelven a cero.
    fn llamada_buena(&mut self) {
        self.denegaciones_seguidas = 0;
        self.ultima_denegada = None;
        self.etiquetas_como_texto = 0;
    }

    /// Una denegación. Es, igualmente, una llamada estructurada de verdad —el modelo ya ha
    /// demostrado saber invocar la herramienta, aunque con un argumento que no cuadra—, así que
    /// las etiquetas vuelven a cero; y solo cuenta como seguida si es la misma herramienta.
    /// Devuelve cuántas van seguidas.
    fn denegada(&mut self, nombre: &str) -> u32 {
        self.etiquetas_como_texto = 0;
        if self.ultima_denegada.as_deref() == Some(nombre) {
            self.denegaciones_seguidas += 1;
        } else {
            self.denegaciones_seguidas = 1;
            self.ultima_denegada = Some(nombre.to_string());
        }
        self.denegaciones_seguidas
    }

    /// Una etiqueta escrita como texto. Devuelve cuántas van seguidas.
    fn etiqueta_como_texto(&mut self) -> u32 {
        self.etiquetas_como_texto += 1;
        self.etiquetas_como_texto
    }

    /// Una solicitud que gasta cupo. Devuelve cuántas van.
    fn gastar_cupo(&mut self) -> u32 {
        self.usadas += 1;
        self.usadas
    }
}

/// Un encargo mientras se atiende: la conversación, lo que se lleva contado y desde dónde son
/// suyas las propuestas del repertorio.
struct EnCurso<'a, 't> {
    repertorio: &'a mut Repertorio<'t>,
    conversacion: Vec<Mensaje>,
    limites: &'a Limites,
    /// Con lo que se espera entre reintentos al motor.
    reloj: &'a mut dyn Reloj,
    historial: HistorialRepeticiones,
    cuentas: Cuentas,
    /// El repertorio es de toda la pasada: lo que escribieron los encargos anteriores no es de este.
    propuestas_al_empezar: usize,
}

impl<'a, 't> EnCurso<'a, 't> {
    fn nuevo(
        repertorio: &'a mut Repertorio<'t>,
        conversacion: Vec<Mensaje>,
        limites: &'a Limites,
        reloj: &'a mut dyn Reloj,
    ) -> Self {
        let propuestas_al_empezar = repertorio.propuestas().len();
        Self {
            repertorio,
            conversacion,
            limites,
            reloj,
            historial: HistorialRepeticiones::nuevo(limites.max_repeticiones_recordadas),
            cuentas: Cuentas::default(),
            propuestas_al_empezar,
        }
    }

    /// Anota en el registro técnico que el arnés cortó el encargo, y por qué.
    fn anotar_el_corte(&self, motivo: MotivoDelCorte) {
        self.limites.registro.anotar(EventoTecnico::EncargoCortado {
            encargo: self.limites.estado_del_encargo.encargo.clone(),
            motivo,
        });
    }

    /// Lo que este encargo dejó en disco, para el motivo de un aborto.
    fn detalle_de_entrega(&self) -> String {
        detalle_de_entrega(self.repertorio, self.propuestas_al_empezar)
    }

    /// Las propuestas que escribió este encargo.
    fn propuestas(&self) -> Vec<String> {
        propuestas_del_encargo(self.repertorio, self.propuestas_al_empezar)
    }

    /// El desenlace de un encargo al que se le acabó el tiempo, antes de una llamada al motor o
    /// durante ella.
    fn fuera_de_plazo(&self) -> Desenlace {
        self.anotar_el_corte(MotivoDelCorte::FueraDePlazo);
        Desenlace::FueraDePlazo(mensajes::fuera_de_plazo(&self.detalle_de_entrega()))
    }

    /// El desenlace de un encargo cancelado, antes de una llamada al motor o durante ella. Sin
    /// empezar solo si el motor no llegó a trabajar: ninguna llamada terminada y la cancelación
    /// vista antes de llamar. Cortada a media respuesta, la llamada ya usó el modelo (en las pruebas
    /// manuales: decía «sin atender» con la tarjeta llevando nueve minutos escribiendo).
    fn cancelado(&self, a_peticion_de: String, durante_una_llamada: bool) -> Desenlace {
        Desenlace::Cancelado {
            a_peticion_de,
            propuestas: self.propuestas(),
            sin_empezar: !durante_una_llamada && self.cuentas.llamadas_al_motor == 0,
        }
    }

    /// Lo que entregó el modelo si llamó a `publicar`.
    fn publicado(&mut self) -> Option<Desenlace> {
        self.repertorio
            .tomar_pendiente_de_publicar()
            .map(Desenlace::Publicado)
    }

    /// La siguiente respuesta del motor, reintentando lo que diga `evaluar_reintento`. Si se acaba
    /// el plazo o se agotan los reintentos, el desenlace con que se corta el encargo.
    fn pedir_respuesta(&mut self, motor: &mut dyn Motor) -> Result<Respuesta, Desenlace> {
        let mut reintentos_motor = 0u32;
        loop {
            // Antes de cada llamada, también de los reintentos: una respuesta del motor puede
            // tardar minutos, y es ahí donde se va el tiempo.
            match self.limites.por_que_cortar() {
                Some(MotivoParaCortar::Cancelado(a_peticion_de)) => {
                    return Err(self.cancelado(a_peticion_de, false));
                }
                Some(MotivoParaCortar::FueraDePlazo) => return Err(self.fuera_de_plazo()),
                None => {}
            }
            // Y durante la llamada: el motor corta la respuesta en curso por lo mismo.
            let cortar = || self.limites.por_que_cortar();
            let vigilancia = Vigilancia {
                cortar: &cortar,
                mirar_cada: self.limites.mirar_cancelacion_cada,
            };
            let respuesta = motor.responder_vigilando(&self.conversacion, &vigilancia);
            let fallo = match respuesta {
                Ok(respuesta) => {
                    self.cuentas.llamadas_al_motor += 1;
                    return Ok(respuesta);
                }
                Err(Error::MotorCancelado(a_peticion_de)) => {
                    return Err(self.cancelado(a_peticion_de, true));
                }
                Err(Error::MotorFueraDePlazo) => return Err(self.fuera_de_plazo()),
                Err(fallo) => {
                    self.cuentas.llamadas_al_motor += 1;
                    fallo
                }
            };
            if let Some(rechazo) = motor.ultimo_rechazo() {
                self.limites.registro.anotar(rechazo.evento());
            }
            let salud = motor.comprobar_salud();
            match evaluar_reintento(
                reintentos_motor,
                self.limites.max_reintentos_motor,
                salud,
                &fallo,
                self.limites.espera_reintento_motor,
            ) {
                DecisionReintento::Reintentar {
                    intento_siguiente,
                    espera,
                } => {
                    self.limites.registro.anotar(EventoTecnico::Reintento {
                        intento: intento_siguiente,
                        de: self.limites.max_reintentos_motor,
                    });
                    reintentos_motor = intento_siguiente;
                    if !espera.is_zero() {
                        self.reloj.esperar(espera);
                    }
                }
                DecisionReintento::Abortar(motivo) => {
                    let estado = EstadoDelFallo {
                        intento: Some((
                            reintentos_motor + 1,
                            self.limites.max_reintentos_motor + 1,
                        )),
                        motor_vivo: Some(!matches!(salud, EstadoServidor::NoDisponible)),
                        ..self.limites.estado_del_encargo.clone()
                    }
                    .con_las_cifras_de(&fallo);
                    let bloque = BloqueDeFallo::de(&fallo, estado);
                    let registro = &self.limites.registro;
                    registro.anotar(EventoTecnico::Fallo(Box::new(bloque)));
                    self.anotar_el_corte(motivo_del_corte_por_el_motor(&fallo));
                    return Err(Desenlace::Abortado(mensajes::abortado_por_el_motor(
                        &motivo,
                        &self.detalle_de_entrega(),
                    )));
                }
            }
        }
    }

    /// Una respuesta en texto: cierra el encargo, salvo que sea una etiqueta escrita a mano, que
    /// se le corrige al modelo y se sigue (`None`).
    fn atender_texto(&mut self, texto: String) -> Option<Desenlace> {
        if let Some(publicado) = self.publicado() {
            return Some(publicado);
        }

        // El modelo escribe la etiqueta de una llamada a herramienta como texto plano en vez de
        // invocarla de verdad (visto en uso real): imita el rótulo que el propio arnés deja en
        // el historial tras una llamada ya resuelta. Sin esto, el encargo terminaba en el acto
        // dando SinEntrega aunque el modelo solo necesitara corregir el formato de la llamada, no
        // abandonar el encargo.
        if texto.trim_start().starts_with(PREFIJO_ETIQUETA_SOLICITUD) {
            if self.cuentas.etiqueta_como_texto() >= self.limites.max_denegaciones_seguidas {
                self.anotar_el_corte(MotivoDelCorte::EtiquetaComoTexto);
                return Some(Desenlace::Abortado(
                    mensajes::abortado_por_etiqueta_como_texto(&self.detalle_de_entrega()),
                ));
            }
            self.conversacion.push(Mensaje::nuevo(Papel::Modelo, texto));
            self.conversacion.push(Mensaje::nuevo(
                Papel::Usuario,
                mensajes::AVISO_ETIQUETA_COMO_TEXTO,
            ));
            return None;
        }

        let propuestas = self.propuestas();
        if propuestas.is_empty() {
            Some(Desenlace::SinEntrega(texto))
        } else {
            Some(Desenlace::SinPublicar { texto, propuestas })
        }
    }

    /// Una respuesta que el motor cortó a medias.
    fn atender_cortada(&mut self, texto: String) -> Desenlace {
        if let Some(publicado) = self.publicado() {
            return publicado;
        }
        Desenlace::Cortado {
            texto,
            propuestas: self.propuestas(),
        }
    }

    /// Una solicitud de herramienta: se concede o se deniega y el encargo sigue (`None`), salvo que
    /// se pase de un límite o que con ella se haya publicado.
    fn atender_herramienta(&mut self, solicitud: SolicitudHerramienta) -> Option<Desenlace> {
        let nombre = solicitud.nombre.clone();

        // Colapsar llamadas idénticas repetidas sin gastar cupo ni volver a ejecutar
        if let Some(salida_previa) = self.historial.buscar_repeticion(&solicitud) {
            self.cuentas.llamada_buena();
            let llamada = llamada_hecha(&mut self.cuentas.llamadas_hechas, &solicitud);
            self.conversacion
                .push(Mensaje::llamada_del_modelo(llamada.clone()));
            self.conversacion.push(Mensaje::resultado_de(
                &llamada,
                mensajes::resultado_repetido(&nombre, salida_previa),
            ));
            return None;
        }

        if self.cuentas.gastar_cupo() > self.limites.max_herramientas {
            self.anotar_el_corte(MotivoDelCorte::TopeDeHerramientas);
            return Some(Desenlace::Abortado(mensajes::abortado_por_el_tope(
                self.limites.max_herramientas,
                &self.detalle_de_entrega(),
            )));
        }

        let decision = self.repertorio.atender(&solicitud);
        self.limites.registro.anotar(EventoTecnico::Herramienta {
            nombre: nombre_del_repertorio(&nombre),
            denegada: match &decision {
                Decision::Concedida(_) => None,
                Decision::Denegada(denegacion) => Some(denegacion.categoria()),
            },
        });
        let devuelto = match decision {
            Decision::Concedida(salida) => {
                self.cuentas.llamada_buena();
                let devuelto = mensajes::resultado_concedido(&nombre, &salida);
                self.historial.registrar(&solicitud, salida);
                devuelto
            }
            Decision::Denegada(motivo) => {
                if self.cuentas.denegada(&nombre) >= self.limites.max_denegaciones_seguidas {
                    self.anotar_el_corte(MotivoDelCorte::DenegacionesSeguidas);
                    return Some(Desenlace::Abortado(mensajes::abortado_por_insistir(
                        &nombre,
                        &motivo,
                        &self.detalle_de_entrega(),
                    )));
                }
                mensajes::resultado_denegado(&nombre, &motivo)
            }
        };

        let llamada = llamada_hecha(&mut self.cuentas.llamadas_hechas, &solicitud);
        self.conversacion
            .push(Mensaje::llamada_del_modelo(llamada.clone()));
        self.conversacion
            .push(Mensaje::resultado_de(&llamada, devuelto));

        // **`publicar` cierra el encargo.** Es lo que dicen las normas («llama a `publicar` una
        // sola vez», «paras cuando has entregado y publicado»), y dejar el ciclo abierto hacía que
        // el modelo volviera a publicar lo mismo hasta cuatro veces (investigación del
        // 12/11/2026).
        self.publicado()
    }
}

/// Por qué se corta un encargo cuando el motor falla y no se reintenta más.
fn motivo_del_corte_por_el_motor(fallo: &Error) -> MotivoDelCorte {
    match fallo {
        Error::VentanaDesbordada { .. } => MotivoDelCorte::VentanaDesbordada,
        _ => MotivoDelCorte::MotorSinRespuesta,
    }
}

/// Lo que este encargo dejó en disco, para el motivo de un aborto.
fn detalle_de_entrega(repertorio: &Repertorio, al_empezar: usize) -> String {
    estado_entrega_propuestas(&propuestas_del_encargo(repertorio, al_empezar))
}

/// Las propuestas que escribió este encargo, sin repetir y en el orden en que se escribieron.
fn propuestas_del_encargo(repertorio: &Repertorio, al_empezar: usize) -> Vec<String> {
    let todas = repertorio.propuestas();
    deduplicar_conservando_orden(todas.get(al_empezar..).unwrap_or_default())
}

/// Deduplica los nombres de propuestas preservando el orden de aparición.
fn deduplicar_conservando_orden(propuestas: &[String]) -> Vec<String> {
    let mut unicos = Vec::new();
    for p in propuestas {
        if !unicos.contains(p) {
            unicos.push(p.clone());
        }
    }
    unicos
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::arnes::herramientas::Repertorio;
    use crate::arnes::Ambito;
    use crate::error::Error;
    use crate::motor::proceso::EstadoServidor;
    use crate::motor::{MotorDoble, Respuesta, SolicitudHerramienta};

    fn repertorio() -> (tempfile::TempDir, Repertorio<'static>) {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("nota.txt"), "contenido\n").unwrap();
        for i in 0..30 {
            std::fs::write(carpeta.path().join(format!("nota_{i}.txt")), "contenido\n").unwrap();
        }
        let ambito = Ambito::nuevo(carpeta.path()).unwrap();
        let canal = crate::protocolo::Canal::nuevo(carpeta.path(), "Programator").unwrap();
        (
            carpeta,
            Repertorio::nuevo(ambito, canal, &crate::terminal::TerminalReal),
        )
    }

    fn pedir(nombre: &str, argumentos: serde_json::Value) -> Respuesta {
        Respuesta::Herramienta(SolicitudHerramienta {
            nombre: nombre.to_string(),
            argumentos,
        })
    }

    #[test]
    fn el_modelo_ve_entera_la_llamada_que_hizo_y_su_resultado_enlazado() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "cola.lua", "contenido": "local Cola = {}\n\
                                                                       return Cola\n"}),
            ),
            Respuesta::Texto("Terminado.".to_string()),
        ]);

        atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        let conversacion = motor.ultima_conversacion();
        let turno = conversacion
            .iter()
            .find(|m| m.papel == Papel::Modelo)
            .expect("el turno del modelo debe estar en el historial");
        let llamada = turno.llamada.as_ref().expect("el turno lleva su llamada");
        assert_eq!(llamada.nombre, "escribir_propuesta");
        assert_eq!(
            llamada.argumentos["contenido"],
            "local Cola = {}\n\
             return Cola\n"
        );
        assert_eq!(llamada.id.len(), LONGITUD_ID_LLAMADA);
        assert!(
            llamada.id.chars().all(|c| c.is_ascii_alphanumeric()),
            "{}",
            llamada.id
        );

        let resultado = conversacion
            .iter()
            .find(|m| m.papel == Papel::Herramienta)
            .expect("el resultado debe estar en el historial");
        assert_eq!(resultado.llamada.as_ref().map(|l| &l.id), Some(&llamada.id));
        assert!(
            resultado.contenido.contains("cola.lua"),
            "{}",
            resultado.contenido
        );
    }

    #[test]
    fn cada_llamada_del_encargo_lleva_un_identificador_distinto() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_1.txt"})),
            Respuesta::Texto("Terminado.".to_string()),
        ]);

        atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        let ids: Vec<&str> = motor
            .ultima_conversacion()
            .iter()
            .filter(|m| m.papel == Papel::Modelo)
            .filter_map(|m| m.llamada.as_ref().map(|l| l.id.as_str()))
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn publicar_cierra_el_encargo_sin_volver_a_preguntar_al_modelo() {
        let (_dir, mut r) = repertorio();
        // Un guion de una sola respuesta: si el ciclo volviera a preguntar, el doble daría error.
        let mut motor = MotorDoble::con_guion(vec![pedir(
            "publicar",
            serde_json::json!({"texto": "Hecho y comprobado."}),
        )]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::Publicado(cuerpo) => assert!(cuerpo.contains("Hecho y comprobado.")),
            otro => panic!("se esperaba Publicado: {otro:?}"),
        }
    }

    #[test]
    fn un_encargo_normal_termina_publicando() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir(
                "publicar",
                serde_json::json!({"texto": "He leído la nota."}),
            ),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::Publicado(ref t) if t.contains("He leído la nota")));
    }

    #[test]
    fn dos_denegaciones_iguales_seguidas_abortan_el_ciclo() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
            pedir(
                "leer_fichero",
                serde_json::json!({"ruta": "../../otra.txt"}),
            ),
            Respuesta::Texto("nunca se llega aquí".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::Abortado(ref m) if m.contains("insistió")));
    }

    #[test]
    fn una_denegacion_aislada_no_aborta_y_el_modelo_puede_rectificar() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
            pedir("listar", serde_json::json!({"ruta": "."})),
            pedir("publicar", serde_json::json!({"texto": "Rectifiqué."})),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::Publicado(_)));
    }

    #[test]
    fn el_limite_de_herramientas_corta_un_bucle_improductivo() {
        let (_dir, mut r) = repertorio();
        let guion: Vec<Respuesta> = (0..20)
            .map(|i| {
                pedir(
                    "leer_fichero",
                    serde_json::json!({"ruta": format!("nota_{i}.txt")}),
                )
            })
            .collect();
        let mut motor = MotorDoble::con_guion(guion);
        let limites = Limites {
            max_herramientas: 12,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(matches!(desenlace, Desenlace::Abortado(ref m) if m.contains("12")));
    }

    #[test]
    fn un_motor_agotado_se_registra_como_parada_y_no_como_exito() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::Abortado(_)));
    }

    #[test]
    fn terminar_sin_publicar_no_cuenta_como_publicado() {
        let (_dir, mut r) = repertorio();
        let mut motor =
            MotorDoble::con_guion(vec![Respuesta::Texto("He pensado mucho.".to_string())]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::SinEntrega(_)));
    }

    #[test]
    fn una_respuesta_cortada_por_el_motor_no_es_sin_entrega() {
        // El modelo llena el contexto razonando: el arnés no puede publicar que «no invocó
        // herramientas», como si hubiera cerrado por su cuenta.
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![Respuesta::Cortada(String::new())]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::Cortado { texto, propuestas } => {
                assert!(texto.is_empty());
                assert!(propuestas.is_empty());
            }
            otro => panic!("se esperaba Cortado: {otro:?}"),
        }
    }

    #[test]
    fn una_respuesta_cortada_tras_escribir_nombra_lo_que_quedo_en_disco() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "cola.lua", "contenido": "return {}"}),
            ),
            Respuesta::Cortada("Ahora repaso".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::Cortado { texto, propuestas } => {
                assert_eq!(texto, "Ahora repaso");
                assert_eq!(propuestas, vec!["cola.lua".to_string()]);
            }
            otro => panic!("se esperaba Cortado: {otro:?}"),
        }
    }

    #[test]
    fn cerrar_con_texto_tras_escribir_una_propuesta_no_es_sin_entrega() {
        // Propuesta escrita y cierre con texto: el aviso no puede decir que no se invocó ninguna
        // herramienta de entrega.
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "cola.lua", "contenido": "return {}"}),
            ),
            Respuesta::Texto("Ya está.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::SinPublicar { texto, propuestas } => {
                assert_eq!(texto, "Ya está.");
                assert_eq!(propuestas, vec!["cola.lua".to_string()]);
            }
            otro => panic!("se esperaba SinPublicar: {otro:?}"),
        }
    }

    #[test]
    fn las_propuestas_de_un_encargo_anterior_no_cuentan_como_de_este() {
        let (_dir, mut r) = repertorio();
        let mut primero = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "a.rs", "contenido": "fn a() {}"}),
            ),
            pedir("publicar", serde_json::json!({"texto": "Entregado a.rs."})),
        ]);
        atender_encargo(&mut primero, &mut r, vec![], &Limites::default());

        // Una herramienta concedida antes del texto: con el cuerpo del primer encargo todavía
        // pendiente, el segundo cerraba ahí publicando lo del primero.
        let mut segundo = MotorDoble::con_guion(vec![
            pedir("listar", serde_json::json!({"ruta": "."})),
            Respuesta::Texto("Nada que hacer.".to_string()),
        ]);
        let desenlace = atender_encargo(&mut segundo, &mut r, vec![], &Limites::default());

        assert!(
            matches!(desenlace, Desenlace::SinEntrega(_)),
            "{desenlace:?}"
        );
    }

    #[test]
    fn con_el_plazo_vencido_tras_la_segunda_vuelta_no_hay_tercera_llamada_al_motor() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        let (_dir, mut r) = repertorio();
        // Tres respuestas en el guion: si hubiera tercera llamada, el encargo publicaría.
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "cola.lua", "contenido": "return {}"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("publicar", serde_json::json!({"texto": "nunca se llega"})),
        ]);
        // Un reloj de mentira: el plazo vence a la tercera vez que se pregunta, es decir, justo
        // antes de la tercera llamada al motor.
        let preguntas = Arc::new(AtomicU32::new(0));
        let contador = Arc::clone(&preguntas);
        let limites = Limites {
            plazo: Some(Plazo::con_reloj(move || {
                contador.fetch_add(1, Ordering::SeqCst) >= 2
            })),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::FueraDePlazo(motivo) => {
                assert!(motivo.contains("tiempo máximo"), "{motivo}");
                assert!(motivo.contains("cola.lua"), "{motivo}");
                // El 12/11/2026 una edición perdió la continuación de línea y el mensaje salía
                // con una racha de espacios en mitad de la frase.
                assert!(!motivo.contains("  "), "{motivo}");
            }
            otro => panic!("se esperaba FueraDePlazo: {otro:?}"),
        }
        // La última conversación que vio el motor es la de la segunda llamada: la primera
        // llamada a herramienta y su resultado.
        assert_eq!(motor.ultima_conversacion().len(), 2);
    }

    /// En el ciclo: la cancelación llega entre la segunda y la tercera llamada.
    #[test]
    fn cancelado_entre_dos_llamadas_no_hay_tercera_y_lleva_las_propuestas() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "cola.lua", "contenido": "return {}"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("publicar", serde_json::json!({"texto": "nunca se llega"})),
        ]);
        let preguntas = Arc::new(AtomicU32::new(0));
        let contador = Arc::clone(&preguntas);
        let limites = Limites {
            cancelacion: Some(CancelacionEnCurso::con(move || {
                (contador.fetch_add(1, Ordering::SeqCst) >= 2).then(|| "Claude 1".to_string())
            })),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Cancelado {
                a_peticion_de,
                propuestas,
                sin_empezar,
            } => {
                assert!(!sin_empezar);
                assert_eq!(a_peticion_de, "Claude 1");
                assert_eq!(propuestas, vec!["cola.lua".to_string()]);
            }
            otro => panic!("se esperaba Cancelado: {otro:?}"),
        }
        assert_eq!(motor.ultima_conversacion().len(), 2);
    }

    /// Cancelado antes de la primera llamada, el encargo no llegó a empezar y el motor no se usa.
    #[test]
    fn cancelado_antes_de_la_primera_llamada_no_llega_a_empezar() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![pedir(
            "publicar",
            serde_json::json!({"texto": "nunca se llega"}),
        )]);
        let limites = Limites {
            cancelacion: Some(CancelacionEnCurso::con(|| Some("Claude 1".to_string()))),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(
                desenlace,
                Desenlace::Cancelado {
                    sin_empezar: true,
                    ..
                }
            ),
            "{desenlace:?}"
        );
        assert!(motor.ultima_conversacion().is_empty());
    }

    /// Un motor que, como el de verdad, mira la vigilancia mientras responde y corta si se lo
    /// dicen. Anota cada cuánto le pidieron mirar.
    struct MotorQueVigila {
        llamadas: u32,
        mirar_cada: Option<std::time::Duration>,
    }

    impl Motor for MotorQueVigila {
        fn responder(&mut self, _: &[Mensaje]) -> crate::error::Resultado<Respuesta> {
            unreachable!("el ciclo tiene que llamar a responder_vigilando")
        }

        fn responder_vigilando(
            &mut self,
            _: &[Mensaje],
            vigilancia: &Vigilancia,
        ) -> crate::error::Resultado<Respuesta> {
            self.llamadas += 1;
            self.mirar_cada = Some(vigilancia.mirar_cada);
            match (vigilancia.cortar)() {
                Some(MotivoParaCortar::Cancelado(quien)) => Err(Error::MotorCancelado(quien)),
                Some(MotivoParaCortar::FueraDePlazo) => Err(Error::MotorFueraDePlazo),
                None => Ok(Respuesta::Texto("sigo".into())),
            }
        }

        fn contar_tokens(
            &mut self,
            _: &[Mensaje],
            _: &crate::motor::Vigilancia,
        ) -> crate::error::Resultado<Option<u32>> {
            Ok(None)
        }
    }

    /// La cancelación llega a mitad de la primera llamada; el motor la ve por la vigilancia que le
    /// pasa el ciclo, y el encargo acaba cancelado. No «sin empezar»: el motor ya estaba
    /// trabajando y gastó la tarjeta, así que quien encargó tiene que saber que se canceló.
    #[test]
    fn cancelado_a_mitad_de_una_llamada_acaba_cancelado_sin_esperar_a_la_siguiente() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        let (_dir, mut r) = repertorio();
        let mut motor = MotorQueVigila {
            llamadas: 0,
            mirar_cada: None,
        };
        let preguntas = Arc::new(AtomicU32::new(0));
        let contador = Arc::clone(&preguntas);
        let limites = Limites {
            // La primera pregunta es la de antes de llamar; la segunda, ya dentro del motor.
            cancelacion: Some(CancelacionEnCurso::con(move || {
                (contador.fetch_add(1, Ordering::SeqCst) >= 1).then(|| "Claude 1".to_string())
            })),
            mirar_cancelacion_cada: std::time::Duration::from_millis(123),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(
                desenlace,
                Desenlace::Cancelado { ref a_peticion_de, sin_empezar: false, .. }
                    if a_peticion_de == "Claude 1"
            ),
            "{desenlace:?}"
        );
        assert_eq!(motor.llamadas, 1);
        assert_eq!(
            motor.mirar_cada,
            Some(std::time::Duration::from_millis(123))
        );
    }

    /// El plazo vence a mitad de la primera llamada: se corta esa respuesta, no se reintenta y el
    /// encargo acaba como cualquier otro al que se le acabó el tiempo.
    #[test]
    fn el_plazo_que_vence_a_mitad_de_una_llamada_corta_la_respuesta() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let mut motor = MotorQueVigila {
            llamadas: 0,
            mirar_cada: None,
        };
        let preguntas = AtomicU32::new(0);
        let limites = Limites {
            // La primera pregunta es la de antes de llamar; la segunda, ya dentro del motor.
            plazo: Some(Plazo::con_reloj(move || {
                preguntas.fetch_add(1, Ordering::SeqCst) >= 1
            })),
            // Sin reintentos: si el corte se tomara por un fallo del motor, el encargo acabaría
            // abortado por él.
            max_reintentos_motor: 0,
            registro: registro.clone(),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(desenlace, Desenlace::FueraDePlazo(ref motivo)
                if motivo.contains("se acabó el tiempo máximo")),
            "{desenlace:?}"
        );
        assert_eq!(motor.llamadas, 1);
        let lineas = registro.lineas().join("\n");
        assert!(lineas.contains("motivo=fuera_de_plazo"), "{lineas}");
    }

    #[test]
    fn sin_plazo_el_ciclo_sigue_como_siempre() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("publicar", serde_json::json!({"texto": "Hecho."})),
        ]);
        let limites = Limites {
            plazo: None,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(desenlace, Desenlace::Publicado(_)),
            "{desenlace:?}"
        );
    }

    #[test]
    fn abortar_por_tope_con_propuesta_escrita_nombra_la_propuesta() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "parcial.rs", "contenido": "fn f() {}"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_0.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_1.txt"})),
        ]);
        let limites = Limites {
            max_herramientas: 2,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("superó las 2 solicitudes"));
                assert!(motivo.contains("parcial.rs"));
                assert!(!motivo.contains("No hay entrega"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn abortar_por_tope_sin_propuesta_dice_que_no_hay_entrega() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_0.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_1.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_2.txt"})),
        ]);
        let limites = Limites {
            max_herramientas: 2,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("superó las 2 solicitudes"));
                assert!(motivo.contains("No hay entrega"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn abortar_por_insistencia_con_propuesta_escrita_nombra_la_propuesta() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "entrega.rs", "contenido": "struct S;"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
            pedir(
                "leer_fichero",
                serde_json::json!({"ruta": "../../otra.txt"}),
            ),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("insistió"));
                assert!(motivo.contains("entrega.rs"));
                assert!(!motivo.contains("No hay entrega"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn abortar_con_multiples_propuestas_las_nombra_todas() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "primera.rs", "contenido": "struct A;"}),
            ),
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "segunda.rs", "contenido": "struct B;"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
            pedir(
                "leer_fichero",
                serde_json::json!({"ruta": "../../otra.txt"}),
            ),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("insistió"));
                assert!(motivo.contains("primera.rs"));
                assert!(motivo.contains("segunda.rs"));
                assert!(motivo.contains("Quedaron en disco las propuestas"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn dos_llamadas_identicas_gastan_un_solo_cupo() {
        let (_dir, mut r) = repertorio();
        // Con max_herramientas: 1, si la segunda llamada idéntica consumiera cupo,
        // la cuenta llegaría a 2 y abortaría. Como no consume cupo, termina en SinEntrega sin abortar.
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            Respuesta::Texto("Listo tras repetir.".to_string()),
        ]);
        let limites = Limites {
            max_herramientas: 1,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(desenlace, Desenlace::SinEntrega(ref t) if t.contains("Listo tras repetir"))
        );
    }

    #[test]
    fn segunda_llamada_identica_devuelve_lo_mismo_y_declara_repeticion() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            Respuesta::Texto("Terminado.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());
        assert!(matches!(desenlace, Desenlace::SinEntrega(_)));

        // Verificamos en la conversación del motor qué recibió el modelo en el segundo turno
        let conversacion = motor.ultima_conversacion();
        // El resultado de una llamada es un mensaje de herramienta, enlazado con ella.
        let ultimo_mensaje_usuario = conversacion
            .iter()
            .rfind(|m| m.papel == Papel::Herramienta)
            .expect("debe haber un resultado de herramienta");

        assert!(ultimo_mensaje_usuario.contenido.contains("repetición"));
        assert!(ultimo_mensaje_usuario.contenido.contains("contenido"));
        assert!(ultimo_mensaje_usuario
            .contenido
            .contains("Esta llamada es idéntica a una anterior"));
        assert!(ultimo_mensaje_usuario.contenido.contains("sin gastar cupo"));
    }

    #[test]
    fn dos_llamadas_con_distintos_argumentos_no_se_colapsan() {
        let (_dir, mut r) = repertorio();
        // Con max_herramientas: 1, dos llamadas al mismo verbo con distintos argumentos
        // deben consumir 1 cupo cada una y abortar en la segunda por superar el cupo.
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_0.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota_1.txt"})),
        ]);
        let limites = Limites {
            max_herramientas: 1,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("superó las 1 solicitudes de herramienta"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn abortar_por_insistencia_tras_denegacion_sigue_funcionando() {
        let (_dir, mut r) = repertorio();
        // Dos llamadas idénticas que resultan en denegación NO deben colapsarse ni ocultar
        // el mecanismo de insistencia tras denegación.
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
            pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
        ]);
        let limites = Limites {
            max_herramientas: 12,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("insistió en «leer_fichero» tras una denegación"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn propuesta_con_mismo_nombre_y_distinto_contenido_no_se_colapsa_y_se_versiona() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "calc.rs", "contenido": "v1"}),
            ),
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "calc.rs", "contenido": "v2"}),
            ),
            pedir("publicar", serde_json::json!({"texto": "Entregado."})),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());
        assert!(matches!(desenlace, Desenlace::Publicado(_)));

        let propuestas = r.propuestas();
        assert_eq!(propuestas.len(), 2);
        assert_eq!(propuestas[0], "calc.rs");
        assert_eq!(propuestas[1], "calc-002.rs");
    }

    #[test]
    fn propuesta_con_mismo_nombre_y_mismo_contenido_se_colapsa_sin_versionar() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "calc.rs", "contenido": "v1"}),
            ),
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "calc.rs", "contenido": "v1"}),
            ),
            pedir("publicar", serde_json::json!({"texto": "Entregado."})),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());
        assert!(matches!(desenlace, Desenlace::Publicado(_)));

        let propuestas = r.propuestas();
        // Solo debe haber una propuesta registrada en disco, no calc-002.rs
        assert_eq!(propuestas.len(), 1);
        assert_eq!(propuestas[0], "calc.rs");
    }

    #[test]
    fn lectura_repetida_tras_mutacion_no_se_colapsa() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "p.rs", "contenido": "fn p(){}"}),
            ),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
        ]);
        let limites = Limites {
            max_herramientas: 2,
            max_denegaciones_seguidas: 2,
            max_repeticiones_recordadas: 12,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(motivo.contains("superó las 2 solicitudes de herramienta"));
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn el_modelo_que_escribe_la_etiqueta_de_solicitud_como_texto_recibe_un_aviso_y_puede_rectificar(
    ) {
        let (_dir, mut r) = repertorio();
        // El modelo imita «[solicito leer_fichero]» como texto plano (visto en uso real) en vez
        // de invocar la herramienta de verdad. El arnés no debe darlo por terminado: debe avisarle y
        // dejarle rectificar, igual que ante una denegación.
        let mut motor = MotorDoble::con_guion(vec![
            Respuesta::Texto("[solicito leer_fichero]".to_string()),
            pedir(
                "publicar",
                serde_json::json!({"texto": "Rectifiqué tras el aviso."}),
            ),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(
            matches!(desenlace, Desenlace::Publicado(ref t) if t.contains("Rectifiqué tras el aviso"))
        );
    }

    #[test]
    fn el_aviso_por_etiqueta_como_texto_explica_que_hay_que_invocar_la_herramienta() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            Respuesta::Texto("[solicito leer_fichero]".to_string()),
            pedir("publicar", serde_json::json!({"texto": "Ya."})),
            Respuesta::Texto("Listo.".to_string()),
        ]);

        atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        // El primer mensaje de usuario que ve el modelo es el aviso del mimetismo.
        let conversacion = motor.ultima_conversacion();
        let aviso = conversacion
            .iter()
            .find(|m| m.papel == Papel::Usuario)
            .expect("debe haber al menos un mensaje de usuario");
        assert!(aviso.contenido.contains("texto plano"));
        assert!(aviso.contenido.contains("invóca"));
    }

    #[test]
    fn insistir_escribiendo_la_etiqueta_como_texto_aborta_igual_que_insistir_en_una_denegacion() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![
            Respuesta::Texto("[solicito leer_fichero]".to_string()),
            Respuesta::Texto("[solicito leer_fichero]".to_string()),
        ]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(
            matches!(desenlace, Desenlace::Abortado(ref m) if m.contains("etiqueta de una herramienta como texto"))
        );
    }

    #[test]
    fn un_texto_final_que_no_empieza_por_la_etiqueta_de_solicitud_termina_sin_entrega_como_siempre()
    {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_guion(vec![Respuesta::Texto(
            "He terminado de pensar, pero no publico nada.".to_string(),
        )]);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(matches!(desenlace, Desenlace::SinEntrega(_)));
    }

    /// Entre un fallo transitorio y el reintento se espera lo configurado, y se espera con el
    /// reloj que recibe el ciclo, no con el de verdad: la prueba no duerme.
    #[test]
    fn el_reintento_espera_lo_configurado_con_el_reloj_que_recibe() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_fallos(vec![
            Err(Error::MotorSinRespuesta("contención de GPU".into())),
            Ok(pedir("publicar", serde_json::json!({"texto": "Hecho."}))),
            Ok(Respuesta::Texto("Listo.".to_string())),
        ])
        .con_salud_fija(EstadoServidor::Listo);
        let limites = Limites {
            espera_reintento_motor: std::time::Duration::from_secs(5),
            ..Limites::default()
        };
        let mut reloj = crate::reloj::RelojDeMentira::default();

        let desenlace = atender_encargo_con_reloj(&mut motor, &mut r, vec![], &limites, &mut reloj);

        assert!(
            matches!(desenlace, Desenlace::Publicado(_)),
            "{desenlace:?}"
        );
        assert_eq!(reloj.esperas(), 1);
        assert_eq!(reloj.transcurrido(), std::time::Duration::from_secs(5));
    }

    #[test]
    fn un_fallo_transitorio_del_motor_seguido_de_respuesta_buena_entrega_el_encargo() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_fallos(vec![
            Err(Error::MotorSinRespuesta(
                "contención de GPU con Godot".into(),
            )),
            Ok(pedir(
                "publicar",
                serde_json::json!({"texto": "Completado tras reintento."}),
            )),
            Ok(Respuesta::Texto("Listo.".to_string())),
        ])
        .con_salud_fija(EstadoServidor::Listo);

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &Limites::default());

        assert!(
            matches!(desenlace, Desenlace::Publicado(ref t) if t.contains("Completado tras reintento"))
        );
    }

    #[test]
    fn un_fallo_persistente_aborta_tras_los_reintentos_configurados_y_declara_cuenta_y_salud() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_fallos(vec![
            Err(Error::MotorSinRespuesta("GPU timeout 1".into())),
            Err(Error::MotorSinRespuesta("GPU timeout 2".into())),
            Err(Error::MotorSinRespuesta("GPU timeout 3".into())),
        ])
        .con_salud_fija(EstadoServidor::Listo);

        let limites = Limites {
            max_reintentos_motor: 2,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(
                    motivo.contains("2 reintentos"),
                    "debe indicar 2 reintentos: {motivo}"
                );
                assert!(
                    motivo.contains("3 intentos en total"),
                    "debe indicar 3 intentos: {motivo}"
                );
                assert!(
                    motivo.contains("el servidor está listo y responde"),
                    "debe indicar que la salud era Listo: {motivo}"
                );
                assert!(
                    motivo.contains("No hay entrega"),
                    "debe reflejar que no hubo entrega: {motivo}"
                );
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    #[test]
    fn un_fallo_con_servidor_no_disponible_aborta_en_primer_intento_indicando_salud() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_fallos(vec![Err(Error::MotorSinRespuesta(
            "conexión rechazada".into(),
        ))])
        .con_salud_fija(EstadoServidor::NoDisponible);

        let limites = Limites {
            max_reintentos_motor: 3,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(
                    motivo.contains("1 intento"),
                    "debe indicar 1 intento: {motivo}"
                );
                assert!(
                    motivo.contains("el servidor no está disponible"),
                    "debe indicar NoDisponible: {motivo}"
                );
                assert!(
                    motivo.contains("conexión rechazada"),
                    "debe incluir el error: {motivo}"
                );
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }

    /// Lo que se sabe del encargo en curso, como lo pone la sesión.
    fn estado_del_encargo() -> EstadoDelFallo {
        EstadoDelFallo {
            encargo: crate::registro_tecnico::eventos::Huella::de("0123456789abcdef"),
            tokens: Some(30_000),
            ventana: Some(16_384),
            ..EstadoDelFallo::default()
        }
    }

    /// Una herramienta denegada queda en el registro con la
    /// categoría de su motivo, y nunca con la ruta que pidió el modelo.
    #[test]
    fn una_herramienta_denegada_se_anota_con_la_categoria_y_sin_la_ruta() {
        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let mut motor = MotorDoble::con_guion(vec![
            pedir(
                "leer_fichero",
                serde_json::json!({"ruta": "CENTINELA-FICHERO.py"}),
            ),
            pedir(
                "leer_fichero",
                serde_json::json!({"ruta": "../CENTINELA-RUTA"}),
            ),
            pedir("leer_fichero", serde_json::json!({})),
            pedir("leer_fichero", serde_json::json!({"ruta": "nota.txt"})),
            Respuesta::Texto("Terminado.".to_string()),
        ]);
        // Tres denegaciones seguidas de la misma herramienta no cortan el encargo.
        const DENEGACIONES_QUE_NO_CORTAN: u32 = 10;
        let limites = Limites {
            registro: registro.clone(),
            max_denegaciones_seguidas: DENEGACIONES_QUE_NO_CORTAN,
            ..Limites::default()
        };

        atender_encargo(&mut motor, &mut r, vec![], &limites);

        let lineas: Vec<String> = registro
            .lineas()
            .into_iter()
            .filter(|l| l.contains("herramienta leer_fichero"))
            .collect();
        assert_eq!(
            lineas,
            [
                "- programator I herramienta leer_fichero: denegada motivo=no_encontrado",
                "- programator I herramienta leer_fichero: denegada motivo=fuera_de_la_carpeta",
                "- programator I herramienta leer_fichero: denegada motivo=argumento_no_valido",
                "- programator I herramienta leer_fichero: concedida",
            ]
        );
    }

    /// Un rechazo HTTP del motor queda en el registro con su código real y su tipo, aunque no sea
    /// por la ventana.
    #[test]
    fn un_rechazo_del_motor_se_anota_con_su_codigo_real() {
        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let rechazo = crate::motor::Rechazo {
            estado_http: 503,
            tipo: crate::registro_tecnico::eventos::TipoDeRechazo::NoDisponible,
            pedidos: None,
            ventana: None,
        };
        let mut motor = MotorDoble::con_fallos(vec![Err(Error::MotorSinRespuesta("x".into()))])
            .con_salud_fija(EstadoServidor::NoDisponible)
            .con_rechazo(rechazo);
        let limites = Limites {
            registro: registro.clone(),
            ..Limites::default()
        };

        atender_encargo(&mut motor, &mut r, vec![], &limites);

        let lineas = registro.lineas().join("\n");
        assert!(
            lineas.contains("rechazo del motor: http=503 tipo=unavailable_error"),
            "{lineas}"
        );
        assert!(lineas.contains("motivo=motor_sin_respuesta"), "{lineas}");
    }

    /// El bloque de un desbordamiento lleva la huella del encargo y las cifras que dio el motor,
    /// y el corte su motivo.
    #[test]
    fn el_bloque_de_un_desbordamiento_lleva_encargo_tokens_y_ventana() {
        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let mut motor = MotorDoble::con_fallos(vec![Err(Error::VentanaDesbordada {
            pedidos: Some(91_725),
            ventana: Some(32_768),
            motivo: "no cabe".into(),
        })]);
        let limites = Limites {
            registro: registro.clone(),
            estado_del_encargo: estado_del_encargo(),
            ..Limites::default()
        };

        atender_encargo(&mut motor, &mut r, vec![], &limites);

        let lineas = registro.lineas().join("\n");
        assert!(
            lineas.contains("estado: encargo=0123456789abcdef intento=1 de"),
            "{lineas}"
        );
        assert!(lineas.contains("tokens=91725 ventana=32768"), "{lineas}");
        assert!(
            lineas.contains(
                "encargo cortado por el arnés: 0123456789abcdef motivo=ventana_desbordada"
            ),
            "{lineas}"
        );
    }

    /// Sin cifras del motor, el bloque lleva la ocupación medida antes de enviar y la ventana
    /// configurada.
    #[test]
    fn sin_cifras_del_motor_el_bloque_lleva_las_medidas() {
        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let mut motor = MotorDoble::con_fallos(vec![Err(Error::MotorSinRespuesta("x".into()))])
            .con_salud_fija(EstadoServidor::NoDisponible);
        let limites = Limites {
            registro: registro.clone(),
            estado_del_encargo: estado_del_encargo(),
            ..Limites::default()
        };

        atender_encargo(&mut motor, &mut r, vec![], &limites);

        let lineas = registro.lineas().join("\n");
        assert!(lineas.contains("tokens=30000 ventana=16384"), "{lineas}");
    }

    /// Cada corte del arnés deja su motivo como enumeración y la huella del encargo.
    #[test]
    fn los_cortes_del_arnes_anotan_su_motivo() {
        let casos: [(Vec<Respuesta>, u32, &str); 3] = [
            (
                vec![
                    pedir("leer_fichero", serde_json::json!({"ruta": "nota_0.txt"})),
                    pedir("leer_fichero", serde_json::json!({"ruta": "nota_1.txt"})),
                ],
                1,
                "motivo=tope_de_herramientas",
            ),
            (
                vec![
                    pedir("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
                    pedir("leer_fichero", serde_json::json!({"ruta": "../otra.txt"})),
                ],
                12,
                "motivo=denegaciones_seguidas",
            ),
            (
                vec![
                    Respuesta::Texto("[solicito leer_fichero]".to_string()),
                    Respuesta::Texto("[solicito leer_fichero]".to_string()),
                ],
                12,
                "motivo=etiqueta_como_texto",
            ),
        ];
        for (guion, max_herramientas, esperado) in casos {
            let (_dir, mut r) = repertorio();
            let registro =
                std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
            let mut motor = MotorDoble::con_guion(guion);
            let limites = Limites {
                max_herramientas,
                max_denegaciones_seguidas: 2,
                registro: registro.clone(),
                estado_del_encargo: estado_del_encargo(),
                ..Limites::default()
            };

            let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

            assert!(matches!(desenlace, Desenlace::Abortado(_)), "{desenlace:?}");
            let lineas = registro.lineas().join("\n");
            assert!(
                lineas.contains(&format!(
                    "encargo cortado por el arnés: 0123456789abcdef {esperado}"
                )),
                "{lineas}"
            );
        }
    }

    /// Fuera de plazo también deja su motivo.
    #[test]
    fn fuera_de_plazo_anota_su_motivo() {
        let (_dir, mut r) = repertorio();
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let mut motor = MotorDoble::con_guion(vec![Respuesta::Texto("nunca".into())]);
        let limites = Limites {
            plazo: Some(Plazo::con_reloj(|| true)),
            registro: registro.clone(),
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        assert!(
            matches!(desenlace, Desenlace::FueraDePlazo(_)),
            "{desenlace:?}"
        );
        let lineas = registro.lineas().join("\n");
        assert!(lineas.contains("motivo=fuera_de_plazo"), "{lineas}");
    }

    #[test]
    fn fallo_persistente_con_propuesta_escrita_nombra_la_propuesta_y_la_salud() {
        let (_dir, mut r) = repertorio();
        let mut motor = MotorDoble::con_fallos(vec![
            Ok(pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "avance.rs", "contenido": "fn avance(){}"}),
            )),
            Err(Error::MotorSinRespuesta("GPU pegada".into())),
            Err(Error::MotorSinRespuesta("GPU pegada de nuevo".into())),
        ])
        .con_salud_fija(EstadoServidor::Listo);

        let limites = Limites {
            max_reintentos_motor: 1,
            ..Limites::default()
        };

        let desenlace = atender_encargo(&mut motor, &mut r, vec![], &limites);

        match desenlace {
            Desenlace::Abortado(motivo) => {
                assert!(
                    motivo.contains("1 reintento"),
                    "cuenta de reintentos: {motivo}"
                );
                assert!(
                    motivo.contains("2 intentos en total"),
                    "total de intentos: {motivo}"
                );
                assert!(
                    motivo.contains("el servidor está listo y responde"),
                    "salud del servidor: {motivo}"
                );
                assert!(
                    motivo.contains("avance.rs"),
                    "debe nombrar la propuesta en disco: {motivo}"
                );
                assert!(
                    !motivo.contains("No hay entrega"),
                    "no debe decir que no hay entrega: {motivo}"
                );
            }
            otro => panic!("se esperaba Abortado: {otro:?}"),
        }
    }
}
