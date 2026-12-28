//! Pruebas del registro técnico en una sesión entera: qué se anota y, sobre todo, que no se cuela
//! nada del trabajo del usuario.

use super::pruebas::{carpeta_de_prueba, escribir_buzon, sembrar_registro_no_vacio};
use super::pruebas_motores::{MotorConEfecto, MotoresDeMentira};
use super::*;
use crate::motor::proceso::EstadoServidor;
use crate::motor::{Mensaje, Motor, MotorDoble, Rechazo, Respuesta, SolicitudHerramienta};
use crate::registro_tecnico::eventos::TipoDeRechazo;
use crate::registro_tecnico::{RegistroDeMentira, RegistroTecnico};
use std::path::Path;
use std::sync::Arc;

/// Lo que no puede aparecer nunca en el registro: el texto de un encargo, el nombre de un fichero
/// del proyecto, el de un buzón, una carpeta de trabajo y lo que responde el modelo.
const CENTINELAS: [&str; 5] = [
    "CENTINELA-ENCARGO-7f3a",
    "CENTINELA-FICHERO.py",
    "centinela-agente.md",
    "CENTINELA-RUTA",
    "CENTINELA-MODELO",
];

/// El encargo de un buzón del gestor de agentes que atienden las pruebas de este fichero.
const BUZON_CON_UN_ENCARGO: &str =
    "# Bandeja de Codex\n\nLATIDO: 2026-12-04 10:00:00\nPara Programator: haz algo\n";

/// Pasa una vez por el canal de `carpeta` con `motor` y devuelve lo que quedó en el registro
/// técnico, una línea por evento.
fn registro_de_una_pasada(carpeta: &Path, motor: Box<dyn Motor>) -> String {
    let mut motores = MotoresDeMentira {
        motor_a_medida: Some(motor),
        ..MotoresDeMentira::default()
    };
    let mentira = Arc::new(RegistroDeMentira::default());
    let registro: Arc<dyn RegistroTecnico> = mentira.clone();
    let limites = Limites::default();
    let verificacion = Verificacion::default();
    let ajustes = Ajustes {
        registro: &registro,
        ..Ajustes::con_limites(&limites, &verificacion, &crate::terminal::TerminalReal)
    };

    ejecutar_pasada_con_motores(
        carpeta,
        "Programator",
        &ajustes,
        &mut motores,
        &mut SinRevision,
    )
    .unwrap();

    mentira.lineas().join("\n")
}

/// La huella del encargo que cita la línea `estado:` de un bloque de fallo, si es una huella de
/// verdad: 16 cifras hexadecimales.
fn huella_del_bloque(texto: &str) -> Option<&str> {
    let estado = texto
        .lines()
        .find(|l| l.trim_start().starts_with("estado: encargo="))?;
    let huella = estado
        .trim_start()
        .trim_start_matches("estado: encargo=")
        .get(..16)?;
    huella
        .chars()
        .all(|c| c.is_ascii_hexdigit())
        .then_some(huella)
}

/// Un fallo del motor en una sesión deja en su bloque la huella del encargo, lo que ocupaba la
/// conversación al enviarla y la ventana de una conversación; un desbordamiento, las cifras del
/// motor.
#[test]
fn el_bloque_de_un_fallo_en_la_sesion_lleva_encargo_tokens_y_ventana() {
    let casos = [
        (
            crate::error::Error::MotorSinRespuesta("caído".to_string()),
            "tokens=1234 ventana=16384",
        ),
        (
            crate::error::Error::VentanaDesbordada {
                pedidos: Some(91_725),
                ventana: Some(32_768),
                motivo: "no cabe".to_string(),
            },
            "tokens=91725 ventana=32768",
        ),
    ];
    for (error, cifras) in casos {
        let (_temporal, carpeta) = carpeta_de_prueba();
        sembrar_registro_no_vacio(&carpeta);
        escribir_buzon(&carpeta, "codex.md", BUZON_CON_UN_ENCARGO);
        let motor = MotorDoble::con_fallos(vec![Err(error)])
            .con_salud_fija(EstadoServidor::NoDisponible)
            .con_cuenta(1234);

        let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

        let estado = texto
            .lines()
            .find(|l| l.trim_start().starts_with("estado: encargo="))
            .unwrap_or_else(|| panic!("falta el estado del bloque:\n{texto}"));
        assert!(huella_del_bloque(&texto).is_some(), "{texto}");
        assert!(estado.contains(cifras), "{texto}");
    }
}

