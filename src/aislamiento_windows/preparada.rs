//! Una carpeta preparada para el código del modelo, con su AppContainer, y las herramientas que
//! pueden leer todos los contenedores de Programator. Solo código seguro: junta las piezas de
//! [`super::contenedor`] y [`super::concesiones`].
//!
//! - **La carpeta.** Cada carpeta preparada tiene su propio contenedor, cuya capacidad de la
//!   carpeta ([`super::contenedor::sid_de_la_capacidad_de_la_carpeta`]) tiene permiso de modificar
//!   sobre ella y todo lo de dentro, que es donde está la carpeta de trabajo de cada orden y sus
//!   cachés y temporales. Se concede recién creada, vacía, así que no hay nada que recorrer. Al
//!   soltarla se retira el permiso y se borra el perfil del contenedor. El código de una carpeta
//!   no ve la de otra: son contenedores distintos, cada uno con su capacidad. Se concede a la
//!   capacidad y no al SID del contenedor para que el bash de Git del banco, que corre fuera de
//!   cualquier contenedor y con integridad baja, también pueda trabajar en la carpeta: una entrada
//!   de un SID de paquete se lo impediría.
//! - **Si Programator muere.** Sin soltar la carpeta, su perfil y su permiso se quedarían. Por eso,
//!   antes de conceder nada, se anota en la carpeta del perfil qué carpeta es
//!   ([`NOMBRE_DE_LA_NOTA_DE_LA_CARPETA`]), y al empezar, el lanzador del código borra los perfiles
//!   de Programator cuyo proceso ya no existe y retira su permiso de la carpeta anotada
//!   ([`limpiar_los_contenedores_huerfanos`]).
//! - **Las herramientas.** Se conceden a la capacidad de Programator, que llevan todos sus
//!   contenedores, para leer y ejecutar, una vez y para siempre: retirarlas al terminar una orden
//!   dejaría sin compilador a otra que esté corriendo, y en una carpeta de herramientas con decenas
//!   de miles de ficheros, como un toolchain de rustup, cada cambio recorre todos. Dos concesiones a
//!   la vez escriben la misma entrada, así que no se pisan. Se retiran con
//!   [`retirar_las_herramientas`] o con `icacls <carpeta> /remove:g *<SID de la capacidad>`. Una
//!   ruta cuyos permisos tu usuario no puede leer o cambiar (como las carpetas de Visual Studio en
//!   `C:\ProgramData`, que son de los administradores) se salta y se dice por qué: las demás se
//!   conceden igual, y el código sigue en su contenedor, sin leer esa.

use std::path::{Path, PathBuf};

use super::concesiones::{conceder, retirar, tiene, tiene_sin_heredar, Permiso};
use super::contenedor::{
    borrar_el_perfil, nombre_y_proceso_del_perfil, sid_de_la_capacidad,
    sid_de_la_capacidad_de_la_carpeta, Contenedor,
};
use super::lanzamiento::carpeta_local_del_usuario;
use super::sid::SidPropio;
use super::{marcar_carpeta_de_integridad_baja, nombre_del_proceso};
use crate::aislamiento::RutaSaltada;
use crate::error::Resultado;

/// La carpeta, dentro de la de datos locales, donde Windows crea la de cada perfil de AppContainer
/// con su nombre en minúsculas: medido en una máquina Windows de pruebas (17/12/2026), donde
/// `CreateAppContainerProfile` dejó `%LOCALAPPDATA%\Packages\programator.codigo.7580.…`.
const CARPETA_DE_LOS_PERFILES: &str = "Packages";
/// El fichero, dentro de la carpeta del perfil, con la ruta de la carpeta preparada de ese
/// contenedor: lo que necesita la limpieza de los perfiles huérfanos para retirar su permiso.
pub const NOMBRE_DE_LA_NOTA_DE_LA_CARPETA: &str = "programator-carpeta.txt";

/// La carpeta donde Windows guarda los perfiles de AppContainer de este usuario: la de sus datos
/// locales que da Windows (`FOLDERID_LocalAppData`), la misma con la que se crea el contenedor, y
/// no la de la variable `LOCALAPPDATA`, que puede faltar o haberse cambiado.
fn carpeta_de_los_perfiles() -> Resultado<PathBuf> {
    carpeta_local_del_usuario().map(|datos| PathBuf::from(datos).join(CARPETA_DE_LOS_PERFILES))
}

