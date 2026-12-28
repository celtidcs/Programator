//! La adopción de una compilación descargada, al arrancar y antes de lanzar el motor, y la vuelta
//! atrás de `--motor-anterior`. Aquí se toca el disco: qué motor hay, qué hay descargado, mover
//! los ficheros del motor y anotar las rechazadas. Lo que decide si se adopta es
//! [`super::adoptar_al_arrancar`].
//!
//! El motor vive suelto en la carpeta de las herramientas (`llama-server` y sus bibliotecas), como
//! lo dejan los guiones de preparación. Cambiarlo es mover esos ficheros a `motor-anterior/` y
//! subir los de la compilación nueva, y de eso, de deshacerlo si falla y de terminarlo si se cortó
//! se encarga [`super::cambio`]. Todo se hace con el turno tomado ([`super::turno`]): si otro
//! Programator con la misma carpeta lo tiene, aquí no se toca nada y se arranca igual.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::cambio::{self, Cambio, Recuperado};
use super::carpetas::{
    a_medias, borrar_la_descarga, carpeta_de_la_descarga, descargas_incompletas,
    descargas_pendientes, motor_entero, nombre_del_motor_en_este_sistema, AMedias, Quietud,
    CARPETA_DEL_MOTOR_ANTERIOR,
};
use super::descarga::TIEMPO_MAXIMO_DE_DESEMPAQUETAR;
use super::ficheros_del_motor::{Disco, DiscoDeVerdad};
use super::{
    adoptar_al_arrancar, incompletas, mensajes, rechazadas, sin_arrancar, sin_ejecutable, turno,
    veredicto_de_la_adopcion, MotorInstalado, Veredicto,
};
use crate::config::{Config, MotorConfig};
use crate::error::{Error, Resultado};
use crate::motor::aviso_al_autor::del_equipo;
use crate::motor::clave::ClaveDelMotor;
use crate::motor::compilacion::{NumeroDeCompilacion, Variante, VersionDeProgramator};
use crate::motor::comprobacion::sondas::SondasDelMotor;
use crate::motor::comprobacion::{self, CausaDelFallo, Comprobacion};
use crate::motor::ficha::{ficha_junto_a, FichaDelMotor};
use crate::motor::hardware::Gpu;
use crate::motor::mensajes::falta_el_fichero_del_modelo;
use crate::motor::modelo_entero::por_que_no_esta_entero;
use crate::motor::tarjeta_del_motor::se_perderia_la_tarjeta;
use crate::registro_tecnico::eventos::{EventoTecnico, ResultadoDeLaPuestaAlDia};

/// La carpeta donde instalan el motor los guiones de preparación, junto a la configuración.
pub const CARPETA_DE_LAS_HERRAMIENTAS: &str = "herramientas";

/// El motor configurado: dónde está y quién lo puso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotorDelEquipo {
    /// El `llama-server` que lanza Programator.
    pub binario: PathBuf,
    /// La carpeta de las herramientas, si el motor está en ella; `None` si `[motor] binario`
    /// apunta a otro sitio.
    pub herramientas: Option<PathBuf>,
    pub instalado: MotorInstalado,
}

/// El motor de `config`; `None` sin `[motor] binario`. La compilación de uno sin ficha es `dicha`, la que
/// dijo él.
pub fn motor_del_equipo(
    config: &Config,
    dicha: Option<NumeroDeCompilacion>,
) -> Option<MotorDelEquipo> {
    let binario = config.ruta_del_motor()?.ruta;
    let herramientas = carpeta_del_motor(config);
    let ficha = herramientas
        .is_some()
        .then(|| ficha_junto_a(&binario))
        .flatten();
    let instalado = match ficha {
        Some(ficha) => MotorInstalado::DeProgramator(ficha),
        None => MotorInstalado::AMano(dicha),
    };
    Some(MotorDelEquipo {
        binario,
        herramientas,
        instalado,
    })
}

impl MotorDelEquipo {
    /// El motor que hay ahora, por si otro Programator lo cambió después de leerlo. Uno puesto a
    /// mano sigue siéndolo: no hace falta volver a preguntarle su compilación.
    pub(super) fn releido(&self) -> Self {
        let instalado = match &self.instalado {
            MotorInstalado::DeProgramator(_) => ficha_junto_a(&self.binario)
                .map_or(MotorInstalado::AMano(None), MotorInstalado::DeProgramator),
            a_mano => a_mano.clone(),
        };
        Self {
            instalado,
            ..self.clone()
        }
    }
}

/// La carpeta de las herramientas, si el motor de `config` está en ella.
fn carpeta_del_motor(config: &Config) -> Option<PathBuf> {
    let binario = config.ruta_del_motor()?.ruta;
    let herramientas = config.resolver(CARPETA_DE_LAS_HERRAMIENTAS);
    misma_carpeta(binario.parent()?, &herramientas).then_some(herramientas)
}

/// Si dos rutas son la misma carpeta, también escritas de otra forma.
fn misma_carpeta(una: &Path, otra: &Path) -> bool {
    match (std::fs::canonicalize(una), std::fs::canonicalize(otra)) {
        (Ok(una), Ok(otra)) => una == otra,
        _ => una == otra,
    }
}

/// Las descargas pendientes que quedan atrás al adoptar `adoptada`: las de su variante que no son
/// más nuevas que ella, que ya no se adoptarán nunca.
fn las_que_quedan_atras(
    descargadas: &[FichaDelMotor],
    adoptada: NumeroDeCompilacion,
    variante: Variante,
) -> Vec<NumeroDeCompilacion> {
    descargadas
        .iter()
        .filter(|ficha| ficha.variante() == variante && ficha.compilacion() <= adoptada)
        .map(FichaDelMotor::compilacion)
        .collect()
}

/// Borra con `borrar` la carpeta de cada compilación de `numeros`, que quedan atrás al adoptar
/// `adoptada`, o de la que salió ella misma. La que no se puede borrar se queda, y se dice con
/// `avisar`: no deshace la adopción, que ya está hecha.
fn borrar_las_que_quedan_atras(
    herramientas: &Path,
    numeros: &[NumeroDeCompilacion],
    adoptada: NumeroDeCompilacion,
    borrar: &dyn Fn(&Path) -> Resultado<()>,
    avisar: &mut dyn FnMut(String),
) {
    for numero in numeros {
        if let Err(fallo) = borrar(&carpeta_de_la_descarga(herramientas, *numero)) {
            avisar(if *numero == adoptada {
                mensajes::carpeta_de_la_adoptada_sin_borrar(adoptada, &fallo)
            } else {
                mensajes::descarga_vieja_sin_borrar(*numero, &fallo)
            });
        }
    }
}

/// Cómo se borran las descargas que ya no hacen falta al adoptar o rechazar una compilación, con
/// lo que toca el exterior inyectado: el borrado de una carpeta y la hora.
pub(super) struct LimpiezaDeDescargas<'a> {
    pub(super) borrar: &'a dyn Fn(&Path) -> Resultado<()>,
    pub(super) quietud: Quietud,
}

/// Lo que puede pasar sin que cambie nada en la carpeta de una descarga en curso: la espera más
/// larga de la red, la de `config`, y lo que puede tardar en desempaquetarse un paquete.
pub(super) fn margen_de_una_descarga_en_curso(config: &Config) -> Duration {
    Duration::from_secs(config.revision.tiempo_espera_segundos) + TIEMPO_MAXIMO_DE_DESEMPAQUETAR
}

/// En qué quedó la adopción.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopcion {
    /// Pasó la comprobación: es el motor desde ahora y la anterior está en `motor-anterior/`.
    Adoptada {
        anterior: NumeroDeCompilacion,
        nueva: NumeroDeCompilacion,
    },
    /// Se terminó una adopción que no había quedado cerrada en una sesión anterior. `anterior` es la
    /// de `motor-anterior/`, si se sabe.
    Terminada {
        anterior: Option<NumeroDeCompilacion>,
        nueva: NumeroDeCompilacion,
    },
    /// No pasó por algo del motor, o no arrancó en
    /// [`super::VECES_SIN_ARRANCAR_PARA_RECHAZAR`] comprobaciones seguidas: sigue la anterior, y
    /// la nueva se anota como rechazada y se borra. `enlace` es el aviso al autor, si se pudo
    /// componer. Sin `anotada`, no se pudo anotar: la nueva sigue descargada y puede volver a
    /// probarse.
    Rechazada {
        anterior: NumeroDeCompilacion,
        nueva: NumeroDeCompilacion,
        causa: CausaDelFallo,
        enlace: Option<String>,
        anotada: bool,
    },
    /// No se pudo comprobar, o falló por algo del equipo (sin modelo, otro servidor en el puerto,
    /// la tarjeta ocupada): se deja para la próxima. Si no arrancó, se cuenta en
    /// [`sin_arrancar`]. `motivo`, si es por el modelo de la persona o porque no ve la tarjeta.
    SinComprobar {
        nueva: NumeroDeCompilacion,
        motivo: Option<String>,
    },
}

impl Adopcion {
    /// La línea de la terminal.
    pub fn mensaje(&self) -> String {
        match self {
            Adopcion::Adoptada { anterior, nueva } => mensajes::adoptada(*anterior, *nueva),
            Adopcion::Terminada { nueva, .. } => mensajes::adopcion_terminada(*nueva),
            Adopcion::Rechazada {
                anterior,
                nueva,
                causa,
                enlace,
                anotada: true,
            } => mensajes::rechazada(*anterior, *nueva, *causa, enlace.as_deref()),
            Adopcion::Rechazada {
                anterior,
                nueva,
                causa,
                enlace,
                anotada: false,
            } => mensajes::rechazada_sin_anotar(*anterior, *nueva, *causa, enlace.as_deref()),
            Adopcion::SinComprobar { nueva, motivo } => {
                mensajes::sin_comprobar(*nueva, motivo.as_deref())
            }
        }
    }

    /// El suceso del registro técnico, si cambió algo: solo las dos compilaciones y el resultado.
    pub fn evento(&self) -> Option<EventoTecnico> {
        let (anterior, nueva, resultado) = match *self {
            Adopcion::Adoptada { anterior, nueva } => {
                (Some(anterior), nueva, ResultadoDeLaPuestaAlDia::Adoptada)
            }
            Adopcion::Terminada { anterior, nueva } => {
                (anterior, nueva, ResultadoDeLaPuestaAlDia::Adoptada)
            }
            Adopcion::Rechazada {
                anterior, nueva, ..
            } => (Some(anterior), nueva, ResultadoDeLaPuestaAlDia::Rechazada),
            Adopcion::SinComprobar { .. } => return None,
        };
        Some(EventoTecnico::MotorPuestoAlDia {
            anterior,
            nueva,
            resultado,
        })
    }
}

/// El fichero del modelo de la persona, si está configurado y existe: sin él no se puede
/// comprobar una compilación.
fn modelo_del_equipo(config: &Config) -> Option<PathBuf> {
    let modelo = config.ruta_del_modelo()?.ruta;
    modelo.is_file().then_some(modelo)
}

/// Por qué no se puede comprobar una compilación con el modelo de la persona: no hay ninguno
/// configurado, falta su fichero o no está entero. `None` si está bien.
fn por_que_no_sirve_el_modelo(config: &Config) -> Option<String> {
    let Some(modelo) = config.ruta_del_modelo() else {
        return Some(mensajes::sin_modelo_configurado());
    };
    let ruta = modelo.ruta;
    por_que_no_esta_entero(&ruta)
        .or_else(|| (!ruta.is_file()).then(|| falta_el_fichero_del_modelo(&ruta)))
}

