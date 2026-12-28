//! La tabla de pistas: por cada variante de [`Error`], en qué parte de Programator pasó, su causa
//! más probable y qué mirar primero.
//!
//! Un registro que solo dice que algo falló no basta para arreglarlo: quien lo lee, a veces días
//! después y sin la terminal, necesita saber cómo se llegó al fallo y al menos un sitio por donde
//! empezar a investigar. El `match` de [`pista_de`] no tiene rama comodín: una variante nueva de
//! `Error` no compila hasta que tenga su fila.
//!
//! Los textos son fijos y no llevan nada del error: su texto puede traer rutas o contenido del
//! usuario. Las cifras técnicas que sí lleva una variante (los tokens de `VentanaDesbordada`) las
//! añade el bloque de fallo.

use super::eventos::Componente;
use crate::error::Error;

/// Una fila de la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pista {
    pub componente: Componente,
    /// El nombre de la variante de `Error`.
    pub variante: &'static str,
    /// La causa más probable.
    pub causa: &'static str,
    /// Qué mirar o qué probar primero: la clave del TOML, el módulo o la prueba manual.
    pub mirar: &'static str,
}

/// La fila de `error`.
pub fn pista_de(error: &Error) -> Pista {
    let (componente, variante, causa, mirar) = match error {
        Error::Lectura { .. } => (
            Componente::Canal,
            "Lectura",
            "un fichero no se pudo leer: no existe, está bloqueado por otro programa o no hay \
             permiso",
            "el código del sistema de este bloque (32: bloqueado; 2: no existe; 5: sin permiso) y \
             `src/ficheros.rs`",
        ),
        Error::Escritura { .. } => (
            Componente::Canal,
            "Escritura",
            "un fichero no se pudo escribir: sin permiso, disco lleno o bloqueado por otro programa",
            "el código del sistema de este bloque y el espacio libre del disco; `src/ficheros.rs`",
        ),
        Error::Configuracion(_) => (
            Componente::Configuracion,
            "Configuracion",
            "una clave de «programator.toml» tiene un valor o una sintaxis que no se aceptan",
            "«programator.exe --diagnostico» y `src/config.rs`",
        ),
        Error::ConfiguracionDeLaCarpeta(_) => (
            Componente::Configuracion,
            "ConfiguracionDeLaCarpeta",
            "la carpeta de trabajo configurada no existe o no es una carpeta",
            "la sección [carpeta] y `src/carpeta.rs`",
        ),
        Error::SinCarpetaElegida(_) => (
            Componente::Arranque,
            "SinCarpetaElegida",
            "se cerró la ventana de elegir carpeta sin elegir ninguna",
            "la sección [carpeta]; no es un defecto si se cerró a propósito",
        ),
        Error::ConfiguracionDelMotor(_) => (
            Componente::Configuracion,
            "ConfiguracionDelMotor",
            "el binario de llama-server o el modelo configurados no están o no arrancan, o el \
             puerto lo tiene otro",
            "la sección [motor] y `src/motor/proceso.rs`",
        ),
        Error::MotorQueNoEmpieza(_) => (
            Componente::Motor,
            "MotorQueNoEmpieza",
            "llama-server no llegó a empezar: fichero dañado o de otro equipo, o le falta una \
             biblioteca",
            "el código del sistema de este bloque; `src/plataforma/ejecutable_danado.rs`",
        ),
        Error::FueraDeAmbito(_) => (
            Componente::Herramienta,
            "FueraDeAmbito",
            "el modelo pidió una ruta fuera de la carpeta de trabajo y el confinamiento la denegó",
            "`src/arnes/confinamiento.rs`; no es un defecto si la ruta estaba fuera",
        ),
        Error::NombreNoValido { .. } => (
            Componente::Herramienta,
            "NombreNoValido",
            "el modelo pidió un nombre de fichero que Windows leería como otro y el confinamiento \
             lo denegó",
            "`src/plataforma/nombres.rs`; no es un defecto si el nombre era de esos",
        ),
        Error::MotorSinRespuesta(_) => (
            Componente::Motor,
            "MotorSinRespuesta",
            "llama-server no respondió o rechazó la petición: caído, sin memoria o cargando",
            "las líneas de llama-server de este registro justo antes, el código de salida del motor \
             y `src/motor/llama.rs`",
        ),
        Error::VentanaDesbordada { .. } => (
            Componente::Motor,
            "VentanaDesbordada",
            "la conversación no cabía en la ventana del motor",
            "las líneas «ocupación» y «novedades recortadas» de este registro; las claves \
             contexto, tope_novedades_porcentaje y reserva_para_la_respuesta de [motor]; \
             `src/arnes/novedades.rs` y la prueba manual U",
        ),
        Error::MotorCancelado(_) => (
            Componente::Motor,
            "MotorCancelado",
            "quien encargó canceló el encargo mientras el motor respondía",
            "no es un defecto; si no se pidió cancelar, `src/arnes/cancelacion.rs`",
        ),
        Error::MotorFueraDePlazo => (
            Componente::Motor,
            "MotorFueraDePlazo",
            "se acabó el tiempo máximo del encargo mientras el motor respondía",
            "no es un defecto; el tope es «tiempo_maximo_encargo_segundos» de `banco.toml`",
        ),
        Error::PodaInvalida(_) => (
            Componente::Canal,
            "PodaInvalida",
            "la propuesta de poda de un buzón no cuadra con el buzón",
            "`src/protocolo/poda.rs`",
        ),
        Error::GgufInvalido { .. } => (
            Componente::Motor,
            "GgufInvalido",
            "el fichero del modelo está dañado, incompleto o es de un formato que no se lee",
            "la prueba ignorada de `src/motor/gguf/mod.rs` contra el fichero y su tamaño",
        ),
        Error::Banco(_) => (
            Componente::Banco,
            "Banco",
            "una ficha o la configuración del banco de modelos no es válida",
            "`evaluacion/banco/encargos/README.md` y `src/banco/`",
        ),
        Error::Registro(_) => (
            Componente::Banco,
            "Registro",
            "el registro de modelos está roto o no se puede leer",
            "«--registro-anotar» lo rehace desde las tandas; `src/registro/`",
        ),
        Error::Aislamiento(_) => (
            Componente::Verificacion,
            "Aislamiento",
            "Windows no dejó aislar la comprobación local (integridad baja o Job Object)",
            "`src/aislamiento_windows.rs` y las pruebas de `tests/aislamiento_windows.rs` en un Windows de pruebas",
        ),
        Error::Revision(_) => (
            Componente::Revision,
            "Revision",
            "la revisión de modelos falló: Hugging Face no respondió o la sección [revision] no vale",
            "la sección [revision] y `src/revision/`",
        ),
        Error::ModeloQueElMotorNoCarga(_) => (
            Componente::Revision,
            "ModeloQueElMotorNoCarga",
            "un modelo que el motor instalado no carga no se descargó: su arquitectura o su \
             pre-tokenizador son más nuevos que el motor",
            "la columna «Motor» de la tabla de modelos y `src/revision/motor_del_equipo.rs`",
        ),
        Error::Pendientes(_) => (
            Componente::Arnes,
            "Pendientes",
            "la cola de encargos pendientes no se puede leer",
            "`src/arnes/pendientes.rs`; no borrar la cola sin mirarla",
        ),
        Error::RegistroDeEncargos(_) => (
            Componente::Arnes,
            "RegistroDeEncargos",
            "una ficha del registro de encargos no se puede leer",
            "`src/arnes/registro_de_encargos/`; apartar la ficha que falla",
        ),
        Error::RegistroDeEntregas(_) => (
            Componente::Arnes,
            "RegistroDeEntregas",
            "el registro de entregas no se puede leer",
            "`src/arnes/entregas/disco.rs`",
        ),
        Error::PuestaAlDiaDelMotor(_) => (
            Componente::Motor,
            "PuestaAlDiaDelMotor",
            "la puesta al día del motor no pudo traer la lista de compilaciones, descargar una, \
             adoptarla o volver a la anterior: sin red, sin espacio o un fichero del motor en uso",
            "la carpeta «herramientas», `[actualizaciones] motor` y `src/motor/puesta_al_dia/`",
        ),
        Error::MotorAMedias(_) => (
            Componente::Motor,
            "MotorAMedias",
            "un cambio del motor no se pudo terminar ni deshacer: un fichero en uso, o faltan \
             ficheros del motor en las dos carpetas",
            "la marca `motor-cambio.toml` de la carpeta «herramientas» y \
             `src/motor/puesta_al_dia/cambio.rs`",
        ),
    };
    Pista {
        componente,
        variante,
        causa,
        mirar,
    }
}

