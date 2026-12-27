//! El aislamiento de ficheros del código del modelo en Linux, con Landlock.
//!
//! El código que escribe el modelo y que Programator ejecuta (las pruebas ocultas del banco y las
//! órdenes aisladas de `preparar:`) corre ya sin red, dentro del envoltorio. Esto le quita además
//! los ficheros: solo puede leer lo que necesita para ejecutarse (el intérprete, la toolchain y las
//! bibliotecas del sistema) y solo puede escribir en su carpeta de trabajo y en su temporal.
//!
//! Lo aplica el ayudante (`ayudante_aislado`) sobre sí mismo, justo antes de sustituirse por la
//! orden con `exec`: «Every new thread resulting from a clone(2) inherits Landlock domain
//! restrictions from its parent» y no hay forma de quitarlas
//! (<https://docs.kernel.org/userspace-api/landlock.html>), así que la orden y todo lo que lance
//! quedan dentro. Las llamadas al núcleo las hace el crate oficial `landlock`, con una interfaz
//! segura: aquí no hay `unsafe`.
//!
//! **La versión mínima.** Landlock existe desde Linux 5.13, pero las dos primeras versiones de su
//! ABI no bastan: «File truncation could not be denied before the third Landlock ABI» (la misma
//! página). Con la 1 o la 2, el código podría vaciar cualquier fichero del usuario, así que hace
//! falta la 3 (Linux 6.2). Lo que traen las posteriores se pide si el núcleo lo tiene: las órdenes
//! de dispositivo (ABI 5), las señales y los sockets abstractos fuera de su dominio (ABI 6) y los
//! sockets UNIX con nombre (ABI 9). Si el núcleo no tiene Landlock o lo tiene en una versión
//! anterior a la 3, el ayudante lanza la orden igualmente y Programator avisa de lo que falta
//! (`aislamiento::Carencia`); con `exigir_aislamiento_completo = true`, no la lanza y dice por qué.
//!
//! **Los sockets de fuera.** Antes de aplicarse Landlock, el ayudante tapa `/run`, `/var/run`,
//! `/tmp`, `/var/tmp` y `/dev/shm` con carpetas vacías propias ([`tapas`]), y después carga el
//! filtro de sockets ([`sockets`]), que no deja al código crear sockets UNIX: con la ABI anterior
//! a la 9, Landlock no le impide conectarse a los sockets con nombre de los servicios del equipo.
//! Sin espacio de montaje no hay tapas, y entonces el filtro es lo único que se lo impide: sin
//! filtro ni tapas, la orden no se lanza nunca.
//!
//! **Una ruta que no se puede abrir.** Si una ruta de las reglas existe pero el usuario no puede
//! abrirla, o Landlock no acepta su regla, esa regla se salta y las demás se aplican: el código,
//! que corre con el mismo usuario, tampoco la abriría, así que saltarla solo le quita esa ruta.
//! Se cuenta como [`FalloDelAislamiento::RutaIlegible`], que se avisa con la ruta y su causa; con
//! `exigir_aislamiento_completo = true`, la orden no se lanza.
//!
//! **Lo que ya estaba abierto.** «Files or directories opened before the sandboxing are not subject
//! to these restrictions» (la misma página): el ayudante solo tiene abiertas la entrada y las
//! salidas que le da Programator, porque la biblioteca estándar abre todo lo demás con
//! `O_CLOEXEC`.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::aislamiento::{Carencia, Exigencia};

#[cfg(target_os = "linux")]
pub mod llavero;
pub mod procesos;
pub mod sockets;
pub mod solo_lectura;
pub mod tapas;

/// La versión de la ABI de Landlock que hace falta como mínimo: la primera que deja negar el
/// vaciado de un fichero («File truncation could not be denied before the third Landlock ABI»,
/// <https://docs.kernel.org/userspace-api/landlock.html>). Llegó con Linux 6.2.
pub const ABI_MINIMA: i32 = 3;

/// Las rutas que puede tocar el código aislado, además de lo que ya tenía abierto.
///
/// Invariante: cada ruta es tal cual se recibió; las que no existen se saltan al aplicarlas, y la
/// carpeta de trabajo se añade a las de escritura con [`Self::con_escritura_en`]. Las carpetas
/// tapadas se cubren con una vacía y propia ([`tapas`]): las `tapadas` las tapa el ayudante, y
/// las `tapadas_por_el_envoltorio` ya vienen tapadas por bwrap, y el ayudante solo comprueba que
/// lo están.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReglasDeFicheros {
    lectura: Vec<PathBuf>,
    escritura: Vec<PathBuf>,
    tapadas: Vec<PathBuf>,
    tapadas_por_el_envoltorio: Vec<TapadaPorElEnvoltorio>,
    /// Lo que puede ocupar cada carpeta tapada, en bytes; `None`, lo que dé el sistema.
    tamano_de_las_tapadas: Option<u64>,
    /// Si los montajes (solo lectura, tapadas) los hace el envoltorio (bwrap, con su marca) y el
    /// ayudante solo los comprueba.
    montajes_por_el_envoltorio: bool,
    /// La carpeta en la que Programator lanza la orden, la única de trabajo que puede escribir.
    carpeta_de_la_orden: Option<PathBuf>,
    /// Ficheros de las carpetas que contienen a la de la orden que solo se leen, como el
    /// `Cargo.toml` del proyecto (`aislamiento::antepasados`). A diferencia de `lectura`, no se
    /// conservan dentro de una carpeta tapada: si la tapa la cubre, la orden no los ve y no los
    /// necesita, porque tampoco ve nada de lo que los haría buscar.
    ficheros_de_los_antepasados: Vec<PathBuf>,
    /// Si, con las carpetas de los sockets tapadas, el filtro deja crear sockets UNIX
    /// (`permitir_sockets_unix_con_tapas`, [`sockets::lo_que_se_niega`]). Sin tapas, nunca.
    sockets_unix_con_tapas: bool,
}

/// Una carpeta que tapa el envoltorio (bwrap, con su marcador), con el dispositivo que tiene
/// fuera, en el equipo. Dentro, si de verdad está tapada, es otro: el del `tmpfs` que la cubre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapadaPorElEnvoltorio {
    /// La carpeta, canónica.
    pub carpeta: PathBuf,
    /// Su dispositivo fuera (`st_dev`).
    pub dispositivo_de_fuera: u64,
}

