//! Lo que hace la puesta al día del motor en el hilo del aviso de versión, sin retrasar el
//! arranque: lee la lista de compilaciones comprobadas que publica el repositorio, decide, manda la
//! línea de la terminal por un canal y, si toca, descarga la compilación nueva.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use super::adopcion::{margen_de_una_descarga_en_curso, motor_del_equipo, MotorDelEquipo};
use super::carpetas::{
    a_medias, carpeta_de_la_descarga, contenido, descargas_pendientes, hay_alguna, Quietud,
};
use super::descarga::{
    como_se_baja, descargar_compilacion, elegir_la_descargada, escribir_la_ficha, ComoSeBaja,
    Herramientas,
};
use super::lista_remota::{lista_de_la_respuesta, FalloAlPedirLaLista};
use super::{
    cambio, decidir, la_lista_la_ofrece, la_que_adoptara, mensajes, que_hacer_con_la_pendiente,
    rechazadas, turno, MotorInstalado, QueHacer, QueHacerConLaPendiente, Situacion,
};
use crate::aviso_de_version::{Registro, TrabajoEnElHilo};
use crate::cerrojo::CerrojoDeCarpeta;
use crate::config::{Config, ModoDelMotor};
use crate::error::{Error, Resultado};
use crate::motor::compilacion::{
    ListaDeCompatibles, NumeroDeCompilacion, Variante, VersionDeProgramator,
};
use crate::motor::ficha::FichaDelMotor;
use crate::revision::descarga::{agente_de_descarga, Fuente, FuenteHttp};

/// La variante de este sistema: la que instalan los guiones de preparación en él.
pub fn variante_del_sistema() -> Variante {
    if cfg!(windows) {
        Variante::WindowsCuda124X64
    } else {
        Variante::LinuxCuda128X64
    }
}

/// Lo que el hilo necesita saber, tomado de la configuración al arrancar.
#[derive(Debug, Clone)]
pub struct Encargo {
    modo: ModoDelMotor,
    programator: &'static str,
    motor: MotorDelEquipo,
    espera_de_la_descarga: Duration,
    /// Lo que puede pasar sin cambios una descarga en curso.
    margen: Duration,
    /// Qué hora es, para saber qué descargas a medias están abandonadas.
    reloj: fn() -> SystemTime,
}

/// El encargo para el hilo; `None` con `[actualizaciones] motor = "nunca"`, sin motor configurado
/// o con una versión de Programator que no se entiende: entonces no se consulta nada. `compilacion` es la
/// que dijo el motor, que solo hace falta si no tiene ficha.
pub fn encargo_con_la_compilacion(
    config: &Config,
    programator: &'static str,
    compilacion: Option<NumeroDeCompilacion>,
) -> Option<Encargo> {
    if config.actualizaciones.motor == ModoDelMotor::Nunca {
        return None;
    }
    VersionDeProgramator::desde_texto(programator)?;
    Some(Encargo {
        modo: config.actualizaciones.motor,
        programator,
        motor: motor_del_equipo(config, compilacion)?,
        espera_de_la_descarga: Duration::from_secs(config.revision.tiempo_espera_segundos),
        margen: margen_de_una_descarga_en_curso(config),
        reloj: SystemTime::now,
    })
}

/// El encargo con un motor que tiene su ficha, el de casi todas las pruebas.
#[cfg(test)]
pub(super) fn encargo(config: &Config, programator: &'static str) -> Option<Encargo> {
    encargo_con_la_compilacion(config, programator, None)
}

/// El trabajo del hilo y el canal por el que llega la línea de la terminal. `avisar` cuenta el
/// final de la descarga, que llega cuando el arranque ya terminó.
pub fn trabajo(encargo: Encargo, avisar: Registro) -> (TrabajoEnElHilo, Receiver<String>) {
    let (enviar, recibir) = mpsc::channel();
    let trabajo: TrabajoEnElHilo = Box::new(move |pedir_la_lista| {
        let agente = agente_de_descarga(encargo.espera_de_la_descarga);
        let fuente_de = move |url: &str| -> Box<dyn Fuente> {
            Box::new(FuenteHttp::nueva(url.to_string(), agente.clone()))
        };
        let externos = Herramientas::del_sistema(&fuente_de);
        atender(&encargo, pedir_la_lista(), &externos, &enviar, &*avisar);
    });
    (trabajo, recibir)
}

/// Con la respuesta de la lista, retira la descarga pendiente que la lista ya no ofrece, decide,
/// manda la línea y descarga (o elige la ya descargada) si toca. Si eso falla, el aviso dice qué
/// descarga se usará entonces al próximo arranque, si hay alguna. La ficha de la que se usará se
/// pone al día con la lista ([`renovar_la_ficha`]). Lo retirado se cuenta después de
/// decidir, para decir de lo que no se pudo retirar solo lo que hará el arranque. Sin la lista del
/// repositorio no se retira nada.
///
/// Todo se hace con el turno de la carpeta ([`super::turno`]) y con el motor que haya entonces. Sin
/// él, o con un cambio del motor sin terminar, no se toca nada y la línea lo dice.
pub fn atender(
    encargo: &Encargo,
    respuesta: Result<String, FalloAlPedirLaLista>,
    externos: &Herramientas,
    enviar: &Sender<String>,
    avisar: &dyn Fn(&dyn std::fmt::Display),
) {
    // Si el arranque ya no espera la línea, el canal está cerrado: no es un fallo.
    let Some(lista) = lista_o_su_linea(respuesta, enviar) else {
        return;
    };
    let Some(programator) = VersionDeProgramator::desde_texto(encargo.programator) else {
        return;
    };
    let herramientas: Option<&Path> = encargo.motor.herramientas.as_deref();
    let hay_que_tocar = |carpeta: &&Path| {
        hay_alguna(carpeta) || hay_que_descargar(encargo, programator, carpeta, &lista)
    };
    let turno = herramientas.filter(hay_que_tocar).map(turno_para_tocar);
    let _turno = match turno.transpose() {
        Ok(turno) => turno,
        Err(causa) => {
            let compilacion = encargo.motor.instalado.compilacion();
            let sin_tocar = mensajes::lista_sin_tocar_nada(compilacion, &causa);
            // Avisar no toca nada: se dice igual, y lo que no se ha tocado, aparte.
            let que = herramientas
                .map(|carpeta| lo_que_dice_la_lista(encargo, programator, carpeta, &lista));
            match que.filter(|que| matches!(que, QueHacer::Avisar { .. })) {
                Some(que) => {
                    if let Some(linea) = mensajes::linea_de_la_lista(compilacion, &que) {
                        let _ = enviar.send(linea);
                    }
                    avisar(&sin_tocar);
                }
                None => {
                    let _ = enviar.send(sin_tocar);
                }
            }
            return;
        }
    };
    let instalado = &encargo.motor.releido().instalado;
    let rechazadas = herramientas.map(rechazadas::leer).unwrap_or_default();
    let retiradas = herramientas
        .map(|carpeta| {
            retirar_lo_que_la_lista_no_ofrece(carpeta, &lista, programator, externos.borrar)
        })
        .unwrap_or_default();
    if let (Some(carpeta), MotorInstalado::DeProgramator(ficha)) = (herramientas, instalado) {
        borrar_las_que_no_se_van_a_seguir(carpeta, ficha, &lista, &rechazadas, encargo, externos)
            .iter()
            .for_each(|texto| avisar(texto));
    }
    let descargadas = herramientas.map(descargas_pendientes).unwrap_or_default();
    let situacion = Situacion {
        modo: encargo.modo,
        programator,
        instalado,
        variante_del_sistema: variante_del_sistema(),
        descargadas: &descargadas,
        rechazadas: &rechazadas,
    };
    let que = decidir(&situacion, &lista);
    let si_falla = la_que_adoptara(&situacion);
    let que = match (que, herramientas, instalado) {
        (QueHacer::Descargar { nueva }, Some(carpeta), MotorInstalado::DeProgramator(ficha)) => {
            let la_suya = carpeta_de_la_descarga(carpeta, nueva);
            let estado = contenido(&la_suya, nueva);
            match (
                como_se_baja(carpeta, nueva, ficha.variante(), &estado),
                si_falla,
            ) {
                (ComoSeBaja::Normal, _) => que,
                (ComoSeBaja::OtraVez, _) => {
                    avisar(&mensajes::descarga_sin_el_ejecutable(nueva));
                    que
                }
                // No se baja más: queda la que ya hubiera descargada.
                (ComoSeBaja::NoMas, Some(pendiente)) => {
                    avisar(&mensajes::descarga_que_no_se_repite(nueva, &la_suya));
                    QueHacer::AdoptarAlArrancar { nueva: pendiente }
                }
                (ComoSeBaja::NoMas, None) => {
                    let _ = enviar.send(mensajes::descarga_que_no_se_repite(nueva, &la_suya));
                    contar_las_retiradas(&retiradas, None, avisar);
                    return;
                }
            }
        }
        _ => que,
    };
    if let Some(linea) = mensajes::linea_de_la_lista(instalado.compilacion(), &que) {
        let _ = enviar.send(linea);
    }
    contar_las_retiradas(&retiradas, la_que_ya_se_sabe(&que), avisar);
    let (Some(herramientas), MotorInstalado::DeProgramator(ficha)) = (herramientas, instalado)
    else {
        return;
    };
    let la_descargada = |numero: NumeroDeCompilacion| {
        descargadas
            .iter()
            .find(|ficha| ficha.compilacion() == numero)
    };
    match que {
        QueHacer::Descargar { nueva } | QueHacer::ElegirLaDescargada { nueva } => {
            let Some(compilacion) = lista.compilacion(nueva) else {
                return;
            };
            let hecho = descargar_compilacion(
                herramientas,
                compilacion,
                ficha.variante(),
                encargo.programator,
                externos,
            );
            // La ya descargada solo cambia de ficha: la línea ya dijo que está descargada.
            let solo_se_elige = matches!(que, QueHacer::ElegirLaDescargada { .. });
            let fallo = match hecho {
                Ok(_) if solo_se_elige => return,
                Ok(_) => return avisar(&mensajes::descarga_terminada(nueva)),
                Err(fallo) => fallo,
            };
            if solo_se_elige {
                avisar(&mensajes::eleccion_fallida(nueva, si_falla, &fallo));
            } else {
                avisar(&mensajes::descarga_fallida(nueva, si_falla, &fallo));
            }
            if let Some(pendiente) = si_falla.and_then(la_descargada) {
                renovar_la_ficha(herramientas, pendiente, &lista, encargo, avisar);
            }
        }
        QueHacer::AdoptarAlArrancar { nueva } => {
            if let Some(pendiente) = la_descargada(nueva) {
                renovar_la_ficha(herramientas, pendiente, &lista, encargo, avisar);
            }
        }
        QueHacer::Nada(_) | QueHacer::Avisar { .. } => {}
    }
}