/// Un encargo que no se envía por no caber deja su bloque
/// de fallo, con la huella, las cifras (tokens, ventana y lo que cabe) y una pista de qué probar,
/// y nada del encargo.
#[test]
fn un_encargo_que_no_cabe_deja_su_bloque_de_fallo_con_cifras_y_pista() {
    let (_temporal, carpeta) = carpeta_de_prueba();
    sembrar_registro_no_vacio(&carpeta);
    escribir_buzon(
        &carpeta,
        "centinela-agente.md",
        "# Bandeja de Codex\n\nLATIDO: 2026-12-04 10:00:00\n\
         Para Programator: CENTINELA-ENCARGO-7f3a\n",
    );
    let motor = MotorDoble::con_guion(Vec::new()).con_cuenta(118_869);

    let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

    assert!(
        texto.contains("FALLO en arnés: EncargoQueNoCabe"),
        "{texto}"
    );
    assert!(huella_del_bloque(&texto).is_some(), "{texto}");
    let estado = texto
        .lines()
        .find(|l| l.trim_start().starts_with("estado: encargo="))
        .unwrap_or_default();
    assert!(estado.contains("tokens=118869 ventana=16384"), "{texto}");
    // El motor acaba de contar los tokens, así que está
    // vivo; no hubo llamada para responder, así que no hay intento.
    assert!(estado.contains("motor_vivo=sí"), "{texto}");
    assert!(estado.contains("intento=-"), "{texto}");
    assert!(
        texto.contains("(ocupaba 118869 tokens, la ventana es 16384 y caben 12288"),
        "{texto}"
    );
    for pista in [
        "acortar el encargo",
        "leer_fichero",
        "subir contexto",
        "tope_novedades_porcentaje",
    ] {
        assert!(texto.contains(pista), "falta «{pista}»:\n{texto}");
    }
    for centinela in CENTINELAS {
        assert!(
            !texto.contains(centinela),
            "se coló «{centinela}»:\n{texto}"
        );
    }
}

/// Si el motor no cuenta los tokens y la ocupación sale de la
/// estimación por bytes, el bloque de fallo de lo que no cabe no sabe si el motor estaba vivo.
#[test]
fn un_encargo_que_no_cabe_por_la_estimacion_no_dice_si_el_motor_estaba_vivo() {
    let (_temporal, carpeta) = carpeta_de_prueba();
    sembrar_registro_no_vacio(&carpeta);
    let largo = "palabra ".repeat(40_000);
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("# Bandeja de Codex\n\nLATIDO: 2026-12-04 10:00:00\nPara Programator: {largo}\n"),
    );
    let motor = MotorDoble::con_guion(Vec::new());

    let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

    assert!(
        texto.contains("FALLO en arnés: EncargoQueNoCabe"),
        "{texto}"
    );
    let estado = texto
        .lines()
        .find(|l| l.trim_start().starts_with("estado: encargo="))
        .unwrap_or_default();
    assert!(estado.contains("motor_vivo=-"), "{texto}");
    assert!(estado.contains("intento=-"), "{texto}");
}

/// Una sesión con un encargo que entrega una propuesta y después pierde el motor deja sus
/// eventos, en orden, y ninguna de las cadenas centinela ni la ruta de la carpeta.
#[test]
fn el_registro_de_una_sesion_no_contiene_nada_del_trabajo() {
    let temporal = tempfile::tempdir().unwrap();
    let carpeta = temporal.path().join("CENTINELA-RUTA");
    std::fs::create_dir_all(carpeta.join(".gestor/canal")).unwrap();
    std::fs::write(carpeta.join("PROGRAMATOR.md"), "NORMAS DE LA CASA\n").unwrap();
    sembrar_registro_no_vacio(&carpeta);
    escribir_buzon(
        &carpeta,
        "centinela-agente.md",
        "# Bandeja de Codex\n\nLATIDO: 2026-12-04 10:00:00\n\
         Para Programator: CENTINELA-ENCARGO-7f3a, escribe CENTINELA-FICHERO.py\n",
    );
    let motor = MotorDoble::con_fallos(vec![
        Ok(Respuesta::Herramienta(SolicitudHerramienta {
            nombre: "escribir_propuesta".to_string(),
            argumentos: serde_json::json!({
                "nombre": "CENTINELA-FICHERO.py",
                "contenido": "print('CENTINELA-MODELO')",
            }),
        })),
        Err(crate::error::Error::MotorSinRespuesta(
            "CENTINELA-MODELO en CENTINELA-RUTA".to_string(),
        )),
    ])
    .con_salud_fija(EstadoServidor::NoDisponible);

    let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

    let propuesta = std::fs::read_to_string(
        carpeta.join(".gestor/candidatos/programator/CENTINELA-FICHERO.py"),
    )
    .unwrap();
    assert!(
        propuesta.contains("CENTINELA-MODELO"),
        "la sesión sí trabajó con los centinelas"
    );
    for centinela in CENTINELAS {
        assert!(
            !texto.contains(centinela),
            "se coló «{centinela}»:\n{texto}"
        );
    }
    let raiz = temporal.path().to_string_lossy();
    assert!(!texto.contains(raiz.as_ref()), "se coló la ruta:\n{texto}");

    let orden = [
        "encargo llegado",
        "encargo empezado",
        "ocupación",
        "herramienta escribir_propuesta: concedida",
        "FALLO en motor: MotorSinRespuesta",
        "encargo terminado",
    ];
    let mut desde = 0;
    for esperado in orden {
        let posicion = texto[desde..]
            .find(esperado)
            .unwrap_or_else(|| panic!("falta «{esperado}» tras lo anterior:\n{texto}"));
        desde += posicion;
    }
    assert!(
        texto[desde..].contains("estado=cerrado"),
        "lo abortado queda cerrado:\n{texto}"
    );
}

