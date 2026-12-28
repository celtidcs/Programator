//! Lo que puede llevar el registro técnico: una lista cerrada de eventos.
//!
//! **Por construcción, ningún evento lleva datos del usuario**: así no depende de que cada
//! llamada se acuerde de no pasarlos. Sus campos son números, duraciones,
//! enumeraciones y textos `&'static str` del propio código. Las únicas cadenas que vienen de fuera,
//! el nombre del fichero del modelo, el de la GPU y los tipos de la caché, pasan por
//! [`Identificador`], que se queda con el último componente de una ruta y solo con letras, cifras y
//! `._- `; y la huella de un encargo, por [`Huella`], que solo admite sus 16 cifras hexadecimales.

use crate::motor::compilacion::NumeroDeCompilacion;
use crate::protocolo::identificador::LARGO_DEL_IDENTIFICADOR;
use std::time::Duration;

/// Quién produce la línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origen {
    Programator,
    LlamaServer,
}

/// Cuánto importa la línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gravedad {
    Info,
    Aviso,
    Error,
}

/// La parte de Programator donde pasó algo, para el bloque de fallo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Componente {
    Arranque,
    Configuracion,
    Motor,
    Canal,
    Arnes,
    Herramienta,
    Verificacion,
    Banco,
    Revision,
}

/// Cómo terminó una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinDeLaSesion {
    /// El bucle del agente terminó sin error.
    Normal,
    /// Un error la paró.
    PorError,
    /// La persona pulsó Ctrl+C en la terminal (`motor::proceso::registrar_cierre_ordenado`).
    PorCtrlC,
    /// En Linux, llegó `SIGTERM`: un `kill`, o el sistema que se apaga.
    PorSenalDeTerminar,
    /// En Linux, llegó `SIGHUP`: se cerró la terminal.
    PorCierreDeLaTerminal,
    /// En Windows, un aviso de la consola: Ctrl+C, Ctrl+Break o su cierre, que no se distinguen.
    PorAvisoDeLaConsola,
}

/// Por qué cortó el arnés un encargo antes de que el modelo cerrara. Lo que no cabía en la ventana
/// tiene su propio evento, [`EventoTecnico::EncargoSinEnviar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoDelCorte {
    /// Pasó de `[ciclo] max_herramientas_por_encargo`.
    TopeDeHerramientas,
    /// Insistió en una herramienta denegada hasta `[ciclo] max_denegaciones_seguidas`.
    DenegacionesSeguidas,
    /// Escribió la etiqueta de una herramienta como texto hasta el mismo tope.
    EtiquetaComoTexto,
    /// El motor no respondió y no se reintentó más (`[ciclo] max_reintentos_motor`).
    MotorSinRespuesta,
    /// El motor rechazó la conversación por no caber en la ventana; no se reintenta.
    VentanaDesbordada,
    /// Se acabó el plazo del encargo.
    FueraDePlazo,
}

/// El estado de un encargo, sin nada del encargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoTecnico {
    Pendiente,
    EnCurso,
    Atendido,
    Cancelado,
    Cerrado,
    Visto,
}

impl From<crate::arnes::registro_de_encargos::EstadoDelEncargo> for EstadoTecnico {
    fn from(estado: crate::arnes::registro_de_encargos::EstadoDelEncargo) -> Self {
        use crate::arnes::registro_de_encargos::EstadoDelEncargo as E;
        match estado {
            E::Pendiente => Self::Pendiente,
            E::EnCurso => Self::EnCurso,
            E::Atendido => Self::Atendido,
            E::Cancelado => Self::Cancelado,
            E::Cerrado => Self::Cerrado,
            E::Visto => Self::Visto,
        }
    }
}

/// Un nombre técnico que viene de fuera (el fichero del modelo, la GPU), reducido a lo que no
/// puede llevar datos del usuario: el último componente de una ruta, solo con letras y cifras
/// ASCII y `._- `, y como mucho [`LARGO_MAXIMO_DEL_IDENTIFICADOR`] caracteres.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identificador(String);

/// Cuánto puede medir un [`Identificador`]: el nombre de un GGUF de Hugging Face cabe de sobra
/// (`Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf`, 46).
pub const LARGO_MAXIMO_DEL_IDENTIFICADOR: usize = 96;

