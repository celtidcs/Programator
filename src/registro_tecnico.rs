//! El registro técnico de la última sesión: `.gestor/programator/sesion.log`.
//!
//! Sirve para depurar un fallo de Programator cuando la terminal ya se cerró, y por eso guarda solo
//! la última sesión: se vacía al arrancar. No puede contener nada del trabajo del usuario, porque
//! es un fichero que se adjunta a un informe de fallo y lo puede leer cualquiera. Para que eso no
//! dependa de que cada llamada se acuerde de no pasar un texto, el registro no recibe textos:
//! recibe [`EventoTecnico`], una lista cerrada cuyos campos no pueden llevar datos del usuario, y
//! lo compone él (`mensajes`).
//!
//! Se inyecta como la [`crate::terminal::Terminal`]: quien anota recibe un `&dyn RegistroTecnico`,
//! y las pruebas pasan uno de mentira. Es `Send + Sync` porque el hilo que lee la salida de
//! `llama-server` también anota.
//!
//! No confundir con `crate::registro`, que guarda lo que el banco midió de cada modelo.

pub mod eventos;
pub mod fallo;
pub mod filtro_del_motor;
pub mod mensajes;
pub mod pistas;

pub use eventos::{EventoTecnico, Gravedad, Origen};

use crate::error::{Error, Resultado};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// El nombre del fichero del registro, en el espacio del agente. No es configurable: lo nombra la
/// documentación del usuario, que dice dónde buscarlo cuando algo falla.
pub const NOMBRE_DEL_REGISTRO: &str = "sesion.log";

/// Cómo se escribe la hora de cada línea.
const FORMATO_DE_LA_HORA: &str = "%Y-%m-%d %H:%M:%S";

/// Donde se anotan los eventos técnicos.
pub trait RegistroTecnico: Send + Sync + std::fmt::Debug {
    fn anotar(&self, evento: EventoTecnico);
}

/// El registro nulo compartido: el de quien no tiene sesión (el banco, la revisión, las pruebas).
pub fn nulo() -> &'static Arc<dyn RegistroTecnico> {
    static NULO: LazyLock<Arc<dyn RegistroTecnico>> = LazyLock::new(|| Arc::new(RegistroNulo));
    &NULO
}

/// Dónde está el registro de la sesión de `agente` en `carpeta`.
pub fn ruta_del_registro(carpeta: &Path, agente: &str) -> PathBuf {
    crate::arnes::espacio::carpeta_del_agente(carpeta, agente).join(NOMBRE_DEL_REGISTRO)
}

/// Un registro que no guarda nada: el de quien no tiene dónde escribir.
#[derive(Debug, Default, Clone, Copy)]
pub struct RegistroNulo;

impl RegistroTecnico for RegistroNulo {
    fn anotar(&self, _evento: EventoTecnico) {}
}

/// Un registro que se puede cambiar por otro después de entregarlo: lo que se anota va siempre al
/// último que se fijó. Lo usan los hilos que leen la salida de un `llama-server`, que viven lo que
/// el proceso: si lo lanzó la revisión de modelos, con el nulo, y una pasada de la sesión lo
/// reutiliza, la pasada le fija el de la sesión.
#[derive(Debug, Clone)]
pub struct RegistroIntercambiable(Arc<std::sync::RwLock<Arc<dyn RegistroTecnico>>>);

impl RegistroIntercambiable {
    /// Uno que anota en `registro` hasta que se fije otro.
    pub fn nuevo(registro: Arc<dyn RegistroTecnico>) -> Self {
        Self(Arc::new(std::sync::RwLock::new(registro)))
    }

    /// Desde ahora, lo que se anote en este o en cualquiera de sus clones va a `registro`.
    pub fn fijar(&self, registro: Arc<dyn RegistroTecnico>) {
        match self.0.write() {
            Ok(mut actual) => *actual = registro,
            Err(envenenado) => *envenenado.into_inner() = registro,
        }
    }

    /// El registro fijado ahora.
    fn actual(&self) -> Arc<dyn RegistroTecnico> {
        match self.0.read() {
            Ok(actual) => Arc::clone(&actual),
            Err(envenenado) => Arc::clone(&envenenado.into_inner()),
        }
    }
}

impl RegistroTecnico for RegistroIntercambiable {
    fn anotar(&self, evento: EventoTecnico) {
        self.actual().anotar(evento);
    }
}

/// El registro en su fichero, que se vacía al abrirlo: solo guarda la sesión en curso.
#[derive(Debug)]
pub struct RegistroEnFichero {
    escritura: Mutex<Escritura>,
}

