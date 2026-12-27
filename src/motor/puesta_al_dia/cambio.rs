//! El cambio del motor en el disco: apartar el que hay, subir el nuevo y, al volver atrás, guardar
//! el que se deja. Si se corta (se cierra el programa, se va la luz), el arranque siguiente o
//! `--motor-anterior` lo terminan o lo deshacen: nunca se queda un motor a trozos.
//!
//! Antes de mover nada se escribe una marca, `motor-cambio.toml`, en la carpeta de las
//! herramientas, con la fase y quién cambia por quién; no lleva rutas, para que no pueda mandar a
//! tocar otra carpeta. Las fases:
//!
//! 1. `apartar`: el motor que hay va a su carpeta (`motor-anterior/` al adoptar una descarga,
//!    `motor-intercambio/` al volver atrás), ya vaciada. Cortado aquí, lo apartado vuelve.
//! 2. `subir`: el nuevo sube de la suya. Cortado aquí, se termina de subir; si no se puede, vuelve
//!    el que se apartó.
//! 3. `guardar`, solo al volver atrás: la que se deja se anota como rechazada y pasa de
//!    `motor-intercambio/` a `motor-anterior/`. El motor ya está cambiado: lo que falle se dice y
//!    se reintenta la vez siguiente.
//!
//! Cada fichero está siempre en un solo sitio, porque cambiar de nombre no copia, y la ficha es la
//! primera que se va y la última que llega ([`super::ficheros_del_motor`]). Por eso, si la carpeta
//! tiene el motor con su ficha, está entero, y entonces nunca se mueve nada a ella: tampoco si
//! una versión que no conoce la marca, como la 1.6.0, o la persona, con el guion de preparación o a
//! mano, pusieron otro entre medias ([`el_puesto`]). Lo que el cambio dejó en la otra carpeta está
//! entonces a trozos, aunque tenga `llama-server` y ficha, y se borra. Hay un solo caso en que un
//! motor con ficha no está entero y no se nota: el que dejó una 1.6.0 cortada tras subir la ficha,
//! que ella no subía la última (`mtmd.dll` va detrás por nombre). La 1.6.0 toma
//! un motor sin ficha por uno puesto a mano y no lo cambia, y la marca, por un fichero más del
//! motor: si cambia uno entero, se la lleva con él a `motor-anterior/`.
//!
//! La marca se asegura en el disco antes de mover ([`crate::ficheros::escribir_de_una_vez_en_el_disco`]).
//! Con un corte de luz, el orden de los cambios de nombre es cosa del sistema de ficheros.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::carpetas::{
    carpeta_de_la_descarga, motor_entero, nombre_del_motor_en_este_sistema,
    CARPETA_DEL_INTERCAMBIO, CARPETA_DEL_MOTOR_ANTERIOR, CARPETA_DE_LA_PREPARACION,
};
use super::ficheros_del_motor::{apartar, en_orden_de_subir, subir, Disco};
use super::{mensajes, rechazadas};
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::compilacion::NumeroDeCompilacion;
use crate::motor::ficha::ficha_junto_a;

/// El nombre de la marca, en la carpeta de las herramientas.
pub const NOMBRE_DE_LA_MARCA: &str = "motor-cambio.toml";

/// Qué cambio es: de él salen las dos carpetas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cambio {
    /// Se adopta la compilación descargada `nueva`.
    Adopcion { nueva: NumeroDeCompilacion },
    /// Se vuelve a la de `motor-anterior/` y se deja `se_deja`.
    Vuelta { se_deja: NumeroDeCompilacion },
}

impl Cambio {
    /// La carpeta de donde sube el motor nuevo.
    fn de_donde_sube(self, herramientas: &Path) -> PathBuf {
        match self {
            Cambio::Adopcion { nueva } => carpeta_de_la_descarga(herramientas, nueva),
            Cambio::Vuelta { .. } => herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR),
        }
    }

    /// La carpeta donde se aparta el que hay.
    fn donde_se_aparta(self, herramientas: &Path) -> PathBuf {
        herramientas.join(match self {
            Cambio::Adopcion { .. } => CARPETA_DEL_MOTOR_ANTERIOR,
            Cambio::Vuelta { .. } => CARPETA_DEL_INTERCAMBIO,
        })
    }
}

/// Por dónde va el cambio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Fase {
    Apartar,
    Subir,
    Guardar,
}