/// El modelo y la configuración del motor con que se comprueba una compilación en el equipo de la
/// tarjeta `gpu`: los de la persona, con las conversaciones de `--comprobar-motor`. `None` si no
/// hay modelo o si con esa configuración no se cargaría.
fn lo_que_se_comprueba(config: &Config, gpu: Option<&Gpu>) -> Option<(PathBuf, MotorConfig)> {
    let modelo = modelo_del_equipo(config)?;
    let mut motor = config.motor.clone();
    motor.paralelo = comprobacion::CONVERSACIONES_DE_LA_COMPROBACION;
    match comprobacion::por_que_no_se_puede_empezar(&motor, &modelo, gpu) {
        Some(_) => None,
        None => Some((modelo, motor)),
    }
}

/// La comprobación del motor `binario` con la configuración y el modelo de la persona, con las
/// mismas opciones y conversaciones que `--comprobar-motor`; `None` si no se puede ni empezar
/// (sin modelo, sin clave del motor o con una configuración que no carga el modelo). Si con ese motor se
/// dejaría de usar la tarjeta, falla con [`CausaDelFallo::NoVeLaTarjeta`] sin cargar el modelo.
pub fn comprobar_con_la_configuracion(config: &Config, binario: &Path) -> Option<Comprobacion> {
    comprobar_con_la_tarjeta(config, binario, crate::motor::hardware::describir_gpu())
}

/// [`comprobar_con_la_configuracion`] en un equipo con la tarjeta `gpu`.
fn comprobar_con_la_tarjeta(
    config: &Config,
    binario: &Path,
    gpu: Option<Gpu>,
) -> Option<Comprobacion> {
    let (modelo, motor) = lo_que_se_comprueba(config, gpu.as_ref())?;
    // Antes que lo demás: cargar el modelo sin la tarjeta puede tardar minutos.
    let actual = config.ruta_del_motor().map(|motor| motor.ruta);
    if actual.is_some_and(|actual| se_perderia_la_tarjeta(gpu.as_ref(), binario, &actual)) {
        return Some(Comprobacion::sin_arrancar_por(CausaDelFallo::NoVeLaTarjeta));
    }
    let clave = ClaveDelMotor::nueva(&motor.clave).ok()?;
    let mut sondas = SondasDelMotor::nuevas(&motor, binario, &modelo, clave);
    Some(comprobacion::comprobar(
        &mut sondas,
        motor.contexto,
        motor.paralelo,
    ))
}

/// Adopta la compilación descargada si toca. `comprobar` hace la comprobación del motor con el
/// binario nuevo y el modelo de la persona; `None` si no se pudo ni empezar. `tarjeta` es el
/// nombre de la tarjeta del equipo, para el aviso al autor si se rechaza. `avisar` dice que
/// empieza, porque tarda, y lo que no se pudo borrar ni anotar. Al adoptar, borra las descargas de
/// la misma variante que quedan atrás ([`las_que_quedan_atras`]), también las que se quedaron a
/// medias ([`a_medias`]). Antes, si un cambio se había cortado, lo termina o lo deshace, también con
/// la puesta al día desactivada; si era una adopción y queda terminada, es lo que se devuelve y no se
/// adopta otra en este arranque. Si a la que toca la dejó incompleta la 1.6.0, la completa
/// ([`super::incompletas`]). `Ok(None)` si no había nada que adoptar, o si no se pudo tocar
/// nada, y se dijo.
///
/// Errores: solo los de cambiar el motor: con [`Error::MotorAMedias`] no se pudo ni deshacer; con
/// otro, sigue el de antes. Lo que falla después de cambiarlo, o de rechazar la nueva, se avisa y
/// no cambia el resultado.
pub fn adoptar_si_toca(
    config: &Config,
    programator: VersionDeProgramator,
    tarjeta: Option<&str>,
    comprobar: &mut dyn FnMut(&Path) -> Option<Comprobacion>,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Option<Adopcion>> {
    let limpieza = LimpiezaDeDescargas {
        borrar: &borrar_la_descarga,
        quietud: Quietud {
            ahora: SystemTime::now(),
            margen: margen_de_una_descarga_en_curso(config),
        },
    };
    adoptar_y_limpiar(config, programator, tarjeta, comprobar, avisar, &limpieza)
}

/// Lo que hace falta para adoptar: el motor de ahora, las descargas y la que toca.
struct PorAdoptar {
    ficha: FichaDelMotor,
    descargadas: Vec<FichaDelMotor>,
    nueva: NumeroDeCompilacion,
}

/// Lo que toca adoptar en `herramientas`; `None` si nada.
fn lo_que_toca_adoptar(
    config: &Config,
    herramientas: &Path,
    programator: VersionDeProgramator,
) -> Option<PorAdoptar> {
    let ficha = motor_entero(herramientas)?;
    let descargadas = descargas_pendientes(herramientas);
    let nueva = adoptar_al_arrancar(
        config.actualizaciones.motor,
        programator,
        &MotorInstalado::DeProgramator(ficha.clone()),
        &descargadas,
        &rechazadas::leer(herramientas),
    )?;
    Some(PorAdoptar {
        ficha,
        descargadas,
        nueva,
    })
}

/// La descarga que tocaría adoptar si no le faltara subir parte del paquete
/// ([`super::incompletas`]); `None` si toca una completa o ninguna.
fn la_incompleta_que_toca(
    config: &Config,
    herramientas: &Path,
    programator: VersionDeProgramator,
) -> Option<NumeroDeCompilacion> {
    let ficha = motor_entero(herramientas)?;
    let incompletas = descargas_incompletas(herramientas);
    let mut todas = descargas_pendientes(herramientas);
    todas.extend(incompletas.iter().cloned());
    adoptar_al_arrancar(
        config.actualizaciones.motor,
        programator,
        &MotorInstalado::DeProgramator(ficha),
        &todas,
        &rechazadas::leer(herramientas),
    )
    .filter(|numero| {
        incompletas
            .iter()
            .any(|incompleta| incompleta.compilacion() == *numero)
    })
}

/// Lo de [`adoptar_si_toca`], con la limpieza que se le da.
pub(super) fn adoptar_y_limpiar(
    config: &Config,
    programator: VersionDeProgramator,
    tarjeta: Option<&str>,
    comprobar: &mut dyn FnMut(&Path) -> Option<Comprobacion>,
    avisar: &mut dyn FnMut(String),
    limpieza: &LimpiezaDeDescargas,
) -> Resultado<Option<Adopcion>> {
    let Some(herramientas) = carpeta_del_motor(config) else {
        return Ok(None);
    };
    let herramientas = herramientas.as_path();
    // Sin nada que hacer no se toma el turno: un arranque normal no toca la carpeta.
    if !cambio::hay_uno_sin_terminar(herramientas)
        && lo_que_toca_adoptar(config, herramientas, programator).is_none()
        && la_incompleta_que_toca(config, herramientas, programator).is_none()
    {
        return Ok(None);
    }
    let _turno = match turno::tomar(herramientas) {
        Ok(turno) => turno,
        Err(fallo) => {
            avisar(mensajes::arranque_sin_tocar_el_motor(&fallo));
            return Ok(None);
        }
    };
    match cambio::recuperar(&DiscoDeVerdad, herramientas, avisar) {
        Ok(Some(Recuperado::Adoptada { nueva })) => {
            limpiar_tras_terminar(herramientas, nueva, limpieza, avisar);
            let anterior = motor_entero(&herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR))
                .map(|ficha| ficha.compilacion());
            return Ok(Some(Adopcion::Terminada { anterior, nueva }));
        }
        Ok(Some(recuperado)) => avisar(mensaje_de_lo_recuperado(recuperado)),
        Ok(None) => {}
        Err(fallo @ Error::MotorAMedias(_)) => return Err(fallo),
        Err(fallo) => {
            avisar(mensajes::arranque_sin_tocar_el_motor(&fallo));
            return Ok(None);
        }
    }
    // Una marca que sigue ahí tiene algo por hacer, como anotar la que se dejó: antes que eso no
    // se adopta nada. Con el turno tomado se vuelve a mirar todo: otro pudo cambiarlo antes.
    if cambio::hay_marca(herramientas) {
        return Ok(None);
    }
    if let Some(numero) = la_incompleta_que_toca(config, herramientas, programator) {
        avisar(match incompletas::completar(herramientas, numero) {
            Ok(true) => mensajes::descarga_completada(numero),
            Ok(false) => mensajes::descarga_que_no_se_completa(numero),
            Err(fallo) => mensajes::descarga_sin_completar(numero, &fallo),
        });
    }
    let Some(PorAdoptar {
        ficha,
        descargadas,
        nueva,
    }) = lo_que_toca_adoptar(config, herramientas, programator)
    else {
        return Ok(None);
    };
    let anterior = ficha.compilacion();
    // Sin el modelo no hay comprobación que valga: no se lanza nada y se deja para la próxima.
    if let Some(motivo) = por_que_no_sirve_el_modelo(config) {
        return Ok(Some(Adopcion::SinComprobar {
            nueva,
            motivo: Some(motivo),
        }));
    }
    let carpeta_nueva = carpeta_de_la_descarga(herramientas, nueva);
    let binario_nuevo = carpeta_nueva.join(nombre_del_motor_en_este_sistema());
    avisar(mensajes::comprobando(nueva));
    let comprobacion = comprobar(&binario_nuevo);
    let decision = veredicto_de_la_adopcion(
        nueva,
        comprobacion.as_ref(),
        sin_arrancar::leer(herramientas),
    );
    // Sin la cuenta guardada, a lo sumo se cuenta de menos: no cambia lo que se decidió.
    if let Err(fallo) = sin_arrancar::guardar(herramientas, decision.sin_arrancar) {
        avisar(mensajes::cuenta_sin_guardar(&fallo));
    }
    match decision.veredicto {
        Veredicto::SinComprobar => Ok(Some(Adopcion::SinComprobar {
            nueva,
            motivo: por_que_queda_sin_comprobar(comprobacion.as_ref()),
        })),
        Veredicto::Rechazar(causa) => {
            // El enlace se compone antes de borrar la carpeta: lee la ficha de la compilación.
            let enlace = del_equipo::enlace_del_equipo(
                &config.actualizaciones.repositorio,
                Some(binario_nuevo.as_path()),
                tarjeta,
                causa,
                comprobacion.as_ref(),
            );
            let anotada = match rechazadas::anotar(herramientas, nueva) {
                Ok(()) => true,
                Err(fallo) => {
                    avisar(mensajes::rechazo_sin_anotar(nueva, &fallo));
                    false
                }
            };
            // Sin anotar se deja descargada: borrarla solo haría bajarla otra vez para lo mismo.
            if anotada {
                if let Err(fallo) = (limpieza.borrar)(&carpeta_nueva) {
                    avisar(mensajes::rechazada_sin_borrar(nueva, &fallo));
                }
            }
            Ok(Some(Adopcion::Rechazada {
                anterior,
                nueva,
                causa,
                enlace,
                anotada,
            }))
        }
        Veredicto::Adoptar => {
            // Antes de cambiarlo: después, la carpeta de la nueva también parece una a medias.
            let medias = a_medias(
                herramientas,
                &|numero| numero <= nueva,
                ficha.variante(),
                &limpieza.quietud,
            );
            let adopcion = Cambio::Adopcion { nueva };
            cambio::cambiar(&DiscoDeVerdad, herramientas, adopcion, avisar)?;
            let atras = las_que_quedan_atras(&descargadas, nueva, ficha.variante());
            limpiar_tras_adoptar(herramientas, nueva, atras, medias, limpieza, avisar);
            Ok(Some(Adopcion::Adoptada { anterior, nueva }))
        }
    }
}