/// Un fallo al publicar el desenlace, que no para la sesión, deja su bloque con la huella del
/// encargo, y el encargo no se da por terminado.
#[test]
fn un_fallo_al_publicar_el_desenlace_deja_su_bloque() {
    let (_temporal, carpeta) = carpeta_de_prueba();
    sembrar_registro_no_vacio(&carpeta);
    escribir_buzon(&carpeta, "codex.md", BUZON_CON_UN_ENCARGO);
    // Mientras el modelo contesta, el buzón propio deja de poder escribirse: el desenlace no sale.
    let buzon = carpeta.join(".gestor/canal/programator.md");
    let motor = MotorConEfecto {
        doble: MotorDoble::con_guion(vec![Respuesta::Texto("Hecho.".to_string())]),
        llamadas: 0,
        en_la: 1,
        efecto: Some(Box::new(move || {
            let _ = std::fs::remove_file(&buzon);
            std::fs::create_dir_all(&buzon).unwrap();
        })),
    };

    let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

    assert!(texto.contains("FALLO en "), "falta el bloque:\n{texto}");
    assert!(huella_del_bloque(&texto).is_some(), "{texto}");
    assert!(!texto.contains("encargo terminado"), "{texto}");
}

/// El rechazo con que un `llama-server` contesta a la cuenta de tokens.
const RECHAZO_DE_LA_CUENTA: Rechazo = Rechazo {
    estado_http: 503,
    tipo: TipoDeRechazo::NoDisponible,
    pedidos: None,
    ventana: None,
};

/// Un motor cuyo servidor rechaza la cuenta de tokens, como `MotorLlama`: la cuenta deja su
/// rechazo y la respuesta siguiente lo borra.
struct MotorQueRechazaLaCuenta {
    doble: MotorDoble,
    cuenta_rechazada: bool,
}

impl Motor for MotorQueRechazaLaCuenta {
    fn responder(&mut self, conversacion: &[Mensaje]) -> crate::error::Resultado<Respuesta> {
        self.cuenta_rechazada = false;
        self.doble.responder(conversacion)
    }

    fn contar_tokens(
        &mut self,
        _conversacion: &[Mensaje],
        _: &crate::motor::Vigilancia,
    ) -> crate::error::Resultado<Option<u32>> {
        self.cuenta_rechazada = true;
        Err(crate::error::Error::MotorSinRespuesta(
            "la cuenta se rechazó".to_string(),
        ))
    }

    fn ultimo_rechazo(&self) -> Option<Rechazo> {
        self.cuenta_rechazada.then_some(RECHAZO_DE_LA_CUENTA)
    }
}

/// Si el motor rechaza la cuenta de tokens, el rechazo queda en el registro con su código y su
/// tipo, además de que se estima por bytes.
#[test]
fn un_rechazo_del_motor_al_contar_los_tokens_se_anota() {
    let (_temporal, carpeta) = carpeta_de_prueba();
    sembrar_registro_no_vacio(&carpeta);
    escribir_buzon(&carpeta, "codex.md", BUZON_CON_UN_ENCARGO);
    let motor = MotorQueRechazaLaCuenta {
        doble: MotorDoble::con_guion(vec![Respuesta::Texto("Hecho.".to_string())]),
        cuenta_rechazada: false,
    };

    let texto = registro_de_una_pasada(&carpeta, Box::new(motor));

    assert!(
        texto.contains("rechazo del motor: http=503 tipo=unavailable_error"),
        "{texto}"
    );
    assert!(
        texto.contains("el motor no pudo contar los tokens"),
        "{texto}"
    );
}