/// El turno para tocar las descargas de `herramientas`.
///
/// Errores: los de [`turno::tomar`], y que haya un cambio del motor sin terminar: sus ficheros
/// pueden estar en la carpeta de una descarga, que no se puede borrar ni bajar otra vez.
fn turno_para_tocar(herramientas: &Path) -> Resultado<CerrojoDeCarpeta> {
    let turno = turno::tomar(herramientas)?;
    if cambio::hay_marca(herramientas) {
        return Err(Error::PuestaAlDiaDelMotor(
            mensajes::hay_un_cambio_sin_terminar(),
        ));
    }
    Ok(turno)
}

/// Dice de cada retirada en qué quedó. `se_usara` es la descargada que adoptará el próximo arranque,
/// si se sabe ya.
fn contar_las_retiradas(
    retiradas: &[Retirada],
    se_usara: Option<NumeroDeCompilacion>,
    avisar: &dyn Fn(&dyn std::fmt::Display),
) {
    for retirada in retiradas {
        avisar(&retirada.mensaje(se_usara));
    }
}

/// Si, sin ninguna descarga en `herramientas`, la lista lleva a bajar una.
fn hay_que_descargar(
    encargo: &Encargo,
    programator: VersionDeProgramator,
    herramientas: &Path,
    lista: &ListaDeCompatibles,
) -> bool {
    let que = lo_que_dice_la_lista(encargo, programator, herramientas, lista);
    matches!(que, QueHacer::Descargar { .. })
}

/// Lo que se decide con `lista` como si no hubiera ninguna descarga en `herramientas`.
fn lo_que_dice_la_lista(
    encargo: &Encargo,
    programator: VersionDeProgramator,
    herramientas: &Path,
    lista: &ListaDeCompatibles,
) -> QueHacer {
    let situacion = Situacion {
        modo: encargo.modo,
        programator,
        instalado: &encargo.motor.instalado,
        variante_del_sistema: variante_del_sistema(),
        descargadas: &[],
        rechazadas: &rechazadas::leer(herramientas),
    };
    decidir(&situacion, lista)
}

/// Borra lo que quedó de las descargas a medias que ya no se van a seguir, y devuelve lo que hay
/// que decir: las rechazadas, las que no son más nuevas que el motor de `ficha` y las que ya no
/// están en la lista. Las que han cambiado hace poco se quedan para otra vez: una 1.6.0, que no
/// conoce el turno, puede estar bajándolas.
fn borrar_las_que_no_se_van_a_seguir(
    herramientas: &Path,
    ficha: &FichaDelMotor,
    lista: &ListaDeCompatibles,
    rechazadas: &[NumeroDeCompilacion],
    encargo: &Encargo,
    externos: &Herramientas,
) -> Vec<String> {
    let sobra = |numero: NumeroDeCompilacion| {
        numero <= ficha.compilacion()
            || rechazadas.contains(&numero)
            || lista.compilacion(numero).is_none()
    };
    let quietud = Quietud {
        ahora: (encargo.reloj)(),
        margen: encargo.margen,
    };
    a_medias(herramientas, &sobra, ficha.variante(), &quietud)
        .abandonadas
        .into_iter()
        .map(
            |numero| match (externos.borrar)(&carpeta_de_la_descarga(herramientas, numero)) {
                Ok(()) => mensajes::descarga_a_medias_borrada(numero),
                Err(fallo) => mensajes::descarga_a_medias_sin_borrar(numero, &fallo),
            },
        )
        .collect()
}

/// La descargada que adoptará el próximo arranque si ya se sabe con lo decidido: si se va a bajar o
/// a elegir otra, depende de cómo termine, y eso lo dice su propio aviso.
fn la_que_ya_se_sabe(que: &QueHacer) -> Option<NumeroDeCompilacion> {
    match que {
        QueHacer::AdoptarAlArrancar { nueva } => Some(*nueva),
        _ => None,
    }
}

/// Pone al día la ficha de `pendiente`, la descarga que adoptará esta versión: si la lista la da
/// ahora también por comprobada con una serie anterior, la pone en la clave que lee esa serie, para
/// que la adopte si se vuelve a ella. Si `lista` ya no la ofrece a esta versión, no la toca.
fn renovar_la_ficha(
    herramientas: &Path,
    pendiente: &FichaDelMotor,
    lista: &ListaDeCompatibles,
    encargo: &Encargo,
    avisar: &dyn Fn(&dyn std::fmt::Display),
) {
    let numero = pendiente.compilacion();
    let ofrecida = VersionDeProgramator::desde_texto(encargo.programator)
        .filter(|programator| la_lista_la_ofrece(lista, *programator, pendiente))
        .and_then(|_| lista.compilacion(numero));
    let Some(compilacion) = ofrecida else {
        return;
    };
    let renovada = elegir_la_descargada(
        herramientas,
        pendiente.clone(),
        compilacion,
        encargo.programator,
    );
    if let Err(fallo) = renovada {
        avisar(&mensajes::ficha_sin_renovar(numero, &fallo));
    }
}

