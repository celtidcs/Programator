//! El registro de la conversación: lo que el arnés le dice al modelo y lo que el modelo contesta.
//!
//! **Por qué existe.** Cuando un modelo se atasca, por ejemplo reescribiendo el mismo fichero una
//! y otra vez sin llamar nunca a `publicar`, en disco solo quedan sus versiones y el aborto. Lo
//! que el arnés le contestó en cada vuelta es lo que explica la causa, y sin este registro no lo
//! guardaría nadie.
//!
//! Va desactivado por defecto (`[agente] registro_de_conversacion`): la conversación lleva el
//! contenido de los ficheros del proyecto anfitrión y no tiene por qué quedarse en disco.
//!
//! **Nunca tumba un encargo.** Si no se puede escribir, se avisa una vez por la terminal y el
//! encargo sigue como si el registro no existiera.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::error::Resultado;
use crate::motor::{
    proceso::EstadoServidor, Consumo, Mensaje, Motor, Papel, Respuesta, Vigilancia,
};
use crate::terminal::Terminal;

/// Un motor que deja por escrito cada vuelta de la conversación antes de devolverla.
pub struct MotorRegistrado<'a> {
    interno: &'a mut dyn Motor,
    /// La carpeta de trabajo, dentro de la que va `fichero`: ningún tramo entre las dos se sigue
    /// si es un enlace.
    raiz: PathBuf,
    fichero: PathBuf,
    /// Por dónde se avisa, una vez, si no se puede escribir.
    terminal: &'a dyn Terminal,
    /// Cuántos mensajes de la conversación están ya en el fichero: en cada vuelta solo se
    /// escriben los nuevos, para no repetir las normas y el encargo en cada línea.
    escritos: usize,
    vuelta: u32,
    avisado: bool,
}

impl<'a> MotorRegistrado<'a> {
    pub fn nuevo(
        interno: &'a mut dyn Motor,
        (raiz, fichero): (PathBuf, PathBuf),
        terminal: &'a dyn Terminal,
    ) -> Self {
        Self {
            interno,
            raiz,
            fichero,
            terminal,
            escritos: 0,
            vuelta: 0,
            avisado: false,
        }
    }

    fn anotar(&mut self, lineas: &[Value]) {
        if let Err(e) = anadir_lineas(&self.raiz, &self.fichero, lineas) {
            if !self.avisado {
                self.terminal
                    .avisar(&aviso_fallo_al_anotar(&self.fichero, &e));
                self.avisado = true;
            }
        }
    }
}

impl Motor for MotorRegistrado<'_> {
    fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
        self.responder_vigilando(conversacion, &Vigilancia::ninguna())
    }

    fn responder_vigilando(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Respuesta> {
        let respuesta = self.interno.responder_vigilando(conversacion, vigilancia);
        self.vuelta += 1;
        let lineas = lineas_de_la_vuelta(self.vuelta, conversacion, self.escritos, &respuesta);
        self.anotar(&lineas);
        self.escritos = conversacion.len();
        respuesta
    }

    fn comprobar_salud(&mut self) -> EstadoServidor {
        self.interno.comprobar_salud()
    }

    fn sigue_escuchando(&mut self) -> bool {
        self.interno.sigue_escuchando()
    }

    fn ocupado(&mut self) -> bool {
        self.interno.ocupado()
    }

    fn ultimo_consumo(&self) -> Option<Consumo> {
        self.interno.ultimo_consumo()
    }

    fn ultimo_rechazo(&self) -> Option<crate::motor::Rechazo> {
        self.interno.ultimo_rechazo()
    }

    fn contar_tokens(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Option<u32>> {
        self.interno.contar_tokens(conversacion, vigilancia)
    }
}

/// Las líneas de una vuelta: los mensajes que no estaban en el fichero y la respuesta del modelo.
///
/// Si la conversación es más corta que lo ya escrito —no debería pasar, el ciclo solo añade— se
/// escribe entera, para que el registro no se salte nada en silencio.
pub fn lineas_de_la_vuelta(
    vuelta: u32,
    conversacion: &[Mensaje],
    escritos: usize,
    respuesta: &Resultado<Respuesta>,
) -> Vec<Value> {
    let desde = if escritos <= conversacion.len() {
        escritos
    } else {
        0
    };
    let mut lineas: Vec<Value> = conversacion[desde..]
        .iter()
        .map(|m| {
            let mut linea = json!({"vuelta": vuelta, "papel": nombre_del_papel(m.papel), "contenido": m.contenido});
            if let Some(llamada) = &m.llamada {
                linea["llamada"] = json!({"id": llamada.id, "nombre": llamada.nombre, "argumentos": llamada.argumentos});
            }
            linea
        })
        .collect();
    lineas.push(match respuesta {
        Ok(Respuesta::Texto(texto)) => {
            json!({"vuelta": vuelta, "papel": "respuesta", "texto": texto})
        }
        Ok(Respuesta::Cortada(texto)) => {
            json!({"vuelta": vuelta, "papel": "respuesta", "texto": texto, "cortada": true})
        }
        Ok(Respuesta::Herramienta(s)) => json!({
            "vuelta": vuelta,
            "papel": "respuesta",
            "herramienta": s.nombre,
            "argumentos": s.argumentos,
        }),
        Err(e) => json!({"vuelta": vuelta, "papel": "respuesta", "error": e.to_string()}),
    });
    lineas
}

fn nombre_del_papel(papel: Papel) -> &'static str {
    match papel {
        Papel::Sistema => "sistema",
        Papel::Usuario => "usuario",
        Papel::Modelo => "modelo",
        Papel::Herramienta => "herramienta",
    }
}