/// Lo que separa el dispositivo de la carpeta en el texto de una [`TapadaPorElEnvoltorio`].
const SEPARADOR_DEL_DISPOSITIVO: char = ':';

impl TapadaPorElEnvoltorio {
    /// El texto con que viaja como argumento del ayudante: `DISPOSITIVO:CARPETA`.
    pub fn como_texto(&self) -> String {
        format!(
            "{}{SEPARADOR_DEL_DISPOSITIVO}{}",
            self.dispositivo_de_fuera,
            self.carpeta.display()
        )
    }

    /// La que dice `texto`, como lo escribe [`Self::como_texto`]; `None` si no lo es.
    pub fn leida(texto: &str) -> Option<Self> {
        let (dispositivo, carpeta) = texto.split_once(SEPARADOR_DEL_DISPOSITIVO)?;
        if carpeta.is_empty() {
            return None;
        }
        Some(Self {
            carpeta: carpeta.into(),
            dispositivo_de_fuera: dispositivo.parse().ok()?,
        })
    }
}

impl ReglasDeFicheros {
    /// Unas reglas que dejan leer (y ejecutar) bajo `lectura` y leer, ejecutar, crear, cambiar y
    /// borrar bajo `escritura`.
    pub fn nuevas(lectura: Vec<PathBuf>, escritura: Vec<PathBuf>) -> Self {
        Self {
            lectura,
            escritura,
            tapadas: Vec::new(),
            tapadas_por_el_envoltorio: Vec::new(),
            tamano_de_las_tapadas: None,
            montajes_por_el_envoltorio: false,
            carpeta_de_la_orden: None,
            ficheros_de_los_antepasados: Vec::new(),
            sockets_unix_con_tapas: false,
        }
    }

    /// Las mismas reglas, con los sockets UNIX permitidos si las carpetas quedan tapadas (`si`).
    pub fn con_sockets_unix_con_tapas(mut self, si: bool) -> Self {
        self.sockets_unix_con_tapas = si;
        self
    }

    /// Si con las carpetas tapadas el filtro deja crear sockets UNIX.
    pub fn sockets_unix_con_tapas(&self) -> bool {
        self.sockets_unix_con_tapas
    }

    /// Las mismas reglas, con `ficheros` como los de las carpetas que contienen a la de la orden
    /// que solo se leen.
    pub fn con_ficheros_de_los_antepasados(mut self, ficheros: Vec<PathBuf>) -> Self {
        self.ficheros_de_los_antepasados = ficheros;
        self
    }

    /// Los ficheros de las carpetas que contienen a la de la orden que solo se leen.
    pub fn ficheros_de_los_antepasados(&self) -> &[PathBuf] {
        &self.ficheros_de_los_antepasados
    }

    /// Las mismas reglas, con los montajes hechos por el envoltorio si `si`.
    pub fn con_montajes_por_el_envoltorio(mut self, si: bool) -> Self {
        self.montajes_por_el_envoltorio = si;
        self
    }

    /// Si los montajes los hace el envoltorio y el ayudante solo los comprueba.
    pub fn montajes_por_el_envoltorio(&self) -> bool {
        self.montajes_por_el_envoltorio
    }

    /// Las mismas reglas, con `carpeta` como la de la orden.
    pub fn con_carpeta_de_la_orden(mut self, carpeta: Option<PathBuf>) -> Self {
        self.carpeta_de_la_orden = carpeta;
        self
    }

    /// La carpeta en la que Programator lanza la orden, si la dijo.
    pub fn carpeta_de_la_orden(&self) -> Option<&Path> {
        self.carpeta_de_la_orden.as_deref()
    }

    /// Las mismas reglas, con `bytes` como lo que puede ocupar cada carpeta tapada.
    pub fn con_tamano_de_las_tapadas(mut self, bytes: Option<u64>) -> Self {
        self.tamano_de_las_tapadas = bytes;
        self
    }

    /// Lo que puede ocupar cada carpeta tapada, en bytes; `None`, lo que dé el sistema.
    pub fn tamano_de_las_tapadas(&self) -> Option<u64> {
        self.tamano_de_las_tapadas
    }

    /// Las mismas reglas, con `tapadas` como las carpetas que ya tapa el envoltorio.
    pub fn con_tapadas_por_el_envoltorio(mut self, tapadas: Vec<TapadaPorElEnvoltorio>) -> Self {
        self.tapadas_por_el_envoltorio = tapadas;
        self
    }

    /// Las carpetas que ya tapa el envoltorio.
    pub fn tapadas_por_el_envoltorio(&self) -> &[TapadaPorElEnvoltorio] {
        &self.tapadas_por_el_envoltorio
    }

    /// Las mismas reglas, con `tapadas` como las carpetas que se cubren con una vacía.
    pub fn con_tapadas(mut self, tapadas: Vec<PathBuf>) -> Self {
        self.tapadas = tapadas;
        self
    }

    /// Las carpetas que se cubren con una vacía.
    pub fn tapadas(&self) -> &[PathBuf] {
        &self.tapadas
    }

    /// Las rutas donde solo se lee y se ejecuta.
    pub fn lectura(&self) -> &[PathBuf] {
        &self.lectura
    }

    /// Las rutas donde además se escribe.
    pub fn escritura(&self) -> &[PathBuf] {
        &self.escritura
    }

    /// Las mismas reglas, con `a` para escribir en lugar de `de`, si estaba.
    pub fn con_la_escritura_cambiada(mut self, de: &Path, a: &Path) -> Self {
        for carpeta in self
            .escritura
            .iter_mut()
            .filter(|carpeta| carpeta.as_path() == de)
        {
            *carpeta = a.to_path_buf();
        }
        self
    }

    /// Las mismas reglas, con `carpeta` también para escribir: la carpeta de trabajo de la orden.
    pub fn con_escritura_en(mut self, carpeta: PathBuf) -> Self {
        self.escritura.push(carpeta);
        self
    }

    /// Si no dejan tocar nada.
    pub fn estan_vacias(&self) -> bool {
        self.lectura.is_empty() && self.escritura.is_empty()
    }
}

