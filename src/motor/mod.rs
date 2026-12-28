//! Capa de inferencia. No sabe qué es un buzón, ni un agente, ni el protocolo: solo conversa.
//! Esa ignorancia deliberada es lo que permite probar todo lo demás sin encender la GPU.

pub mod aviso_al_autor;
pub mod binario;
pub mod cabida;
pub mod carpeta_de_modelos;
pub mod clave;
pub mod compatibilidad;
pub mod compilacion;
pub mod comprobacion;
pub mod consumo;
pub mod continuidad;
pub mod cuenta;
pub mod declaracion;
pub mod doble;
pub mod encaje;
pub mod encaje_historico;
pub mod escucha;
pub mod ficha;
pub mod fichero_de_modelo;
pub mod flujo;
pub mod gguf;
pub mod hardware;
pub mod llama;
pub mod mensajes;
pub mod modelo_entero;
pub mod partes;
pub mod proceso;
pub mod puesta_al_dia;
pub mod soltar;
pub mod tarjeta_del_motor;
pub mod tipos_tensor;
pub mod topes;
pub mod ventana;
pub mod version_del_motor;

/// Dirección local en la que se confina la comunicación con el motor de inferencia.
///
/// **Invariante de seguridad de confinamiento**: Programator arranca y gestiona `llama-server`
/// exclusivamente en la interfaz de bucle invertido local (`127.0.0.1`). Exponer el motor a
/// interfaces de red externas (`0.0.0.0` o IPs de red) permitiría acceso no autenticado a la GPU
/// y al proceso del servidor, violando el principio de confinamiento estricto.
pub(crate) const ANFITRION_LOCAL: &str = "127.0.0.1";

/// Rutas de la API de `llama-server` que usa Programator (`tools/server/README.md` de llama.cpp):
/// la de salud, la de propiedades, que solo tiene `llama-server`, y la de conversación, la
/// compatible con OpenAI.
pub(crate) const RUTA_SALUD: &str = "/health";
pub(crate) const RUTA_PROPIEDADES: &str = "/props";
pub(crate) const RUTA_CONVERSACION: &str = "/v1/chat/completions";

/// La ruta que dice si queda sitio para otra petición: con `fail_on_no_slot=1` contesta 503 si no
/// lo hay. Viene activada de fábrica y se quita con `--no-slots` («GET `/slots`», en
/// https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/README.md).
pub(crate) const RUTA_SITIO_LIBRE: &str = "/slots?fail_on_no_slot=1";

/// La dirección base del motor en `puerto`, siempre en `ANFITRION_LOCAL`.
pub(crate) fn url_local(puerto: u16) -> String {
    format!("http://{ANFITRION_LOCAL}:{puerto}")
}

use crate::error::Resultado;

/// Quién habla en un turno de la conversación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Papel {
    Sistema,
    Usuario,
    Modelo,
    /// El resultado de una llamada a herramienta, enlazado con ella por su identificador.
    Herramienta,
}

/// Una llamada a herramienta ya hecha, tal como queda en el historial.
///
/// **Por qué el historial guarda la llamada entera.** Si el turno del modelo se guardara solo como
/// un texto como `[solicito escribir_propuesta]`, sin argumentos, el modelo no vería lo que acaba
/// de escribir y lo volvería a generar, una y otra vez, con el mismo fichero.
#[derive(Debug, Clone, PartialEq)]
pub struct Llamada {
    pub id: String,
    pub nombre: String,
    pub argumentos: serde_json::Value,
}

/// Un turno de la conversación.
///
/// Se puede comparar porque el cliente del motor necesita saber si una conversación continúa la
/// anterior (`motor::continuidad`).
#[derive(Debug, Clone, PartialEq)]
pub struct Mensaje {
    pub papel: Papel,
    pub contenido: String,
    /// En un turno del modelo, la llamada que hizo; en un resultado, la llamada a la que responde.
    pub llamada: Option<Llamada>,
}

impl Mensaje {
    /// Un turno de texto, sin llamada.
    pub fn nuevo(papel: Papel, contenido: impl Into<String>) -> Self {
        Self {
            papel,
            contenido: contenido.into(),
            llamada: None,
        }
    }

    /// El turno en que el modelo llamó a una herramienta.
    pub fn llamada_del_modelo(llamada: Llamada) -> Self {
        Self {
            papel: Papel::Modelo,
            contenido: String::new(),
            llamada: Some(llamada),
        }
    }

    /// Lo que el arnés contesta a una llamada.
    pub fn resultado_de(llamada: &Llamada, contenido: impl Into<String>) -> Self {
        Self {
            papel: Papel::Herramienta,
            contenido: contenido.into(),
            llamada: Some(llamada.clone()),
        }
    }
}

/// Petición del modelo para usar una herramienta del repertorio.
#[derive(Debug, Clone)]
pub struct SolicitudHerramienta {
    pub nombre: String,
    pub argumentos: serde_json::Value,
}

/// Lo que devuelve el modelo en un turno.
#[derive(Debug, Clone)]
pub enum Respuesta {
    Texto(String),
    Herramienta(SolicitudHerramienta),
    /// El motor cortó la respuesta antes de que el modelo terminara, porque se acabó el contexto
    /// o el tope de tokens. Lleva lo que llegó a escribir, que suele ser nada: un modelo que razona
    /// sin parar llena así el contexto, y sin esta variante el arnés lo contaría como «no invocó
    /// herramientas».
    Cortada(String),
}

