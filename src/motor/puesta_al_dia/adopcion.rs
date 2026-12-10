//! La adopción de una compilación descargada, al arrancar y antes de lanzar el motor, y la vuelta
//! atrás de `--motor-anterior`. Aquí se toca el disco: qué motor hay, qué hay descargado, mover
//! los ficheros del motor y anotar las rechazadas. Lo que decide si se adopta es
//! [`super::adoptar_al_arrancar`].
//!
//! El motor vive suelto en la carpeta de las herramientas (`llama-server` y sus bibliotecas), como
//! lo dejan los guiones de preparación. Cambiarlo es mover esos ficheros a `motor-anterior/` y
//! subir los de la compilación nueva; si un movimiento falla a medias (un fichero en uso), se
//! deshace lo movido y el motor queda como estaba.

use std::path::{Path, PathBuf};

use super::descarga::{
    carpeta_de_la_descarga, nombre_del_motor_en_este_sistema, PREFIJO_DE_LA_CARPETA,
};
use super::rechazadas::{self, NOMBRE_DE_LAS_RECHAZADAS};
use super::sin_arrancar::{self, NOMBRE_DE_LA_CUENTA};
use super::{adoptar_al_arrancar, mensajes, veredicto_de_la_adopcion, MotorInstalado, Veredicto};
use crate::config::Config;
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::aviso_al_autor::del_equipo;
use crate::motor::clave::ClaveDelMotor;
use crate::motor::compilacion::{NumeroDeCompilacion, VersionDeProgramator};
use crate::motor::comprobacion::sondas::SondasDelMotor;
use crate::motor::comprobacion::{self, CausaDelFallo, Comprobacion};
use crate::motor::ficha::{ficha_junto_a, FichaDelMotor};
use crate::motor::version_del_motor::compilacion_instalada;
use crate::registro_tecnico::eventos::{EventoTecnico, ResultadoDeLaPuestaAlDia};

/// La carpeta donde instalan el motor los guiones de preparación, junto a la configuración.
pub const CARPETA_DE_LAS_HERRAMIENTAS: &str = "herramientas";

/// Donde se guarda la compilación anterior al adoptar otra.
pub const CARPETA_DEL_MOTOR_ANTERIOR: &str = "motor-anterior";

/// Donde se apartan un momento los ficheros del motor al volver atrás.
const CARPETA_DEL_INTERCAMBIO: &str = "motor-intercambio";

/// Los ficheros sueltos de la carpeta de las herramientas que son de la instalación y no de un
/// motor: las rechazadas y la cuenta de las veces que la descarga no arrancó. No se mueven con él.
const FICHEROS_DE_LA_INSTALACION: [&str; 2] = [NOMBRE_DE_LAS_RECHAZADAS, NOMBRE_DE_LA_CUENTA];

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

/// El motor de `config`; `None` sin `[motor] binario`.
pub fn motor_del_equipo(config: &Config) -> Option<MotorDelEquipo> {
    let binario = config.ruta_del_motor()?.ruta;
    let herramientas = config.resolver(CARPETA_DE_LAS_HERRAMIENTAS);
    let en_las_herramientas = binario
        .parent()
        .is_some_and(|carpeta| misma_carpeta(carpeta, &herramientas));
    let ficha = en_las_herramientas
        .then(|| ficha_junto_a(&binario))
        .flatten();
    let instalado = match ficha {
        Some(ficha) => MotorInstalado::DeProgramator(ficha),
        None => MotorInstalado::AMano(compilacion_instalada(&binario)),
    };
    Some(MotorDelEquipo {
        binario,
        herramientas: en_las_herramientas.then_some(herramientas),
        instalado,
    })
}

/// Si dos rutas son la misma carpeta, también escritas de otra forma.
fn misma_carpeta(una: &Path, otra: &Path) -> bool {
    match (std::fs::canonicalize(una), std::fs::canonicalize(otra)) {
        (Ok(una), Ok(otra)) => una == otra,
        _ => una == otra,
    }
}