/// Lo que se dice de una comprobación que no cuenta, si se sabe qué pasó y no es del modelo.
fn por_que_queda_sin_comprobar(comprobacion: Option<&Comprobacion>) -> Option<String> {
    let (_, causa) = comprobacion?.fallo()?;
    (causa == CausaDelFallo::NoVeLaTarjeta).then(mensajes::no_ve_la_tarjeta)
}

/// Lo que sobra con `nueva` ya puesta: la cuenta de las veces que se volvió a bajar y las descargas
/// que quedan atrás, las completas de `atras` y las a medias de `medias`.
fn limpiar_tras_adoptar(
    herramientas: &Path,
    nueva: NumeroDeCompilacion,
    mut atras: Vec<NumeroDeCompilacion>,
    medias: AMedias,
    limpieza: &LimpiezaDeDescargas,
    avisar: &mut dyn FnMut(String),
) {
    // Si no se borra, vale para otra compilación solo si es esta misma.
    let _ = sin_ejecutable::olvidar(herramientas);
    atras.extend(medias.abandonadas);
    borrar_las_que_quedan_atras(herramientas, &atras, nueva, limpieza.borrar, avisar);
    for numero in medias.recientes {
        avisar(mensajes::descarga_a_medias_reciente(numero));
    }
}

/// Lo de [`limpiar_tras_adoptar`] cuando la adopción de `nueva` se ha terminado al recuperarla: su
/// carpeta ya no tiene nada suyo.
fn limpiar_tras_terminar(
    herramientas: &Path,
    nueva: NumeroDeCompilacion,
    limpieza: &LimpiezaDeDescargas,
    avisar: &mut dyn FnMut(String),
) {
    let Some(ficha) = motor_entero(herramientas) else {
        return;
    };
    let variante = ficha.variante();
    let descargadas = descargas_pendientes(herramientas);
    let atras = las_que_quedan_atras(&descargadas, nueva, variante);
    let medias = a_medias(
        herramientas,
        &|numero| numero < nueva,
        variante,
        &limpieza.quietud,
    );
    limpiar_tras_adoptar(herramientas, nueva, atras, medias, limpieza, avisar);
}

/// Una vuelta atrás hecha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vuelta {
    /// La compilación que se deja.
    pub de: NumeroDeCompilacion,
    /// La que vuelve a ser el motor.
    pub a: NumeroDeCompilacion,
    /// Si la que se deja quedó entre las rechazadas; si no, se dijo aparte y se reintenta al
    /// arrancar.
    pub anotada: bool,
}

impl Vuelta {
    /// Lo que se le dice a la persona.
    pub fn mensaje(&self) -> String {
        if self.de == self.a {
            mensajes::vuelta_a_la_misma(self.a)
        } else if self.anotada {
            mensajes::vuelta_atras(self.de, self.a)
        } else {
            mensajes::vuelta_atras_sin_anotar(self.de, self.a)
        }
    }
}

/// `--motor-anterior`: vuelve a la compilación guardada en `motor-anterior/`, guarda la de ahora
/// en su lugar y la anota como rechazada, para que la puesta al día no la vuelva a poner. Si una
/// vuelta anterior se había cortado, la termina y es esa la que cuenta. Con el motor ya cambiado,
/// lo que falle se dice con `avisar` y no es un error.
///
/// Errores: [`Error::MotorAMedias`] si el cambio no se pudo terminar ni deshacer; con cualquier
/// otro el motor sigue como estaba: no lo instaló Programator, no hay compilación anterior, otro
/// Programator lo está usando o un fichero no se puede mover.
pub fn volver_al_anterior(config: &Config, avisar: &mut dyn FnMut(String)) -> Resultado<Vuelta> {
    volver_con(&DiscoDeVerdad, config, avisar)
}