impl Fase {
    /// Como se escribe en la marca.
    fn nombre(self) -> &'static str {
        match self {
            Fase::Apartar => "apartar",
            Fase::Subir => "subir",
            Fase::Guardar => "guardar",
        }
    }
}

/// La marca de un cambio que no ha terminado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Marca {
    pub(super) fase: Fase,
    pub(super) cambio: Cambio,
}

/// Una clave de más es de una versión posterior, que puede querer decir otra cosa: no se entiende.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarcaCruda {
    fase: Fase,
    adopta: Option<String>,
    vuelve_de: Option<String>,
}

impl Marca {
    /// La marca que dice `texto`; `None` si no se entiende entera.
    fn leer(texto: &str) -> Option<Self> {
        let cruda: MarcaCruda = toml::from_str(texto).ok()?;
        let numero = |texto: &str| NumeroDeCompilacion::desde_texto(texto);
        let cambio = match (cruda.adopta.as_deref(), cruda.vuelve_de.as_deref()) {
            // Adoptar no tiene nada que guardar: `motor-anterior/` ya es donde se aparta.
            (Some(nueva), None) if cruda.fase != Fase::Guardar => Cambio::Adopcion {
                nueva: numero(nueva)?,
            },
            (None, Some(se_deja)) => Cambio::Vuelta {
                se_deja: numero(se_deja)?,
            },
            _ => return None,
        };
        Some(Self {
            fase: cruda.fase,
            cambio,
        })
    }

    /// El texto del fichero.
    fn componer(self) -> String {
        let quien = match self.cambio {
            Cambio::Adopcion { nueva } => format!("adopta = \"{nueva}\""),
            Cambio::Vuelta { se_deja } => format!("vuelve_de = \"{se_deja}\""),
        };
        format!(
            "# Un cambio del motor que no ha terminado. La escribe Programator, que lo termina o lo\n\
             # deshace al arrancar; no la borres.\n\
             fase = \"{}\"\n\
             {quien}\n",
            self.fase.nombre()
        )
    }
}

/// Lo que hay donde va la marca.
#[derive(Debug, PartialEq, Eq)]
enum LaMarca {
    NoEsta,
    Es(Marca),
    /// Está y no se entiende o no se puede leer: no se toca nada.
    NoSeEntiende,
}

fn ruta_de_la_marca(herramientas: &Path) -> PathBuf {
    herramientas.join(NOMBRE_DE_LA_MARCA)
}

fn leer_la_marca(herramientas: &Path) -> LaMarca {
    match std::fs::read_to_string(ruta_de_la_marca(herramientas)) {
        Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => LaMarca::NoEsta,
        Err(_) => LaMarca::NoSeEntiende,
        Ok(texto) => Marca::leer(&texto).map_or(LaMarca::NoSeEntiende, LaMarca::Es),
    }
}

/// Si hay un cambio sin terminar en `herramientas`: una marca, o en `motor-intercambio/` un motor
/// entero, que es lo que dejaba una vuelta atrás de la 1.6.0 cuando fallaba después de cambiarlo.
pub(super) fn hay_uno_sin_terminar(herramientas: &Path) -> bool {
    hay_marca(herramientas) || motor_entero(&herramientas.join(CARPETA_DEL_INTERCAMBIO)).is_some()
}

/// Si hay una marca, se entienda o no.
pub(super) fn hay_marca(herramientas: &Path) -> bool {
    leer_la_marca(herramientas) != LaMarca::NoEsta
}

/// El motor que hay en la carpeta de las herramientas, si no es el resto de un corte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Puesto {
    /// Con su ficha.
    Entero(NumeroDeCompilacion),
    /// Sin ficha: lo puso la persona.
    AMano,
}

impl Puesto {
    fn compilacion(self) -> Option<NumeroDeCompilacion> {
        match self {
            Puesto::Entero(numero) => Some(numero),
            Puesto::AMano => None,
        }
    }
}

/// El motor de `herramientas` con un cambio cortado en el que se movían ficheros con la carpeta
/// `otra`; `None` si no hay, o si es el resto del corte. Un corte solo deja aquí `llama-server` sin
/// su ficha entre los movimientos de los dos, y entonces en `otra` está la ficha y no
/// `llama-server`: en cualquier otro caso lo ha puesto alguien.
fn el_puesto(herramientas: &Path, otra: Option<&Path>) -> Option<Puesto> {
    if let Some(ficha) = motor_entero(herramientas) {
        return Some(Puesto::Entero(ficha.compilacion()));
    }
    let nombre = nombre_del_motor_en_este_sistema();
    let del_corte = otra.is_some_and(|otra| {
        let motor = otra.join(&nombre);
        !motor.is_file() && ficha_junto_a(&motor).is_some()
    });
    (herramientas.join(&nombre).is_file() && !del_corte).then_some(Puesto::AMano)
}