/// La compilación descargada y completa (con motor y ficha) más nueva que hay en la carpeta de
/// las herramientas.
pub fn descarga_pendiente(herramientas: &Path) -> Option<FichaDelMotor> {
    ficheros::entradas(herramientas)
        .ok()?
        .into_iter()
        .filter(|entrada| {
            entrada.is_dir()
                && entrada
                    .file_name()
                    .and_then(|nombre| nombre.to_str())
                    .and_then(|nombre| nombre.strip_prefix(PREFIJO_DE_LA_CARPETA))
                    .and_then(NumeroDeCompilacion::desde_texto)
                    .is_some()
        })
        .filter_map(|carpeta| {
            let motor = carpeta.join(nombre_del_motor_en_este_sistema());
            motor.is_file().then(|| ficha_junto_a(&motor)).flatten()
        })
        .max_by_key(FichaDelMotor::compilacion)
}

/// En qué quedó la adopción.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopcion {
    /// Pasó la comprobación: es el motor desde ahora y la anterior está en `motor-anterior/`.
    Adoptada {
        anterior: NumeroDeCompilacion,
        nueva: NumeroDeCompilacion,
    },
    /// No pasó por algo del motor, o no arrancó en
    /// [`super::VECES_SIN_ARRANCAR_PARA_RECHAZAR`] comprobaciones seguidas: sigue la anterior, la
    /// nueva se borra y se anota como rechazada. `enlace` es el aviso al autor, si se pudo
    /// componer.
    Rechazada {
        anterior: NumeroDeCompilacion,
        nueva: NumeroDeCompilacion,
        causa: CausaDelFallo,
        enlace: Option<String>,
    },
    /// No se pudo comprobar, o falló por algo del equipo (sin modelo, otro servidor en el puerto,
    /// la tarjeta ocupada): se deja para la próxima. Si no arrancó, se cuenta en
    /// [`sin_arrancar`].
    SinComprobar { nueva: NumeroDeCompilacion },
}

impl Adopcion {
    /// La línea de la terminal.
    pub fn mensaje(&self) -> String {
        match self {
            Adopcion::Adoptada { anterior, nueva } => mensajes::adoptada(*anterior, *nueva),
            Adopcion::Rechazada {
                anterior,
                nueva,
                causa,
                enlace,
            } => mensajes::rechazada(*anterior, *nueva, *causa, enlace.as_deref()),
            Adopcion::SinComprobar { nueva } => mensajes::sin_comprobar(*nueva),
        }
    }

    /// El suceso del registro técnico, si cambió algo: solo las dos compilaciones y el resultado.
    pub fn evento(&self) -> Option<EventoTecnico> {
        let (anterior, nueva, resultado) = match *self {
            Adopcion::Adoptada { anterior, nueva } => {
                (anterior, nueva, ResultadoDeLaPuestaAlDia::Adoptada)
            }
            Adopcion::Rechazada {
                anterior, nueva, ..
            } => (anterior, nueva, ResultadoDeLaPuestaAlDia::Rechazada),
            Adopcion::SinComprobar { .. } => return None,
        };
        Some(EventoTecnico::MotorPuestoAlDia {
            anterior: Some(anterior),
            nueva,
            resultado,
        })
    }
}

/// El fichero del modelo de la persona, si está configurado y existe: sin él no se puede
/// comprobar una compilación.
fn modelo_del_equipo(config: &Config) -> Option<PathBuf> {
    let modelo = config.resolver(config.motor.modelo.as_deref()?);
    modelo.is_file().then_some(modelo)
}