/// Lo de [`volver_al_anterior`], con el disco que se le da.
fn volver_con(
    disco: &dyn Disco,
    config: &Config,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Vuelta> {
    let a_mano = || Error::PuestaAlDiaDelMotor(mensajes::motor_puesto_a_mano());
    let herramientas = carpeta_del_motor(config).ok_or_else(a_mano)?;
    // Sin la ficha es de la persona, salvo que la quitara un cambio que se cortó.
    if motor_entero(&herramientas).is_none() && !cambio::hay_uno_sin_terminar(&herramientas) {
        return Err(a_mano());
    }
    let _turno = turno::tomar(&herramientas)?;
    match cambio::recuperar(disco, &herramientas, avisar)? {
        Some(Recuperado::Vuelta { de, a, anotada }) => return Ok(Vuelta { de, a, anotada }),
        Some(recuperado) => avisar(mensaje_de_lo_recuperado(recuperado)),
        None => {}
    }
    let de = motor_entero(&herramientas)
        .ok_or_else(a_mano)?
        .compilacion();
    let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
    let Some(ficha_anterior) = motor_entero(&anterior) else {
        return Err(Error::PuestaAlDiaDelMotor(mensajes::sin_motor_anterior(
            &anterior,
        )));
    };
    let hecho = cambio::cambiar(disco, &herramientas, Cambio::Vuelta { se_deja: de }, avisar)?;
    Ok(Vuelta {
        de,
        a: ficha_anterior.compilacion(),
        anotada: hecho.anotada,
    })
}

/// Lo que se dice de un cambio cortado que se terminó o se deshizo.
fn mensaje_de_lo_recuperado(recuperado: Recuperado) -> String {
    match recuperado {
        Recuperado::Adoptada { nueva } => mensajes::adopcion_terminada(nueva),
        Recuperado::Vuelta { de, a, anotada } => Vuelta { de, a, anotada }.mensaje(),
        Recuperado::Deshecho { sigue } => mensajes::cambio_deshecho(sigue),
        Recuperado::Dejado { sigue } => mensajes::cambio_dejado(sigue),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::config::ModoDelMotor;
    use crate::ficheros;
    use crate::motor::compilacion::Variante;
    use crate::motor::comprobacion::{Estado, Punto};
    use crate::motor::ficha::ruta_de_la_ficha;
    use crate::motor::puesta_al_dia::carpetas::pruebas_apoyo::envejecer;
    use crate::motor::puesta_al_dia::carpetas::CARPETA_DEL_INTERCAMBIO;
    #[cfg(unix)]
    use crate::motor::puesta_al_dia::incompletas::pruebas_apoyo::{
        como_la_deja_la_160, tiene_sus_enlaces, BIBLIOTECA,
    };
    use crate::motor::puesta_al_dia::rechazadas::NOMBRE_DE_LAS_RECHAZADAS;
    use crate::motor::puesta_al_dia::sin_arrancar::NOMBRE_DE_LA_CUENTA;
    use crate::motor::tarjeta_del_motor::pruebas_apoyo::{
        lanzado_con, motor_con_cuda, CON_TARJETA, SIN_TARJETA,
    };

    /// Donde se anotan el rechazo y la cuenta.
    const FICHEROS_DE_LA_INSTALACION: [&str; 2] = [NOMBRE_DE_LAS_RECHAZADAS, NOMBRE_DE_LA_CUENTA];

    /// La vuelta atrás sin mirar sus avisos: de qué compilación a cuál.
    fn volver_al_anterior(
        config: &Config,
    ) -> Resultado<(NumeroDeCompilacion, NumeroDeCompilacion)> {
        super::volver_al_anterior(config, &mut |_| {}).map(|vuelta| (vuelta.de, vuelta.a))
    }

    const VARIANTE: Variante = Variante::LinuxCuda128X64;

    /// La tarjeta que se pasa a la adopción, para el aviso al autor.
    const TARJETA: &str = "NVIDIA GeForce RTX 3060";

    /// Una compilación no se comprueba, ni se le apunta un fallo, con una configuración que no
    /// cargaría el modelo; sin ese motivo se comprueba con la configuración de la persona.
    #[test]
    fn no_se_comprueba_con_una_configuracion_que_no_carga_el_modelo() {
        let (_d, kimi) = crate::motor::gguf::pruebas_apoyo::gguf_de_juguete_de("kimi-linear");
        let gpu = Gpu {
            nombre: TARJETA.into(),
            vram_total: 1 << 30,
            vram_libre: 1 << 30,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("programator.toml");
        let config_con = |reparto: &str| {
            std::fs::write(
                &ruta,
                format!(
                    "[motor]\nmodelo = {:?}\n{reparto}",
                    kimi.display().to_string()
                ),
            )
            .unwrap();
            Config::cargar(&ruta).unwrap()
        };

        assert!(lo_que_se_comprueba(&config_con("expertos_en_cpu = 1\n"), Some(&gpu)).is_none());
        let (modelo, motor) = lo_que_se_comprueba(&config_con(""), Some(&gpu)).unwrap();
        assert_eq!(modelo, kimi);
        assert_eq!(
            motor.paralelo,
            comprobacion::CONVERSACIONES_DE_LA_COMPROBACION
        );
    }

    /// El modelo de la persona, escrito por su nombre, es el fichero con que se carga.
    #[test]
    fn el_modelo_del_equipo_se_encuentra_por_su_nombre() {
        let carpeta = tempfile::tempdir().unwrap();
        let primera = carpeta.path().join("p-00001-of-00001.gguf");
        std::fs::write(&primera, "").unwrap();
        let ruta = carpeta.path().join("programator.toml");
        std::fs::write(&ruta, "[motor]\nmodelo = \"p\"\n").unwrap();
        let config = Config::cargar(&ruta).unwrap();
        assert_eq!(modelo_del_equipo(&config), Some(primera));
    }

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    fn version() -> VersionDeProgramator {
        VersionDeProgramator::desde_texto("1.6.0").unwrap()
    }

    /// Un motor de mentira en `carpeta`: el binario, una biblioteca y su ficha.
    fn poner_motor(carpeta: &Path, numero: &str, programator: Option<&str>) {
        std::fs::create_dir_all(carpeta).unwrap();
        std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), numero).unwrap();
        std::fs::write(carpeta.join("ggml.dll"), numero).unwrap();
        let ficha = FichaDelMotor::nueva(b(numero), VARIANTE);
        let ficha = match programator {
            Some(version) => ficha.para_programator(version),
            None => ficha,
        };
        std::fs::write(ruta_de_la_ficha(carpeta), ficha.componer()).unwrap();
    }

    /// Una instalación con el motor b100 de los guiones en `herramientas/` y la b200 descargada.
    fn instalacion(modo: &str) -> (tempfile::TempDir, Config) {
        let raiz = tempfile::tempdir().unwrap();
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        poner_motor(&herramientas, "b100", None);
        poner_motor(&herramientas.join("motor-b200"), "b200", Some("1.6.0"));
        std::fs::write(raiz.path().join("m.gguf"), b"un modelo").unwrap();
        let ruta = raiz.path().join("programator.toml");
        std::fs::write(
            &ruta,
            format!(
                "[motor]\nmodelo = \"m.gguf\"\nbinario = \"herramientas/llama-server\"\n\
                 [actualizaciones]\nmotor = \"{modo}\"\n"
            ),
        )
        .unwrap();
        let config = Config::cargar(&ruta).unwrap();
        (raiz, config)
    }

    fn lo_que_dice_el_motor(raiz: &Path) -> String {
        std::fs::read_to_string(
            raiz.join(CARPETA_DE_LAS_HERRAMIENTAS)
                .join(nombre_del_motor_en_este_sistema()),
        )
        .unwrap()
    }

    fn bien() -> Option<Comprobacion> {
        Some(Comprobacion {
            puntos: Punto::TODOS.iter().map(|p| (*p, Estado::Bien)).collect(),
        })
    }

    /// La compilación se deja para la próxima, y no por el modelo.
    fn sin_comprobar(nueva: &str) -> Option<Adopcion> {
        Some(Adopcion::SinComprobar {
            nueva: b(nueva),
            motivo: None,
        })
    }

    fn falla(causa: CausaDelFallo) -> Option<Comprobacion> {
        Some(Comprobacion {
            puntos: vec![(Punto::Opciones, Estado::Falla(causa))],
        })
    }

    fn adoptar(
        config: &Config,
        resultado: Option<Comprobacion>,
    ) -> (Option<Adopcion>, Vec<PathBuf>) {
        let mut comprobados = Vec::new();
        let adopcion = adoptar_si_toca(
            config,
            version(),
            Some(TARJETA),
            &mut |binario| {
                comprobados.push(binario.to_path_buf());
                resultado.clone()
            },
            &mut |_| {},
        )
        .unwrap();
        (adopcion, comprobados)
    }

    #[test]
    fn el_motor_de_los_guiones_es_de_programator() {
        let (_raiz, config) = instalacion("automatico");
        let motor = motor_del_equipo(&config, None).unwrap();
        assert!(motor.herramientas.is_some());
        assert_eq!(motor.instalado.compilacion(), Some(b("b100")), "{motor:?}");
        assert!(matches!(motor.instalado, MotorInstalado::DeProgramator(_)));
        let numeros = |herramientas: &Path| -> Vec<NumeroDeCompilacion> {
            descargas_pendientes(herramientas)
                .iter()
                .map(FichaDelMotor::compilacion)
                .collect()
        };
        let herramientas = motor.herramientas.as_deref().unwrap();
        assert_eq!(numeros(herramientas), [b("b200")]);
        // Con dos descargadas, de la más nueva a la más vieja.
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        assert_eq!(numeros(herramientas), [b("b300"), b("b200")]);
        // Solo cuentan las carpetas motor-bNNNNN: la anterior, aunque tenga un motor con su
        // ficha, no es una descarga.
        for carpeta in [CARPETA_DEL_MOTOR_ANTERIOR, "motor-b", "motor-xyz"] {
            poner_motor(&herramientas.join(carpeta), "b900", Some("1.6.0"));
        }
        assert_eq!(numeros(herramientas), [b("b300"), b("b200")]);
        // Ni una cuya ficha dice otra compilación que la de su carpeta: retirarla o adoptarla
        // tocaría la carpeta de esa otra.
        poner_motor(&herramientas.join("motor-b400"), "b300", Some("1.6.0"));
        poner_motor(&herramientas.join("motor-b500"), "b600", Some("1.6.0"));
        assert_eq!(numeros(herramientas), [b("b300"), b("b200")]);
    }

    /// Al adoptar la b200, se borran las descargas de su variante que quedan atrás, también las
    /// de otra serie; una más nueva, de otra serie, se queda.
    #[test]
    fn adoptar_borra_las_descargas_que_quedan_atras() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        poner_motor(&herramientas.join("motor-b150"), "b150", Some("1.6.0"));
        poner_motor(&herramientas.join("motor-b120"), "b120", Some("1.5.0"));
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.5.0"));
        let (adopcion, _) = adoptar(&config, bien());
        assert_eq!(
            adopcion,
            Some(Adopcion::Adoptada {
                anterior: b("b100"),
                nueva: b("b200")
            })
        );
        assert!(!herramientas.join("motor-b150").exists());
        assert!(!herramientas.join("motor-b120").exists());
        assert!(herramientas.join("motor-b300").is_dir());
        let quedan: Vec<NumeroDeCompilacion> = descargas_pendientes(&herramientas)
            .iter()
            .map(FichaDelMotor::compilacion)
            .collect();
        assert_eq!(quedan, [b("b300")]);
    }

    /// Lo que queda atrás: lo de su variante no más nuevo que la adoptada.
    #[test]
    fn lo_que_queda_atras_es_lo_de_su_variante_no_mas_nuevo() {
        let ficha = |numero, variante| FichaDelMotor::nueva(b(numero), variante);
        let otra = Variante::WindowsCuda124X64;
        let descargadas = [
            ficha("b300", VARIANTE),
            ficha("b200", VARIANTE),
            ficha("b150", otra),
            ficha("b120", VARIANTE),
        ];
        assert_eq!(
            las_que_quedan_atras(&descargadas, b("b200"), VARIANTE),
            [b("b200"), b("b120")]
        );
    }

    /// Si una de las que quedan atrás no se puede borrar, se dice y se sigue con las demás.
    #[test]
    fn la_que_no_se_puede_borrar_se_dice_y_se_sigue() {
        let carpeta = tempfile::tempdir().unwrap();
        for numero in ["b120", "b150"] {
            poner_motor(
                &carpeta_de_la_descarga(carpeta.path(), b(numero)),
                numero,
                Some("1.6.0"),
            );
        }
        let la_b120 = carpeta_de_la_descarga(carpeta.path(), b("b120"));
        let borrar = |ruta: &Path| -> Resultado<()> {
            if ruta == la_b120 {
                return Err(Error::PuestaAlDiaDelMotor("en uso".into()));
            }
            ficheros::borrar_si_existe(ruta)
        };
        let mut avisos = Vec::new();
        borrar_las_que_quedan_atras(
            carpeta.path(),
            &[b("b120"), b("b150")],
            b("b200"),
            &borrar,
            &mut |aviso| avisos.push(aviso),
        );
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(
            avisos[0].contains("b120") && avisos[0].contains("en uso"),
            "{avisos:?}"
        );
        assert!(la_b120.is_dir());
        assert!(!carpeta_de_la_descarga(carpeta.path(), b("b150")).exists());
    }

    /// Una limpieza con `borrar` y la hora de dentro de un día: nada de lo que ya hay es reciente.
    fn limpieza_con(borrar: &dyn Fn(&Path) -> Resultado<()>) -> LimpiezaDeDescargas<'_> {
        LimpiezaDeDescargas {
            borrar,
            quietud: Quietud {
                ahora: SystemTime::now() + Duration::from_secs(24 * 60 * 60),
                margen: Duration::from_secs(60),
            },
        }
    }

    /// La adopción con `resultado` y `limpieza`, y los avisos que da además del de empezar.
    fn adoptar_con_avisos(
        config: &Config,
        resultado: Option<Comprobacion>,
        limpieza: &LimpiezaDeDescargas,
    ) -> (Option<Adopcion>, Vec<String>) {
        let mut avisos = Vec::new();
        let adopcion = adoptar_y_limpiar(
            config,
            version(),
            Some(TARJETA),
            &mut |_| resultado.clone(),
            &mut |aviso| avisos.push(aviso),
            limpieza,
        )
        .unwrap();
        assert_eq!(avisos.remove(0), mensajes::comprobando(b("b200")));
        (adopcion, avisos)
    }

    fn en_uso(_: &Path) -> Resultado<()> {
        Err(Error::PuestaAlDiaDelMotor("en uso".into()))
    }

    /// Con el motor ya cambiado, no poder borrar la carpeta de la que salió no niega la adopción:
    /// se registra, las demás que quedan atrás se borran y se dice la que no se pudo, sin decir de
    /// ella que el motor es más nuevo.
    #[test]
    fn si_no_se_borra_la_carpeta_de_la_adoptada_la_adopcion_vale() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        poner_motor(&herramientas.join("motor-b150"), "b150", Some("1.6.0"));
        let la_nueva = herramientas.join("motor-b200");
        let borrar = |carpeta: &Path| {
            if carpeta == la_nueva {
                en_uso(carpeta)
            } else {
                borrar_la_descarga(carpeta)
            }
        };
        let (adopcion, avisos) = adoptar_con_avisos(&config, bien(), &limpieza_con(&borrar));
        let adoptada = Adopcion::Adoptada {
            anterior: b("b100"),
            nueva: b("b200"),
        };
        assert_eq!(adopcion.as_ref(), Some(&adoptada));
        assert!(adoptada.evento().is_some());
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert!(!herramientas.join("motor-b150").exists());
        assert!(la_nueva.is_dir());
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(
            avisos[0].contains("La compilación b200 ya es el motor")
                && avisos[0].contains("en uso")
                && !avisos[0].contains("más nuevo"),
            "{avisos:?}"
        );
        // Lo que queda no se toma por una descarga: el arranque siguiente no hace nada.
        assert!(descargas_pendientes(&herramientas).is_empty());
        assert_eq!(adoptar(&config, bien()).0, None);
    }

    /// Lo mismo de verdad, en Windows: con la carpeta de la descarga abierta sin dejar borrarla,
    /// como la tiene un programa que la usa de carpeta de trabajo, sus ficheros se mueven pero la
    /// carpeta no se puede quitar.
    #[test]
    #[cfg(windows)]
    fn con_la_carpeta_de_la_adoptada_abierta_la_adopcion_vale() {
        use std::os::windows::fs::OpenOptionsExt;
        // Lo que hace falta para abrir una carpeta, y compartirla para leer y escribir pero no para
        // borrar (https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew).
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_SHARE_READ_Y_WRITE: u32 = 0x1 | 0x2;
        let (raiz, config) = instalacion("automatico");
        let la_nueva = raiz.path().join("herramientas").join("motor-b200");
        let abierta = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_Y_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(&la_nueva)
            .unwrap();
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
            avisos.push(aviso)
        });
        drop(abierta);
        assert!(
            matches!(adopcion, Ok(Some(Adopcion::Adoptada { .. }))),
            "{adopcion:?}"
        );
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert!(
            avisos.iter().any(|aviso| aviso.contains("ya es el motor")),
            "{avisos:?}"
        );
    }

    /// El arranque de verdad borra la que lleva dos días a medias, y de cada una quita la ficha la
    /// primera: si no puede (aquí, porque es una carpeta), no borra nada más de ella.
    #[test]
    fn el_arranque_borra_las_abandonadas_con_la_ficha_la_primera() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let [abandonada, con_la_ficha_fija] = ["b140", "b150"].map(|numero| {
            let carpeta = carpeta_de_la_descarga(&herramientas, b(numero));
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join("ggml.dll"), "medio").unwrap();
            carpeta
        });
        let ficha = ruta_de_la_ficha(&con_la_ficha_fija);
        std::fs::create_dir_all(ficha.join("dentro")).unwrap();
        for carpeta in [&abandonada, &con_la_ficha_fija] {
            envejecer(&carpeta.join("ggml.dll"));
        }
        for ruta in [&ficha, &abandonada, &con_la_ficha_fija] {
            envejecer(ruta);
        }
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
            avisos.push(aviso)
        });
        assert!(matches!(adopcion, Ok(Some(Adopcion::Adoptada { .. }))));
        assert!(!abandonada.exists(), "{avisos:?}");
        assert!(con_la_ficha_fija.join("ggml.dll").is_file(), "{avisos:?}");
        assert!(
            avisos.iter().any(|aviso| aviso.contains("b150")),
            "{avisos:?}"
        );
    }

    /// Al adoptar la b200 se borran también las que se quedaron a medias y no son más nuevas que
    /// ella; una más nueva a medias se queda, para seguir bajándola, y una que ha cambiado hace
    /// poco también, porque otro Programator puede estar bajándola, y se dice.
    #[test]
    fn adoptar_borra_las_que_se_quedaron_a_medias() {
        let a_medio_bajar = |herramientas: &Path, numero: &str| {
            let carpeta = carpeta_de_la_descarga(herramientas, b(numero));
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join("motor.zip.parcial"), "medio").unwrap();
            carpeta
        };
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let vieja = a_medio_bajar(&herramientas, "b150");
        let mas_nueva = a_medio_bajar(&herramientas, "b250");
        let limpieza = limpieza_con(&borrar_la_descarga);
        let (adopcion, avisos) = adoptar_con_avisos(&config, bien(), &limpieza);
        assert!(matches!(adopcion, Some(Adopcion::Adoptada { .. })));
        assert!(avisos.is_empty(), "{avisos:?}");
        assert!(!vieja.exists());
        assert!(!herramientas.join("motor-b200").exists());
        assert!(mas_nueva.join("motor.zip.parcial").is_file());

        // Con la hora de verdad, la recién escrita se queda y se dice.
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let reciente = a_medio_bajar(&herramientas, "b150");
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
            avisos.push(aviso)
        })
        .unwrap();
        assert!(matches!(adopcion, Some(Adopcion::Adoptada { .. })));
        assert!(reciente.join("motor.zip.parcial").is_file());
        assert_eq!(
            avisos[1..],
            [mensajes::descarga_a_medias_reciente(b("b150"))]
        );
    }

    /// Una descarga en curso puede pasar sin cambios lo que se espera a la red más lo que tarda en
    /// desempaquetarse un paquete.
    #[test]
    fn el_margen_de_una_descarga_en_curso_sale_de_la_configuracion() {
        let (_raiz, mut config) = instalacion("automatico");
        config.revision.tiempo_espera_segundos = 45;
        assert_eq!(
            margen_de_una_descarga_en_curso(&config),
            Duration::from_secs(45) + TIEMPO_MAXIMO_DE_DESEMPAQUETAR
        );
    }

    /// Rechazada y anotada, no poder borrarla no se lleva la causa ni el enlace al autor: se dice
    /// aparte.
    #[test]
    fn si_no_se_borra_la_rechazada_siguen_la_causa_y_el_enlace() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let (adopcion, avisos) = adoptar_con_avisos(
            &config,
            falla(CausaDelFallo::OpcionRechazada),
            &limpieza_con(&en_uso),
        );
        let Some(Adopcion::Rechazada {
            causa: CausaDelFallo::OpcionRechazada,
            enlace: Some(_),
            anotada: true,
            ..
        }) = &adopcion
        else {
            panic!("{adopcion:?}");
        };
        let mensaje = adopcion.unwrap().mensaje();
        assert!(mensaje.contains("no se vuelve a probar"), "{mensaje}");
        assert_eq!(rechazadas::leer(&herramientas), [b("b200")]);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(
            avisos[0].contains("b200") && avisos[0].contains("en uso"),
            "{avisos:?}"
        );
        assert_eq!(adoptar(&config, bien()).0, None, "no se vuelve a probar");
    }

    /// Si no se puede anotar el rechazo ni la cuenta (aquí, porque en su sitio hay una carpeta),
    /// siguen la causa y el enlace, no se dice que no se volverá a probar, y la descarga se queda,
    /// porque puede volver a probarse.
    #[test]
    fn un_rechazo_sin_anotar_no_promete_que_no_se_repite() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        for nombre in FICHEROS_DE_LA_INSTALACION {
            std::fs::create_dir_all(herramientas.join(nombre).join("dentro")).unwrap();
        }
        let (adopcion, avisos) = adoptar_con_avisos(
            &config,
            falla(CausaDelFallo::OpcionRechazada),
            &limpieza_con(&borrar_la_descarga),
        );
        let adopcion = adopcion.unwrap();
        assert!(
            matches!(
                adopcion,
                Adopcion::Rechazada {
                    causa: CausaDelFallo::OpcionRechazada,
                    enlace: Some(_),
                    anotada: false,
                    ..
                }
            ),
            "{adopcion:?}"
        );
        let mensaje = adopcion.mensaje();
        assert!(mensaje.contains("sigues con la b100"), "{mensaje}");
        assert!(mensaje.contains("https://"), "{mensaje}");
        assert!(!mensaje.contains("no se vuelve a probar"), "{mensaje}");
        assert_eq!(avisos.len(), 2, "{avisos:?}");
        assert!(avisos[0].contains("la cuenta"), "{avisos:?}");
        assert!(avisos[1].contains("puede volver a probarse"), "{avisos:?}");
        assert!(herramientas.join("motor-b200").is_dir());
        let (_, comprobados) = adoptar(&config, bien());
        assert_eq!(comprobados.len(), 1, "se vuelve a probar");
    }

    /// Si un fichero de la compilación nueva no se puede subir (aquí, porque en las herramientas
    /// hay una carpeta con su nombre), se deshace todo: el motor sigue siendo el anterior, entero,
    /// y la compilación descargada sigue entera en su carpeta.
    #[test]
    fn un_cambio_que_falla_a_medias_deja_el_motor_como_estaba() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let descargada = herramientas.join("motor-b200");
        // El último en orden, para que antes se hayan movido los demás.
        std::fs::write(descargada.join("zz-choca"), "b200").unwrap();
        std::fs::create_dir_all(herramientas.join("zz-choca").join("dentro")).unwrap();
        let mut comprobar = |_: &Path| bien();
        let resultado = adoptar_si_toca(&config, version(), None, &mut comprobar, &mut |_| {});
        assert!(resultado.is_err(), "{resultado:?}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert_eq!(
            std::fs::read_to_string(herramientas.join("ggml.dll")).unwrap(),
            "b100"
        );
        assert_eq!(
            ficha_junto_a(&herramientas.join(nombre_del_motor_en_este_sistema()))
                .map(|ficha| ficha.compilacion()),
            Some(b("b100"))
        );
        for nombre in [
            nombre_del_motor_en_este_sistema().as_str(),
            "ggml.dll",
            "zz-choca",
        ] {
            assert_eq!(
                std::fs::read_to_string(descargada.join(nombre)).unwrap(),
                "b200",
                "{nombre}"
            );
        }
    }

    /// Las rechazadas son de la instalación, no de un motor: no se van con el anterior.
    #[test]
    fn las_rechazadas_se_quedan_al_cambiar_de_motor() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        rechazadas::anotar(&herramientas, b("b150")).unwrap();
        adoptar(&config, bien());
        assert_eq!(rechazadas::leer(&herramientas), vec![b("b150")]);
    }

    /// Pasa la comprobación: el binario comprobado es el nuevo, el motor pasa a ser la b200 y la
    /// b100 queda en `motor-anterior/`.
    #[test]
    fn una_adopcion_que_pasa_cambia_el_motor_y_guarda_el_anterior() {
        let (raiz, config) = instalacion("automatico");
        let (adopcion, comprobados) = adoptar(&config, bien());
        assert_eq!(
            adopcion,
            Some(Adopcion::Adoptada {
                anterior: b("b100"),
                nueva: b("b200")
            })
        );
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        assert_eq!(
            comprobados,
            [herramientas
                .join("motor-b200")
                .join(nombre_del_motor_en_este_sistema())]
        );
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert_eq!(
            motor_del_equipo(&config, None)
                .unwrap()
                .instalado
                .compilacion(),
            Some(b("b200"))
        );
        let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
        assert_eq!(
            ficha_junto_a(&anterior.join(nombre_del_motor_en_este_sistema()))
                .map(|ficha| ficha.compilacion()),
            Some(b("b100"))
        );
        assert!(!herramientas.join("motor-b200").exists());
        // Ya no queda nada que adoptar.
        assert_eq!(adoptar(&config, bien()).0, None);
    }

    /// Un motor nuevo que no ve la tarjeta que el de ahora sí ve no se adopta: se dice por qué, sin
    /// llegar a cargar el modelo, y se deja para otro arranque.
    #[test]
    fn un_motor_que_no_ve_la_tarjeta_no_se_adopta_en_silencio() {
        let (raiz, mut config) = instalacion("automatico");
        let sano = motor_con_cuda(raiz.path(), "sano", CON_TARJETA);
        let ciego = motor_con_cuda(raiz.path(), "ciego", SIN_TARJETA);
        let gpu = Gpu {
            nombre: TARJETA.into(),
            vram_total: 1 << 30,
            vram_libre: 1 << 30,
        };
        config.motor.binario = Some(sano.to_string_lossy().into_owned());
        let comprobacion = comprobar_con_la_tarjeta(&config, &ciego, Some(gpu));
        assert_eq!(
            comprobacion.as_ref().and_then(Comprobacion::fallo),
            Some((Punto::Salud, CausaDelFallo::NoVeLaTarjeta))
        );
        assert_eq!(lanzado_con(&ciego), ["--list-devices"]);

        let (raiz, config) = instalacion("automatico");
        let adopcion = adoptar(&config, comprobacion).0.unwrap();
        assert!(
            adopcion.mensaje().contains("no ve la tarjeta"),
            "{}",
            adopcion.mensaje()
        );
        assert!(matches!(adopcion, Adopcion::SinComprobar { .. }));
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(raiz.path().join("herramientas/motor-b200").exists());
    }

    /// No pasa: sigue la b100, la b200 se borra y se anota, y no se vuelve a probar aunque se
    /// descargue otra vez.
    #[test]
    fn una_adopcion_que_falla_deja_el_motor_y_no_se_reintenta() {
        let (raiz, config) = instalacion("automatico");
        let (adopcion, _) = adoptar(&config, falla(CausaDelFallo::OpcionRechazada));
        let Some(Adopcion::Rechazada {
            anterior,
            nueva,
            causa,
            enlace,
            anotada: true,
        }) = adopcion
        else {
            panic!("{adopcion:?}");
        };
        assert_eq!(
            (anterior, nueva, causa),
            (b("b100"), b("b200"), CausaDelFallo::OpcionRechazada)
        );
        // El aviso al autor sale con la causa y la variante de la compilación rechazada.
        let enlace = crate::motor::aviso_al_autor::descodificar(&enlace.unwrap());
        assert!(enlace.contains("OpcionRechazada"), "{enlace}");
        assert!(enlace.contains(VARIANTE.nombre()), "{enlace}");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(!herramientas.join("motor-b200").exists());
        assert_eq!(rechazadas::leer(&herramientas), vec![b("b200")]);
        poner_motor(&herramientas.join("motor-b200"), "b200", Some("1.6.0"));
        let (adopcion, comprobados) = adoptar(&config, bien());
        assert_eq!(adopcion, None);
        assert!(comprobados.is_empty(), "no se vuelve a comprobar");
    }

    /// Sin poder comprobar, o con un fallo del equipo (otro servidor en el puerto, un motor que no
    /// termina de cargar, uno que ni se lanza), nada cambia ni se rechaza.
    #[test]
    fn sin_poder_comprobar_nada_cambia() {
        for resultado in [
            None,
            falla(CausaDelFallo::PuertoOcupado),
            falla(CausaDelFallo::NoQuedaListo),
            falla(CausaDelFallo::NoArranca),
        ] {
            let (raiz, config) = instalacion("automatico");
            let (adopcion, _) = adoptar(&config, resultado);
            assert_eq!(adopcion, sin_comprobar("b200"));
            let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
            assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
            assert!(herramientas.join("motor-b200").exists());
            assert!(rechazadas::leer(&herramientas).is_empty());
        }
    }

    /// Una compilación que no arranca tres comprobaciones seguidas, con el modelo presente, se
    /// rechaza como un fallo del motor, con el aviso al autor; hasta entonces se deja pendiente y
    /// la cuenta se guarda junto a la descarga.
    #[test]
    fn tres_no_arranca_seguidos_rechazan_con_el_aviso() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        for veces in 1..super::super::VECES_SIN_ARRANCAR_PARA_RECHAZAR {
            let (adopcion, _) = adoptar(&config, falla(CausaDelFallo::NoArranca));
            assert_eq!(adopcion, sin_comprobar("b200"));
            assert!(herramientas.join("motor-b200").exists());
            assert!(rechazadas::leer(&herramientas).is_empty());
            assert_eq!(
                sin_arrancar::leer(&herramientas),
                Some(super::super::SinArrancar {
                    compilacion: b("b200"),
                    veces
                })
            );
        }
        let (adopcion, comprobados) = adoptar(&config, falla(CausaDelFallo::NoArranca));
        assert_eq!(comprobados.len(), 1, "la tercera también se comprueba");
        let Some(Adopcion::Rechazada {
            anterior,
            nueva,
            causa,
            enlace: Some(enlace),
            anotada: true,
        }) = adopcion.clone()
        else {
            panic!("{adopcion:?}");
        };
        assert_eq!(
            (anterior, nueva, causa),
            (b("b100"), b("b200"), CausaDelFallo::NoArranca)
        );
        let leido = crate::motor::aviso_al_autor::descodificar(&enlace);
        assert!(leido.contains("NoArranca"), "{leido}");
        let mensaje = adopcion.unwrap().mensaje();
        assert!(mensaje.contains("seguidas"), "{mensaje}");
        assert!(mensaje.contains(&enlace), "{mensaje}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(!herramientas.join("motor-b200").exists());
        assert_eq!(rechazadas::leer(&herramientas), vec![b("b200")]);
        assert_eq!(sin_arrancar::leer(&herramientas), None);
        assert!(!herramientas.join(NOMBRE_DE_LA_CUENTA).exists());
    }

    /// Entre dos `NoArranca`, otra causa del equipo o el modelo ausente no suman ni borran la
    /// cuenta; si llega otra compilación, la cuenta empieza de cero para ella.
    #[test]
    fn las_causas_del_equipo_no_suman_y_otra_compilacion_empieza_de_cero() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let cuenta = |compilacion: &str, veces| {
            Some(super::super::SinArrancar {
                compilacion: b(compilacion),
                veces,
            })
        };
        adoptar(&config, falla(CausaDelFallo::NoArranca));
        adoptar(&config, falla(CausaDelFallo::PuertoOcupado));
        adoptar(&config, falla(CausaDelFallo::NoQuedaListo));
        adoptar(&config, None);
        let modelo = raiz.path().join("m.gguf");
        std::fs::remove_file(&modelo).unwrap();
        adoptar(&config, falla(CausaDelFallo::NoArranca));
        std::fs::write(&modelo, b"un modelo").unwrap();
        assert_eq!(sin_arrancar::leer(&herramientas), cuenta("b200", 1));
        let (adopcion, _) = adoptar(&config, falla(CausaDelFallo::NoArranca));
        assert_eq!(adopcion, sin_comprobar("b200"));
        assert_eq!(sin_arrancar::leer(&herramientas), cuenta("b200", 2));

        // Llega la b300: su primer NoArranca es el primero.
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        let (adopcion, _) = adoptar(&config, falla(CausaDelFallo::NoArranca));
        assert_eq!(adopcion, sin_comprobar("b300"));
        assert_eq!(sin_arrancar::leer(&herramientas), cuenta("b300", 1));
        assert!(rechazadas::leer(&herramientas).is_empty());
    }

    /// La cuenta es de la instalación: `--motor-anterior` no se la lleva con el motor, y adoptar
    /// la borra.
    #[test]
    fn la_cuenta_no_se_mueve_con_el_motor_y_adoptar_la_borra() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        adoptar(&config, bien());
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        adoptar(&config, falla(CausaDelFallo::NoArranca));
        let una = sin_arrancar::leer(&herramientas);
        assert!(una.is_some());
        volver_al_anterior(&config).unwrap();
        assert_eq!(sin_arrancar::leer(&herramientas), una);
        assert!(!herramientas
            .join(CARPETA_DEL_MOTOR_ANTERIOR)
            .join(NOMBRE_DE_LA_CUENTA)
            .exists());
        let (adopcion, _) = adoptar(&config, bien());
        assert_eq!(
            adopcion,
            Some(Adopcion::Adoptada {
                anterior: b("b100"),
                nueva: b("b300")
            })
        );
        assert_eq!(sin_arrancar::leer(&herramientas), None);
    }

    /// Si un fichero de la compilación anterior no se puede subir al volver atrás (aquí, porque en
    /// las herramientas hay una carpeta con su nombre), se deshace todo: el motor en uso sigue
    /// entero en su sitio y la compilación anterior, entera en `motor-anterior/`.
    #[test]
    fn una_vuelta_atras_que_falla_a_medias_deja_el_motor_como_estaba() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        adoptar(&config, bien());
        let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
        // El último en orden, para que antes se hayan movido los demás.
        std::fs::write(anterior.join("zz-choca"), "b100").unwrap();
        std::fs::create_dir_all(herramientas.join("zz-choca").join("dentro")).unwrap();
        let resultado = volver_al_anterior(&config);
        assert!(resultado.is_err(), "{resultado:?}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert_eq!(
            std::fs::read_to_string(herramientas.join("ggml.dll")).unwrap(),
            "b200"
        );
        assert_eq!(
            ficha_junto_a(&herramientas.join(nombre_del_motor_en_este_sistema()))
                .map(|ficha| ficha.compilacion()),
            Some(b("b200"))
        );
        for nombre in [
            nombre_del_motor_en_este_sistema().as_str(),
            "ggml.dll",
            "zz-choca",
        ] {
            assert_eq!(
                std::fs::read_to_string(anterior.join(nombre)).unwrap(),
                "b100",
                "{nombre}"
            );
        }
        assert!(rechazadas::leer(&herramientas).is_empty());
    }

    /// Con el modelo cortado o al que le falta una parte tampoco, y no se anuncia una comprobación que
    /// no se va a hacer: se dice qué le pasa.
    #[test]
    fn con_el_modelo_a_medias_no_se_anuncia_la_comprobacion_y_se_dice_por_que() {
        for (fichero, contenido, motivo) in [
            ("m.gguf", "GGUF", "no está entero"),
            ("m-00001-of-00002.gguf", "", "falta la parte 2 de 2"),
        ] {
            let (raiz, config) = instalacion("automatico");
            std::fs::remove_file(raiz.path().join("m.gguf")).unwrap();
            std::fs::write(raiz.path().join(fichero), contenido).unwrap();
            let mut avisos = Vec::new();
            let adopcion = adoptar_si_toca(
                &config,
                version(),
                None,
                &mut |_| panic!("no se lanza nada"),
                &mut |aviso| avisos.push(aviso),
            )
            .unwrap()
            .unwrap();
            assert_eq!(avisos, Vec::<String>::new());
            assert!(
                matches!(&adopcion, Adopcion::SinComprobar { nueva, .. } if *nueva == b("b200")),
                "{adopcion:?}"
            );
            let mensaje = adopcion.mensaje();
            assert!(mensaje.contains(motivo), "{mensaje}");
            assert!(mensaje.contains("Se volverá a intentar"), "{mensaje}");
        }
    }

    /// Sin el fichero del modelo no se lanza la comprobación y la compilación queda pendiente.
    #[test]
    fn sin_el_modelo_no_se_comprueba_ni_se_rechaza() {
        let (raiz, config) = instalacion("automatico");
        std::fs::remove_file(raiz.path().join("m.gguf")).unwrap();
        let (adopcion, comprobados) = adoptar(&config, falla(CausaDelFallo::OpcionRechazada));
        let mensaje = adopcion.unwrap().mensaje();
        assert!(mensaje.contains("falta el fichero del modelo"), "{mensaje}");
        assert!(comprobados.is_empty(), "no se lanza nada sin modelo");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        assert!(herramientas.join("motor-b200").exists());
        assert!(rechazadas::leer(&herramientas).is_empty());
    }

    #[test]
    fn en_modo_avisar_no_se_adopta() {
        let (raiz, config) = instalacion("avisar");
        let (adopcion, comprobados) = adoptar(&config, bien());
        assert_eq!(adopcion, None);
        assert!(comprobados.is_empty());
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
    }

    /// Un motor sin ficha, o fuera de `herramientas/`, es de la persona: ni se comprueba ni se
    /// cambia, ni se vuelve atrás.
    #[test]
    fn un_motor_puesto_a_mano_no_se_toca() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        std::fs::remove_file(ruta_de_la_ficha(&herramientas)).unwrap();
        let (adopcion, comprobados) = adoptar(&config, bien());
        assert_eq!(adopcion, None);
        assert!(comprobados.is_empty());
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(matches!(
            volver_al_anterior(&config),
            Err(Error::PuestaAlDiaDelMotor(_))
        ));

        let (raiz, _) = instalacion("automatico");
        let otra = raiz.path().join("otro-sitio");
        poner_motor(&otra, "b100", None);
        let ruta = raiz.path().join("programator.toml");
        std::fs::write(
            &ruta,
            "[motor]\nmodelo = \"m.gguf\"\nbinario = \"otro-sitio/llama-server\"\n",
        )
        .unwrap();
        let config = Config::cargar(&ruta).unwrap();
        let motor = motor_del_equipo(&config, Some(b("b100"))).unwrap();
        assert_eq!(motor.herramientas, None);
        assert_eq!(motor.instalado, MotorInstalado::AMano(Some(b("b100"))));
        assert_eq!(adoptar(&config, bien()).0, None);
        assert_eq!(config.actualizaciones.motor, ModoDelMotor::Automatico);
    }

    /// Tras adoptar, `--motor-anterior` vuelve a la b100, guarda la b200 como anterior y la
    /// anota para que no se vuelva a poner sola.
    #[test]
    fn la_vuelta_atras_intercambia_y_anota() {
        let (raiz, config) = instalacion("automatico");
        adoptar(&config, bien());
        assert_eq!(volver_al_anterior(&config).unwrap(), (b("b200"), b("b100")));
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert_eq!(
            std::fs::read_to_string(herramientas.join("ggml.dll")).unwrap(),
            "b100"
        );
        let anterior = herramientas
            .join(CARPETA_DEL_MOTOR_ANTERIOR)
            .join(nombre_del_motor_en_este_sistema());
        assert_eq!(std::fs::read_to_string(anterior).unwrap(), "b200");
        assert_eq!(rechazadas::leer(&herramientas), vec![b("b200")]);
        assert!(!herramientas.join(CARPETA_DEL_INTERCAMBIO).exists());

        // Otra vuelta deja la b200 en uso: sale de las rechazadas y entra la b100.
        assert_eq!(volver_al_anterior(&config).unwrap(), (b("b100"), b("b200")));
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert_eq!(rechazadas::leer(&herramientas), vec![b("b100")]);
    }

    /// El suceso de una adopción en una instalación con la ruta y el usuario marcados no lleva
    /// nada de eso: solo las compilaciones y el resultado.
    #[test]
    fn el_suceso_no_lleva_rutas_ni_nombres() {
        let (raiz, config) = instalacion("automatico");
        let marcada = raiz.path().join("CENTINELA-USUARIO").join("CENTINELA-RUTA");
        std::fs::create_dir_all(&marcada).unwrap();
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        std::fs::rename(&herramientas, marcada.join(CARPETA_DE_LAS_HERRAMIENTAS)).unwrap();
        let ruta = marcada.join("programator.toml");
        std::fs::write(
            &ruta,
            "[motor]\nmodelo = \"CENTINELA-MODELO.gguf\"\nbinario = \"herramientas/llama-server\"\n",
        )
        .unwrap();
        std::fs::write(marcada.join("CENTINELA-MODELO.gguf"), b"un modelo").unwrap();
        let config_marcada = Config::cargar(&ruta).unwrap();
        drop(config);
        let centinelas = ["CENTINELA-USUARIO", "CENTINELA-RUTA", "CENTINELA-MODELO"];
        let adopcion = adoptar(&config_marcada, bien()).0.unwrap();
        let linea =
            crate::registro_tecnico::mensajes::texto_del_evento(&adopcion.evento().unwrap());
        for centinela in centinelas {
            assert!(!linea.contains(centinela), "{linea}");
        }
        assert_eq!(
            linea,
            "motor puesto al día: anterior=b100 nueva=b200 resultado=adoptada"
        );
        assert_eq!(sin_comprobar("b200").unwrap().evento(), None);

        // Una rechazada tampoco: ni en el suceso ni en el aviso al autor.
        let herramientas = marcada.join(CARPETA_DE_LAS_HERRAMIENTAS);
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        let adopcion = adoptar(&config_marcada, falla(CausaDelFallo::OpcionRechazada))
            .0
            .unwrap();
        let linea =
            crate::registro_tecnico::mensajes::texto_del_evento(&adopcion.evento().unwrap());
        let mensaje = adopcion.mensaje();
        let Adopcion::Rechazada {
            enlace: Some(enlace),
            ..
        } = adopcion
        else {
            panic!("{adopcion:?}");
        };
        let leido = crate::motor::aviso_al_autor::descodificar(&enlace);
        for centinela in centinelas {
            assert!(!linea.contains(centinela), "{linea}");
            assert!(!enlace.contains(centinela), "{enlace}");
            assert!(!leido.contains(centinela), "{leido}");
        }
        assert!(mensaje.contains(&enlace), "{mensaje}");
    }

    /// Abre `carpeta` como la tiene un programa que la usa de carpeta de trabajo: se puede leer y
    /// escribir en ella, pero no borrarla
    /// (https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew).
    #[cfg(windows)]
    fn abrir_sin_dejar_borrar(carpeta: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_SHARE_READ_Y_WRITE: u32 = 0x1 | 0x2;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_Y_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(carpeta)
            .unwrap()
    }

    /// Con una consola abierta dentro de `motor-anterior/`, la vuelta atrás vale: la que se deja
    /// queda guardada y rechazada, y no hay nada que avisar.
    #[test]
    #[cfg(windows)]
    fn con_la_carpeta_del_anterior_abierta_la_vuelta_vale() {
        let (raiz, config) = instalacion("automatico");
        adoptar(&config, bien());
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let abierta = abrir_sin_dejar_borrar(&herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR));
        let mut avisos = Vec::new();
        let vuelta = super::volver_al_anterior(&config, &mut |aviso| avisos.push(aviso)).unwrap();
        drop(abierta);
        assert!(vuelta.anotada);
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert_eq!(rechazadas::leer(&herramientas), [b("b200")]);
        assert!(!herramientas.join(CARPETA_DEL_INTERCAMBIO).exists());
        assert_eq!(volver_al_anterior(&config).unwrap(), (b("b100"), b("b200")));
    }

    /// Y la adopción también: la carpeta se vacía aunque no se pueda quitar.
    #[test]
    #[cfg(windows)]
    fn con_la_carpeta_del_anterior_abierta_se_adopta() {
        let (raiz, config) = instalacion("automatico");
        let anterior = raiz
            .path()
            .join(CARPETA_DE_LAS_HERRAMIENTAS)
            .join(CARPETA_DEL_MOTOR_ANTERIOR);
        poner_motor(&anterior, "b50", None);
        let abierta = abrir_sin_dejar_borrar(&anterior);
        let (adopcion, _) = adoptar(&config, bien());
        drop(abierta);
        assert!(
            matches!(adopcion, Some(Adopcion::Adoptada { .. })),
            "{adopcion:?}"
        );
        assert_eq!(motor_entero(&anterior).unwrap().compilacion(), b("b100"));
    }

    /// Si no se puede anotar el rechazo de la que se deja, la vuelta vale, se dice y no se promete
    /// que no volverá. El arranque no adopta nada hasta anotarlo; cuando puede, lo anota.
    #[test]
    fn una_vuelta_sin_anotar_no_promete_nada_y_el_arranque_la_anota() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        adoptar(&config, bien());
        let estorbo = herramientas.join(NOMBRE_DE_LAS_RECHAZADAS);
        std::fs::create_dir_all(estorbo.join("dentro")).unwrap();
        let mut avisos = Vec::new();
        let vuelta = super::volver_al_anterior(&config, &mut |aviso| avisos.push(aviso)).unwrap();
        assert_eq!((vuelta.de, vuelta.a), (b("b200"), b("b100")));
        assert!(!vuelta.anotada);
        assert!(!vuelta.mensaje().contains("no se volverá"), "{vuelta:?}");
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("b200"), "{avisos:?}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");

        // La b200 vuelve a estar descargada: no se adopta mientras no se pueda anotar.
        poner_motor(&herramientas.join("motor-b200"), "b200", Some("1.6.0"));
        let (adopcion, comprobados) = adoptar(&config, bien());
        assert_eq!(adopcion, None);
        assert!(comprobados.is_empty());
        std::fs::remove_dir_all(&estorbo).unwrap();
        assert_eq!(adoptar(&config, bien()).0, None);
        assert_eq!(rechazadas::leer(&herramientas), [b("b200")]);
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(!cambio::hay_marca(&herramientas));
    }

    /// Anotada, se promete que no volverá.
    #[test]
    fn una_vuelta_anotada_lo_dice() {
        let vuelta = Vuelta {
            de: b("b200"),
            a: b("b100"),
            anotada: true,
        };
        assert!(vuelta.mensaje().contains("no se volverá a descargar"));
    }

    /// Deja a medio subir la b200, con la b100 ya apartada, como un corte al adoptarla.
    fn cortar_la_adopcion(raiz: &Path) -> PathBuf {
        let herramientas = raiz.join(CARPETA_DE_LAS_HERRAMIENTAS);
        let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
        poner_motor(&anterior, "b100", None);
        let motor = nombre_del_motor_en_este_sistema();
        std::fs::remove_file(ruta_de_la_ficha(&herramientas)).unwrap();
        std::fs::remove_file(herramientas.join(motor)).unwrap();
        ficheros::renombrar(
            &herramientas.join("motor-b200").join("ggml.dll"),
            &herramientas.join("ggml.dll"),
        )
        .unwrap();
        std::fs::write(
            herramientas.join(cambio::NOMBRE_DE_LA_MARCA),
            "fase = \"subir\"\nadopta = \"b200\"\n",
        )
        .unwrap();
        herramientas
    }

    /// Un corte al adoptar se termina en el arranque siguiente, en cualquier modo, y se dice.
    #[test]
    fn el_arranque_termina_la_adopcion_que_se_corto() {
        for modo in ["automatico", "nunca"] {
            let (raiz, config) = instalacion(modo);
            let herramientas = cortar_la_adopcion(raiz.path());
            let mut avisos = Vec::new();
            let adopcion =
                adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
                    avisos.push(aviso)
                })
                .unwrap();
            // Queda en el registro técnico como cualquier otra: qué había y qué hay.
            let terminada = adopcion.unwrap();
            assert_eq!(
                terminada.evento(),
                Some(EventoTecnico::MotorPuestoAlDia {
                    anterior: Some(b("b100")),
                    nueva: b("b200"),
                    resultado: ResultadoDeLaPuestaAlDia::Adoptada,
                }),
                "{modo}"
            );
            assert_eq!(
                terminada.mensaje(),
                mensajes::adopcion_terminada(b("b200")),
                "{modo}"
            );
            assert!(avisos.is_empty(), "{modo}: {avisos:?}");
            assert_eq!(
                motor_entero(&herramientas).unwrap().compilacion(),
                b("b200")
            );
            assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
            assert!(!cambio::hay_uno_sin_terminar(&herramientas));
        }
    }

    /// Al terminar una adopción cortada se borran también las descargas que quedan atrás, las
    /// completas y las abandonadas a medias, y la cuenta de las veces que se volvió a bajar. Una más
    /// nueva se queda para el arranque siguiente, y a medias, también; y la que cambió hace poco.
    #[test]
    fn al_terminar_la_adopcion_cortada_se_borran_las_que_quedan_atras() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = cortar_la_adopcion(raiz.path());
        poner_motor(&herramientas.join("motor-b150"), "b150", Some("1.6.0"));
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        sin_ejecutable::sumar(&herramientas, b("b200")).unwrap();
        let [vieja, reciente, mas_nueva] = ["b140", "b145", "b310"].map(|numero| {
            let carpeta = carpeta_de_la_descarga(&herramientas, b(numero));
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join("ggml.dll"), "medio").unwrap();
            carpeta
        });
        for carpeta in [&vieja, &mas_nueva] {
            envejecer(&carpeta.join("ggml.dll"));
            envejecer(carpeta);
        }
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(
            &config,
            version(),
            None,
            &mut |_| panic!("no se comprueba otra en este arranque"),
            &mut |aviso| avisos.push(aviso),
        );
        assert!(
            matches!(adopcion, Ok(Some(Adopcion::Terminada { .. }))),
            "{adopcion:?}"
        );
        assert!(!herramientas.join("motor-b150").exists());
        assert!(!vieja.exists());
        assert!(reciente.is_dir());
        assert!(mas_nueva.is_dir());
        assert_eq!(avisos, [mensajes::descarga_a_medias_reciente(b("b145"))]);
        assert_eq!(sin_ejecutable::veces(&herramientas, b("b200")), 0);
        assert!(herramientas.join("motor-b300").is_dir());
        assert!(matches!(
            adoptar(&config, bien()).0,
            Some(Adopcion::Adoptada { .. })
        ));
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b300");
    }

    /// Cortada la adopción, la persona pone otro motor con el guion: la descarga, ya a trozos, ni se
    /// comprueba ni se rechaza, y no se dice que se haya adoptado.
    #[test]
    fn con_otro_motor_puesto_tras_el_corte_la_descarga_a_trozos_no_se_rechaza() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = cortar_la_adopcion(raiz.path());
        poner_motor(&herramientas, "b150", None);
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(
            &config,
            version(),
            None,
            &mut |_| panic!("no se comprueba"),
            &mut |aviso| avisos.push(aviso),
        );
        assert_eq!(adopcion.unwrap(), None);
        assert_eq!(avisos, [mensajes::cambio_dejado(Some(b("b150")))]);
        assert!(avisos[0].contains("la b150"), "{avisos:?}");
        assert!(!herramientas.join("motor-b200").exists());
        assert!(rechazadas::leer(&herramientas).is_empty());
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b150");
    }

    /// Volver a la misma compilación no la rechaza, y no se dice que no se volverá a usar.
    #[test]
    fn volver_a_la_misma_compilacion_no_dice_que_se_rechaza() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        poner_motor(&herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR), "b100", None);
        let vuelta = super::volver_al_anterior(&config, &mut |aviso| panic!("{aviso}")).unwrap();
        assert_eq!(vuelta.mensaje(), mensajes::vuelta_a_la_misma(b("b100")));
        assert!(rechazadas::leer(&herramientas).is_empty());
    }

    /// `--motor-anterior` tras ese corte termina la adopción, lo dice, y vuelve a la b100.
    #[test]
    fn la_vuelta_atras_termina_antes_la_adopcion_que_se_corto() {
        let (raiz, config) = instalacion("automatico");
        cortar_la_adopcion(raiz.path());
        let mut avisos = Vec::new();
        let vuelta = super::volver_al_anterior(&config, &mut |aviso| avisos.push(aviso)).unwrap();
        assert_eq!((vuelta.de, vuelta.a), (b("b200"), b("b100")));
        assert_eq!(avisos, [mensajes::adopcion_terminada(b("b200"))]);
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
    }

    /// Una vuelta que se cortó con el motor ya cambiado cuenta como hecha al repetirla: no vuelve a
    /// poner la que se quería dejar.
    #[test]
    fn repetir_una_vuelta_cortada_la_termina_y_no_la_deshace() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        std::fs::remove_dir_all(herramientas.join("motor-b200")).unwrap();
        poner_motor(&herramientas.join(CARPETA_DEL_INTERCAMBIO), "b200", None);
        std::fs::write(
            herramientas.join(cambio::NOMBRE_DE_LA_MARCA),
            "fase = \"guardar\"\nvuelve_de = \"b200\"\n",
        )
        .unwrap();
        assert_eq!(volver_al_anterior(&config).unwrap(), (b("b200"), b("b100")));
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert_eq!(rechazadas::leer(&herramientas), [b("b200")]);
    }

    /// Una marca que no se entiende no impide arrancar: se dice y no se adopta nada.
    #[test]
    fn una_marca_que_no_se_entiende_se_dice_y_no_se_adopta() {
        let (raiz, config) = instalacion("automatico");
        let marca = raiz
            .path()
            .join(CARPETA_DE_LAS_HERRAMIENTAS)
            .join(cambio::NOMBRE_DE_LA_MARCA);
        std::fs::write(&marca, "fase = \"de otra versión\"\n").unwrap();
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
            avisos.push(aviso)
        });
        assert_eq!(adopcion.unwrap(), None);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains(cambio::NOMBRE_DE_LA_MARCA), "{avisos:?}");
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
        assert!(marca.is_file());
        assert!(volver_al_anterior(&config).is_err());
    }

    /// Con el turno de otro, ni se adopta ni se vuelve atrás: no se comprueba ni se mueve nada, y se
    /// dice por qué. Al soltarlo, todo sigue.
    #[test]
    fn con_el_turno_de_otro_no_se_toca_el_motor() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let de_otro = turno::tomar(&herramientas).unwrap();
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(
            &config,
            version(),
            None,
            &mut |_| panic!("no se comprueba"),
            &mut |aviso| avisos.push(aviso),
        );
        assert_eq!(adopcion.unwrap(), None);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("otro Programator"), "{avisos:?}");
        let fallo = volver_al_anterior(&config).unwrap_err().to_string();
        assert!(fallo.contains("otro Programator"), "{fallo}");
        assert!(herramientas.join("motor-b200").is_dir());
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");

        // Sin nada que hacer, el turno no hace falta ni se dice nada.
        let (otra, al_dia) = instalacion("automatico");
        let las_otras = otra.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        std::fs::remove_dir_all(las_otras.join("motor-b200")).unwrap();
        let _tambien = turno::tomar(&las_otras).unwrap();
        let callado = adoptar_si_toca(&al_dia, version(), None, &mut |_| None, &mut |aviso| {
            panic!("{aviso}")
        });
        assert_eq!(callado.unwrap(), None);

        drop(de_otro);
        assert!(matches!(
            adoptar(&config, bien()).0,
            Some(Adopcion::Adoptada { .. })
        ));
    }

    /// La adopción tiene el turno mientras comprueba.
    #[test]
    fn mientras_se_comprueba_nadie_mas_toma_el_turno() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let mut mirado = false;
        adoptar_si_toca(
            &config,
            version(),
            None,
            &mut |_| {
                mirado = turno::tomar(&herramientas).is_err();
                bien()
            },
            &mut |_| {},
        )
        .unwrap();
        assert!(mirado);
        assert!(turno::tomar(&herramientas).is_ok(), "al acabar se suelta");
    }

    /// Mientras cambia el motor, la vuelta atrás tiene el turno.
    #[test]
    fn mientras_se_vuelve_atras_nadie_mas_toma_el_turno() {
        struct DiscoQueMira(std::cell::Cell<usize>);
        impl Disco for DiscoQueMira {
            fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
                DiscoDeVerdad.renombrar(de, a)
            }
            fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
                assert!(turno::tomar(ruta.parent().unwrap()).is_err());
                self.0.set(self.0.get() + 1);
                DiscoDeVerdad.escribir(ruta, texto)
            }
            fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
                DiscoDeVerdad.borrar_fichero(ruta)
            }
            fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()> {
                DiscoDeVerdad.borrar_carpeta(carpeta)
            }
            fn anotar_la_vuelta(
                &self,
                herramientas: &Path,
                se_deja: NumeroDeCompilacion,
                en_uso: Option<NumeroDeCompilacion>,
            ) -> Resultado<()> {
                DiscoDeVerdad.anotar_la_vuelta(herramientas, se_deja, en_uso)
            }
        }
        let (_raiz, config) = instalacion("automatico");
        adoptar(&config, bien());
        let disco = DiscoQueMira(std::cell::Cell::new(0));
        volver_con(&disco, &config, &mut |_| {}).unwrap();
        assert_eq!(disco.0.get(), 3, "una marca por fase");
    }

    /// La que la 1.6.0 dejó con los enlaces en la subcarpeta se completa al arrancar, se dice y se
    /// adopta con sus bibliotecas, aunque llevara dos veces sin arrancar.
    #[cfg(unix)]
    #[test]
    fn la_incompleta_de_la_160_se_completa_y_se_adopta() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        como_la_deja_la_160(&herramientas.join("motor-b200"));
        let cuenta = super::super::SinArrancar {
            compilacion: b("b200"),
            veces: 2,
        };
        sin_arrancar::guardar(&herramientas, Some(cuenta)).unwrap();
        let mut avisos = Vec::new();
        let nueva = herramientas.join("motor-b200");
        let adopcion = adoptar_si_toca(
            &config,
            version(),
            None,
            &mut |_| {
                assert!(tiene_sus_enlaces(&nueva), "se comprueba ya completa");
                bien()
            },
            &mut |aviso| avisos.push(aviso),
        );
        assert!(
            matches!(adopcion, Ok(Some(Adopcion::Adoptada { .. }))),
            "{adopcion:?}"
        );
        assert_eq!(avisos[0], mensajes::descarga_completada(b("b200")));
        assert!(tiene_sus_enlaces(&herramientas));
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b200");
        assert_eq!(sin_arrancar::leer(&herramientas), None);
    }

    /// Con una completa más nueva que adoptar, la incompleta no se toca ni se nombra.
    #[test]
    fn con_una_completa_mas_nueva_la_incompleta_no_se_toca() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let vieja = herramientas.join("motor-b150");
        poner_motor(&vieja, "b150", Some("1.6.0"));
        poner_motor(&vieja.join("dentro"), "b150", None);
        let mut avisos = Vec::new();
        let adopcion = adoptar_si_toca(&config, version(), None, &mut |_| bien(), &mut |aviso| {
            avisos.push(aviso)
        });
        assert!(matches!(adopcion, Ok(Some(Adopcion::Adoptada { .. }))));
        assert_eq!(avisos[0], mensajes::comprobando(b("b200")), "{avisos:?}");
        assert!(vieja.join("dentro").is_dir());
    }

    /// Si no se puede completar, no se comprueba ni se rechaza: se dice y se queda a medias. Una
    /// rechazada no se toca, y sin la puesta al día automática, tampoco.
    #[cfg(unix)]
    #[test]
    fn la_incompleta_que_no_se_completa_no_se_rechaza() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        let nueva = herramientas.join("motor-b200");
        como_la_deja_la_160(&nueva);
        let nunca = |config: &Config| {
            let mut avisos = Vec::new();
            let adopcion = adoptar_si_toca(
                config,
                version(),
                None,
                &mut |_| panic!("no se comprueba"),
                &mut |aviso| avisos.push(aviso),
            );
            assert_eq!(adopcion.unwrap(), None);
            avisos
        };
        let (_otra, solo_avisa) = instalacion("avisar");
        let mut avisar = config.clone();
        avisar.actualizaciones = solo_avisa.actualizaciones.clone();
        assert!(nunca(&avisar).is_empty());
        rechazadas::anotar(&herramientas, b("b200")).unwrap();
        assert!(nunca(&config).is_empty());
        assert!(!tiene_sus_enlaces(&nueva), "no se ha tocado");
        rechazadas::quitar(&herramientas, b("b200")).unwrap();

        // Un enlace no cabe en la raíz: sigue incompleta para la vez siguiente.
        let estorbo = nueva.join("libggml.so.1");
        std::fs::create_dir_all(estorbo.join("dentro")).unwrap();
        let avisos = nunca(&config);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("libggml.so.1"), "{avisos:?}");
        std::fs::remove_dir_all(estorbo).unwrap();

        // Falta la biblioteca a la que llevan los enlaces: hay que bajarla otra vez.
        std::fs::remove_file(nueva.join(BIBLIOTECA)).unwrap();
        assert_eq!(
            nunca(&config),
            [mensajes::descarga_que_no_se_completa(b("b200"))]
        );
        assert!(ficha_junto_a(&nueva.join(nombre_del_motor_en_este_sistema())).is_none());
        assert!(rechazadas::leer(&herramientas).is_empty());
        assert_eq!(sin_arrancar::leer(&herramientas), None);
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
    }

    /// Al adoptar no queda la cuenta de las veces que la descarga perdió el motor.
    #[test]
    fn adoptar_olvida_las_veces_que_se_volvio_a_bajar() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join(CARPETA_DE_LAS_HERRAMIENTAS);
        sin_ejecutable::sumar(&herramientas, b("b200")).unwrap();
        adoptar(&config, bien());
        assert_eq!(sin_ejecutable::veces(&herramientas, b("b200")), 0);
    }

    #[test]
    fn sin_compilacion_anterior_no_se_vuelve() {
        let (raiz, config) = instalacion("automatico");
        let fallo = volver_al_anterior(&config).unwrap_err().to_string();
        assert!(
            fallo.contains("no hay ninguna compilación anterior"),
            "{fallo}"
        );
        assert_eq!(lo_que_dice_el_motor(raiz.path()), "b100");
    }
}
