//! La comprobación de una propuesta ya escrita: el subproceso del comprobador de su extensión.
//!
//! Corre en una carpeta propia y vacía dentro del proyecto, que se borra al terminar. Quedarse sin
//! comprobar nunca tumba un encargo: lo que no se pudo comprobar se dice en el veredicto.

use super::{mensajes, Repertorio};
use crate::arnes::verificacion::entorno::entorno_del_comprobador;
use crate::arnes::verificacion::fugas::{sin_lo_de_fuera, Comprobada};
use crate::arnes::verificacion::{verificar_sin_recortar, Lanzamiento, Veredicto};
use std::path::Path;

impl Repertorio<'_> {
    /// Pasa la propuesta por el comprobador de su extensión, si hay alguno configurado.
    ///
    /// El trabajo se hace en una carpeta propia y vacía, `.gestor/<agente>/verificacion-<marca>/`,
    /// que se borra al terminar: comprobadores como `rustc --emit=metadata` dejan artefactos, y el
    /// canal no es sitio para ellos. Va dentro de la carpeta de trabajo, y no en el temporal del
    /// sistema, porque Programator no escribe fuera del proyecto en el que trabaja. Si ni siquiera
    /// se puede crear, no se verifica y se dice: **quedarse sin comprobar nunca puede tumbar un
    /// encargo**.
    ///
    /// El comprobador recibe solo las variables de entorno de `[verificacion] variables_heredadas`.
    /// Un rechazo cuya salida podría traer algo de fuera de la carpeta de trabajo llega sin esa
    /// salida (`verificacion::fugas`): el comprobador no está confinado como `leer_fichero`. Eso se
    /// mira en la salida entera, antes de recortarla para el modelo, y antes de borrar la carpeta en
    /// la que corrió, contra la que se resuelven sus rutas relativas. `contenido` es lo que se
    /// escribió en `fichero`.
    pub(super) fn verificar_propuesta(&self, fichero: &Path, contenido: &str) -> Veredicto {
        if self.comprobadores.is_empty() {
            return Veredicto::SinComprobador {
                extension: extension_en_minusculas(fichero),
            };
        }

        let raiz = crate::plataforma::sin_prefijo_extendido(self.ambito.raiz());
        let temporal =
            crate::arnes::espacio::carpeta_de_verificacion(&raiz, self.canal.yo(), &marca_unica());
        if let Err(e) = crate::ficheros::crear_carpeta_o_su_fallo(&temporal) {
            return Veredicto::NoSePudo {
                motivo: mensajes::sin_carpeta_de_comprobacion(&e),
            };
        }

        let entorno = entorno_del_comprobador(std::env::vars_os(), &self.variables_del_comprobador);
        let veredicto = verificar_sin_recortar(
            fichero,
            &Lanzamiento {
                comprobadores: &self.comprobadores,
                tiempo_maximo: self.tiempo_de_verificacion,
                directorio_de_trabajo: &temporal,
                entorno: &entorno,
            },
        );
        let visible = sin_lo_de_fuera(
            veredicto,
            &Comprobada {
                fichero,
                contenido,
                raiz: &raiz,
                carpeta_del_comprobador: &temporal,
            },
            self.maximo_salida_de_verificacion,
        );

        // Si no se deja borrar, se sigue igual: el veredicto ya está y un temporal huérfano no es
        // motivo para tumbar un encargo.
        let _ = std::fs::remove_dir_all(&temporal);
        visible
    }
}

/// La extensión del fichero en minúsculas, o vacía si no tiene: es la que busca el comprobador.
fn extension_en_minusculas(fichero: &Path) -> String {
    fichero
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Una marca que no se repite entre comprobaciones: el proceso y el instante, en nanosegundos.
///
/// Un nombre propio y no `tempfile`, aunque esa crate ya va en las dependencias: la carpeta
/// tiene que quedar dentro de la del proyecto y con un nombre que se reconozca, y basta una
/// carpeta vacía con nombre único.
fn marca_unica() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    )
}