/// El fichero y lo que lleva escrito, para decir en un bloque de fallo cómo se llegó.
#[derive(Debug)]
struct Escritura {
    fichero: std::fs::File,
    /// Los sucesos anotados, no las líneas: un bloque de fallo es un suceso de varias líneas.
    sucesos: u64,
    desde: Option<String>,
}

impl RegistroEnFichero {
    /// Abre `ruta`, dentro de la carpeta de trabajo `raiz`, vacía, creando su carpeta si falta y
    /// sin seguir enlaces en ningún tramo ([`crate::ficheros::abrir_registro`]).
    pub fn abrir(raiz: &Path, ruta: &Path) -> Resultado<Self> {
        let fichero =
            crate::ficheros::abrir_registro(raiz, ruta, crate::ficheros::ModoDelRegistro::Vaciar)
                .map_err(|causa| Error::Escritura {
                ruta: ruta.to_path_buf(),
                causa,
            })?;
        Ok(Self {
            escritura: Mutex::new(Escritura {
                fichero,
                sucesos: 0,
                desde: None,
            }),
        })
    }
}

impl RegistroTecnico for RegistroEnFichero {
    /// Escribe la línea. Si no se puede, se pierde esa línea y nada más: el registro nunca para a
    /// Programator.
    fn anotar(&self, evento: EventoTecnico) {
        let hora = crate::calendario::ahora_local()
            .strftime(FORMATO_DE_LA_HORA)
            .to_string();
        let linea = mensajes::linea(&hora, &evento);
        let Ok(mut escritura) = self.escritura.lock() else {
            return;
        };
        let _ = writeln!(escritura.fichero, "{linea}");
        if matches!(evento, EventoTecnico::Fallo(_)) {
            let antecedentes =
                mensajes::antecedentes(escritura.sucesos, escritura.desde.as_deref());
            let _ = writeln!(escritura.fichero, "{antecedentes}");
        }
        escritura.sucesos += 1;
        if escritura.desde.is_none() {
            escritura.desde = Some(hora);
        }
    }
}

/// El registro de la sesión: el fichero si se puede abrir y, si no, uno nulo y un aviso en la
/// terminal.
pub fn abrir_o_nulo(
    raiz: &Path,
    ruta: &Path,
    terminal: &dyn crate::terminal::Terminal,
) -> Box<dyn RegistroTecnico> {
    match RegistroEnFichero::abrir(raiz, ruta) {
        Ok(registro) => Box::new(registro),
        Err(fallo) => {
            terminal.avisar(&mensajes::aviso_sin_registro(&fallo));
            Box::new(RegistroNulo)
        }
    }
}

/// Un registro para las pruebas: guarda las líneas compuestas, sin hora.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct RegistroDeMentira {
    lineas: Mutex<Vec<String>>,
}