impl Identificador {
    /// El identificador de `texto`: si es una ruta, solo su último componente.
    pub fn de(texto: &str) -> Self {
        let ultimo = texto.rsplit(['/', '\\']).next().unwrap_or_default();
        Self(
            ultimo
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
                .take(LARGO_MAXIMO_DEL_IDENTIFICADOR)
                .collect(),
        )
    }

    pub fn como_texto(&self) -> &str {
        &self.0
    }
}

/// La huella de un encargo: sus 16 cifras hexadecimales (`protocolo::identificador`), que no dicen
/// nada de él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Huella(String);

impl Huella {
    /// La huella, si `texto` lo es: exactamente [`LARGO_DEL_IDENTIFICADOR`] cifras hexadecimales.
    /// `None` si trae otra cosa o tiene otro largo, aunque sean cifras: así no puede colarse en el
    /// registro un número largo que venga del encargo.
    pub fn de(texto: &str) -> Option<Self> {
        (texto.len() == LARGO_DEL_IDENTIFICADOR && texto.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| Self(texto.to_ascii_lowercase()))
    }

    pub fn como_texto(&self) -> &str {
        &self.0
    }
}

/// El tipo de un rechazo de `llama-server`, contrastado con una lista fija: los `type_str` de
/// `format_error_response` en `tools/server/server-common.cpp`, etiqueta `b13368` de
/// ggml-org/llama.cpp
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server-common.cpp#L100-L143),
/// los mismos ocho que en b10993 y b12977. Son también los únicos `…_error` que escribe a mano el
/// resto de `tools/server` de b13368 (el 401 de la clave y el 403 de `--cors-origins` en
/// `server-http.cpp`, y los avisos de la transcripción en tiempo real de `server-context.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoDeRechazo {
    /// `invalid_request_error` (HTTP 400).
    PeticionInvalida,
    /// `authentication_error` (HTTP 401).
    Autenticacion,
    /// `not_found_error` (HTTP 404).
    NoEncontrado,
    /// `server_error` (HTTP 500).
    Servidor,
    /// `permission_error` (HTTP 403).
    Permiso,
    /// `not_supported_error` (HTTP 501).
    NoAdmitido,
    /// `unavailable_error` (HTTP 503).
    NoDisponible,
    /// `exceed_context_size_error` (HTTP 400).
    VentanaDesbordada,
    /// Sin `type`, o uno que no está en la lista.
    Otro,
}

/// La lista fija: el `type` del JSON de error de llama-server b13368 y su tipo.
pub const TIPOS_DE_RECHAZO: [(&str, TipoDeRechazo); 8] = [
    ("invalid_request_error", TipoDeRechazo::PeticionInvalida),
    ("authentication_error", TipoDeRechazo::Autenticacion),
    ("not_found_error", TipoDeRechazo::NoEncontrado),
    ("server_error", TipoDeRechazo::Servidor),
    ("permission_error", TipoDeRechazo::Permiso),
    ("not_supported_error", TipoDeRechazo::NoAdmitido),
    ("unavailable_error", TipoDeRechazo::NoDisponible),
    (
        "exceed_context_size_error",
        TipoDeRechazo::VentanaDesbordada,
    ),
];

impl TipoDeRechazo {
    /// El tipo de `tipo`, el campo `type` del error: [`TipoDeRechazo::Otro`] si falta o no está en
    /// [`TIPOS_DE_RECHAZO`]. El texto de fuera no se guarda: solo decide la variante.
    pub fn del_tipo(tipo: Option<&str>) -> Self {
        TIPOS_DE_RECHAZO
            .iter()
            .find(|(nombre, _)| Some(*nombre) == tipo)
            .map_or(Self::Otro, |(_, variante)| *variante)
    }

    /// Su nombre en el registro: el `type` de llama-server, o «otro».
    pub fn nombre(self) -> &'static str {
        TIPOS_DE_RECHAZO
            .iter()
            .find(|(_, variante)| *variante == self)
            .map_or(NOMBRE_DEL_RECHAZO_DESCONOCIDO, |(nombre, _)| *nombre)
    }
}

/// Lo que se escribe como tipo de un rechazo que no está en la lista.
const NOMBRE_DEL_RECHAZO_DESCONOCIDO: &str = "otro";