/// Por qué hay que cortar una respuesta que el motor todavía está escribiendo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotivoParaCortar {
    /// Cancelaron el encargo; lleva quién.
    Cancelado(String),
    /// Se acabó el tiempo máximo del encargo.
    FueraDePlazo,
}

impl From<MotivoParaCortar> for crate::error::Error {
    fn from(motivo: MotivoParaCortar) -> Self {
        match motivo {
            MotivoParaCortar::Cancelado(quien) => Self::MotorCancelado(quien),
            MotivoParaCortar::FueraDePlazo => Self::MotorFueraDePlazo,
        }
    }
}

/// Lo que vigila una respuesta mientras se genera: si hay que cortarla, y cada cuánto se mira.
#[derive(Clone, Copy)]
pub struct Vigilancia<'a> {
    /// Por qué hay que cortarla ya, si hay que hacerlo.
    pub cortar: &'a dyn Fn() -> Option<MotivoParaCortar>,
    /// `[ciclo] mirar_cancelacion_cada_ms`.
    pub mirar_cada: std::time::Duration,
}

/// La comprobación de una vigilancia que no corta.
fn nada_la_corta() -> Option<MotivoParaCortar> {
    None
}

impl Vigilancia<'static> {
    /// Una vigilancia que nunca corta: la de quien no tiene por qué cortar.
    pub fn ninguna() -> Self {
        Self {
            cortar: &nada_la_corta,
            mirar_cada: std::time::Duration::from_millis(
                crate::config::MIRAR_CANCELACION_POR_DEFECTO_MS,
            ),
        }
    }
}

/// Una respuesta HTTP de error del motor, reducida a lo técnico: su código, su tipo contrastado
/// con la lista fija de llama-server y, si no cabía, los tokens pedidos y la ventana. Nada de su
/// texto, que puede citar la conversación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rechazo {
    pub estado_http: u16,
    pub tipo: crate::registro_tecnico::eventos::TipoDeRechazo,
    pub pedidos: Option<u32>,
    pub ventana: Option<u32>,
}

impl Rechazo {
    /// El evento con que se anota en el registro técnico.
    pub fn evento(self) -> crate::registro_tecnico::EventoTecnico {
        crate::registro_tecnico::EventoTecnico::Rechazo {
            estado_http: self.estado_http,
            tipo: self.tipo,
            pedidos: self.pedidos,
            ventana: self.ventana,
        }
    }
}

/// Cualquier cosa capaz de responder a una conversación.
pub trait Motor {
    fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta>;

    /// Como `responder`, pero cortando la respuesta en curso si lo dice `vigilancia`: devuelve
    /// `Error::MotorCancelado` si cancelaron el encargo y `Error::MotorFueraDePlazo` si se acabó su
    /// tiempo. Por defecto no corta, y las dos cosas solo se ven entre una llamada y la siguiente.
    fn responder_vigilando(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Respuesta> {
        let _ = vigilancia;
        self.responder(conversacion)
    }

    /// Comprueba la salud del motor de inferencia sin lanzar una inferencia completa.
    ///
    /// Permite determinar si un fallo fue ocasionado por contención transitoria
    /// (GPU ocupada por otros procesos) o si el motor ha caído definitivamente.
    fn comprobar_salud(&mut self) -> proceso::EstadoServidor {
        proceso::EstadoServidor::Listo
    }

    /// Si sigue habiendo alguien en el puerto del motor cuando `comprobar_salud` dice que no está
    /// disponible: un motor muy cargado puede no contestar a tiempo sin haberse cerrado. Por
    /// defecto, no: el que no habla por un puerto y no está disponible, no está.
    fn sigue_escuchando(&mut self) -> bool {
        false
    }

    /// Si el motor sigue con una petición anterior y no puede empezar otra todavía. Por defecto, no:
    /// un motor que no lo sabe decir no hace esperar a nadie.
    fn ocupado(&mut self) -> bool {
        false
    }

    /// Tokens y tiempos de la última respuesta, si el motor los cuenta. Por defecto, `None`: un
    /// motor que no los conoce no tiene que hacer nada.
    fn ultimo_consumo(&self) -> Option<Consumo> {
        None
    }

    /// El rechazo HTTP de la última petición, si el motor contestó con un código de error. Lo
    /// borra cada petición nueva (`responder_vigilando` y `contar_tokens`). Por defecto, `None`:
    /// un motor que no habla HTTP no rechaza así.
    fn ultimo_rechazo(&self) -> Option<Rechazo> {
        None
    }

    /// Cuántos tokens ocupa la conversación, contados por el propio motor con la plantilla del
    /// modelo y las herramientas. `Ok(None)` es un motor que no sabe contar: el arnés estima por
    /// bytes. Un `Err` es una cuenta que se intentó y falló; el arnés también estima entonces.
    ///
    /// No tiene implementación por defecto a propósito: un motor que envuelve a otro (el que mide
    /// el consumo del banco, el que registra la conversación) tiene que reenviarla, y si el rasgo
    /// diera `Ok(None)` por defecto, olvidar el reenvío pasaría a estimar sin ningún aviso. Así el
    /// compilador obliga a cada motor a decidir qué contesta.
    ///
    /// Se deja de contar si lo dice `vigilancia`, con los mismos errores que
    /// `responder_vigilando`: un motor colgado tampoco contesta a esto.
    fn contar_tokens(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Option<u32>>;
}

pub use consumo::Consumo;
pub use doble::MotorDoble;
pub use gguf::MetadatosModelo;
pub use llama::MotorLlama;

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_url_del_motor_va_siempre_al_bucle_local() {
        assert_eq!(url_local(8080), "http://127.0.0.1:8080");
    }
}