/// En qué quedó la retirada de una descarga que la lista ya no ofrece a esta versión.
enum Retirada {
    /// Se queda para otra serie de su ficha, sin esta.
    ParaOtraSerie(NumeroDeCompilacion),
    /// Se queda para otra serie, pero no se pudo quitar esta de su ficha.
    SinApartar(NumeroDeCompilacion, Error),
    /// Se borró.
    Borrada(NumeroDeCompilacion),
    /// No se pudo borrar.
    SinBorrar(NumeroDeCompilacion, Error),
}

impl Retirada {
    /// Lo que se le dice a la persona. `se_usara` es la descargada que adoptará el próximo
    /// arranque, si ya se sabe.
    fn mensaje(&self, se_usara: Option<NumeroDeCompilacion>) -> String {
        match self {
            Retirada::ParaOtraSerie(numero) => mensajes::descarga_para_otra_serie(*numero),
            Retirada::SinApartar(numero, fallo) => {
                mensajes::descarga_sin_apartar(*numero, se_usara, fallo)
            }
            Retirada::Borrada(numero) => mensajes::descarga_retirada(*numero),
            Retirada::SinBorrar(numero, fallo) => {
                mensajes::descarga_sin_retirar(*numero, se_usara, fallo)
            }
        }
    }
}

/// Retira las descargas pendientes que `lista` ya no ofrece a esta versión, como dice
/// [`que_hacer_con_la_pendiente`], y devuelve en qué quedó cada una, para contarlo: una compilación
/// que se ha quitado de la lista no se adopta. La que la lista ofrece a otra serie de su ficha se
/// queda para ella, sin esta serie en su ficha; la que no ofrece a ninguna se borra con `borrar`.
/// Si una no se puede cambiar o borrar, sigue con las demás.
fn retirar_lo_que_la_lista_no_ofrece(
    herramientas: &Path,
    lista: &ListaDeCompatibles,
    programator: VersionDeProgramator,
    borrar: &dyn Fn(&Path) -> Resultado<()>,
) -> Vec<Retirada> {
    descargas_pendientes(herramientas)
        .into_iter()
        .filter_map(|ficha| {
            let numero = ficha.compilacion();
            let carpeta = carpeta_de_la_descarga(herramientas, numero);
            match que_hacer_con_la_pendiente(lista, programator, &ficha) {
                QueHacerConLaPendiente::Dejarla => None,
                QueHacerConLaPendiente::QuitarleEstaSerie => {
                    let sin_esta = ficha.sin_la_serie_de(programator);
                    Some(match escribir_la_ficha(&carpeta, &sin_esta) {
                        Ok(()) => Retirada::ParaOtraSerie(numero),
                        Err(fallo) => Retirada::SinApartar(numero, fallo),
                    })
                }
                QueHacerConLaPendiente::Borrarla => Some(match borrar(&carpeta) {
                    Ok(()) => Retirada::Borrada(numero),
                    Err(fallo) => Retirada::SinBorrar(numero, fallo),
                }),
            }
        })
        .collect()
}

/// La lista que trae la respuesta; si no la trae, manda la línea que lo cuenta y da `None`.
fn lista_o_su_linea(
    respuesta: Result<String, FalloAlPedirLaLista>,
    enviar: &Sender<String>,
) -> Option<ListaDeCompatibles> {
    let linea = match respuesta {
        Ok(json) => match lista_de_la_respuesta(&json) {
            Ok(lista) => return Some(lista),
            Err(fallo) => mensajes::lista_no_comprobada(&fallo),
        },
        Err(FalloAlPedirLaLista::NoEsta) => mensajes::lista_no_publicada(),
        Err(FalloAlPedirLaLista::Otro(causa)) => mensajes::lista_no_comprobada(&causa),
    };
    let _ = enviar.send(linea);
    None
}