/// Un evento técnico. Lista cerrada: añadir uno es añadir aquí su variante y su texto en
/// `mensajes::texto_del_evento`.
#[derive(Debug, Clone, PartialEq)]
pub enum EventoTecnico {
    /// Empezó una sesión.
    SesionIniciada {
        version: &'static str,
        sistema: &'static str,
    },
    /// Las claves numéricas de la configuración que deciden la ventana.
    Ventana {
        contexto: u32,
        /// Las conversaciones en paralelo: cada una tiene `contexto / paralelo` de ventana.
        paralelo: u32,
        bytes_por_token: u32,
        tope_novedades_porcentaje: u32,
        reserva_para_la_respuesta: u32,
        umbral_aviso_contexto: u32,
    },
    /// El equipo medido.
    Equipo {
        gpu: Option<Identificador>,
        vram_mib: Option<u64>,
        ram_mib: Option<u64>,
    },
    /// Se lanzó `llama-server`.
    MotorArrancado {
        modelo: Identificador,
        capas_en_tarjeta: Option<u32>,
        capas_del_modelo: Option<u32>,
        /// Las primeras capas cuyos expertos se quedan en la RAM.
        expertos_en_ram: u32,
        /// Las primeras capas cuya FFN se queda en la RAM.
        ffn_en_ram: u32,
        /// Si la caché se queda en la RAM.
        cache_en_ram: bool,
        /// Cuántos patrones de `tensores_en_cpu` mandan tensores a la RAM. No se copian: los escribe
        /// el usuario.
        patrones_en_ram: usize,
        /// Los tipos de la caché de claves y de la de valores, solo si no son el de `cache_kv`.
        cache_k: Option<Identificador>,
        cache_v: Option<Identificador>,
    },
    /// Programator vio listo por primera vez el motor que lanzó. `tardo` va desde que lo lanzó
    /// hasta esa comprobación, que se hace antes de atender un encargo (o, si se espera la carga,
    /// cada `motores::preparar::LATIDO_DE_CARGA`): puede pasar de lo que tardó de verdad en cargar
    /// en hasta un intervalo de sondeo del canal.
    MotorListo { tardo: Duration },
    /// El proceso del motor terminó.
    MotorTerminado {
        codigo: Option<i32>,
        /// La señal que lo terminó, en Linux.
        senal: Option<i32>,
        vivo: Duration,
    },
    /// Se reintenta una llamada al motor.
    Reintento { intento: u32, de: u32 },
    /// El motor contestó a una petición con un código HTTP de error: el código real y el tipo.
    Rechazo {
        estado_http: u16,
        tipo: TipoDeRechazo,
        pedidos: Option<u32>,
        ventana: Option<u32>,
    },
    /// Lo que ocupa una conversación antes de enviarla.
    Ocupacion {
        tokens: u32,
        contada: bool,
        ventana: u32,
    },
    /// El motor no pudo contar y se estimó.
    CuentaNoDisponible,
    /// Las novedades pasaron del tope.
    NovedadesRecortadas {
        buzones: usize,
        bytes_omitidos: usize,
    },
    /// Llegó un encargo.
    EncargoLlegado { encargo: Option<Huella> },
    /// Se empezó a atender.
    EncargoEmpezado { encargo: Option<Huella> },
    /// Se publicó su desenlace.
    EncargoTerminado {
        encargo: Option<Huella>,
        estado: EstadoTecnico,
    },
    /// No se envió porque no cabía.
    EncargoSinEnviar {
        encargo: Option<Huella>,
        tokens: u32,
        cabe: u32,
    },
    /// El arnés cortó el encargo antes de que el modelo cerrara.
    EncargoCortado {
        encargo: Option<Huella>,
        motivo: MotivoDelCorte,
    },
    /// El modelo pidió una herramienta del repertorio: concedida (`None`) o denegada, con la
    /// categoría del motivo, nunca su texto, que puede nombrar la ruta pedida.
    Herramienta {
        nombre: &'static str,
        denegada: Option<crate::arnes::herramientas::CategoriaDeLaDenegacion>,
    },
    /// Una línea de llama-server que pasó el filtro, ya reducida.
    LineaDelMotor {
        /// La marca de tiempo del motor, en microsegundos desde que arrancó.
        marca: Option<u64>,
        nivel: char,
        componente: &'static str,
        funcion: &'static str,
        campos: Vec<(&'static str, i64)>,
        /// El nombre del fichero del modelo, en la línea que lo carga.
        modelo: Option<Identificador>,
    },
    /// Cuántas líneas de llama-server no pasaron el filtro.
    LineasDelMotorOmitidas { cuantas: u64 },
    /// Un fallo, con cómo se llegó y por dónde investigar (`fallo`).
    Fallo(Box<super::fallo::BloqueDeFallo>),
    /// Un pánico: dónde del código pasó y en qué hilo; nunca su mensaje.
    Panico {
        ubicacion: super::fallo::UbicacionDelCodigo,
        linea: u32,
        hilo: Option<Identificador>,
    },
    /// Al arrancar, la puesta al día del motor probó una compilación descargada: la compilación
    /// que había, la nueva y en qué quedó. Solo números y una enumeración: nunca rutas.
    MotorPuestoAlDia {
        anterior: Option<NumeroDeCompilacion>,
        nueva: NumeroDeCompilacion,
        resultado: ResultadoDeLaPuestaAlDia,
    },
    /// Falta una capa del aislamiento del código del modelo y se ejecuta igualmente: solo su
    /// nombre, de una lista cerrada (`aislamiento::Carencia`).
    AislamientoIncompleto {
        carencia: crate::aislamiento::Carencia,
    },
    /// Una ruta de las que lee el código del modelo no se le pudo dar y se saltó: ni la ruta ni la
    /// causa, que van solo a la terminal.
    RutaDelCodigoSaltada,
    /// Terminó la sesión.
    SesionTerminada { fin: FinDeLaSesion },
}

/// En qué quedó la adopción de una compilación del motor al arrancar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultadoDeLaPuestaAlDia {
    /// Pasó la comprobación y es el motor desde ahora.
    Adoptada,
    /// No pasó la comprobación: sigue la anterior y esta no se vuelve a probar.
    Rechazada,
}