/// El aviso, una sola vez por encargo, de que el registro de la conversación no se pudo escribir.
fn aviso_fallo_al_anotar(fichero: &std::path::Path, fallo: &std::io::Error) -> String {
    format!(
        "⚠️ No se pudo escribir el registro de la conversación en «{}»: {fallo}. \
         El encargo sigue igual; solo falta el registro. Si no lo necesitas, desactiva \
         «registro_de_conversacion» en la sección [agente] del TOML.",
        fichero.display()
    )
}

fn anadir_lineas(
    raiz: &std::path::Path,
    fichero: &std::path::Path,
    lineas: &[Value],
) -> std::io::Result<()> {
    let mut abierto =
        crate::ficheros::abrir_registro(raiz, fichero, crate::ficheros::ModoDelRegistro::Anadir)?;
    for linea in lineas {
        writeln!(abierto, "{linea}")?;
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::{MotorDoble, SolicitudHerramienta};
    use crate::terminal::TerminalDeMentira;

    /// Un enlace en la ruta del registro de la conversación no se sigue: al fichero del otro lado
    /// no se le añade nada.
    #[test]
    fn la_conversacion_no_se_escribe_en_el_fichero_al_que_apunta_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let victima = carpeta.path().join("victima.txt");
        std::fs::write(&victima, "DEL USUARIO").unwrap();
        let ruta = carpeta.path().join("conversacion.jsonl");
        crate::ficheros::para_pruebas::enlazar_fichero(&victima, &ruta);

        anadir_lineas(carpeta.path(), &ruta, &[Value::from("linea")]).unwrap();

        assert_eq!(std::fs::read_to_string(&victima).unwrap(), "DEL USUARIO");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap().trim(), "\"linea\"");
    }

    fn mensaje(papel: Papel, contenido: &str) -> Mensaje {
        Mensaje::nuevo(papel, contenido)
    }

    #[test]
    fn la_primera_vuelta_escribe_toda_la_conversacion_y_la_respuesta() {
        let conversacion = [
            mensaje(Papel::Sistema, "normas"),
            mensaje(Papel::Usuario, "encargo"),
        ];
        let lineas =
            lineas_de_la_vuelta(1, &conversacion, 0, &Ok(Respuesta::Texto("hecho".into())));
        assert_eq!(lineas.len(), 3);
        assert_eq!(lineas[0]["papel"], "sistema");
        assert_eq!(lineas[1]["contenido"], "encargo");
        assert_eq!(lineas[2]["texto"], "hecho");
    }

    #[test]
    fn las_vueltas_siguientes_solo_escriben_lo_nuevo() {
        let conversacion = [
            mensaje(Papel::Sistema, "normas"),
            mensaje(Papel::Usuario, "encargo"),
            mensaje(Papel::Modelo, "[solicito escribir_propuesta]"),
            mensaje(Papel::Usuario, "Resultado de «escribir_propuesta»"),
        ];
        let respuesta = Ok(Respuesta::Herramienta(SolicitudHerramienta {
            nombre: "publicar".into(),
            argumentos: json!({"texto": "listo"}),
        }));
        let lineas = lineas_de_la_vuelta(2, &conversacion, 2, &respuesta);
        assert_eq!(lineas.len(), 3);
        assert_eq!(lineas[0]["papel"], "modelo");
        assert_eq!(lineas[2]["herramienta"], "publicar");
        assert_eq!(lineas[2]["argumentos"]["texto"], "listo");
        assert!(lineas.iter().all(|l| l["vuelta"] == 2));
    }

    #[test]
    fn una_respuesta_cortada_queda_marcada_en_la_conversacion() {
        let conversacion = [mensaje(Papel::Usuario, "encargo")];
        let lineas = lineas_de_la_vuelta(1, &conversacion, 0, &Ok(Respuesta::Cortada("".into())));
        assert_eq!(lineas[1]["texto"], "");
        assert_eq!(lineas[1]["cortada"], true);
    }

    #[test]
    fn una_conversacion_mas_corta_que_lo_escrito_se_escribe_entera() {
        let conversacion = [mensaje(Papel::Usuario, "encargo")];
        let lineas = lineas_de_la_vuelta(3, &conversacion, 5, &Ok(Respuesta::Texto("x".into())));
        assert_eq!(lineas.len(), 2);
    }

    #[test]
    fn el_motor_registrado_deja_una_linea_por_mensaje_y_respuesta() {
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("sub").join("conversacion.jsonl");
        let mut doble = MotorDoble::con_guion(vec![
            Respuesta::Texto("primera".into()),
            Respuesta::Texto("segunda".into()),
        ]);
        let terminal = TerminalDeMentira::default();
        let mut registrado = MotorRegistrado::nuevo(
            &mut doble,
            (carpeta.path().to_path_buf(), fichero.clone()),
            &terminal,
        );
        let mut conversacion = vec![mensaje(Papel::Usuario, "encargo")];
        registrado.responder(&conversacion).unwrap();
        conversacion.push(mensaje(Papel::Modelo, "primera"));
        conversacion.push(mensaje(Papel::Usuario, "sigue"));
        registrado.responder(&conversacion).unwrap();

        let texto = std::fs::read_to_string(&fichero).unwrap();
        let lineas: Vec<Value> = texto
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        // Vuelta 1: encargo + respuesta. Vuelta 2: los dos mensajes nuevos + respuesta.
        assert_eq!(lineas.len(), 5);
        assert_eq!(lineas[1]["texto"], "primera");
        assert_eq!(lineas[4]["texto"], "segunda");
        assert_eq!(lineas[4]["vuelta"], 2);
    }

    #[test]
    fn si_no_se_puede_escribir_el_motor_sigue_respondiendo() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        // Un fichero donde debería ir la carpeta: create_dir_all falla.
        let estorbo = carpeta_temporal.path().join("estorbo");
        std::fs::write(&estorbo, "").unwrap();
        let mut doble = MotorDoble::con_guion(vec![Respuesta::Texto("hecho".into())]);
        let terminal = TerminalDeMentira::default();
        let mut registrado = MotorRegistrado::nuevo(
            &mut doble,
            (
                carpeta_temporal.path().to_path_buf(),
                estorbo.join("conversacion.jsonl"),
            ),
            &terminal,
        );
        let respuesta = registrado.responder(&[mensaje(Papel::Usuario, "encargo")]);
        assert!(matches!(respuesta, Ok(Respuesta::Texto(ref t)) if t == "hecho"));
    }

    /// Lo que cuenta el motor de prueba: una cifra cualquiera distinta de `None`.
    const TOKENS_CONTADOS: u32 = 4_321;

    /// Registrar la conversación no puede cambiar cómo se cuenta: el motor registrado reenvía la
    /// cuenta de tokens al motor que envuelve en vez de dejar que el arnés estime.
    #[test]
    fn el_motor_registrado_devuelve_la_cuenta_del_motor_que_envuelve() {
        let carpeta = tempfile::tempdir().unwrap();
        let mut doble = MotorDoble::con_guion(vec![]).con_cuenta(TOKENS_CONTADOS);
        let terminal = TerminalDeMentira::default();
        let mut registrado = MotorRegistrado::nuevo(
            &mut doble,
            (
                carpeta.path().to_path_buf(),
                carpeta.path().join("conversacion.jsonl"),
            ),
            &terminal,
        );

        assert_eq!(
            registrado
                .contar_tokens(
                    &[mensaje(Papel::Usuario, "encargo")],
                    &Vigilancia::ninguna()
                )
                .unwrap(),
            Some(TOKENS_CONTADOS)
        );
    }
}