/// La comprobación del motor `binario` con la configuración y el modelo de la persona, con las
/// mismas opciones y conversaciones que `--comprobar-motor`; `None` si no se puede ni empezar
/// (sin modelo o sin clave del motor).
pub fn comprobar_con_la_configuracion(config: &Config, binario: &Path) -> Option<Comprobacion> {
    let modelo = modelo_del_equipo(config)?;
    let mut motor = config.motor.clone();
    motor.paralelo = comprobacion::CONVERSACIONES_DE_LA_COMPROBACION;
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
/// empieza, porque tarda. `Ok(None)` si no había nada que adoptar.
pub fn adoptar_si_toca(
    config: &Config,
    programator: VersionDeProgramator,
    tarjeta: Option<&str>,
    comprobar: &mut dyn FnMut(&Path) -> Option<Comprobacion>,
    avisar: &mut dyn FnMut(String),
) -> Resultado<Option<Adopcion>> {
    let Some(motor) = motor_del_equipo(config) else {
        return Ok(None);
    };
    let Some(herramientas) = motor.herramientas.as_deref() else {
        return Ok(None);
    };
    let MotorInstalado::DeProgramator(ficha) = &motor.instalado else {
        return Ok(None);
    };
    let anterior = ficha.compilacion();
    let descargada = descarga_pendiente(herramientas);
    let Some(nueva) = adoptar_al_arrancar(
        config.actualizaciones.motor,
        programator,
        &motor.instalado,
        descargada.as_ref(),
        &rechazadas::leer(herramientas),
    ) else {
        return Ok(None);
    };
    // Sin el modelo no hay comprobación que valga: no se lanza nada y se deja para la próxima.
    if modelo_del_equipo(config).is_none() {
        return Ok(Some(Adopcion::SinComprobar { nueva }));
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
    sin_arrancar::guardar(herramientas, decision.sin_arrancar)?;
    match decision.veredicto {
        Veredicto::SinComprobar => Ok(Some(Adopcion::SinComprobar { nueva })),
        Veredicto::Rechazar(causa) => {
            // El enlace se compone antes de borrar la carpeta: lee la ficha de la compilación.
            let enlace = del_equipo::enlace_del_equipo(
                &config.actualizaciones.repositorio,
                Some(binario_nuevo.as_path()),
                tarjeta,
                causa,
                comprobacion.as_ref(),
            );
            rechazadas::anotar(herramientas, nueva)?;
            ficheros::borrar_si_existe(&carpeta_nueva)?;
            Ok(Some(Adopcion::Rechazada {
                anterior,
                nueva,
                causa,
                enlace,
            }))
        }
        Veredicto::Adoptar => {
            cambiar_el_motor(herramientas, &carpeta_nueva)?;
            Ok(Some(Adopcion::Adoptada { anterior, nueva }))
        }
    }
}

/// Guarda el motor de `herramientas` en `motor-anterior/` (sustituyendo el que hubiera) y sube el
/// de `carpeta_nueva`. Si algo falla, el motor queda como estaba.
fn cambiar_el_motor(herramientas: &Path, carpeta_nueva: &Path) -> Resultado<()> {
    let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
    ficheros::borrar_si_existe(&anterior)?;
    ficheros::crear_carpeta(&anterior)?;
    mover_ficheros(herramientas, &anterior)?;
    if let Err(fallo) = mover_ficheros(carpeta_nueva, herramientas) {
        mover_ficheros(&anterior, herramientas)?;
        return Err(fallo);
    }
    ficheros::borrar_si_existe(carpeta_nueva)
}

/// `--motor-anterior`: vuelve a la compilación guardada en `motor-anterior/`, guarda la de ahora
/// en su lugar y la anota como rechazada, para que la puesta al día no la vuelva a poner. Devuelve
/// de qué compilación a cuál se volvió.
///
/// Errores: [`Error::PuestaAlDiaDelMotor`] si el motor no lo instaló Programator, si no hay
/// compilación anterior o si un fichero no se puede mover (y entonces nada cambia).
pub fn volver_al_anterior(
    config: &Config,
) -> Resultado<(NumeroDeCompilacion, NumeroDeCompilacion)> {
    let motor = motor_del_equipo(config);
    let (herramientas, actual) = match motor {
        Some(MotorDelEquipo {
            herramientas: Some(herramientas),
            instalado: MotorInstalado::DeProgramator(ficha),
            ..
        }) => (herramientas, ficha.compilacion()),
        _ => return Err(Error::PuestaAlDiaDelMotor(mensajes::motor_puesto_a_mano())),
    };
    let anterior = herramientas.join(CARPETA_DEL_MOTOR_ANTERIOR);
    let Some(ficha_anterior) = ficha_junto_a(&anterior.join(nombre_del_motor_en_este_sistema()))
    else {
        return Err(Error::PuestaAlDiaDelMotor(mensajes::sin_motor_anterior(
            &anterior,
        )));
    };
    let intercambio = herramientas.join(CARPETA_DEL_INTERCAMBIO);
    ficheros::borrar_si_existe(&intercambio)?;
    ficheros::crear_carpeta(&intercambio)?;
    mover_ficheros(&herramientas, &intercambio)?;
    if let Err(fallo) = mover_ficheros(&anterior, &herramientas) {
        mover_ficheros(&intercambio, &herramientas)?;
        return Err(fallo);
    }
    ficheros::borrar_si_existe(&anterior)?;
    ficheros::renombrar(&intercambio, &anterior)?;
    // La que vuelve a estar en uso no puede seguir rechazada: si no, dos vueltas seguidas
    // dejarían rechazadas las dos.
    rechazadas::quitar(&herramientas, ficha_anterior.compilacion())?;
    rechazadas::anotar(&herramientas, actual)?;
    Ok((actual, ficha_anterior.compilacion()))
}

/// Mueve los ficheros sueltos de `origen` a `destino`, salvo los de la instalación
/// ([`FICHEROS_DE_LA_INSTALACION`]), que son de la carpeta y no del motor. Las subcarpetas se
/// quedan. Si uno no se puede mover, devuelve a `origen` los ya movidos y da el error.
fn mover_ficheros(origen: &Path, destino: &Path) -> Resultado<()> {
    let mut movidos: Vec<(PathBuf, PathBuf)> = Vec::new();
    // En orden, para que lo que se mueve y lo que se deshace no dependa del sistema de ficheros.
    let mut entradas = ficheros::entradas(origen)?;
    entradas.sort();
    for entrada in entradas {
        let Some(nombre) = entrada.file_name() else {
            continue;
        };
        if !entrada.is_file()
            || FICHEROS_DE_LA_INSTALACION
                .iter()
                .any(|propio| nombre == *propio)
        {
            continue;
        }
        let nueva = destino.join(nombre);
        if let Err(fallo) = ficheros::renombrar(&entrada, &nueva) {
            for (de, a) in movidos.iter().rev() {
                // Deshacer es lo mejor que se puede hacer: si también falla, queda el primer
                // error, que es el que explica qué pasó.
                let _ = ficheros::renombrar(a, de);
            }
            return Err(fallo);
        }
        movidos.push((entrada, nueva));
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::config::ModoDelMotor;
    use crate::motor::compilacion::Variante;
    use crate::motor::comprobacion::{Estado, Punto};
    use crate::motor::ficha::ruta_de_la_ficha;

    const VARIANTE: Variante = Variante::LinuxCuda128X64;

    /// La tarjeta que se pasa a la adopción, para el aviso al autor.
    const TARJETA: &str = "NVIDIA GeForce RTX 3060";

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
        let motor = motor_del_equipo(&config).unwrap();
        assert!(motor.herramientas.is_some());
        assert_eq!(motor.instalado.compilacion(), Some(b("b100")), "{motor:?}");
        assert!(matches!(motor.instalado, MotorInstalado::DeProgramator(_)));
        let descargada = descarga_pendiente(motor.herramientas.as_deref().unwrap()).unwrap();
        assert_eq!(descargada.compilacion(), b("b200"));
        // Con dos descargadas, la pendiente es la más nueva.
        let herramientas = motor.herramientas.as_deref().unwrap();
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        assert_eq!(
            descarga_pendiente(herramientas).map(|ficha| ficha.compilacion()),
            Some(b("b300"))
        );
        // Solo cuentan las carpetas motor-bNNNNN: la anterior, aunque tenga un motor con su
        // ficha, no es una descarga.
        for carpeta in [CARPETA_DEL_MOTOR_ANTERIOR, "motor-b", "motor-xyz"] {
            poner_motor(&herramientas.join(carpeta), "b900", Some("1.6.0"));
        }
        assert_eq!(
            descarga_pendiente(herramientas).map(|ficha| ficha.compilacion()),
            Some(b("b300"))
        );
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
            motor_del_equipo(&config).unwrap().instalado.compilacion(),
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
            assert_eq!(adopcion, Some(Adopcion::SinComprobar { nueva: b("b200") }));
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
            assert_eq!(adopcion, Some(Adopcion::SinComprobar { nueva: b("b200") }));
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
        assert_eq!(adopcion, Some(Adopcion::SinComprobar { nueva: b("b200") }));
        assert_eq!(sin_arrancar::leer(&herramientas), cuenta("b200", 2));

        // Llega la b300: su primer NoArranca es el primero.
        poner_motor(&herramientas.join("motor-b300"), "b300", Some("1.6.0"));
        let (adopcion, _) = adoptar(&config, falla(CausaDelFallo::NoArranca));
        assert_eq!(adopcion, Some(Adopcion::SinComprobar { nueva: b("b300") }));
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

    /// Los ficheros se mueven en el orden de sus nombres, sea cual sea el del sistema de ficheros:
    /// con varios que chocan, el error es siempre el del primero por nombre, y no queda nada a
    /// medias. Los ficheros se crean desordenados para que ni el orden de creación ni su inverso
    /// coincidan con el de los nombres.
    #[test]
    fn los_ficheros_se_mueven_en_el_orden_de_sus_nombres() {
        let carpeta = tempfile::tempdir().unwrap();
        let origen = carpeta.path().join("origen");
        let destino = carpeta.path().join("destino");
        std::fs::create_dir_all(&origen).unwrap();
        std::fs::create_dir_all(&destino).unwrap();
        let nombres = [
            "f-choca", "c-choca", "j-choca", "a-choca", "h-choca", "d-choca", "i-choca", "b-choca",
            "g-choca", "e-choca",
        ];
        for nombre in nombres {
            std::fs::write(origen.join(nombre), nombre).unwrap();
            std::fs::create_dir_all(destino.join(nombre).join("dentro")).unwrap();
        }
        let fallo = mover_ficheros(&origen, &destino).unwrap_err();
        let Error::Escritura { ruta, .. } = &fallo else {
            panic!("{fallo:?}");
        };
        assert_eq!(ruta, &destino.join("a-choca"), "{fallo}");
        for nombre in nombres {
            assert_eq!(
                std::fs::read_to_string(origen.join(nombre)).unwrap(),
                nombre
            );
        }
    }

    /// Sin el fichero del modelo no se lanza la comprobación y la compilación queda pendiente.
    #[test]
    fn sin_el_modelo_no_se_comprueba_ni_se_rechaza() {
        let (raiz, config) = instalacion("automatico");
        std::fs::remove_file(raiz.path().join("m.gguf")).unwrap();
        let (adopcion, comprobados) = adoptar(&config, falla(CausaDelFallo::OpcionRechazada));
        assert_eq!(adopcion, Some(Adopcion::SinComprobar { nueva: b("b200") }));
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
        let motor = motor_del_equipo(&config).unwrap();
        assert_eq!(motor.herramientas, None);
        assert!(matches!(motor.instalado, MotorInstalado::AMano(_)));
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
        assert_eq!(Adopcion::SinComprobar { nueva: b("b200") }.evento(), None);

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
