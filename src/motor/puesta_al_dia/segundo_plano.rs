//! Lo que hace la puesta al día del motor en el hilo del aviso de versión, sin retrasar el
//! arranque: lee la lista de compilaciones comprobadas que publica el repositorio, decide, manda la
//! línea de la terminal por un canal y, si toca, descarga la compilación nueva.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use super::adopcion::{descarga_pendiente, motor_del_equipo, MotorDelEquipo};
use super::descarga::{descargar_compilacion, desempaquetar_con_tar, Herramientas};
use super::lista_remota::{lista_de_la_respuesta, FalloAlPedirLaLista};
use super::{decidir, mensajes, rechazadas, MotorInstalado, QueHacer, Situacion};
use crate::aviso_de_version::{Registro, TrabajoEnElHilo};
use crate::config::{Config, ModoDelMotor};
use crate::motor::compilacion::{ListaDeCompatibles, Variante, VersionDeProgramator};
use crate::revision::descarga::{agente_de_descarga, espacio_libre, Fuente, FuenteHttp};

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
}

/// El encargo para el hilo; `None` con `[actualizaciones] motor = "nunca"`, sin motor configurado
/// o con una versión de Programator que no se entiende: entonces no se consulta nada.
pub fn encargo(config: &Config, programator: &'static str) -> Option<Encargo> {
    if config.actualizaciones.motor == ModoDelMotor::Nunca {
        return None;
    }
    VersionDeProgramator::desde_texto(programator)?;
    Some(Encargo {
        modo: config.actualizaciones.motor,
        programator,
        motor: motor_del_equipo(config)?,
        espera_de_la_descarga: Duration::from_secs(config.revision.tiempo_espera_segundos),
    })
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
        let externos = Herramientas {
            fuente_de: &fuente_de,
            desempaquetar: &desempaquetar_con_tar,
            espacio_libre: &espacio_libre,
        };
        atender(&encargo, pedir_la_lista(), &externos, &enviar, &*avisar);
    });
    (trabajo, recibir)
}

/// Con la respuesta de la lista, decide, manda la línea y descarga si toca.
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
    let rechazadas = herramientas.map(rechazadas::leer).unwrap_or_default();
    let situacion = Situacion {
        modo: encargo.modo,
        programator,
        instalado: &encargo.motor.instalado,
        variante_del_sistema: variante_del_sistema(),
        descargada: herramientas
            .and_then(descarga_pendiente)
            .map(|ficha| ficha.compilacion()),
        rechazadas: &rechazadas,
    };
    let que = decidir(&situacion, &lista);
    if let Some(linea) = mensajes::linea_de_la_lista(encargo.motor.instalado.compilacion(), &que) {
        let _ = enviar.send(linea);
    }
    let (QueHacer::Descargar { nueva }, Some(herramientas), MotorInstalado::DeProgramator(ficha)) =
        (que, herramientas, &encargo.motor.instalado)
    else {
        return;
    };
    let Some(compilacion) = lista.compilacion(nueva) else {
        return;
    };
    let hecho: Result<PathBuf, _> = descargar_compilacion(
        herramientas,
        compilacion,
        ficha.variante(),
        encargo.programator,
        externos,
    );
    match hecho {
        Ok(_) => avisar(&mensajes::descarga_terminada(nueva)),
        Err(fallo) => avisar(&mensajes::descarga_fallida(nueva, &fallo)),
    }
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

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::compilacion::NumeroDeCompilacion;
    use crate::motor::ficha::{ficha_junto_a, ruta_de_la_ficha, FichaDelMotor};
    use crate::motor::puesta_al_dia::descarga::nombre_del_motor_en_este_sistema;
    use crate::motor::puesta_al_dia::descarga::pruebas_apoyo::{
        desempaquetar_de_mentira, FuenteFija,
    };
    use crate::revision::pruebas_comunes::sobra_espacio;
    use std::sync::Mutex;

    /// Codifica en base64, para servir la lista como la API de contenidos.
    fn como_la_api(texto: &str) -> String {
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
    fn instalacion(modo: &str) -> (tempfile::TempDir, Config) {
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

    /// La lista con la b100 de fábrica y la b200, de la 1.6.0, cuyo paquete trae el motor.
    fn json_de_la_lista(contenido: &[u8]) -> String {
        let texto = format!(
            "fabrica = \"b100\"\n\
             [[compilacion]]\nversion = \"b100\"\nfecha = \"2026-09-16\"\nprogramator = \"1.5.0\"\n\
             arquitecturas = [\"llama\"]\n[[compilacion.paquete]]\nvariante = \"{v}\"\n\
             nombre = \"viejo.zip\"\nsha256 = \"{h}\"\nbytes = 1\n\
             [[compilacion]]\nversion = \"b200\"\nfecha = \"2026-12-01\"\nprogramator = \"1.6.0\"\n\
             arquitecturas = [\"llama\"]\n[[compilacion.paquete]]\nvariante = \"{v}\"\n\
             nombre = \"motor.zip\"\nsha256 = \"{h}\"\nbytes = {b}\n",
            v = variante_del_sistema().nombre(),
            h = crate::ficheros::huella_sha256_de_bytes(contenido),
            b = contenido.len(),
        );
        como_la_api(&texto)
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

    #[test]
    fn en_modo_avisar_solo_se_avisa() {
        let (raiz, config) = instalacion("avisar");
        let (lineas, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), &paquete());
        assert!(lineas[0].contains("b200"), "{lineas:?}");
        assert!(avisos.is_empty());
        assert!(!raiz.path().join("herramientas/motor-b200").exists());
    }

    /// Una descarga con la huella mala se cuenta y no deja nada que adoptar.
    #[test]
    fn una_descarga_mala_se_cuenta_y_no_deja_nada() {
        let (raiz, config) = instalacion("automatico");
        let (_, avisos) = atender_con(&config, Ok(json_de_la_lista(&paquete())), b"otra cosa");
        assert!(avisos[0].contains("No se pudo descargar"), "{avisos:?}");
        assert!(descarga_pendiente(&raiz.path().join("herramientas")).is_none());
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