/// Por qué no se pudo aislar la orden. Los que son de una capa del aislamiento
/// ([`FalloDelAislamiento::carencia`]) solo niegan con exigencia completa; los demás, que son de
/// corrección (la orden fuera de su carpeta), niegan siempre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FalloDelAislamiento {
    /// El núcleo no tiene Landlock, o lo tiene apagado.
    SinLandlock,
    /// Tiene Landlock, pero en una versión anterior a [`ABI_MINIMA`].
    LandlockAntiguo { abi: i32 },
    /// Una ruta de las reglas existe pero no se pudo abrir, o Landlock no aceptó su regla: se
    /// salta, y las demás se aplican.
    RutaIlegible { ruta: PathBuf, causa: String },
    /// Landlock no aplicó las reglas.
    NoSeAplico(String),
    /// No se pudo cargar el filtro de sockets; las carpetas de los sockets sí están tapadas.
    SinFiltroDeSockets(String),
    /// No se pudo cargar el filtro de sockets y las carpetas de los sockets no están tapadas: el
    /// código llegaría al bus de tu sesión. No es una capa que se pueda tolerar: niega siempre.
    SinFiltroNiTapas(String),
    /// Las carpetas tapadas no cubren estas de los sockets del equipo
    /// (`sockets::CARPETAS_DE_LOS_SOCKETS`): el filtro niega los sockets UNIX aunque la clave los
    /// permita.
    SocketsSinTapar { carpetas: Vec<PathBuf> },
    /// No se pudo crear el espacio de montaje propio donde se tapan las carpetas.
    SinEspacioDeMontaje(String),
    /// No se pudo tapar una carpeta.
    NoSeTapo { carpeta: PathBuf, causa: String },
    /// El envoltorio tenía que tapar la carpeta y no la tapó: dentro sigue la del equipo.
    NoLaTapoElEnvoltorio { carpeta: PathBuf },
    /// No se pudo volver a montar en su sitio algo que la orden necesita y que estaba dentro de
    /// una carpeta tapada.
    NoSeConservo { ruta: PathBuf, causa: String },
    /// La orden no está en un espacio de procesos propio: es el de Programator, o no se supo.
    SinEspacioDeProcesos,
    /// Está en un espacio de procesos propio, pero el `/proc` que ve es el del equipo.
    ProcDeFuera,
    /// La orden no está en un espacio IPC propio: es el de Programator, o no se supo.
    SinEspacioIpc,
    /// Se pidió un grupo de control con esos topes y la orden no está en uno que los lleve.
    SinGrupoDeControl { tareas: u64, memoria_mib: u64 },
    /// No se pudo dar a la orden un llavero de sesión propio y vacío.
    SinLlaveroPropio(String),
    /// No se pudo poner el tope de memoria o el de tareas de cada proceso.
    SinTopes(String),
    /// Hacía falta el tope de tareas de tu usuario y no se supo en qué espacio de usuarios corre la
    /// orden o el de Programator: no se sabe qué contaría.
    SinEspacioDeUsuarios,
    /// No se pudo saber qué montajes ve la orden.
    SinSoloLectura { punto: PathBuf, causa: String },
    /// La orden ve de lectura y escritura un montaje que no puede escribir: podría cambiar los
    /// permisos y las fechas de lo que hay en él, que Landlock no corta.
    SeEscribeFuera { punto: PathBuf },
    /// Programator no dijo en qué carpeta lanza la orden.
    SinCarpetaDeLaOrden,
    /// El ayudante no está en la carpeta en la que Programator lanzó la orden: el envoltorio la
    /// cambió.
    OtraCarpeta { esperada: PathBuf, actual: PathBuf },
}

impl FalloDelAislamiento {
    /// La capa del aislamiento que falta con este fallo, o `None` si no es de una capa: una ruta
    /// saltada ([`Self::ruta_saltada`]), lo que no se tolera nunca (sin filtro de sockets ni tapas)
    /// y lo que es de corrección (la orden no está en su carpeta, y escribiría donde no debe).
    pub fn carencia(&self) -> Option<Carencia> {
        match self {
            Self::SinLandlock => Some(Carencia::SinLandlock),
            Self::NoSeAplico(_) => Some(Carencia::LandlockSinAplicar),
            Self::LandlockAntiguo { .. } => Some(Carencia::LandlockAntiguo),
            Self::SinFiltroDeSockets(_) => Some(Carencia::SinFiltroDeSockets),
            Self::SocketsSinTapar { .. } => Some(Carencia::SocketsSinTapar),
            Self::SinEspacioDeMontaje(_)
            | Self::NoSeTapo { .. }
            | Self::NoLaTapoElEnvoltorio { .. }
            | Self::NoSeConservo { .. } => Some(Carencia::SinTapas),
            Self::SinEspacioDeProcesos | Self::ProcDeFuera => Some(Carencia::SinEspacioDeProcesos),
            Self::SinEspacioIpc => Some(Carencia::SinEspacioIpc),
            Self::SinGrupoDeControl { .. } => Some(Carencia::SinGrupoDeControl),
            Self::SinLlaveroPropio(_) => Some(Carencia::SinLlavero),
            Self::SinTopes(_) => Some(Carencia::SinTopes),
            Self::SinEspacioDeUsuarios => Some(Carencia::SinTopeDeTareas),
            Self::SinSoloLectura { .. } | Self::SeEscribeFuera { .. } => {
                Some(Carencia::SinSoloLectura)
            }
            Self::RutaIlegible { .. }
            | Self::SinFiltroNiTapas(_)
            | Self::SinCarpetaDeLaOrden
            | Self::OtraCarpeta { .. } => None,
        }
    }

    /// La ruta que se saltó con este fallo, si es de una ruta: no quita ninguna capa, solo esa
    /// ruta al código.
    pub fn ruta_saltada(&self) -> Option<crate::aislamiento::RutaSaltada> {
        match self {
            Self::RutaIlegible { ruta, causa } => {
                Some(crate::aislamiento::RutaSaltada::nueva(ruta, causa))
            }
            _ => None,
        }
    }

