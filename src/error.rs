//! Tipos de error del proyecto. Ningún módulo entra en pánico: todo se propaga.

use std::path::PathBuf;

/// Error de cualquier operación de Programator.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no se pudo leer «{ruta}»: {causa}")]
    Lectura {
        ruta: PathBuf,
        causa: std::io::Error,
    },

    #[error("no se pudo escribir «{ruta}»: {causa}")]
    Escritura {
        ruta: PathBuf,
        causa: std::io::Error,
    },

    #[error("configuración inválida: {0}")]
    Configuracion(String),

    /// Un fallo de configuración de la carpeta de trabajo. Se lee igual que `Configuracion`, pero
    /// el consejo del arranque sale de la variante y no de buscar palabras en el texto, que
    /// lleva rutas del usuario.
    #[error("configuración inválida: {0}")]
    ConfiguracionDeLaCarpeta(String),

    /// Se cerró sin elegir la ventana que pide la carpeta de trabajo. No es un fallo de la
    /// configuración, que puede pedir a propósito que se pregunte siempre
    /// (`[carpeta] preguntar_siempre`): lo decidió la persona.
    #[error("{0}")]
    SinCarpetaElegida(String),

    /// Un fallo de configuración del motor: su binario, su modelo o su arranque. Se lee igual que
    /// `Configuracion`, por la misma razón que `ConfiguracionDeLaCarpeta`.
    #[error("configuración inválida: {0}")]
    ConfiguracionDelMotor(String),

    /// El motor no llega a empezar: su fichero está dañado o es de otro equipo, o le falta una de
    /// sus bibliotecas. No es un fallo de la configuración, así que no se lee como tal; el texto ya
    /// dice cómo reponerlo.
    #[error("{0}")]
    MotorQueNoEmpieza(String),

    #[error("ruta fuera del ámbito permitido: «{0}»")]
    FueraDeAmbito(PathBuf),

    /// Una ruta pedida dentro del ámbito con un tramo que Windows leería como otro fichero (acaba
    /// en punto o espacio, lleva `:` o un carácter reservado, o es un dispositivo como `NUL`).
    /// Lleva la ruta y el motivo de `plataforma::nombres`.
    #[error("nombre de fichero no válido en «{ruta}»: {motivo}")]
    NombreNoValido { ruta: PathBuf, motivo: String },

    #[error("el motor local no respondió: {0}")]
    MotorSinRespuesta(String),

    /// El motor rechazó la petición porque no cabe en su ventana de contexto. Reintentarla da lo
    /// mismo, porque se manda la misma conversación. Lleva los tokens pedidos y la ventana si el
    /// motor los dio, y el mismo texto que antes de la 1.5.0 llevaba `MotorSinRespuesta`.
    #[error("el motor local no respondió: {motivo}")]
    VentanaDesbordada {
        pedidos: Option<u32>,
        ventana: Option<u32>,
        motivo: String,
    },

    /// Se cortó la respuesta del motor a mitad porque cancelaron el encargo; lleva quién.
    #[error("respuesta cortada: {0} canceló el encargo")]
    MotorCancelado(String),

    /// Se cortó la respuesta del motor a mitad porque se acabó el tiempo máximo del encargo.
    #[error("respuesta cortada: se acabó el tiempo máximo del encargo")]
    MotorFueraDePlazo,

    #[error("propuesta de poda descartada: {0}")]
    PodaInvalida(String),

    #[error("cabecera GGUF inválida en «{ruta}»: {causa}")]
    GgufInvalido {
        ruta: PathBuf,
        causa: String,
        /// El fichero acaba antes de lo que dice su propia cabecera: es una copia a medias, y no un
        /// formato que Programator no entienda.
        cortado: bool,
    },

    #[error("banco de modelos: {0}")]
    Banco(String),

    #[error("registro de modelos: {0}")]
    Registro(String),

    #[error("no se pudo aislar la orden: {0}")]
    Aislamiento(String),

    #[error("revisión de modelos: {0}")]
    Revision(String),

    /// Un modelo que el motor instalado no carga no se descarga: nadie dijo que sí, nadie podía
    /// decirlo o es la revisión autónoma, que lo anota como no evaluado.
    #[error("revisión de modelos: {0}")]
    ModeloQueElMotorNoCarga(String),

    #[error("cola de encargos pendientes: {0}")]
    Pendientes(String),

    #[error("registro de encargos: {0}")]
    RegistroDeEncargos(String),

    #[error("registro de entregas: {0}")]
    RegistroDeEntregas(String),

    /// La puesta al día del motor no pudo traer la lista, descargar, adoptar o volver atrás.
    #[error("puesta al día del motor: {0}")]
    PuestaAlDiaDelMotor(String),

    /// Un cambio del motor no se pudo terminar ni deshacer: sus ficheros están repartidos entre dos
    /// carpetas y hay una marca que lo dice, con la que el arranque siguiente lo termina. Lleva la
    /// causa. Es aparte de [`Error::PuestaAlDiaDelMotor`] porque aquí el motor no sigue como estaba.
    #[error("el cambio del motor se quedó a medias: {0}")]
    MotorAMedias(String),
}

/// Alias corto para los resultados del proyecto.
pub type Resultado<T> = std::result::Result<T, Error>;