impl ResultadoDeLaPuestaAlDia {
    /// Su nombre en el registro.
    pub fn nombre(self) -> &'static str {
        match self {
            ResultadoDeLaPuestaAlDia::Adoptada => "adoptada",
            ResultadoDeLaPuestaAlDia::Rechazada => "rechazada",
        }
    }
}

impl EventoTecnico {
    /// Quién lo produce.
    pub fn origen(&self) -> Origen {
        match self {
            Self::LineaDelMotor { .. } => Origen::LlamaServer,
            _ => Origen::Programator,
        }
    }

    /// Cuánto importa.
    pub fn gravedad(&self) -> Gravedad {
        match self {
            Self::Fallo(_)
            | Self::Panico { .. }
            | Self::MotorTerminado { .. }
            | Self::EncargoSinEnviar { .. } => Gravedad::Error,
            Self::Reintento { .. }
            | Self::Rechazo { .. }
            | Self::CuentaNoDisponible
            | Self::NovedadesRecortadas { .. }
            | Self::EncargoCortado { .. }
            | Self::AislamientoIncompleto { .. }
            | Self::RutaDelCodigoSaltada
            | Self::MotorPuestoAlDia {
                resultado: ResultadoDeLaPuestaAlDia::Rechazada,
                ..
            } => Gravedad::Aviso,
            Self::LineaDelMotor { nivel: 'E', .. } => Gravedad::Error,
            Self::LineaDelMotor { nivel: 'W', .. } => Gravedad::Aviso,
            _ => Gravedad::Info,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_identificador_se_queda_con_el_nombre_del_fichero() {
        let id = Identificador::de(r"C:\Users\x\CENTINELA-RUTA\modelos\Devstral-Q4_K_M.gguf");
        assert_eq!(id.como_texto(), "Devstral-Q4_K_M.gguf");
        let id = Identificador::de("/home/CENTINELA-RUTA/m.gguf");
        assert_eq!(id.como_texto(), "m.gguf");
    }

    #[test]
    fn el_identificador_quita_lo_que_no_es_un_nombre_tecnico() {
        let id = Identificador::de("NVIDIA GeForce «RTX» 3060\n> cita");
        assert_eq!(id.como_texto(), "NVIDIA GeForce RTX 3060 cita");
        let largo = Identificador::de(&"a".repeat(500));
        assert_eq!(largo.como_texto().len(), LARGO_MAXIMO_DEL_IDENTIFICADOR);
    }

    #[test]
    fn la_huella_solo_admite_cifras_hexadecimales() {
        assert_eq!(
            Huella::de("0123abcdEF456789").map(|h| h.como_texto().to_string()),
            Some("0123abcdef456789".to_string())
        );
        assert_eq!(Huella::de("CENTINELA-ENCARGO-7f3a"), None);
        assert_eq!(Huella::de(""), None);
    }

    /// Solo vale el largo de un identificador de encargo: ni una cifra más ni una menos.
    #[test]
    fn la_huella_solo_admite_el_largo_de_un_identificador() {
        assert_eq!(LARGO_DEL_IDENTIFICADOR, 16);
        assert!(Huella::de(&"a".repeat(LARGO_DEL_IDENTIFICADOR)).is_some());
        assert_eq!(Huella::de(&"a".repeat(LARGO_DEL_IDENTIFICADOR - 1)), None);
        assert_eq!(Huella::de(&"a".repeat(LARGO_DEL_IDENTIFICADOR + 1)), None);
        assert_eq!(Huella::de("7f3a"), None);
        assert_eq!(Huella::de(&"0".repeat(64)), None);
        // Con el largo justo, una palabra que no es hexadecimal tampoco pasa.
        assert_eq!(Huella::de("CENTINELAZORRO12"), None);
    }

    /// El tipo de un rechazo sale de la lista fija; lo que no está en ella es «otro», sin guardarlo.
    #[test]
    fn el_tipo_del_rechazo_se_contrasta_con_la_lista_fija() {
        assert_eq!(
            TipoDeRechazo::del_tipo(Some("unavailable_error")),
            TipoDeRechazo::NoDisponible
        );
        assert_eq!(
            TipoDeRechazo::del_tipo(Some("server_error")),
            TipoDeRechazo::Servidor
        );
        assert_eq!(
            TipoDeRechazo::del_tipo(Some("CENTINELA-MODELO")),
            TipoDeRechazo::Otro
        );
        assert_eq!(TipoDeRechazo::del_tipo(None), TipoDeRechazo::Otro);
        for (nombre, variante) in TIPOS_DE_RECHAZO {
            assert_eq!(variante.nombre(), nombre);
        }
        assert_eq!(TipoDeRechazo::Otro.nombre(), "otro");
    }

    #[test]
    fn el_estado_tecnico_sale_del_estado_del_encargo() {
        use crate::arnes::registro_de_encargos::EstadoDelEncargo;
        assert_eq!(
            EstadoTecnico::from(EstadoDelEncargo::Cerrado),
            EstadoTecnico::Cerrado
        );
    }

    #[test]
    fn las_lineas_del_motor_son_de_llama_server_y_lo_demas_de_programator() {
        let linea = EventoTecnico::LineaDelMotor {
            marca: None,
            nivel: 'E',
            componente: "srv",
            funcion: "send_error",
            campos: Vec::new(),
            modelo: None,
        };
        assert_eq!(linea.origen(), Origen::LlamaServer);
        assert_eq!(linea.gravedad(), Gravedad::Error);
        assert_eq!(
            EventoTecnico::CuentaNoDisponible.origen(),
            Origen::Programator
        );
    }

    /// Una compilación rechazada al ponerse al día es un aviso; una adoptada, información.
    #[test]
    fn la_puesta_al_dia_rechazada_es_un_aviso() {
        let evento = |resultado| EventoTecnico::MotorPuestoAlDia {
            anterior: None,
            nueva: NumeroDeCompilacion::desde_texto("b1").unwrap(),
            resultado,
        };
        assert_eq!(
            evento(ResultadoDeLaPuestaAlDia::Rechazada).gravedad(),
            Gravedad::Aviso
        );
        assert_eq!(
            evento(ResultadoDeLaPuestaAlDia::Adoptada).gravedad(),
            Gravedad::Info
        );
    }

    /// Un encargo que no se envió porque no cabía es un error, no un aviso: el encargo no se
    /// atendió.
    #[test]
    fn un_encargo_sin_enviar_es_un_error() {
        let sin_enviar = EventoTecnico::EncargoSinEnviar {
            encargo: None,
            tokens: 9,
            cabe: 1,
        };
        assert_eq!(sin_enviar.gravedad(), Gravedad::Error);
    }
}