    /// Las carpetas de los sockets del equipo que no quedaron tapadas, si el fallo es ese.
    pub fn sockets_sin_tapar(&self) -> &[PathBuf] {
        match self {
            Self::SocketsSinTapar { carpetas } => carpetas,
            _ => &[],
        }
    }

    /// Si de fábrica se ejecuta igualmente con este fallo: el de una capa o una ruta saltada.
    fn se_tolera(&self) -> bool {
        self.carencia().is_some() || self.ruta_saltada().is_some()
    }
}

/// Lo que se hace con los `fallos` de un paso del aislamiento según la `exigencia`: con la completa,
/// o con uno que no se tolera nunca (de corrección, o sin filtro de sockets ni tapas), el primero
/// de esos niega; si no, todos quedan como lo que falta y la orden sigue.
pub fn tolerados(
    exigencia: Exigencia,
    fallos: Vec<FalloDelAislamiento>,
) -> Result<Vec<FalloDelAislamiento>, FalloDelAislamiento> {
    let niega = |fallo: &FalloDelAislamiento| exigencia.es_completa() || !fallo.se_tolera();
    match fallos.iter().position(niega) {
        Some(indice) => Err(fallos[indice].clone()),
        None => Ok(fallos),
    }
}

impl fmt::Display for FalloDelAislamiento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&mensaje_del_fallo(self))
    }
}