/// La fila de un encargo que no se envió al modelo porque su conversación no cabía en la ventana
/// dejando la reserva para la respuesta. No es una variante de `Error`: el encargo se cierra sin
/// consultar al motor. Las cifras del momento las añade el bloque de fallo. Lo que se propone es
/// lo mismo que dice la respuesta en el canal.
pub const PISTA_DEL_ENCARGO_QUE_NO_CABE: Pista = Pista {
    componente: Componente::Arnes,
    variante: "EncargoQueNoCabe",
    causa: "la conversación del encargo (normas, novedades del canal y encargo) no cabía en la \
            ventana dejando la reserva para la respuesta, y no se envió al modelo",
    mirar: "acortar el encargo, o pedir que lo largo se lea con leer_fichero en vez de copiarlo \
            en el canal; si hace falta, subir contexto o bajar tope_novedades_porcentaje en \
            [motor]; la línea «novedades recortadas» de este registro, `src/arnes/contexto.rs` y \
            la prueba manual V",
};

/// El código del sistema de un error de E/S, si lo trae: es lo único de él que se anota.
pub fn codigo_del_sistema(error: &Error) -> Option<i32> {
    match error {
        Error::Lectura { causa, .. } | Error::Escritura { causa, .. } => causa.raw_os_error(),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use std::path::PathBuf;

    /// Un error de cada variante. Si se añade una a `Error`, `pista_de` deja de compilar; esta
    /// lista es la que recorre la prueba.
    pub(crate) fn uno_de_cada() -> Vec<Error> {
        let io = || std::io::Error::from_raw_os_error(32);
        let ruta = || PathBuf::from("CENTINELA-RUTA/a.txt");
        let texto = || "CENTINELA-ENCARGO-7f3a".to_string();
        vec![
            Error::Lectura {
                ruta: ruta(),
                causa: io(),
            },
            Error::Escritura {
                ruta: ruta(),
                causa: io(),
            },
            Error::Configuracion(texto()),
            Error::ConfiguracionDeLaCarpeta(texto()),
            Error::SinCarpetaElegida(texto()),
            Error::ConfiguracionDelMotor(texto()),
            Error::FueraDeAmbito(ruta()),
            Error::MotorSinRespuesta(texto()),
            Error::VentanaDesbordada {
                pedidos: Some(91_725),
                ventana: Some(32_768),
                motivo: texto(),
            },
            Error::MotorCancelado(texto()),
            Error::PodaInvalida(texto()),
            Error::GgufInvalido {
                ruta: ruta(),
                causa: texto(),
                cortado: false,
            },
            Error::Banco(texto()),
            Error::Registro(texto()),
            Error::Aislamiento(texto()),
            Error::Revision(texto()),
            Error::ModeloQueElMotorNoCarga(texto()),
            Error::Pendientes(texto()),
            Error::RegistroDeEncargos(texto()),
            Error::RegistroDeEntregas(texto()),
            Error::PuestaAlDiaDelMotor(texto()),
            // Al final, para no mover el índice de las que la prueba toma por su posición.
            Error::MotorAMedias(texto()),
            Error::MotorQueNoEmpieza(texto()),
            Error::MotorFueraDePlazo,
            Error::NombreNoValido {
                ruta: ruta(),
                motivo: texto(),
            },
        ]
    }

    /// Toda variante tiene su fila, con causa y qué mirar, y ninguna repite nombre.
    #[test]
    fn toda_variante_de_error_tiene_su_pista() {
        let errores = uno_de_cada();
        let mut nombres: Vec<&str> = errores.iter().map(|e| pista_de(e).variante).collect();
        for error in &errores {
            let pista = pista_de(error);
            assert!(!pista.causa.is_empty(), "{error:?}");
            assert!(!pista.mirar.is_empty(), "{error:?}");
            assert!(
                format!("{error:?}").starts_with(pista.variante),
                "el nombre de la fila es el de la variante: {error:?}"
            );
        }
        nombres.sort_unstable();
        nombres.dedup();
        assert_eq!(nombres.len(), errores.len());
    }

    /// El desbordamiento de la ventana apunta a las claves que la reparten.
    #[test]
    fn el_desbordamiento_apunta_a_las_claves_de_la_ventana() {
        let pista = pista_de(&uno_de_cada()[8]);
        assert_eq!(pista.componente, Componente::Motor);
        assert!(
            pista.mirar.contains("tope_novedades_porcentaje"),
            "{pista:?}"
        );
    }

    /// Toda prueba manual que cita una pista existe en `docs/pruebas-manuales.md` con esa misma
    /// letra: una pista que remite a una prueba que no está manda a buscar algo que no existe.
    #[test]
    fn las_pruebas_manuales_que_cita_una_pista_existen() {
        let documento = include_str!("../../docs/pruebas-manuales.md");
        let mut miradas: Vec<&str> = uno_de_cada().iter().map(|e| pista_de(e).mirar).collect();
        miradas.push(PISTA_DEL_ENCARGO_QUE_NO_CABE.mirar);
        let prefijo = "prueba manual ";
        let mut citadas = 0;
        for mirar in miradas {
            for (inicio, _) in mirar.match_indices(prefijo) {
                let letra: String = mirar[inicio + prefijo.len()..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric())
                    .collect();
                assert!(
                    documento.contains(&format!("\nPrueba {letra} — ")),
                    "no existe la prueba manual {letra}: {mirar}"
                );
                citadas += 1;
            }
        }
        assert!(
            citadas >= 2,
            "las pistas de la ventana citan su prueba manual"
        );
    }

    #[test]
    fn de_un_error_de_e_s_solo_se_toma_el_codigo_del_sistema() {
        assert_eq!(codigo_del_sistema(&uno_de_cada()[0]), Some(32));
        assert_eq!(codigo_del_sistema(&uno_de_cada()[2]), None);
    }
}