#[cfg(test)]
impl RegistroDeMentira {
    pub fn lineas(&self) -> Vec<String> {
        self.lineas.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
impl RegistroTecnico for RegistroDeMentira {
    fn anotar(&self, evento: EventoTecnico) {
        if let Ok(mut lineas) = self.lineas.lock() {
            lineas.push(mensajes::linea("-", &evento));
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un enlace en la ruta del registro, como el que puede traer un repositorio clonado, no se
    /// sigue: el fichero del otro lado no se vacía.
    #[test]
    fn el_registro_no_vacia_el_fichero_al_que_apunta_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let victima = carpeta.path().join("victima.txt");
        std::fs::write(&victima, "DEL USUARIO").unwrap();
        let ruta = carpeta.path().join("sesion.log");
        crate::ficheros::para_pruebas::enlazar_fichero(&victima, &ruta);

        drop(RegistroEnFichero::abrir(carpeta.path(), &ruta).unwrap());

        assert_eq!(std::fs::read_to_string(&victima).unwrap(), "DEL USUARIO");
        assert!(std::fs::symlink_metadata(&ruta).unwrap().is_file());
    }

    /// Dos sesiones seguidas dejan solo las líneas de la segunda, cada una con su hora.
    #[test]
    fn la_segunda_sesion_vacia_el_registro_de_la_primera() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = ruta_del_registro(carpeta.path(), "Programator");
        {
            let primera = RegistroEnFichero::abrir(carpeta.path(), &ruta).unwrap();
            primera.anotar(EventoTecnico::Reintento { intento: 1, de: 9 });
        }
        {
            let segunda = RegistroEnFichero::abrir(carpeta.path(), &ruta).unwrap();
            segunda.anotar(EventoTecnico::CuentaNoDisponible);
        }
        let texto = std::fs::read_to_string(&ruta).unwrap();
        let lineas: Vec<&str> = texto.lines().collect();
        assert_eq!(lineas.len(), 1, "{texto}");
        assert!(lineas[0].contains("no pudo contar"), "{texto}");
        assert!(!texto.contains("reintento 1 de 9"), "{texto}");
        let hora = lineas[0].get(..19).unwrap_or_default();
        assert!(
            crate::calendario::leer(hora, FORMATO_DE_LA_HORA).is_ok(),
            "la línea empieza por su hora: {texto}"
        );
    }

    /// Un fallo de prueba, para anotarlo.
    fn un_fallo() -> EventoTecnico {
        EventoTecnico::Fallo(Box::new(fallo::BloqueDeFallo::de(
            &Error::MotorSinRespuesta("x".into()),
            fallo::EstadoDelFallo::default(),
        )))
    }

    /// El bloque de fallo dice cuántos sucesos lo preceden y desde qué hora.
    #[test]
    fn el_bloque_de_fallo_dice_como_se_llego() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = ruta_del_registro(carpeta.path(), "Programator");
        let registro = RegistroEnFichero::abrir(carpeta.path(), &ruta).unwrap();
        registro.anotar(EventoTecnico::CuentaNoDisponible);
        registro.anotar(EventoTecnico::Reintento { intento: 1, de: 2 });
        registro.anotar(un_fallo());
        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert!(
            texto.contains("cómo se llegó: los 2 sucesos anteriores de este registro, desde 20"),
            "{texto}"
        );
    }

    /// Lo que se cuenta son sucesos, no líneas: un bloque de fallo anterior ocupa varias líneas
    /// del fichero y cuenta como uno.
    #[test]
    fn un_fallo_anterior_cuenta_como_un_suceso_aunque_ocupe_varias_lineas() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = ruta_del_registro(carpeta.path(), "Programator");
        let registro = RegistroEnFichero::abrir(carpeta.path(), &ruta).unwrap();
        registro.anotar(un_fallo());
        let lineas_del_primero = std::fs::read_to_string(&ruta).unwrap().lines().count();
        registro.anotar(un_fallo());
        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert!(lineas_del_primero > 1, "{texto}");
        assert!(
            texto.contains("cómo se llegó: los 0 sucesos anteriores de este registro, desde -"),
            "{texto}"
        );
        assert!(
            texto.contains("cómo se llegó: el suceso anterior de este registro, desde 20"),
            "{texto}"
        );
    }

    /// Lo anotado por un clon, como el que se llevó un hilo, va al registro fijado después.
    #[test]
    fn el_registro_intercambiable_anota_en_el_ultimo_fijado() {
        let primero = Arc::new(RegistroDeMentira::default());
        let segundo = Arc::new(RegistroDeMentira::default());
        let compartido =
            RegistroIntercambiable::nuevo(Arc::clone(&primero) as Arc<dyn RegistroTecnico>);
        let del_hilo = compartido.clone();
        del_hilo.anotar(EventoTecnico::CuentaNoDisponible);

        compartido.fijar(Arc::clone(&segundo) as Arc<dyn RegistroTecnico>);
        del_hilo.anotar(EventoTecnico::Reintento { intento: 1, de: 2 });

        assert_eq!(primero.lineas().len(), 1);
        assert_eq!(segundo.lineas(), vec!["- programator W reintento 1 de 2"]);
    }

    #[test]
    fn el_registro_vive_en_el_espacio_del_agente() {
        let ruta = ruta_del_registro(Path::new("proyecto"), "Programator");
        assert!(ruta.ends_with(".gestor/programator/sesion.log"), "{ruta:?}");
    }

    /// Un registro que no se puede abrir avisa y no para nada.
    #[test]
    fn un_registro_que_no_se_abre_avisa_y_sigue() {
        let carpeta = tempfile::tempdir().unwrap();
        // Un directorio con el nombre del fichero: no se puede abrir como fichero.
        let ruta = carpeta.path().join("sesion.log");
        std::fs::create_dir_all(&ruta).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();

        let registro = abrir_o_nulo(carpeta.path(), &ruta, &terminal);
        registro.anotar(EventoTecnico::CuentaNoDisponible);

        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("registro técnico"), "{avisos:?}");
    }
}