/// El texto de cada fallo, para la salida de errores del ayudante, que llega al informe del banco
/// o a la respuesta de `preparar:`.
fn mensaje_del_fallo(fallo: &FalloDelAislamiento) -> String {
    match fallo {
        FalloDelAislamiento::SinLandlock => format!(
            "este núcleo de Linux no tiene Landlock, o lo tiene apagado, y sin él Programator no \
             puede impedir que el código del modelo lea y escriba tus ficheros, así que no lo \
             ejecuta. Hace falta Linux 6.2 o posterior con Landlock activo (la ABI {ABI_MINIMA} o \
             posterior): si el núcleo lo trae, «landlock» aparece en /sys/kernel/security/lsm"
        ),
        FalloDelAislamiento::LandlockAntiguo { abi } => format!(
            "este núcleo de Linux tiene Landlock en la versión {abi} de su ABI, y hace falta la \
             {ABI_MINIMA} (Linux 6.2) o posterior: con una anterior, el código del modelo podría \
             vaciar ficheros tuyos. Programator no lo ejecuta"
        ),
        FalloDelAislamiento::RutaIlegible { ruta, causa } => format!(
            "no se pudo dar al código del modelo «{}» (su regla de Landlock): {causa}",
            ruta.display()
        ),
        FalloDelAislamiento::NoSeAplico(causa) => {
            format!("Landlock no aplicó las reglas de ficheros: {causa}")
        }
        FalloDelAislamiento::SinFiltroDeSockets(causa) => format!(
            "no se pudo cargar el filtro de sockets (seccomp) del código del modelo: {causa}"
        ),
        FalloDelAislamiento::SinFiltroNiTapas(causa) => format!(
            "no se pudo cargar el filtro de sockets (seccomp) del código del modelo ({causa}) y \
             las carpetas de los sockets del equipo, como /run, no están tapadas: el código \
             podría pedirle al bus de tu sesión que lance programas sin ningún aislamiento, que \
             leerían y escribirían tus ficheros. Programator no lo ejecuta, con ninguna \
             configuración. Hace falta un núcleo con seccomp (CONFIG_SECCOMP_FILTER) en x86_64, \
             aarch64 o riscv64, o que los usuarios normales puedan crear espacios de nombres (o \
             bwrap con {}) para tapar esas carpetas",
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::SocketsSinTapar { carpetas } => format!(
            "carpetas_tapadas no tapa al código del modelo {}, de las carpetas donde dejan sus \
             sockets los servicios del equipo: por ellas llegaría al bus de tu sesión, que lanza \
             programas sin ningún aislamiento. Escribe en carpetas_tapadas las de fábrica ({}) y \
             después las tuyas",
            carpetas
                .iter()
                .map(|carpeta| carpeta.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
            sockets::CARPETAS_DE_LOS_SOCKETS.join(", ")
        ),
        FalloDelAislamiento::SinEspacioDeMontaje(causa) => format!(
            "no se pudo crear un espacio de montaje propio para tapar al código del modelo las \
             carpetas de los sockets del equipo, como /run y /tmp ({causa}), y sin taparlas \
             Programator no lo ejecuta. Con el envoltorio de fábrica, el sistema tiene que dejar \
             a los usuarios normales crear espacios de nombres; con bwrap, el envoltorio tiene que \
             llevar {}, que las tapa con bwrap, como explica el ejemplo de la configuración",
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::NoSeTapo { carpeta, causa } => format!(
            "no se pudo tapar «{}» al código del modelo: {causa}. Programator no lo ejecuta",
            carpeta.display()
        ),
        FalloDelAislamiento::NoLaTapoElEnvoltorio { carpeta } => format!(
            "el envoltorio tenía que tapar «{}» al código del modelo y no lo hizo: dentro se ve la \
             de tu equipo. Con bwrap, {} tiene que ir detrás de «--ro-bind / /», como en el \
             ejemplo de la configuración. Programator no lo ejecuta",
            carpeta.display(),
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::NoSeConservo { ruta, causa } => format!(
            "no se pudo dejar «{}» al alcance de la orden tras tapar su carpeta: {causa}",
            ruta.display()
        ),
        FalloDelAislamiento::SinEspacioDeProcesos => format!(
            "el código del modelo no corre en un espacio de procesos propio: vería los procesos de \
             tu equipo y podría mandarles señales, así que Programator no lo ejecuta. El \
             envoltorio de fábrica lo crea con «unshare --pid --fork --mount-proc»; con bwrap, lo \
             crea {}, como en el ejemplo de la configuración",
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::ProcDeFuera => format!(
            "el código del modelo corre en un espacio de procesos propio, pero ve el /proc de tu \
             equipo, con los procesos de fuera y su línea de órdenes, así que Programator no lo \
             ejecuta. El envoltorio tiene que montar el suyo: «--mount-proc» con unshare; con \
             bwrap, {} lo monta, y tiene que ir detrás de «--ro-bind / /»",
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::SinEspacioIpc => format!(
            "el código del modelo no corre en un espacio IPC propio: podría leer y escribir la \
             memoria compartida, las colas y los semáforos de System V de tus programas, así que \
             Programator no lo ejecuta. El envoltorio de fábrica lo crea con «unshare --ipc»; con \
             bwrap, lo crea {}, como en el ejemplo de la configuración",
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::SinGrupoDeControl {
            tareas,
            memoria_mib,
        } => format!(
            "el código del modelo no está en un grupo de control con sus topes ({tareas} tareas y \
             {memoria_mib} MiB de memoria para todos sus procesos juntos), así que Programator no \
             lo ejecuta así. Lo que se pone delante en grupo_de_control tiene que crearlo con \
             esos topes, como hace systemd-run en la configuración de fábrica"
        ),
        FalloDelAislamiento::SinLlaveroPropio(causa) => format!(
            "no se pudo dar al código del modelo un llavero de sesión propio y vacío ({causa}): \
             heredaría el tuyo, con las claves que tenga, así que Programator no lo ejecuta"
        ),
        FalloDelAislamiento::SinTopes(causa) => format!(
            "no se pudieron poner los topes de memoria y de procesos del código del modelo \
             ({causa}), así que Programator no lo ejecuta"
        ),
        FalloDelAislamiento::SinEspacioDeUsuarios => "no se pudo saber en qué espacio de usuarios \
             corre el código del modelo, y sin eso no se le puede poner su parte de los procesos de \
             tu usuario: podría dejar sin procesos a tus programas, así que Programator no lo \
             ejecuta"
            .to_string(),
        FalloDelAislamiento::SinSoloLectura { punto, causa } => format!(
            "no se pudo leer «{}» para comprobar que el código del modelo no puede cambiar tus \
             ficheros: {causa}. Programator no lo ejecuta",
            punto.display()
        ),
        FalloDelAislamiento::SeEscribeFuera { punto } => format!(
            "el código del modelo ve «{}» de lectura y escritura: podría cambiar los permisos y \
             las fechas de tus ficheros, que Landlock no impide, así que Programator no lo \
             ejecuta. Con bwrap, el envoltorio tiene que montar la raíz con «--ro-bind / /» y \
             llevar {} detrás, como en el ejemplo de la configuración",
            punto.display(),
            tapas::MARCADOR_TAPAS_DE_BWRAP
        ),
        FalloDelAislamiento::SinCarpetaDeLaOrden => {
            "no se dijo en qué carpeta se lanza la orden, que es la única de trabajo que puede \
             escribir; Programator no la ejecuta"
                .to_string()
        }
        FalloDelAislamiento::OtraCarpeta { esperada, actual } => format!(
            "la orden se lanzó en «{}», pero el envoltorio la llevó a «{}», y allí podría \
             escribir; Programator no la ejecuta. Quita del envoltorio lo que cambia la carpeta, \
             como «--chdir» de bwrap",
            esperada.display(),
            actual.display()
        ),
    }
}

/// Lo que dijo el núcleo al aplicar las reglas, ya sin los tipos del crate, para poder decidir sin
/// tocarlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EstadoDelNucleo {
    /// La versión de la ABI de Landlock con que se aplicaron, o `None` si el núcleo no lo tiene.
    pub abi: Option<i32>,
    /// Si el núcleo impuso las reglas, entera o parcialmente.
    pub impuestas: bool,
}

/// Si con lo que dijo el núcleo la orden queda aislada de los ficheros: Landlock presente, en la
/// versión [`ABI_MINIMA`] o posterior, y con las reglas impuestas.
pub fn veredicto(estado: EstadoDelNucleo) -> Result<(), FalloDelAislamiento> {
    let Some(abi) = estado.abi else {
        return Err(FalloDelAislamiento::SinLandlock);
    };
    if abi < ABI_MINIMA {
        return Err(FalloDelAislamiento::LandlockAntiguo { abi });
    }
    if !estado.impuestas {
        return Err(FalloDelAislamiento::NoSeAplico(mensaje_sin_imponer()));
    }
    Ok(())
}

/// El núcleo dijo tener Landlock pero no impuso las reglas.
fn mensaje_sin_imponer() -> String {
    "el núcleo no las impuso".to_string()
}

/// Qué derechos lleva una ruta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uso {
    /// Leer y ejecutar.
    Lectura,
    /// Todo: leer, ejecutar, crear, cambiar, renombrar y borrar.
    Escritura,
}

/// Cada ruta de las reglas con su uso, primero las de lectura y los ficheros de los antepasados.
pub fn rutas_con_su_uso(reglas: &ReglasDeFicheros) -> Vec<(&Path, Uso)> {
    reglas
        .lectura()
        .iter()
        .chain(reglas.ficheros_de_los_antepasados())
        .map(|ruta| (ruta.as_path(), Uso::Lectura))
        .chain(
            reglas
                .escritura()
                .iter()
                .map(|ruta| (ruta.as_path(), Uso::Escritura)),
        )
        .collect()
}

/// Aplica las reglas al proceso que llama, y a todo lo que lance después, y dice si queda aislado
/// y qué rutas se saltaron ([`FalloDelAislamiento::RutaIlegible`]). No se puede deshacer. Fuera de
/// Linux no hay Landlock.
#[cfg(target_os = "linux")]
pub fn aplicar(reglas: &ReglasDeFicheros) -> Result<Vec<FalloDelAislamiento>, FalloDelAislamiento> {
    con_landlock::aplicar(reglas)
}

#[cfg(target_os = "linux")]
mod con_landlock {
    use super::ReglasDeFicheros;
    use super::{rutas_con_su_uso, veredicto, EstadoDelNucleo, FalloDelAislamiento, Uso};
    use landlock::{
        Access, AccessFs, BitFlags, LandlockStatus, PathBeneath, PathFd, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus, Scope, ABI,
    };
    use std::path::Path;

    /// La ABI de los derechos sobre ficheros que se piden: la 9, la más alta que conoce el crate
    /// con derechos de ficheros nuevos (`AccessFs::ResolveUnix`, los sockets UNIX con nombre). El
    /// crate pide «use a version you tested and vetted instead» de la del núcleo, y quita lo que
    /// el núcleo no tenga («best-effort», `CompatLevel::BestEffort`, el de serie).
    const ABI_DE_LOS_FICHEROS: ABI = ABI::V9;
    /// La ABI de los ámbitos: la 6, la que trae `Scope::Signal` y `Scope::AbstractUnixSocket`, que
    /// impiden mandar señales y conectarse a sockets abstractos fuera del dominio.
    const ABI_DE_LOS_AMBITOS: ABI = ABI::V6;

    /// Las reglas de cada ruta que se pueda abrir, saltando las demás, y el dominio aplicado. Una
    /// regla que Landlock no acepta también se salta: `add_rule` sobre `&mut` deja el conjunto
    /// como estaba («impl RulesetCreatedAttr for &mut RulesetCreated», `src/ruleset.rs` de
    /// landlock 0.4.8).
    pub(super) fn aplicar(
        reglas: &ReglasDeFicheros,
    ) -> Result<Vec<FalloDelAislamiento>, FalloDelAislamiento> {
        let no_se_aplico =
            |causa: landlock::RulesetError| FalloDelAislamiento::NoSeAplico(causa.to_string());
        let mut creado = Ruleset::default()
            .handle_access(AccessFs::from_all(ABI_DE_LOS_FICHEROS))
            .and_then(|reglas| reglas.scope(Scope::from_all(ABI_DE_LOS_AMBITOS)))
            .and_then(|reglas| reglas.create())
            .map_err(no_se_aplico)?;
        let mut saltadas = Vec::new();
        for (ruta, uso) in rutas_con_su_uso(reglas) {
            let regla = match regla(ruta, uso) {
                Ok(Some(regla)) => regla,
                Ok(None) => continue,
                Err(ilegible) => {
                    saltadas.push(ilegible);
                    continue;
                }
            };
            if let Err(causa) = (&mut creado).add_rule(regla) {
                saltadas.push(FalloDelAislamiento::RutaIlegible {
                    ruta: ruta.to_path_buf(),
                    causa: causa.to_string(),
                });
            }
        }
        let estado = creado.restrict_self().map_err(no_se_aplico)?;
        veredicto(EstadoDelNucleo {
            abi: match estado.landlock {
                LandlockStatus::Available { effective_abi, .. } => Some(effective_abi as i32),
                _ => None,
            },
            impuestas: estado.ruleset != RulesetStatus::NotEnforced,
        })?;
        Ok(saltadas)
    }

    /// La regla de `ruta`, o `None` si no existe: una toolchain que no está instalada no se lee. Si
    /// existe y no se puede abrir, [`FalloDelAislamiento::RutaIlegible`], que se salta.
    ///
    /// Si `ruta` es un fichero y no una carpeta, el crate deja solo los derechos que tienen sentido
    /// en un fichero, en vez de que el núcleo rechace la regla («Linux would return EINVAL»,
    /// `PathBeneath::try_compat_inner` en `src/fs.rs` de landlock 0.4.8, en el modo de serie).
    fn regla(ruta: &Path, uso: Uso) -> Result<Option<PathBeneath<PathFd>>, FalloDelAislamiento> {
        let ilegible = |causa: &dyn std::fmt::Display| FalloDelAislamiento::RutaIlegible {
            ruta: ruta.to_path_buf(),
            causa: causa.to_string(),
        };
        match std::fs::metadata(ruta) {
            Ok(_) => {}
            Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(causa) => return Err(ilegible(&causa)),
        }
        let derechos: BitFlags<AccessFs> = match uso {
            Uso::Lectura => AccessFs::from_read(ABI_DE_LOS_FICHEROS),
            Uso::Escritura => AccessFs::from_all(ABI_DE_LOS_FICHEROS),
        };
        let fd = PathFd::new(ruta).map_err(|causa| ilegible(&causa))?;
        Ok(Some(PathBeneath::new(fd, derechos)))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn estado(abi: Option<i32>, impuestas: bool) -> EstadoDelNucleo {
        EstadoDelNucleo { abi, impuestas }
    }

    /// Sin Landlock, con una ABI anterior a la 3 o sin las reglas impuestas, la orden no queda
    /// aislada; con la 3 o posterior y las reglas impuestas, sí.
    #[test]
    fn solo_queda_aislada_con_landlock_desde_la_abi_minima_y_las_reglas_impuestas() {
        assert_eq!(
            veredicto(estado(None, false)),
            Err(FalloDelAislamiento::SinLandlock)
        );
        assert_eq!(
            veredicto(estado(Some(2), true)),
            Err(FalloDelAislamiento::LandlockAntiguo { abi: 2 })
        );
        assert!(matches!(
            veredicto(estado(Some(ABI_MINIMA), false)),
            Err(FalloDelAislamiento::NoSeAplico(_))
        ));
        assert_eq!(veredicto(estado(Some(ABI_MINIMA), true)), Ok(()));
        assert_eq!(veredicto(estado(Some(8), true)), Ok(()));
    }

    /// Las carpetas de los sockets sin tapar van separadas en la negativa, aunque sean varias.
    #[test]
    fn la_negativa_por_los_sockets_sin_tapar_separa_las_carpetas() {
        let texto = FalloDelAislamiento::SocketsSinTapar {
            carpetas: vec![PathBuf::from("/run"), PathBuf::from("/var/tmp")],
        }
        .to_string();

        assert!(
            texto.contains("no tapa al código del modelo /run, /var/tmp,"),
            "{texto}"
        );
    }

    /// El texto de cada fallo dice qué falta, y que el código no se ejecuta.
    #[test]
    fn el_texto_de_cada_fallo_dice_que_falta() {
        let sin = FalloDelAislamiento::SinLandlock.to_string();
        assert!(sin.contains("no tiene Landlock"), "{sin}");
        assert!(sin.contains("no lo ejecuta"), "{sin}");
        assert!(sin.contains("Linux 6.2"), "{sin}");
        let antiguo = FalloDelAislamiento::LandlockAntiguo { abi: 2 }.to_string();
        assert!(antiguo.contains("versión 2"), "{antiguo}");
        assert!(antiguo.contains("la 3 (Linux 6.2)"), "{antiguo}");
        let ruta = FalloDelAislamiento::RutaIlegible {
            ruta: PathBuf::from("/x"),
            causa: "mal".into(),
        }
        .to_string();
        assert!(ruta.contains("«/x»") && ruta.contains("mal"), "{ruta}");
        let sin_montaje = FalloDelAislamiento::SinEspacioDeMontaje("EPERM".into()).to_string();
        for esperado in [
            "espacio de montaje",
            "/run",
            "/tmp",
            "EPERM",
            "no lo ejecuta",
        ] {
            assert!(sin_montaje.contains(esperado), "{sin_montaje}");
        }
        assert!(sin_montaje.contains(tapas::MARCADOR_TAPAS_DE_BWRAP));
        let sin_tapar = FalloDelAislamiento::NoSeTapo {
            carpeta: PathBuf::from("/run"),
            causa: "mal".into(),
        }
        .to_string();
        assert!(sin_tapar.contains("«/run»") && sin_tapar.contains("no lo ejecuta"));
        let sin_conservar = FalloDelAislamiento::NoSeConservo {
            ruta: PathBuf::from("/tmp/t"),
            causa: "mal".into(),
        }
        .to_string();
        assert!(sin_conservar.contains("«/tmp/t»") && sin_conservar.contains("mal"));
        let sin_tapar_el_envoltorio = FalloDelAislamiento::NoLaTapoElEnvoltorio {
            carpeta: PathBuf::from("/tmp"),
        }
        .to_string();
        for esperado in [
            "«/tmp»",
            "--ro-bind / /",
            "no lo ejecuta",
            tapas::MARCADOR_TAPAS_DE_BWRAP,
        ] {
            assert!(
                sin_tapar_el_envoltorio.contains(esperado),
                "{sin_tapar_el_envoltorio}"
            );
        }
        let sin_espacio = FalloDelAislamiento::SinEspacioDeProcesos.to_string();
        for esperado in [
            "espacio de procesos propio",
            "--pid --fork --mount-proc",
            "no lo ejecuta",
            tapas::MARCADOR_TAPAS_DE_BWRAP,
        ] {
            assert!(sin_espacio.contains(esperado), "{sin_espacio}");
        }
        let proc_de_fuera = FalloDelAislamiento::ProcDeFuera.to_string();
        for esperado in ["/proc", "--mount-proc", "no lo ejecuta"] {
            assert!(proc_de_fuera.contains(esperado), "{proc_de_fuera}");
        }
        let sin_topes = FalloDelAislamiento::SinTopes("EPERM".into()).to_string();
        assert!(sin_topes.contains("EPERM") && sin_topes.contains("no lo ejecuta"));
        let sin_usuarios = FalloDelAislamiento::SinEspacioDeUsuarios.to_string();
        for esperado in [
            "espacio de usuarios",
            "procesos de tu usuario",
            "no lo ejecuta",
        ] {
            assert!(sin_usuarios.contains(esperado), "{sin_usuarios}");
        }
        let sin_ipc = FalloDelAislamiento::SinEspacioIpc.to_string();
        for esperado in [
            "espacio IPC propio",
            "System V",
            "--ipc",
            "no lo ejecuta",
            tapas::MARCADOR_TAPAS_DE_BWRAP,
        ] {
            assert!(sin_ipc.contains(esperado), "{sin_ipc}");
        }
        let sin_grupo = FalloDelAislamiento::SinGrupoDeControl {
            tareas: 30,
            memoria_mib: 256,
        }
        .to_string();
        for esperado in ["30 tareas", "256 MiB", "grupo_de_control", "no lo ejecuta"] {
            assert!(sin_grupo.contains(esperado), "{sin_grupo}");
        }
        let sin_llavero = FalloDelAislamiento::SinLlaveroPropio("EDQUOT".into()).to_string();
        for esperado in ["llavero de sesión", "EDQUOT", "no lo ejecuta"] {
            assert!(sin_llavero.contains(esperado), "{sin_llavero}");
        }
        let sin_solo_lectura = FalloDelAislamiento::SinSoloLectura {
            punto: PathBuf::from("/proc/self/mountinfo"),
            causa: "mal".into(),
        }
        .to_string();
        assert!(sin_solo_lectura.contains("«/proc/self/mountinfo»"));
        assert!(sin_solo_lectura.contains(": mal"));
        assert!(sin_solo_lectura.contains("no lo ejecuta"));
        let escribe_fuera = FalloDelAislamiento::SeEscribeFuera {
            punto: PathBuf::from("/home"),
        }
        .to_string();
        for esperado in [
            "«/home»",
            "permisos",
            "--ro-bind / /",
            "no lo ejecuta",
            tapas::MARCADOR_TAPAS_DE_BWRAP,
        ] {
            assert!(escribe_fuera.contains(esperado), "{escribe_fuera}");
        }
        assert!(FalloDelAislamiento::SinCarpetaDeLaOrden
            .to_string()
            .contains("no la ejecuta"));
        let otra = FalloDelAislamiento::OtraCarpeta {
            esperada: PathBuf::from("/t/x"),
            actual: PathBuf::from("/home/u"),
        }
        .to_string();
        for esperado in ["«/t/x»", "«/home/u»", "--chdir", "no la ejecuta"] {
            assert!(otra.contains(esperado), "{otra}");
        }
    }

    /// Cada fallo de una capa dice cuál falta; los de la carpeta de la orden, ninguna.
    #[test]
    fn cada_fallo_de_una_capa_dice_cual_falta() {
        let ruta = || PathBuf::from("/x");
        let casos = [
            (
                FalloDelAislamiento::SinLandlock,
                Some(Carencia::SinLandlock),
            ),
            (
                FalloDelAislamiento::NoSeAplico("x".into()),
                Some(Carencia::LandlockSinAplicar),
            ),
            (
                FalloDelAislamiento::RutaIlegible {
                    ruta: ruta(),
                    causa: "x".into(),
                },
                None,
            ),
            (
                FalloDelAislamiento::SinFiltroDeSockets("x".into()),
                Some(Carencia::SinFiltroDeSockets),
            ),
            (FalloDelAislamiento::SinFiltroNiTapas("x".into()), None),
            (
                FalloDelAislamiento::SocketsSinTapar {
                    carpetas: vec![ruta()],
                },
                Some(Carencia::SocketsSinTapar),
            ),
            (
                FalloDelAislamiento::LandlockAntiguo { abi: 2 },
                Some(Carencia::LandlockAntiguo),
            ),
            (
                FalloDelAislamiento::SinEspacioDeMontaje("x".into()),
                Some(Carencia::SinTapas),
            ),
            (
                FalloDelAislamiento::NoSeTapo {
                    carpeta: ruta(),
                    causa: "x".into(),
                },
                Some(Carencia::SinTapas),
            ),
            (
                FalloDelAislamiento::NoLaTapoElEnvoltorio { carpeta: ruta() },
                Some(Carencia::SinTapas),
            ),
            (
                FalloDelAislamiento::NoSeConservo {
                    ruta: ruta(),
                    causa: "x".into(),
                },
                Some(Carencia::SinTapas),
            ),
            (
                FalloDelAislamiento::SinEspacioDeProcesos,
                Some(Carencia::SinEspacioDeProcesos),
            ),
            (
                FalloDelAislamiento::ProcDeFuera,
                Some(Carencia::SinEspacioDeProcesos),
            ),
            (
                FalloDelAislamiento::SinEspacioIpc,
                Some(Carencia::SinEspacioIpc),
            ),
            (
                FalloDelAislamiento::SinGrupoDeControl {
                    tareas: 1,
                    memoria_mib: 1,
                },
                Some(Carencia::SinGrupoDeControl),
            ),
            (
                FalloDelAislamiento::SinLlaveroPropio("x".into()),
                Some(Carencia::SinLlavero),
            ),
            (
                FalloDelAislamiento::SinTopes("x".into()),
                Some(Carencia::SinTopes),
            ),
            (
                FalloDelAislamiento::SinEspacioDeUsuarios,
                Some(Carencia::SinTopeDeTareas),
            ),
            (
                FalloDelAislamiento::SinSoloLectura {
                    punto: ruta(),
                    causa: "x".into(),
                },
                Some(Carencia::SinSoloLectura),
            ),
            (
                FalloDelAislamiento::SeEscribeFuera { punto: ruta() },
                Some(Carencia::SinSoloLectura),
            ),
            (FalloDelAislamiento::SinCarpetaDeLaOrden, None),
            (
                FalloDelAislamiento::OtraCarpeta {
                    esperada: ruta(),
                    actual: ruta(),
                },
                None,
            ),
        ];
        for (fallo, carencia) in casos {
            assert_eq!(fallo.carencia(), carencia, "{fallo:?}");
        }
    }

    /// Con exigencia completa, el primer fallo niega; sin ella, quedan como lo que falta, salvo uno
    /// de corrección, que niega siempre.
    #[test]
    fn los_fallos_se_toleran_solo_sin_exigencia_completa_y_si_son_de_una_capa() {
        let capas = vec![
            FalloDelAislamiento::SinEspacioIpc,
            FalloDelAislamiento::SinLandlock,
        ];
        assert_eq!(
            tolerados(Exigencia::LoQueSePueda, capas.clone()),
            Ok(capas.clone())
        );
        assert_eq!(
            tolerados(Exigencia::Completa, capas),
            Err(FalloDelAislamiento::SinEspacioIpc)
        );
        assert_eq!(tolerados(Exigencia::Completa, Vec::new()), Ok(Vec::new()));
        assert_eq!(
            tolerados(
                Exigencia::LoQueSePueda,
                vec![
                    FalloDelAislamiento::SinLandlock,
                    FalloDelAislamiento::SinCarpetaDeLaOrden
                ]
            ),
            Err(FalloDelAislamiento::SinCarpetaDeLaOrden)
        );
    }

    /// Una ruta saltada se tolera de fábrica y niega exigiendo; sin filtro de sockets ni tapas,
    /// niega siempre.
    #[test]
    fn la_ruta_saltada_se_tolera_de_fabrica_y_sin_filtro_ni_tapas_nunca() {
        let saltada = FalloDelAislamiento::RutaIlegible {
            ruta: PathBuf::from("/root/x"),
            causa: "Permission denied".into(),
        };
        assert_eq!(
            tolerados(Exigencia::LoQueSePueda, vec![saltada.clone()]),
            Ok(vec![saltada.clone()])
        );
        assert_eq!(
            tolerados(Exigencia::Completa, vec![saltada.clone()]),
            Err(saltada.clone())
        );
        assert_eq!(
            saltada.ruta_saltada(),
            Some(crate::aislamiento::RutaSaltada::nueva(
                Path::new("/root/x"),
                "Permission denied"
            ))
        );
        assert_eq!(FalloDelAislamiento::SinLandlock.ruta_saltada(), None);
        let sin_nada = FalloDelAislamiento::SinFiltroNiTapas("EINVAL".into());
        assert_eq!(
            tolerados(Exigencia::LoQueSePueda, vec![sin_nada.clone()]),
            Err(sin_nada.clone())
        );
        let texto = sin_nada.to_string();
        for esperado in ["EINVAL", "bus de tu sesión", "con ninguna", "seccomp"] {
            assert!(texto.contains(esperado), "{texto}");
        }
    }

    /// Las de lectura van primero y con su uso, y tras ellas los ficheros de los antepasados, que
    /// solo se leen; la carpeta de trabajo se añade a las de escritura.
    #[test]
    fn las_rutas_llevan_su_uso_y_la_carpeta_de_trabajo_se_escribe() {
        let reglas = ReglasDeFicheros::nuevas(vec!["/usr".into()], vec!["/cache".into()])
            .con_ficheros_de_los_antepasados(vec!["/p/Cargo.toml".into()])
            .con_escritura_en("/trabajo".into());
        assert_eq!(
            rutas_con_su_uso(&reglas),
            vec![
                (Path::new("/usr"), Uso::Lectura),
                (Path::new("/p/Cargo.toml"), Uso::Lectura),
                (Path::new("/cache"), Uso::Escritura),
                (Path::new("/trabajo"), Uso::Escritura),
            ]
        );
        assert!(!reglas.estan_vacias());
        assert!(ReglasDeFicheros::default().estan_vacias());
    }
}