/// Lo que comparten las pruebas del hilo y las de los estados de las carpetas.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use super::super::carpetas::nombre_del_motor_en_este_sistema;
    use super::variante_del_sistema;
    use crate::config::Config;
    use crate::motor::compilacion::NumeroDeCompilacion;
    use crate::motor::ficha::{ruta_de_la_ficha, FichaDelMotor};

    /// Codifica en base64, para servir la lista como la API de contenidos.
    pub(crate) fn como_la_api(texto: &str) -> String {
        const ALFABETO: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut cifrado = String::new();
        for grupo in texto.as_bytes().chunks(3) {
            let n = grupo
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                cifrado.push(if i <= grupo.len() {
                    char::from(ALFABETO[((n >> (18 - 6 * i)) & 63) as usize])
                } else {
                    '='
                });
            }
        }
        serde_json::json!({"content": cifrado, "encoding": "base64"}).to_string()
    }

    /// Una instalación con el motor b100 de los guiones, en modo `modo`.
    pub(crate) fn instalacion(modo: &str) -> (tempfile::TempDir, Config) {
        let raiz = tempfile::tempdir().unwrap();
        let herramientas = raiz.path().join("herramientas");
        std::fs::create_dir_all(&herramientas).unwrap();
        std::fs::write(
            herramientas.join(nombre_del_motor_en_este_sistema()),
            "b100",
        )
        .unwrap();
        let ficha = FichaDelMotor::nueva(
            NumeroDeCompilacion::desde_texto("b100").unwrap(),
            variante_del_sistema(),
        );
        std::fs::write(ruta_de_la_ficha(&herramientas), ficha.componer()).unwrap();
        let ruta = raiz.path().join("programator.toml");
        std::fs::write(
            &ruta,
            format!(
                "[motor]\nmodelo = \"m.gguf\"\nbinario = \"herramientas/llama-server\"\n\
                 [actualizaciones]\nmotor = \"{modo}\"\n"
            ),
        )
        .unwrap();
        (raiz, Config::cargar(&ruta).unwrap())
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::{como_la_api, instalacion};
    use super::*;
    use crate::motor::ficha::pruebas_apoyo::como_la_lee_la_160;
    use crate::motor::ficha::{ficha_junto_a, ruta_de_la_ficha};
    use crate::motor::puesta_al_dia::adoptar_al_arrancar;
    use crate::motor::puesta_al_dia::carpetas::{
        borrar_la_descarga, nombre_del_motor_en_este_sistema,
    };
    use crate::motor::puesta_al_dia::descarga::pruebas_apoyo::{
        desempaquetar_de_mentira, FuenteFija,
    };
    use crate::revision::pruebas_comunes::sobra_espacio;
    use std::sync::Mutex;

    /// La lista con la b100 de fábrica y la b200, de la 1.6.0, cuyo paquete trae el motor.
    fn json_de_la_lista(contenido: &[u8]) -> String {
        como_la_api(&texto_de_la_lista(contenido, ""))
    }

    /// El texto de la lista de [`json_de_la_lista`], con `extra` en la entrada de la b200.
    fn texto_de_la_lista(contenido: &[u8], extra: &str) -> String {
        format!(
            "fabrica = \"b100\"\n\
             [[compilacion]]\nversion = \"b100\"\nfecha = \"2026-09-16\"\nprogramator = \"1.5.0\"\n\
             arquitecturas = [\"llama\"]\npre_tokenizadores = [\"qwen2\"]\n[[compilacion.paquete]]\nvariante = \"{v}\"\n\
             nombre = \"viejo.zip\"\nsha256 = \"{h}\"\nbytes = 1\n\
             [[compilacion]]\nversion = \"b200\"\nfecha = \"2026-12-01\"\nprogramator = \"1.6.0\"\n{extra}\
             arquitecturas = [\"llama\"]\npre_tokenizadores = [\"qwen2\"]\n[[compilacion.paquete]]\nvariante = \"{v}\"\n\
             nombre = \"motor.zip\"\nsha256 = \"{h}\"\nbytes = {b}\n",
            v = variante_del_sistema().nombre(),
            h = crate::ficheros::huella_sha256_de_bytes(contenido),
            b = contenido.len(),
        )
    }

    fn atender_con(
        config: &Config,
        respuesta: Result<String, FalloAlPedirLaLista>,
        contenido: &[u8],
    ) -> (Vec<String>, Vec<String>) {
        let encargo = encargo(config, "1.6.0").unwrap();
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.to_vec())) };
        let externos = Herramientas {
            fuente_de: &fuente_de,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
            borrar: &borrar_la_descarga,
        };
        let (enviar, recibir) = mpsc::channel();
        let avisos = Mutex::new(Vec::new());
        atender(
            &encargo,
            respuesta,
            &externos,
            &enviar,
            &|texto: &dyn std::fmt::Display| avisos.lock().unwrap().push(texto.to_string()),
        );
        drop(enviar);
        (recibir.iter().collect(), avisos.into_inner().unwrap())
    }

    fn paquete() -> Vec<u8> {
        format!("{}=b200\n", nombre_del_motor_en_este_sistema()).into_bytes()
    }

    #[test]
    fn en_automatico_la_lista_lleva_a_descargar_la_nueva() {
        let (raiz, config) = instalacion("automatico");
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert_eq!(lineas.len(), 1, "{lineas:?}");
        assert!(lineas[0].contains("se descarga ahora"), "{lineas:?}");
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("está descargada"), "{avisos:?}");
        let motor = raiz
            .path()
            .join("herramientas/motor-b200")
            .join(nombre_del_motor_en_este_sistema());
        assert_eq!(
            ficha_junto_a(&motor).map(|f| f.compilacion().to_string()),
            Some("b200".to_string())
        );
        // La vez siguiente ya está descargada: se adopta al arrancar, no se baja otra vez.
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &[]);
        assert!(lineas[0].contains("ya está descargada"), "{lineas:?}");
        assert!(avisos.is_empty());
    }

    /// La línea y los avisos de atender `respuesta` con `encargo`, con una fuente que no da nada:
    /// si se intentara bajar algo, la huella no cuadraría y se avisaría del fallo.
    fn atender_sin_bajar(
        encargo: &Encargo,
        respuesta: Result<String, FalloAlPedirLaLista>,
    ) -> (String, String) {
        atender_borrando_con(encargo, respuesta, &borrar_la_descarga)
    }

    /// Lo de [`atender_sin_bajar`], con otra forma de borrar una descarga.
    fn atender_borrando_con(
        encargo: &Encargo,
        respuesta: Result<String, FalloAlPedirLaLista>,
        borrar: &dyn Fn(&Path) -> Resultado<()>,
    ) -> (String, String) {
        let sin_bajar = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(Vec::new())) };
        let externos = Herramientas {
            fuente_de: &sin_bajar,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
            borrar,
        };
        let (enviar, recibir) = mpsc::channel();
        let dichos = Mutex::new(Vec::new());
        atender(
            encargo,
            respuesta,
            &externos,
            &enviar,
            &|texto: &dyn std::fmt::Display| dichos.lock().unwrap().push(texto.to_string()),
        );
        drop(enviar);
        (
            recibir.iter().collect::<Vec<_>>().join("\n"),
            dichos.into_inner().unwrap().join("\n"),
        )
    }

    /// Una 1.6.x bajó la b200 y se pasa a una versión de otra serie con la que la lista la da
    /// también por comprobada: la vuelve a elegir sin bajarla y dice desde la primera vez que ya
    /// está descargada, sin «se descarga ahora». La ficha conserva la 1.6.0, para que una 1.6
    /// también la adopte, y el arranque de la nueva la adopta.
    #[test]
    fn la_bajada_por_otra_serie_se_elige_de_nuevo_y_se_adopta() {
        let (raiz, config) = instalacion("automatico");
        atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        let herramientas = raiz.path().join("herramientas");
        let encargo = encargo(&config, "1.7.0").unwrap();
        let lista = como_la_api(&texto_de_la_lista(
            &paquete(),
            "tambien_comprobada_con = [\"1.7.0\"]\n",
        ));
        for vez in 0..2 {
            let (linea, avisos) = atender_sin_bajar(&encargo, Ok(lista.clone()));
            assert!(linea.contains("ya está descargada"), "{vez}: {linea}");
            assert!(!linea.contains("se descarga"), "{vez}: {linea}");
            assert!(avisos.is_empty(), "{vez}: {avisos}");
        }
        let pendientes = descargas_pendientes(&herramientas);
        assert_eq!(pendientes.len(), 1);
        let pendiente = &pendientes[0];
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        assert_eq!(pendiente.programator(), Some(serie("1.6.0")));
        assert!(pendiente.elegida_para_la_serie_de(serie("1.7.0")));
        let instalado = MotorInstalado::DeProgramator(FichaDelMotor::nueva(
            NumeroDeCompilacion::desde_texto("b100").unwrap(),
            variante_del_sistema(),
        ));
        for version in ["1.7.0", "1.6.0"] {
            assert_eq!(
                adoptar_al_arrancar(
                    ModoDelMotor::Automatico,
                    serie(version),
                    &instalado,
                    std::slice::from_ref(pendiente),
                    &[],
                ),
                NumeroDeCompilacion::desde_texto("b200"),
                "{version}"
            );
        }
    }

    /// Con la lista del repositorio, una descarga pendiente que ya no da para esta versión se
    /// borra y se dice; la línea cuenta lo que queda. Sin la lista no se borra nada.
    #[test]
    fn la_lista_del_repositorio_retira_la_descarga_que_ya_no_da() {
        let (raiz, config) = instalacion("automatico");
        atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        let carpeta = raiz.path().join("herramientas/motor-b200");
        assert!(carpeta.is_dir());
        let encargo = encargo(&config, "1.6.0").unwrap();

        let (linea, avisos) =
            atender_sin_bajar(&encargo, Err(FalloAlPedirLaLista::Otro("sin red".into())));
        assert!(linea.contains("sin red"), "{linea}");
        assert!(avisos.is_empty(), "{avisos}");
        assert!(carpeta.is_dir(), "sin la lista no se borra");

        // La lista que solo para otra serie da la b200: para la 1.6 ya no.
        let sin_la_b200 = como_la_api(&texto_de_la_lista(&paquete(), "").replace(
            "version = \"b200\"\nfecha = \"2026-12-01\"\nprogramator = \"1.6.0\"",
            "version = \"b200\"\nfecha = \"2026-12-01\"\nprogramator = \"1.8.0\"",
        ));
        let (linea, avisos) = atender_sin_bajar(&encargo, Ok(sin_la_b200));
        assert!(!carpeta.exists(), "se borra");
        assert!(
            avisos.contains("b200") && avisos.contains("borrado"),
            "{avisos}"
        );
        assert!(!linea.contains("ya está descargada"), "{linea}");
        assert!(descargas_pendientes(&raiz.path().join("herramientas")).is_empty());
    }

    /// La retirada le quita esta serie a la descarga que la lista ya no da para esta versión pero
    /// sí para la 1.6, que también la eligió: la carpeta se queda, se dice, la 1.7 ya no la adopta
    /// y la 1.6 sí. La vez siguiente ya no hay nada que decir.
    #[test]
    fn la_retirada_guarda_para_la_otra_serie_lo_que_esta_ya_no_usa() {
        let (raiz, config) = instalacion("automatico");
        atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        let herramientas = raiz.path().join("herramientas");
        let de_la_1_7 = encargo(&config, "1.7.0").unwrap();
        let con_la_1_7 = como_la_api(&texto_de_la_lista(
            &paquete(),
            "tambien_comprobada_con = [\"1.7.0\"]\n",
        ));
        atender_sin_bajar(&de_la_1_7, Ok(con_la_1_7));
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        assert!(descargas_pendientes(&herramientas)[0].elegida_para_la_serie_de(serie("1.7.0")));

        let solo_la_1_6 = json_de_la_lista(&paquete());
        let (linea, avisos) = atender_sin_bajar(&de_la_1_7, Ok(solo_la_1_6.clone()));
        assert!(avisos.contains("b200"), "{avisos}");
        assert!(avisos.contains("se queda descargada"), "{avisos}");
        assert!(!linea.contains("ya está descargada"), "{linea}");
        assert!(herramientas.join("motor-b200").is_dir(), "no se borra");
        let pendientes = descargas_pendientes(&herramientas);
        assert_eq!(pendientes.len(), 1);
        assert_eq!(pendientes[0].series(), [serie("1.6.0")]);
        let instalado = MotorInstalado::DeProgramator(FichaDelMotor::nueva(
            NumeroDeCompilacion::desde_texto("b100").unwrap(),
            variante_del_sistema(),
        ));
        for (version, adopta) in [
            ("1.7.0", None),
            ("1.6.4", NumeroDeCompilacion::desde_texto("b200")),
        ] {
            assert_eq!(
                adoptar_al_arrancar(
                    ModoDelMotor::Automatico,
                    serie(version),
                    &instalado,
                    &pendientes,
                    &[],
                ),
                adopta,
                "{version}"
            );
        }
        let (_, avisos) = atender_sin_bajar(&de_la_1_7, Ok(solo_la_1_6));
        assert!(avisos.is_empty(), "{avisos}");
    }

    /// La 1.7.0 bajó la b200 cuando la lista solo la daba para ella, y antes de adoptarla la lista
    /// añade la 1.6: la ficha pasa a decir la 1.6.0 en la clave que lee la 1.6.0 publicada, que así
    /// la adopta si se vuelve a ella, y la 1.7.0 sigue adoptándola. No se baja ni se dice nada más.
    #[test]
    fn la_ficha_sigue_a_la_lista_que_anade_una_serie_anterior() {
        let (raiz, config) = instalacion("automatico");
        let ficha = raiz.path().join("herramientas/motor-b200/motor.toml");
        let de_la_1_7 = encargo(&config, "1.7.0").unwrap();
        let con = |tambien: &str| {
            let texto = texto_de_la_lista(&paquete(), tambien).replace(
                "fecha = \"2026-12-01\"\nprogramator = \"1.6.0\"",
                "fecha = \"2026-12-01\"\nprogramator = \"1.7.0\"",
            );
            Ok(como_la_api(&texto))
        };
        let programator_de_la_ficha =
            || como_la_lee_la_160(&std::fs::read_to_string(&ficha).unwrap()).2;
        let contenido = paquete();
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let externos = Herramientas {
            fuente_de: &fuente_de,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
            borrar: &borrar_la_descarga,
        };
        let (enviar, _recibir) = mpsc::channel();
        atender(&de_la_1_7, con(""), &externos, &enviar, &|_| {});
        assert_eq!(programator_de_la_ficha().as_deref(), Some("1.7.0"));

        let (linea, avisos) =
            atender_sin_bajar(&de_la_1_7, con("tambien_comprobada_con = [\"1.6.0\"]\n"));
        assert!(linea.contains("ya está descargada"), "{linea}");
        assert!(avisos.is_empty(), "{avisos}");
        assert_eq!(programator_de_la_ficha().as_deref(), Some("1.6.0"));
        let pendientes = descargas_pendientes(&raiz.path().join("herramientas"));
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        assert_eq!(pendientes[0].series(), [serie("1.6.0"), serie("1.7.0")]);
    }

    /// Si la ficha de la que se adoptará no se puede poner al día, se dice, y la adopción sigue
    /// anunciada.
    #[test]
    fn una_ficha_que_no_se_puede_renovar_se_dice() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.7.0");
        no_dejar_escribir_la_ficha(&herramientas.join("motor-b200"));
        let lista = como_la_api(&texto_de_la_lista(
            &paquete(),
            "tambien_comprobada_con = [\"1.7.0\"]\n",
        ));
        let (linea, avisos) = atender_sin_bajar(&encargo(&config, "1.7.0").unwrap(), Ok(lista));
        assert!(linea.contains("se usará al próximo arranque"), "{linea}");
        assert!(
            avisos.contains("No se pudo anotar en la ficha de la compilación b200"),
            "{avisos}"
        );
    }

    /// Si la ficha de la que se adoptará ya está bien, no se escribe: que no se pueda no se dice.
    #[test]
    fn la_ficha_que_ya_vale_no_se_vuelve_a_escribir() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.6.0");
        no_dejar_escribir_la_ficha(&herramientas.join("motor-b200"));
        let (linea, avisos) = atender_sin_bajar(
            &encargo(&config, "1.6.0").unwrap(),
            Ok(json_de_la_lista(&paquete())),
        );
        assert!(linea.contains("se usará al próximo arranque"), "{linea}");
        assert!(avisos.is_empty(), "{avisos}");
    }

    /// La que la lista ya no da a esta versión y no se pudo borrar conserva su ficha: no se le
    /// anota otra serie que ella no tenía.
    #[test]
    fn la_ficha_de_la_que_no_se_pudo_retirar_no_se_renueva() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.7.0");
        let ruta = ruta_de_la_ficha(&herramientas.join("motor-b200"));
        let ficha = std::fs::read_to_string(&ruta).unwrap();
        let (_, avisos) = atender_borrando_con(
            &encargo(&config, "1.7.0").unwrap(),
            Ok(json_de_la_lista(&paquete())),
            &en_uso,
        );
        assert!(avisos.contains("no se pudo borrar"), "{avisos}");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), ficha);
    }

    /// Una descarga completa de la b200, bajada por la versión `programator`.
    fn poner_la_b200(herramientas: &Path, programator: &str) {
        let carpeta = herramientas.join("motor-b200");
        std::fs::create_dir_all(&carpeta).unwrap();
        std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), "b200").unwrap();
        let numero = NumeroDeCompilacion::desde_texto("b200").unwrap();
        let ficha =
            FichaDelMotor::nueva(numero, variante_del_sistema()).para_programator(programator);
        std::fs::write(ruta_de_la_ficha(&carpeta), ficha.componer()).unwrap();
    }

    /// Hace que la ficha de `carpeta` no se pueda escribir: su temporal es una carpeta con algo.
    fn no_dejar_escribir_la_ficha(carpeta: &Path) {
        let temporal = crate::ficheros::ruta_del_temporal(&ruta_de_la_ficha(carpeta));
        std::fs::create_dir_all(temporal.join("dentro")).unwrap();
    }

    fn en_uso(_: &Path) -> Resultado<()> {
        Err(Error::PuestaAlDiaDelMotor("en uso".into()))
    }

    /// Una descarga que la lista ya no da y que no se puede borrar: que se usará al próximo
    /// arranque se dice solo si es la que adoptará. En modo «avisar», rechazada, de otra variante,
    /// no más nueva que el motor de ahora o de otra serie no se adopta, y no se dice.
    #[test]
    fn la_que_no_se_puede_retirar_dice_que_se_usara_solo_si_es_verdad() {
        let sin_la_b200 = como_la_api(&texto_de_la_lista(&paquete(), "").replace("b200", "b90"));
        let retirar = |modo: &str, preparar: &dyn Fn(&Path)| {
            let (raiz, config) = instalacion(modo);
            let herramientas = raiz.path().join("herramientas");
            poner_la_b200(&herramientas, "1.6.0");
            preparar(&herramientas);
            let encargo = encargo(&config, "1.6.0").unwrap();
            let (_, avisos) = atender_borrando_con(&encargo, Ok(sin_la_b200.clone()), &en_uso);
            assert!(avisos.contains("no se pudo borrar"), "{avisos}");
            assert!(avisos.contains("en uso"), "{avisos}");
            avisos
        };
        let se_usara = "se usará al próximo arranque";
        assert!(retirar("automatico", &|_| {}).contains(se_usara));
        assert!(!retirar("avisar", &|_| {}).contains(se_usara));
        let rechazar = |herramientas: &Path| {
            let b200 = NumeroDeCompilacion::desde_texto("b200").unwrap();
            rechazadas::anotar(herramientas, b200).unwrap();
        };
        assert!(!retirar("automatico", &rechazar).contains(se_usara));
        assert!(!retirar("automatico", &|h| poner_la_b200(h, "1.5.0")).contains(se_usara));
        // Con otra más nueva que se adoptará, tampoco se dice de esta.
        let con_la_b300 = |herramientas: &Path| {
            let carpeta = herramientas.join("motor-b300");
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), "b300").unwrap();
            let b300 = NumeroDeCompilacion::desde_texto("b300").unwrap();
            let ficha =
                FichaDelMotor::nueva(b300, variante_del_sistema()).para_programator("1.6.0");
            std::fs::write(ruta_de_la_ficha(&carpeta), ficha.componer()).unwrap();
        };
        let avisos = retirar("automatico", &con_la_b300);
        let de = |numero: &str| {
            let suyo = format!("la compilación {numero} ");
            avisos.lines().find(|aviso| aviso.contains(&suyo)).unwrap()
        };
        assert!(de("b300").contains(se_usara), "{avisos}");
        assert!(!de("b200").contains(se_usara), "{avisos}");
    }

    /// Lo mismo con la que se queda para otra serie y cuya ficha no se puede cambiar.
    #[test]
    fn la_que_no_se_puede_apartar_dice_que_se_usara_solo_si_es_verdad() {
        for (modo, se_usara) in [("automatico", true), ("avisar", false)] {
            let (raiz, config) = instalacion(modo);
            let herramientas = raiz.path().join("herramientas");
            poner_la_b200(&herramientas, "1.6.0");
            let ruta = ruta_de_la_ficha(&herramientas.join("motor-b200"));
            let ficha = std::fs::read_to_string(&ruta).unwrap();
            let de_las_dos = FichaDelMotor::leer(&ficha)
                .unwrap()
                .elegida_tambien_para("1.7.0");
            std::fs::write(&ruta, de_las_dos.componer()).unwrap();
            no_dejar_escribir_la_ficha(&herramientas.join("motor-b200"));
            let (_, avisos) = atender_sin_bajar(
                &encargo(&config, "1.7.0").unwrap(),
                Ok(json_de_la_lista(&paquete())),
            );
            assert!(avisos.contains("no se pudo anotar"), "{avisos}");
            assert_eq!(
                avisos.contains("se usará al próximo arranque"),
                se_usara,
                "{modo}: {avisos}"
            );
        }
    }

    /// Elegir la ya descargada no baja nada: si falla, el aviso no habla de descargar, dice que no
    /// se usará al próximo arranque y cuál se usará entonces.
    #[test]
    fn elegir_la_descargada_que_falla_no_dice_que_fallo_la_descarga() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.6.0");
        no_dejar_escribir_la_ficha(&herramientas.join("motor-b200"));
        let lista = como_la_api(&texto_de_la_lista(
            &paquete(),
            "tambien_comprobada_con = [\"1.7.0\"]\n",
        ));
        let (linea, avisos) = atender_sin_bajar(&encargo(&config, "1.7.0").unwrap(), Ok(lista));
        assert!(linea.contains("ya está descargada"), "{linea}");
        assert!(!avisos.contains("No se pudo descargar"), "{avisos}");
        assert!(
            avisos.contains("b200") && avisos.contains("al próximo arranque no se usará"),
            "{avisos}"
        );
        assert!(avisos.contains("el motor de ahora sigue igual"), "{avisos}");
    }

    /// Si falla la bajada de una compilación más nueva y ya había otra descargada que adoptará el
    /// arranque, el aviso del fallo dice esa, que es la que se usará.
    #[test]
    fn una_descarga_fallida_dice_la_descargada_que_se_usara() {
        let (raiz, config) = instalacion("automatico");
        atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        let con_la_b300 = format!(
            "{}[[compilacion]]\nversion = \"b300\"\nfecha = \"2026-12-10\"\n\
             programator = \"1.6.0\"\narquitecturas = [\"llama\"]\n\
             pre_tokenizadores = [\"qwen2\"]\n[[compilacion.paquete]]\nvariante = \"{}\"\n\
             nombre = \"motor.zip\"\nsha256 = \"{}\"\nbytes = 3\n",
            texto_de_la_lista(&paquete(), ""),
            variante_del_sistema().nombre(),
            crate::ficheros::huella_sha256_de_bytes(b"b300"),
        );
        let (linea, avisos) = atender_sin_bajar(
            &encargo(&config, "1.6.0").unwrap(),
            Ok(como_la_api(&con_la_b300)),
        );
        assert!(
            linea.contains("b300") && linea.contains("se descarga"),
            "{linea}"
        );
        assert!(
            avisos.contains("No se pudo descargar la compilación b300"),
            "{avisos}"
        );
        assert!(avisos.contains("se usará la b200"), "{avisos}");
        assert!(raiz.path().join("herramientas/motor-b200").is_dir());
    }

    /// Con el turno de otro, el hilo no descarga ni borra nada, y la línea lo dice. Sin nada que
    /// tocar, el turno no hace falta.
    #[test]
    fn con_el_turno_de_otro_el_hilo_no_toca_nada() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        let de_otro = turno::tomar(&herramientas).unwrap();
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert_eq!(lineas.len(), 1, "{lineas:?}");
        assert!(lineas[0].contains("otro Programator"), "{lineas:?}");
        assert!(lineas[0].contains("b100"), "{lineas:?}");
        assert!(!lineas[0].contains("se descarga ahora"), "{lineas:?}");
        assert!(avisos.is_empty(), "{avisos:?}");
        assert!(!herramientas.join("motor-b200").exists());

        // Con una descargada que la lista ya no da, tampoco se borra.
        poner_la_b200(&herramientas, "1.6.0");
        let sin_la_b200 = como_la_api(&texto_de_la_lista(&paquete(), "").replace("b200", "b90"));
        let (lineas, _) = atender_con(&config, Ok(sin_la_b200.clone()), &paquete());
        assert!(lineas[0].contains("otro Programator"), "{lineas:?}");
        assert!(herramientas.join("motor-b200").is_dir());

        std::fs::remove_dir_all(herramientas.join("motor-b200")).unwrap();
        let (lineas, _) = atender_con(&config, Ok(sin_la_b200), &paquete());
        assert!(!lineas[0].contains("otro Programator"), "{lineas:?}");
        drop(de_otro);
        atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert!(herramientas.join("motor-b200").is_dir());
    }

    /// En modo «avisar» no hace falta tocar nada para decir que hay una más nueva: con el turno de
    /// otro se dice, y aparte lo que no se ha tocado.
    #[test]
    fn con_el_turno_de_otro_se_avisa_igual_de_la_nueva() {
        let (raiz, config) = instalacion("avisar");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.6.0");
        let _de_otro = turno::tomar(&herramientas).unwrap();
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert_eq!(lineas.len(), 1, "{lineas:?}");
        assert!(lineas[0].contains("más nueva, la b200"), "{lineas:?}");
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("otro Programator"), "{avisos:?}");
    }

    /// Lo que la lista ya no da se borra y se cuenta también cuando a la nueva se le acabaron las
    /// veces que se vuelve a bajar.
    #[test]
    fn la_retirada_se_cuenta_aunque_la_nueva_no_se_baje_mas() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        let [b200, b300] =
            ["b200", "b300"].map(|numero| NumeroDeCompilacion::desde_texto(numero).unwrap());
        for numero in [b200, b300] {
            let carpeta = carpeta_de_la_descarga(&herramientas, numero);
            std::fs::create_dir_all(&carpeta).unwrap();
            let ficha =
                FichaDelMotor::nueva(numero, variante_del_sistema()).para_programator("1.6.0");
            std::fs::write(ruta_de_la_ficha(&carpeta), ficha.componer()).unwrap();
            if numero == b300 {
                std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), "b300").unwrap();
            }
        }
        for _ in 0..crate::motor::puesta_al_dia::sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR {
            crate::motor::puesta_al_dia::sin_ejecutable::sumar(&herramientas, b200).unwrap();
        }
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        let la_suya = carpeta_de_la_descarga(&herramientas, b200);
        assert_eq!(
            lineas,
            [mensajes::descarga_que_no_se_repite(b200, &la_suya)]
        );
        assert_eq!(avisos, [mensajes::descarga_retirada(b300)]);
        assert!(!carpeta_de_la_descarga(&herramientas, b300).exists());
    }

    /// Mientras descarga, el hilo tiene el turno.
    #[test]
    fn mientras_descarga_el_hilo_tiene_el_turno() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        let ocupado = std::cell::Cell::new(false);
        let contenido = paquete();
        let fuente_de = |_: &str| -> Box<dyn Fuente> {
            ocupado.set(turno::tomar(&herramientas).is_err());
            Box::new(FuenteFija(contenido.clone()))
        };
        let externos = Herramientas {
            fuente_de: &fuente_de,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
            borrar: &borrar_la_descarga,
        };
        let (enviar, _recibir) = mpsc::channel();
        atender(
            &encargo(&config, "1.6.0").unwrap(),
            Ok(json_de_la_lista(&paquete())),
            &externos,
            &enviar,
            &|_| {},
        );
        assert!(ocupado.get());
        assert!(turno::tomar(&herramientas).is_ok());
    }

    /// Con un cambio del motor sin terminar, sus ficheros pueden estar en la carpeta de una
    /// descarga: el hilo no la toca.
    #[test]
    fn con_un_cambio_sin_terminar_el_hilo_no_toca_nada() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        poner_la_b200(&herramientas, "1.6.0");
        std::fs::write(herramientas.join(cambio::NOMBRE_DE_LA_MARCA), "").unwrap();
        let sin_la_b200 = como_la_api(&texto_de_la_lista(&paquete(), "").replace("b200", "b90"));
        let (lineas, avisos) = atender_con(&config, Ok(sin_la_b200), &paquete());
        assert!(lineas[0].contains("sin terminar"), "{lineas:?}");
        assert!(avisos.is_empty(), "{avisos:?}");
        assert!(herramientas.join("motor-b200").is_dir());
    }

    /// Si entre el arranque y el hilo otro Programator cambió el motor, cuenta el que hay.
    #[test]
    fn el_hilo_mira_el_motor_que_hay_entonces() {
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        let encargo = encargo(&config, "1.6.0").unwrap();
        poner_la_b200(&herramientas, "1.6.0");
        let b200 = NumeroDeCompilacion::desde_texto("b200").unwrap();
        let ficha = FichaDelMotor::nueva(b200, variante_del_sistema());
        std::fs::write(ruta_de_la_ficha(&herramientas), ficha.componer()).unwrap();
        let (linea, _) = atender_sin_bajar(&encargo, Ok(json_de_la_lista(&paquete())));
        assert!(linea.contains("Usas el motor b200"), "{linea}");
        assert!(linea.contains("no hay ninguna compilación"), "{linea}");
    }

    /// De la que la lista ya no da y no se pudo borrar no se dice que esté comprobada, aunque se
    /// vaya a usar.
    #[test]
    fn de_una_retirada_no_se_dice_que_este_comprobada() {
        let (raiz, config) = instalacion("automatico");
        poner_la_b200(&raiz.path().join("herramientas"), "1.6.0");
        let sin_la_b200 = como_la_api(&texto_de_la_lista(&paquete(), "").replace("b200", "b90"));
        let encargo = encargo(&config, "1.6.0").unwrap();
        let (linea, _) = atender_borrando_con(&encargo, Ok(sin_la_b200), &en_uso);
        assert!(
            linea.contains("b200") && linea.contains("se usará al próximo arranque"),
            "{linea}"
        );
        assert!(!linea.contains("comprobada"), "{linea}");
    }

    /// Las descargas a medias que no se van a seguir se borran y se dice: la rechazada, la que no es
    /// más nueva que el motor y la que ya no está en la lista. La que sí se puede seguir se queda, y
    /// todas si han cambiado hace poco. Si una no se puede borrar, se dice.
    #[test]
    fn las_que_quedaron_a_medias_y_no_se_siguen_se_borran() {
        fn dentro_de_un_dia() -> SystemTime {
            SystemTime::now() + Duration::from_secs(24 * 60 * 60)
        }
        let b = |texto| NumeroDeCompilacion::desde_texto(texto).unwrap();
        // Con la b200 y la b250 en la lista; la b250, rechazada.
        let lista = como_la_api(&format!(
            "{}{}",
            texto_de_la_lista(&paquete(), ""),
            texto_de_la_lista(&paquete(), "")
                .split_once("[[compilacion]]\nversion = \"b200\"")
                .map(|(_, resto)| format!("[[compilacion]]\nversion = \"b250\"{resto}"))
                .unwrap()
        ));
        let preparar = || {
            let (raiz, config) = instalacion("avisar");
            let herramientas = raiz.path().join("herramientas");
            for numero in ["b90", "b100", "b150", "b200", "b250"] {
                let carpeta = herramientas.join(format!("motor-{numero}"));
                std::fs::create_dir_all(&carpeta).unwrap();
                std::fs::write(carpeta.join("motor.zip.parcial"), "medio").unwrap();
            }
            rechazadas::anotar(&herramientas, b("b250")).unwrap();
            let encargo = encargo(&config, "1.6.0").unwrap();
            (raiz, herramientas, encargo)
        };
        let quedan = |herramientas: &Path| {
            ["b90", "b100", "b150", "b200", "b250"]
                .map(|numero| herramientas.join(format!("motor-{numero}")).exists())
        };
        let (_raiz, herramientas, encargo) = preparar();
        let (_, avisos) = atender_sin_bajar(&encargo, Ok(lista.clone()));
        assert!(avisos.is_empty(), "{avisos}");
        assert_eq!(quedan(&herramientas), [true; 5], "recientes");

        let luego = Encargo {
            reloj: dentro_de_un_dia,
            ..encargo
        };
        let (_, avisos) = atender_borrando_con(&luego, Ok(lista.clone()), &en_uso);
        assert_eq!(avisos.matches("en uso").count(), 4, "{avisos}");
        assert_eq!(quedan(&herramientas), [true; 5]);

        let (_, avisos) = atender_sin_bajar(&luego, Ok(lista));
        assert_eq!(quedan(&herramientas), [false, false, false, true, false]);
        for numero in ["b90", "b100", "b150", "b250"] {
            let dicho = mensajes::descarga_a_medias_borrada(b(numero));
            assert!(avisos.contains(&dicho), "{avisos}");
        }
    }

    /// El trabajo de verdad del hilo, con una lista que no lleva a bajar nada: al borrar la que
    /// quedó a medias quita la ficha la primera, y si no puede (aquí, porque es una carpeta), no
    /// borra nada más.
    #[test]
    fn el_hilo_de_verdad_borra_con_la_ficha_la_primera() {
        fn dentro_de_un_dia() -> SystemTime {
            SystemTime::now() + Duration::from_secs(24 * 60 * 60)
        }
        let (raiz, config) = instalacion("avisar");
        let carpeta = raiz.path().join("herramientas/motor-b150");
        std::fs::create_dir_all(ruta_de_la_ficha(&carpeta).join("dentro")).unwrap();
        std::fs::write(carpeta.join("ggml.dll"), "medio").unwrap();
        let encargo = Encargo {
            reloj: dentro_de_un_dia,
            ..encargo(&config, "1.6.0").unwrap()
        };
        let avisos = std::sync::Arc::new(Mutex::new(Vec::new()));
        let anota = avisos.clone();
        let (hacer, _linea) = trabajo(
            encargo,
            std::sync::Arc::new(move |texto: &dyn std::fmt::Display| {
                anota.lock().unwrap().push(texto.to_string());
            }),
        );
        hacer(&|| Ok(json_de_la_lista(&paquete())));
        let avisos = avisos.lock().unwrap();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("b150"), "{avisos:?}");
        assert!(carpeta.join("ggml.dll").is_file(), "{avisos:?}");
    }

    /// Lo que puede tardar una descarga en curso sale de la configuración.
    #[test]
    fn el_encargo_lleva_el_margen_de_una_descarga_en_curso() {
        let (_raiz, config) = instalacion("automatico");
        assert_eq!(
            encargo(&config, "1.6.0").unwrap().margen,
            margen_de_una_descarga_en_curso(&config)
        );
    }

    /// A la que le falta el `llama-server` se le dice al bajarla otra vez. Agotadas las veces, no se
    /// baja: la línea lo dice o, si hay otra descargada, dice esa y lo demás va en un aviso.
    #[test]
    fn la_que_pierde_el_motor_se_dice_y_deja_de_bajarse() {
        use crate::motor::puesta_al_dia::sin_ejecutable::{sumar, VECES_QUE_SE_VUELVE_A_BAJAR};
        let b200 = NumeroDeCompilacion::desde_texto("b200").unwrap();
        let (raiz, config) = instalacion("automatico");
        let herramientas = raiz.path().join("herramientas");
        let motor = herramientas
            .join("motor-b200")
            .join(nombre_del_motor_en_este_sistema());
        poner_la_b200(&herramientas, "1.6.0");
        std::fs::remove_file(&motor).unwrap();
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert!(lineas[0].contains("se descarga ahora"), "{lineas:?}");
        assert_eq!(
            avisos,
            [
                mensajes::descarga_sin_el_ejecutable(b200),
                mensajes::descarga_terminada(b200)
            ]
        );
        for _ in 1..VECES_QUE_SE_VUELVE_A_BAJAR {
            sumar(&herramientas, b200).unwrap();
        }
        std::fs::remove_file(&motor).unwrap();
        let no_mas = mensajes::descarga_que_no_se_repite(b200, motor.parent().unwrap());
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert_eq!(lineas, std::slice::from_ref(&no_mas));
        assert!(avisos.is_empty(), "{avisos:?}");
        assert!(!motor.exists());

        // Con la b150 descargada, que la lista también da, el arranque adoptará esa.
        poner_la_b200(&herramientas, "1.6.0");
        std::fs::remove_file(&motor).unwrap();
        let la_b150 = herramientas.join("motor-b150");
        std::fs::create_dir_all(&la_b150).unwrap();
        std::fs::write(la_b150.join(nombre_del_motor_en_este_sistema()), "b150").unwrap();
        let ficha = FichaDelMotor::nueva(
            NumeroDeCompilacion::desde_texto("b150").unwrap(),
            variante_del_sistema(),
        );
        let ficha = ficha.para_programator("1.6.0");
        std::fs::write(ruta_de_la_ficha(&la_b150), ficha.componer()).unwrap();
        let texto = texto_de_la_lista(&paquete(), "");
        let (_, la_b200) = texto
            .split_once("[[compilacion]]\nversion = \"b200\"")
            .unwrap();
        let con_las_dos = como_la_api(&format!(
            "{texto}[[compilacion]]\nversion = \"b150\"{la_b200}"
        ));
        let (lineas, avisos) = atender_con(&config, Ok(con_las_dos), &paquete());
        assert!(lineas[0].contains("la b150"), "{lineas:?}");
        assert_eq!(avisos, [no_mas]);
    }

    #[test]
    fn en_modo_avisar_solo_se_avisa() {
        let (raiz, config) = instalacion("avisar");
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert!(lineas[0].contains("b200"), "{lineas:?}");
        assert!(avisos.is_empty());
        assert!(!raiz.path().join("herramientas/motor-b200").exists());
    }

    /// Una descarga con la huella mala se cuenta y no deja nada que adoptar. Sin otra descargada,
    /// el aviso es el del fallo sin ninguna que se vaya a usar: el motor de ahora sigue igual.
    #[test]
    fn una_descarga_mala_se_cuenta_y_no_deja_nada() {
        let (raiz, config) = instalacion("automatico");
        let (_, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), b"otra cosa");
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        let (_, causa) = avisos[0].split_once("Causa: ").unwrap();
        let b200 = NumeroDeCompilacion::desde_texto("b200").unwrap();
        assert_eq!(
            avisos[0],
            mensajes::descarga_fallida(b200, None, &causa),
            "{avisos:?}"
        );
        assert!(descargas_pendientes(&raiz.path().join("herramientas")).is_empty());
    }

    #[test]
    fn sin_lista_se_dice_y_no_se_hace_nada() {
        let (raiz, config) = instalacion("automatico");
        let (lineas, avisos) = atender_con(
            &config,
            Err(FalloAlPedirLaLista::Otro("sin red".into())),
            &paquete(),
        );
        assert!(lineas[0].contains("sin red"), "{lineas:?}");
        assert!(avisos.is_empty());
        assert!(!raiz.path().join("herramientas/motor-b200").exists());
    }

    /// Visto antes de publicar la 1.6.0: sin la lista en el repositorio, GitHub contesta 404 y el
    /// arranque decía «No se pudo saber… Causa: fallo de red». Se dice que no está, sin alarmar.
    #[test]
    fn sin_la_lista_en_el_repositorio_se_dice_sin_alarmar() {
        let (raiz, config) = instalacion("automatico");
        let (lineas, avisos) = atender_con(&config, Err(FalloAlPedirLaLista::NoEsta), &paquete());
        assert_eq!(lineas.len(), 1, "{lineas:?}");
        assert!(lineas[0].contains("no tiene la lista"), "{lineas:?}");
        assert!(lineas[0].contains("No hace falta hacer nada"), "{lineas:?}");
        assert!(!lineas[0].contains("red"), "{lineas:?}");
        assert!(!lineas[0].contains("No se pudo"), "{lineas:?}");
        assert!(!lineas[0].starts_with("⚠️"), "{lineas:?}");
        assert!(avisos.is_empty());
        assert!(!raiz.path().join("herramientas/motor-b200").exists());
    }

    /// En modo «nunca» no hay encargo: el hilo no consulta nada.
    #[test]
    fn en_modo_nunca_no_hay_encargo() {
        let (_raiz, config) = instalacion("nunca");
        assert!(encargo(&config, "1.6.0").is_none());
        let (_raiz, config) = instalacion("automatico");
        assert!(encargo(&config, "1.6.0").is_some());
    }
}