/// Anota en la carpeta del perfil del contenedor `nombre` que su carpeta preparada es `carpeta`,
/// en la primera línea, y lo que puede leer además (`lectura`), una ruta en cada línea siguiente.
fn anotar_la_carpeta(nombre: &str, carpeta: &Path, lectura: &[PathBuf]) -> Resultado<()> {
    crate::ficheros::escribir(
        &carpeta_de_los_perfiles()?
            .join(nombre)
            .join(NOMBRE_DE_LA_NOTA_DE_LA_CARPETA),
        &texto_de_la_nota(carpeta, lectura),
    )
}

/// La nota del perfil: la carpeta y, debajo, lo que puede leer además, una ruta por línea.
fn texto_de_la_nota(carpeta: &Path, lectura: &[PathBuf]) -> String {
    std::iter::once(carpeta)
        .chain(lectura.iter().map(PathBuf::as_path))
        .map(|ruta| ruta.display().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// La carpeta y lo que puede leer además, leídos de la nota del perfil. Sin primera línea, nada.
fn leer_la_nota(texto: &str) -> Option<(PathBuf, Vec<PathBuf>)> {
    let mut lineas = texto
        .lines()
        .map(str::trim)
        .filter(|linea| !linea.is_empty())
        .map(PathBuf::from);
    let carpeta = lineas.next()?;
    Some((carpeta, lineas.collect()))
}

/// Una carpeta con su AppContainer, que puede modificar todo lo de dentro por la capacidad de la
/// carpeta.
pub struct CarpetaDelContenedor {
    carpeta: PathBuf,
    /// `None` solo después de retirar.
    contenedor: Option<Contenedor>,
    /// Lo que puede leer además, fuera de la carpeta ([`Self::dejar_leer`]).
    lectura: Vec<PathBuf>,
}

impl CarpetaDelContenedor {
    /// Prepara `carpeta`, que tiene que existir y estar vacía: le pone la etiqueta de integridad
    /// baja (un contenedor corre con integridad baja y sin ella no podría escribir), crea un
    /// contenedor nuevo y da a su capacidad de la carpeta permiso de modificar todo lo de dentro.
    ///
    /// Antes de conceder, anota la carpeta en la del perfil, para que la limpieza de los perfiles
    /// huérfanos sepa de dónde retirar el permiso si Programator muere sin soltarla. Si no se
    /// puede anotar, la carpeta se prepara igual, con su contenedor: solo se pierde esa limpieza,
    /// y el permiso de una carpeta que se queda no deja al código de otra verla, porque va en otro
    /// contenedor.
    pub fn preparar(carpeta: &Path) -> Resultado<Self> {
        marcar_carpeta_de_integridad_baja(carpeta)?;
        let contenedor = Contenedor::crear()?;
        let _ = anotar_la_carpeta(contenedor.nombre(), carpeta, &[]);
        let capacidad = sid_de_la_capacidad_de_la_carpeta(contenedor.nombre())?;
        conceder(carpeta, &capacidad, Permiso::Modificar)?;
        Ok(Self {
            carpeta: carpeta.to_path_buf(),
            contenedor: Some(contenedor),
            lectura: Vec::new(),
        })
    }

    /// Deja al código de la carpeta leer y ejecutar `rutas` (carpetas, con todo lo de dentro, o
    /// ficheros), por la capacidad de la carpeta, hasta que se suelte: entonces se retira con lo
    /// demás. Se anota antes en la nota del perfil, para que la limpieza de los huérfanos también
    /// lo retire si Programator muere; si no se puede anotar, no se concede nada y es un error,
    /// porque esas rutas son del usuario y el permiso se quedaría en ellas. Lo ya concedido no se
    /// repite.
    pub fn dejar_leer(&mut self, rutas: &[PathBuf]) -> Resultado<()> {
        let Some(contenedor) = &self.contenedor else {
            return Ok(());
        };
        let nuevas: Vec<PathBuf> = rutas
            .iter()
            .filter(|ruta| !self.lectura.contains(ruta))
            .cloned()
            .collect();
        if nuevas.is_empty() {
            return Ok(());
        }
        let capacidad = sid_de_la_capacidad_de_la_carpeta(contenedor.nombre())?;
        let anotadas: Vec<PathBuf> = self.lectura.iter().chain(&nuevas).cloned().collect();
        anotar_la_carpeta(contenedor.nombre(), &self.carpeta, &anotadas)?;
        for ruta in nuevas {
            conceder(&ruta, &capacidad, Permiso::LeerYEjecutar)?;
            self.lectura.push(ruta);
        }
        Ok(())
    }

    /// Si `ruta` está dentro de esta carpeta, o es ella.
    pub fn contiene(&self, ruta: &Path) -> bool {
        ruta.starts_with(&self.carpeta)
    }

    pub fn carpeta(&self) -> &Path {
        &self.carpeta
    }

    /// El nombre del contenedor, que el ayudante necesita para entrar en él.
    pub fn nombre_del_contenedor(&self) -> Option<&str> {
        self.contenedor.as_ref().map(Contenedor::nombre)
    }

    /// Retira el permiso de la carpeta, si aún existe, y borra el perfil del contenedor. Si algo
    /// falla, sigue con lo demás y devuelve el primer fallo.
    pub fn retirar(mut self) -> Resultado<()> {
        self.retirar_lo_concedido()
    }

    fn retirar_lo_concedido(&mut self) -> Resultado<()> {
        let Some(contenedor) = self.contenedor.take() else {
            return Ok(());
        };
        let lectura = std::mem::take(&mut self.lectura);
        let permisos =
            sid_de_la_capacidad_de_la_carpeta(contenedor.nombre()).and_then(|capacidad| {
                std::iter::once(&self.carpeta)
                    .chain(&lectura)
                    .filter(|ruta| ruta.exists())
                    .map(|ruta| retirar(ruta, &capacidad))
                    .fold(Ok(()), Resultado::and)
            });
        let perfil = contenedor.borrar();
        permisos.and(perfil)
    }
}

impl Drop for CarpetaDelContenedor {
    fn drop(&mut self) {
        let _ = self.retirar_lo_concedido();
    }
}

/// El SID de «todos los paquetes de aplicaciones», `ALL_APP_PACKAGES`: «All applications running
/// in an app package context»
/// (<https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-dtyp/81d92bba-d22b-4a8c-908a-554ab29148ab>).
pub const SID_DE_TODOS_LOS_PAQUETES: &str = "S-1-15-2-1";

/// Lo que hizo [`conceder_las_herramientas`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HerramientasConcedidas {
    /// Las que se concedieron ahora.
    pub concedidas: Vec<PathBuf>,
    /// Las que Windows no dejó mirar o conceder, con su causa: el código no las lee.
    pub saltadas: Vec<RutaSaltada>,
}

/// Da a la capacidad de Programator permiso de leer y ejecutar cada ruta de `rutas` que exista
/// (una carpeta, con todo lo de dentro; un fichero, solo él). Las que ya lo tienen no se tocan,
/// ni las que Windows ya deja leer y ejecutar a todos los paquetes de aplicaciones, como
/// `C:\Windows` o `C:\Program Files`, que además no son del usuario. Una cuyos permisos Windows no
/// deja leer o cambiar se salta y se sigue con las demás.
///
/// Solo es un error no saber la capacidad de Programator: entonces no se concede ninguna.
pub fn conceder_las_herramientas(rutas: &[PathBuf]) -> Resultado<HerramientasConcedidas> {
    let capacidad = sid_de_la_capacidad()?;
    let todos = SidPropio::de_texto(SID_DE_TODOS_LOS_PAQUETES)?;
    let mut hecho = HerramientasConcedidas::default();
    for ruta in rutas.iter().filter(|ruta| ruta.exists()) {
        let concedida = tiene_sin_heredar(ruta, &todos, Permiso::LeerYEjecutar).and_then(|ya| {
            if ya {
                return Ok(false);
            }
            conceder(ruta, &capacidad, Permiso::LeerYEjecutar)
        });
        match concedida {
            Ok(true) => hecho.concedidas.push(ruta.clone()),
            Ok(false) => {}
            Err(fallo) => hecho
                .saltadas
                .push(RutaSaltada::nueva(ruta, &fallo.to_string())),
        }
    }
    Ok(hecho)
}

/// Quita de cada ruta de `rutas` que exista lo que tenía concedido la capacidad de Programator.
pub fn retirar_las_herramientas(rutas: &[PathBuf]) -> Resultado<()> {
    let capacidad = sid_de_la_capacidad()?;
    for ruta in rutas.iter().filter(|ruta| ruta.exists()) {
        retirar(ruta, &capacidad)?;
    }
    Ok(())
}

/// Borra los perfiles de AppContainer de Programator cuyo proceso ya no existe, que quedan si
/// Programator muere sin soltar su carpeta, y retira antes su permiso de la carpeta anotada en el
/// perfil, si esa carpeta aún lo tiene. Los de procesos vivos, como este, no se tocan.
///
/// Devuelve los nombres de los que borró y, aparte, lo que no pudo hacer con cada uno: quien llama
/// decide si lo cuenta. Lo que no se pudo se queda para la siguiente vez.
pub fn limpiar_los_contenedores_huerfanos() -> (Vec<String>, Vec<String>) {
    let perfiles = match carpeta_de_los_perfiles() {
        Ok(perfiles) => perfiles,
        Err(fallo) => return (Vec::new(), vec![fallo.to_string()]),
    };
    let Ok(entradas) = std::fs::read_dir(&perfiles) else {
        return (Vec::new(), Vec::new());
    };
    let (mut borrados, mut fallos) = (Vec::new(), Vec::new());
    let huerfanos = entradas
        .flatten()
        .filter_map(|entrada| nombre_y_proceso_del_perfil(&entrada.file_name().to_string_lossy()))
        .filter(|(_, proceso)| esta_muerto(*proceso));
    for (nombre, _) in huerfanos {
        match limpiar_uno(&perfiles, &nombre) {
            Ok(()) => borrados.push(nombre),
            Err(fallo) => fallos.push(fallo.to_string()),
        }
    }
    (borrados, fallos)
}

/// Si el proceso `proceso` ya no existe: ni es este ni se deja preguntar su nombre. Un número que
/// ya usa otro proceso cuenta como vivo, y su perfil se deja para otra vez.
fn esta_muerto(proceso: u32) -> bool {
    proceso != std::process::id() && nombre_del_proceso(proceso).is_none()
}

/// Retira el permiso de la carpeta anotada en el perfil `nombre` y el de lo que podía leer además
/// (solo de lo que lo tiene, así que una nota cambiada no lleva a tocar otra cosa) y borra el
/// perfil.
fn limpiar_uno(perfiles: &Path, nombre: &str) -> Resultado<()> {
    let nota = perfiles.join(nombre).join(NOMBRE_DE_LA_NOTA_DE_LA_CARPETA);
    let leida = std::fs::read_to_string(&nota)
        .ok()
        .and_then(|texto| leer_la_nota(&texto));
    if let Some((carpeta, lectura)) = leida {
        let capacidad = sid_de_la_capacidad_de_la_carpeta(nombre)?;
        let con_permiso = std::iter::once((carpeta, Permiso::Modificar)).chain(
            lectura
                .into_iter()
                .map(|ruta| (ruta, Permiso::LeerYEjecutar)),
        );
        for (ruta, permiso) in con_permiso {
            if ruta.exists() && tiene(&ruta, &capacidad, permiso)? {
                retirar(&ruta, &capacidad)?;
            }
        }
    }
    borrar_el_perfil(nombre)
}

/// La orden va en una carpeta que no se preparó: no tiene contenedor y no se lanza.
pub fn mensaje_carpeta_sin_contenedor(directorio: &Path) -> String {
    format!(
        "la carpeta «{}» no está preparada para el código del modelo: no tiene AppContainer, y \
         la orden no se lanza",
        directorio.display()
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_carpeta_contiene_lo_de_dentro_y_no_lo_de_al_lado() {
        let preparada = CarpetaDelContenedor {
            carpeta: PathBuf::from(r"C:\tanda\comprobacion"),
            contenedor: None,
            lectura: Vec::new(),
        };
        assert!(preparada.contiene(Path::new(r"C:\tanda\comprobacion")));
        assert!(preparada.contiene(Path::new(r"C:\tanda\comprobacion\e01\proyecto")));
        assert!(!preparada.contiene(Path::new(r"C:\tanda\comprobacion-2")));
        assert!(!preparada.contiene(Path::new(r"C:\tanda")));
        assert_eq!(preparada.nombre_del_contenedor(), None);
    }

    /// La nota lleva la carpeta y lo que se puede leer además, y se lee igual; la de antes, con
    /// solo la carpeta, también.
    #[test]
    fn la_nota_del_perfil_lleva_la_carpeta_y_lo_que_se_lee() {
        let carpeta = PathBuf::from(r"C:\p\x");
        let lectura = vec![
            PathBuf::from(r"C:\ws\tres"),
            PathBuf::from(r"C:\ws\Cargo.toml"),
        ];
        let texto = texto_de_la_nota(&carpeta, &lectura);
        assert_eq!(leer_la_nota(&texto), Some((carpeta.clone(), lectura)));
        assert_eq!(leer_la_nota("C:\\p\\x\r\n"), Some((carpeta, Vec::new())));
        assert_eq!(leer_la_nota("  \n"), None);
    }
}