/// Lo que se hace con un cambio sin terminar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paso {
    /// Hay un motor puesto: no se mueve nada a él y se termina lo demás.
    QuedarseConElPuesto,
    /// Lo apartado vuelve a su sitio.
    Devolver,
    /// Se termina de subir el nuevo.
    TerminarDeSubir,
    /// Del nuevo falta algo: se retira lo que subió y vuelve el apartado.
    Retirar,
    /// Falta el motor o su ficha en todas partes: no se toca nada.
    NoSePuede,
}

/// Qué motores hay enteros, contando para el nuevo y el viejo lo que ya está en la carpeta de las
/// herramientas.
#[derive(Debug, Clone, Copy)]
struct Enteros {
    /// El de la carpeta de las herramientas ([`el_puesto`]).
    puesto: bool,
    /// El nuevo, entre su carpeta y la de las herramientas.
    nuevo: bool,
    /// El apartado, entre su carpeta y la de las herramientas.
    viejo: bool,
}

/// La decisión pura: qué se hace con un cambio que se quedó en `fase`.
fn que_hacer(fase: Fase, enteros: Enteros) -> Paso {
    match fase {
        _ if enteros.puesto => Paso::QuedarseConElPuesto,
        Fase::Apartar if enteros.viejo => Paso::Devolver,
        Fase::Subir if enteros.nuevo => Paso::TerminarDeSubir,
        Fase::Subir if enteros.viejo => Paso::Retirar,
        _ => Paso::NoSePuede,
    }
}

/// Si entre `una` y `otra` están el motor y su ficha.
fn entre_las_dos(una: &Path, otra: &Path) -> bool {
    let nombre = nombre_del_motor_en_este_sistema();
    let motores = [una.join(&nombre), otra.join(&nombre)];
    motores.iter().any(|motor| motor.is_file())
        && motores.iter().any(|motor| ficha_junto_a(motor).is_some())
}

/// Un cambio del motor hecho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Hecho {
    /// Si lo que se dejó quedó entre las rechazadas; siempre al adoptar, que no rechaza nada.
    pub(super) anotada: bool,
}

/// En qué quedó un cambio que se había cortado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Recuperado {
    /// La adopción se terminó.
    Adoptada { nueva: NumeroDeCompilacion },
    /// La vuelta atrás se terminó.
    Vuelta {
        de: NumeroDeCompilacion,
        a: NumeroDeCompilacion,
        anotada: bool,
    },
    /// No se terminó: vuelve a estar el de antes.
    Deshecho { sigue: NumeroDeCompilacion },
    /// No se siguió: entre medias se puso otro motor, la compilación `sigue` o, sin ficha, uno
    /// puesto a mano.
    Dejado { sigue: Option<NumeroDeCompilacion> },
}

/// Cambia el motor de `herramientas` por el de `cambio`. Lo que falla con el motor ya cambiado se
/// dice con `avisar` y no es un error.
///
/// Errores: [`Error::MotorAMedias`] si no se pudo ni terminar ni deshacer, y entonces queda la
/// marca; con cualquier otro, el motor sigue como estaba.
pub(super) fn cambiar(
    disco: &dyn Disco,
    herramientas: &Path,
    cambio: Cambio,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Hecho> {
    let nuevo = cambio.de_donde_sube(herramientas);
    let apartado = cambio.donde_se_aparta(herramientas);
    if motor_entero(&nuevo).is_none() {
        return Err(Error::PuestaAlDiaDelMotor(mensajes::nada_que_poner(&nuevo)));
    }
    vaciar(disco, &apartado)?;
    ficheros::crear_carpeta(&apartado)?;
    marcar(disco, herramientas, Fase::Apartar, cambio)?;
    if let Err(fallo) = apartar(disco, herramientas, &apartado) {
        if !fallo.deshecho {
            return Err(a_medias(&fallo.causa));
        }
        quitar_la_marca_si_se_puede(disco, herramientas);
        return Err(fallo.causa);
    }
    let subido = match marcar(disco, herramientas, Fase::Subir, cambio) {
        // La marca sigue diciendo que se aparta: vale para devolverlo.
        Err(causa) => Err(causa),
        Ok(()) => match subir(disco, &nuevo, herramientas) {
            Ok(()) => Ok(()),
            Err(fallo) if !fallo.deshecho => return Err(a_medias(&fallo.causa)),
            Err(fallo) => {
                marcar(disco, herramientas, Fase::Apartar, cambio)
                    .map_err(|_| a_medias(&fallo.causa))?;
                Err(fallo.causa)
            }
        },
    };
    if let Err(causa) = subido {
        devolver(disco, herramientas, &apartado).map_err(|_| a_medias(&causa))?;
        return Err(causa);
    }
    Ok(lo_de_despues(disco, herramientas, cambio, avisar))
}

/// Termina o deshace el cambio de `herramientas` que se quedó a medias, si hay alguno, y dice en qué
/// quedó; `None` si no había nada que contar.
///
/// Errores: la marca no se entiende, o el cambio no se puede terminar ni deshacer ahora; se queda
/// como está para la vez siguiente.
pub(super) fn recuperar(
    disco: &dyn Disco,
    herramientas: &Path,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Option<Recuperado>> {
    let marca = match leer_la_marca(herramientas) {
        LaMarca::NoEsta => return el_intercambio_olvidado(disco, herramientas, avisar),
        LaMarca::NoSeEntiende => {
            return Err(Error::PuestaAlDiaDelMotor(mensajes::marca_ilegible(
                &ruta_de_la_marca(herramientas),
            )))
        }
        LaMarca::Es(marca) => marca,
    };
    let nuevo = marca.cambio.de_donde_sube(herramientas);
    let apartado = marca.cambio.donde_se_aparta(herramientas);
    let otra = match marca.fase {
        Fase::Apartar => Some(apartado.as_path()),
        Fase::Subir => Some(nuevo.as_path()),
        Fase::Guardar => None,
    };
    let puesto = el_puesto(herramientas, otra);
    // Las bibliotecas de la carpeta pueden ser ya las del guion: moviendo se mezclarían.
    let preparacion = herramientas.join(CARPETA_DE_LA_PREPARACION);
    if puesto.is_none() && preparacion.is_dir() {
        return Err(Error::MotorAMedias(mensajes::preparacion_a_medias(
            &preparacion,
        )));
    }
    let enteros = Enteros {
        puesto: puesto.is_some(),
        nuevo: entre_las_dos(herramientas, &nuevo),
        viejo: match marca.fase {
            Fase::Apartar => entre_las_dos(herramientas, &apartado),
            Fase::Subir | Fase::Guardar => motor_entero(&apartado).is_some(),
        },
    };
    let retirar = || -> Resultado<()> {
        apartar(disco, herramientas, &nuevo).map_err(|fallo| a_medias(&fallo.causa))?;
        marcar(disco, herramientas, Fase::Apartar, marca.cambio)
            .map_err(|causa| a_medias(&causa))?;
        devolver(disco, herramientas, &apartado)
    };
    match que_hacer(marca.fase, enteros) {
        Paso::Devolver => {
            devolver(disco, herramientas, &apartado)?;
            return Ok(deshecho(herramientas));
        }
        Paso::Retirar => {
            retirar()?;
            return Ok(deshecho(herramientas));
        }
        Paso::TerminarDeSubir => {
            if let Err(fallo) = subir(disco, &nuevo, herramientas) {
                if motor_entero(&apartado).is_none() {
                    return Err(a_medias(&fallo.causa));
                }
                retirar()?;
                return Ok(deshecho(herramientas));
            }
        }
        Paso::QuedarseConElPuesto => {}
        Paso::NoSePuede => {
            return Err(Error::MotorAMedias(mensajes::cambio_sin_arreglo(
                &ruta_de_la_marca(herramientas),
            )))
        }
    }
    let Some(puesto) = el_puesto(herramientas, otra) else {
        return Ok(None);
    };
    terminar_con_el_puesto(disco, herramientas, marca, puesto, otra, avisar)
}

/// Termina el cambio de `marca` con el motor `puesto`, el nuevo o el que alguien puso entre medias.
/// Lo que quede en `otra`, la carpeta con la que se movían ficheros, está a trozos: si el cambio
/// subió entero, no queda nada. Se borra antes de quitar la marca, que es lo que dice que no está
/// entero; si no se puede, la marca se queda.
///
/// Errores: los de borrar lo que queda en `otra` y, cortado apartando, la marca.
fn terminar_con_el_puesto(
    disco: &dyn Disco,
    herramientas: &Path,
    marca: Marca,
    puesto: Puesto,
    otra: Option<&Path>,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Option<Recuperado>> {
    let mut quedaba = false;
    if let Some(otra) = otra {
        quedaba = !esta_vacia(otra);
        vaciar(disco, otra)?;
    }
    let dejado = Recuperado::Dejado {
        sigue: puesto.compilacion(),
    };
    if marca.fase == Fase::Apartar {
        disco.borrar_fichero(&ruta_de_la_marca(herramientas))?;
        // Sin nada apartado y con el motor entero, no llegó a moverse nada.
        return Ok((quedaba || puesto == Puesto::AMano).then_some(dejado));
    }
    let hecho = lo_de_despues(disco, herramientas, marca.cambio, avisar);
    Ok(Some(match (marca.cambio, puesto) {
        (Cambio::Adopcion { nueva }, Puesto::Entero(numero)) if numero == nueva => {
            Recuperado::Adoptada { nueva }
        }
        (Cambio::Vuelta { se_deja }, Puesto::Entero(a)) => Recuperado::Vuelta {
            de: se_deja,
            a,
            anotada: hecho.anotada,
        },
        _ => dejado,
    }))
}

/// Sin marca, un motor entero en `motor-intercambio/` con otro entero en uso lo dejó una vuelta
/// atrás de una versión anterior, que falló después de cambiar el motor y dijo que seguía igual: la
/// vuelta se termina. Si `motor-anterior/` ya tiene otro, o es el que está en uso, ese sobra y se
/// borra. Con el motor en uso incompleto no se toca nada: puede ser lo único que queda.
fn el_intercambio_olvidado(
    disco: &dyn Disco,
    herramientas: &Path,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Option<Recuperado>> {
    let intercambio = herramientas.join(CARPETA_DEL_INTERCAMBIO);
    let (Some(en_uso), Some(olvidado)) = (motor_entero(herramientas), motor_entero(&intercambio))
    else {
        return Ok(None);
    };
    let (de, a) = (olvidado.compilacion(), en_uso.compilacion());
    if de == a || motor_entero(&herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR)).is_some() {
        if let Err(causa) = disco.borrar_carpeta(&intercambio) {
            avisar(mensajes::intercambio_sin_borrar(&intercambio, &causa));
        }
        return Ok(None);
    }
    let vuelta = Cambio::Vuelta { se_deja: de };
    marcar(disco, herramientas, Fase::Guardar, vuelta)?;
    let anotada = guardar_la_que_se_deja(disco, herramientas, de, avisar);
    Ok(Some(Recuperado::Vuelta { de, a, anotada }))
}

/// Lo que queda con el motor ya cambiado: al adoptar, quitar la marca; al volver atrás, guardar la
/// que se deja. Nada de esto deshace el cambio.
fn lo_de_despues(
    disco: &dyn Disco,
    herramientas: &Path,
    cambio: Cambio,
    avisar: &mut dyn FnMut(String),
) -> Hecho {
    let Cambio::Vuelta { se_deja } = cambio else {
        quitar_la_marca(disco, herramientas, avisar);
        return Hecho { anotada: true };
    };
    // Sin la marca de esta fase no se mueve nada: con la de subir, lo guardado en `motor-anterior/`
    // parecería lo que falta por subir.
    if let Err(causa) = marcar(disco, herramientas, Fase::Guardar, cambio) {
        avisar(mensajes::sin_guardar_la_que_se_deja(se_deja, &causa));
        return Hecho { anotada: false };
    }
    Hecho {
        anotada: guardar_la_que_se_deja(disco, herramientas, se_deja, avisar),
    }
}

/// La fase de guardar: anota `se_deja` entre las rechazadas, lo primero, y la pasa a
/// `motor-anterior/`. Cada fallo se dice y no impide lo demás; con alguno, la marca se queda para
/// repetirlo. Devuelve si quedó anotada.
fn guardar_la_que_se_deja(
    disco: &dyn Disco,
    herramientas: &Path,
    se_deja: NumeroDeCompilacion,
    avisar: &mut dyn FnMut(String),
) -> bool {
    let en_uso = motor_entero(herramientas).map(|ficha| ficha.compilacion());
    let anotacion = disco.anotar_la_vuelta(herramientas, se_deja, en_uso);
    if let Err(causa) = &anotacion {
        avisar(mensajes::vuelta_sin_anotar(se_deja, causa));
    }
    let intercambio = herramientas.join(CARPETA_DEL_INTERCAMBIO);
    let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
    let guardado = if intercambio.is_dir() {
        ficheros::crear_carpeta(&anterior)
            .and_then(|()| subir(disco, &intercambio, &anterior).map_err(|fallo| fallo.causa))
    } else {
        Ok(())
    };
    match &guardado {
        // Ya no tiene ningún motor: si no se puede quitar, no estorba.
        Ok(()) => {
            let _ = disco.borrar_carpeta(&intercambio);
        }
        Err(causa) => avisar(mensajes::sin_guardar_la_que_se_deja(se_deja, causa)),
    }
    if anotacion.is_ok() && guardado.is_ok() {
        quitar_la_marca(disco, herramientas, avisar);
    }
    anotacion.is_ok()
}

/// Anota entre las rechazadas la que se deja y quita la que vuelve a estar en uso: si no, dos
/// vueltas seguidas dejarían rechazadas las dos. Si es la misma, porque se volvió a poner entre
/// medias, no se rechaza.
pub(super) fn anotar_la_vuelta(
    herramientas: &Path,
    se_deja: NumeroDeCompilacion,
    en_uso: Option<NumeroDeCompilacion>,
) -> Resultado<()> {
    if en_uso != Some(se_deja) {
        rechazadas::anotar(herramientas, se_deja)?;
    }
    en_uso.map_or(Ok(()), |en_uso| rechazadas::quitar(herramientas, en_uso))
}

/// Sube a `herramientas` lo que se apartó en `apartado` y quita la marca.
///
/// Errores: [`Error::MotorAMedias`]; la marca se queda.
fn devolver(disco: &dyn Disco, herramientas: &Path, apartado: &Path) -> Resultado<()> {
    subir(disco, apartado, herramientas).map_err(|fallo| a_medias(&fallo.causa))?;
    quitar_la_marca_si_se_puede(disco, herramientas);
    Ok(())
}

fn deshecho(herramientas: &Path) -> Option<Recuperado> {
    motor_entero(herramientas).map(|ficha| Recuperado::Deshecho {
        sigue: ficha.compilacion(),
    })
}

/// Deja `carpeta` sin ningún motor. Que no se pueda quitar la carpeta misma, porque otro programa
/// la tiene abierta, no importa.
///
/// Errores: el de borrarla, si queda algún fichero de un motor.
fn vaciar(disco: &dyn Disco, carpeta: &Path) -> Resultado<()> {
    match disco.borrar_carpeta(carpeta) {
        Err(causa) if !esta_vacia(carpeta) => Err(causa),
        _ => Ok(()),
    }
}

/// Si en `carpeta` no hay ningún fichero de un motor, o no existe. Si no se puede saber, no.
fn esta_vacia(carpeta: &Path) -> bool {
    !carpeta.is_dir() || en_orden_de_subir(carpeta).is_ok_and(|quedan| quedan.is_empty())
}

fn marcar(disco: &dyn Disco, herramientas: &Path, fase: Fase, cambio: Cambio) -> Resultado<()> {
    disco.escribir(
        &ruta_de_la_marca(herramientas),
        &Marca { fase, cambio }.componer(),
    )
}

/// Quita la marca con el motor entero en su sitio. Si no se puede, la vez siguiente no hay nada que
/// mover y se vuelve a intentar.
fn quitar_la_marca_si_se_puede(disco: &dyn Disco, herramientas: &Path) {
    let _ = disco.borrar_fichero(&ruta_de_la_marca(herramientas));
}

/// Como [`quitar_la_marca_si_se_puede`], y si no se puede lo dice.
fn quitar_la_marca(disco: &dyn Disco, herramientas: &Path, avisar: &mut dyn FnMut(String)) {
    if let Err(causa) = disco.borrar_fichero(&ruta_de_la_marca(herramientas)) {
        avisar(mensajes::marca_sin_borrar(&causa));
    }
}

fn a_medias(causa: &Error) -> Error {
    Error::MotorAMedias(causa.to_string())
}

#[cfg(test)]
mod pruebas;
