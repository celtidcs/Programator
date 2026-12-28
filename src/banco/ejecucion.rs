//! Pasar un encargo del banco por el ciclo real de Programator y recoger lo que deja.
//!
//! Nada de atajos: el encargo se escribe en un buzón del canal, como lo haría el agente que dirige,
//! y lo atiende `sesion::ejecutar_pasada`, la misma que usa el bucle de `main`. Así lo que se mide
//! es Programator entero con ese modelo, no el modelo suelto.
//!
//! Cada encargo y cada semilla trabajan en una carpeta nueva, para que nada de uno contamine al
//! siguiente.

use crate::protocolo::respuesta::CABECERA_DE_BANDEJA;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use super::ficha::{Encargo, CARPETA_PARTIDA, NOMBRE_ENUNCIADO};
use super::mensajes;
use crate::arnes::ciclo::Limites;
use crate::arnes::espacio::ruta_de_las_normas;
use crate::arnes::herramientas::carpeta_de_candidatos;
use crate::arnes::sesion::{
    ejecutar_pasada, tomar_instantanea_inicial, Ajustes, DesenlacePasada, EstadoMotor,
};
use crate::error::{Error, Resultado};
use crate::ficheros::{copiar_arbol, crear_carpeta, entradas, escribir, leer, leer_si_existe};
use crate::motor::proceso::EstadoServidor;
use crate::motor::{Consumo, Mensaje, Motor, Respuesta, Vigilancia};
use crate::protocolo::canal::ruta_real_del_buzon;
use crate::protocolo::carpetas::carpeta_del_canal;

/// Lo que se añade al nombre de la carpeta de un encargo cuando se repite.
const SUFIJO_DE_LA_REPETICION: &str = "-repetido";

/// Cuántas veces se le pasa un encargo a un modelo que tumba el motor: la primera y una
/// repetición, porque una caída suelta puede ser casualidad.
const INTENTOS_CON_CAIDA: usize = 2;

/// La carpeta de un encargo en una semilla, dentro de la carpeta de la tanda.
pub fn carpeta_del_encargo(tanda: &Path, id: &str, semilla: i64) -> PathBuf {
    tanda.join(format!("{id}-semilla-{semilla}"))
}

/// La carpeta en que quedó una pasada: la del encargo o, si el motor se cayó con él, la de su
/// repetición. Va aparte porque lo que dejó a medias el primer intento no cuenta.
pub fn carpeta_de_la_pasada(tanda: &Path, id: &str, semilla: i64, caidas: usize) -> PathBuf {
    let primera = carpeta_del_encargo(tanda, id, semilla);
    if caidas == 0 {
        return primera;
    }
    let mut repetida = primera.into_os_string();
    repetida.push(SUFIJO_DE_LA_REPETICION);
    PathBuf::from(repetida)
}

/// El encargo tal como se escribe en el buzón del agente que dirige.
pub fn texto_del_encargo(agente: &str, id: &str, enunciado: &str) -> String {
    format!("## Para {agente}: {id}\n\n{}\n", enunciado.trim_end())
}

/// La primera línea del buzón de quien encarga, antes de que llegue el encargo: la cabecera de
/// bandeja del protocolo, de la que Programator saca la identidad a la que responde.
fn encabezado_del_buzon(buzon: &str) -> String {
    format!("{CABECERA_DE_BANDEJA}{buzon}\n")
}

/// Lo que se pasa de fuera para ejecutar un encargo.
pub struct Preparacion<'a> {
    /// El nombre de Programator en el canal (`[agente] nombre`).
    pub agente: &'a str,
    /// El buzón desde el que se escribe el encargo (`buzon_que_encarga` del banco).
    pub buzon_que_encarga: &'a str,
    /// El contenido de las instrucciones del proyecto, ya compuesto.
    pub normas: &'a str,
    pub tiempo_maximo: Duration,
}

/// El reloj vive en `crate::reloj`; se reexporta aquí para quien ya lo tomaba del banco.
pub use crate::reloj::{Reloj, RelojReal};

/// La suma del consumo de todas las respuestas de un encargo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ConsumoAcumulado {
    pub total: Consumo,
    pub respuestas: usize,
    /// Las que no trajeron consumo: si no es 0, el total se queda corto.
    pub respuestas_sin_consumo: usize,
}

impl ConsumoAcumulado {
    fn anotar(&mut self, consumo: Option<Consumo>) {
        self.respuestas += 1;
        match consumo {
            Some(consumo) => self.total = self.total.sumar(&consumo),
            None => self.respuestas_sin_consumo += 1,
        }
    }
}

/// Por qué el motor dejó un encargo sin hacer.
#[derive(Debug)]
enum FalloDelMotor {
    /// El proceso terminó: ya nadie escucha en su puerto.
    Caida(String),
    /// En su puerto contesta otro, o no acepta la clave: lo tiene que corregir una persona.
    Configuracion(String),
}

/// Envuelve el motor que da la sesión y anota el consumo de cada respuesta y si se cayó.
struct MotorMedido {
    interno: Box<dyn Motor>,
    acumulado: Rc<RefCell<ConsumoAcumulado>>,
    /// Por qué no se pudo hacer el encargo, si el motor falló haciéndolo. Lo borra cada petición
    /// nueva: si el motor vuelve, no hay nada que contar.
    sin_motor: Rc<RefCell<Option<FalloDelMotor>>>,
    /// El último fallo del motor, que explica la caída si después ya no contesta.
    ultimo_fallo: String,
}

impl MotorMedido {
    fn pedir(&mut self, conversacion: &[Mensaje], vigilancia: &Vigilancia) -> Resultado<Respuesta> {
        let respuesta = self.interno.responder_vigilando(conversacion, vigilancia);
        self.acumulado
            .borrow_mut()
            .anotar(self.interno.ultimo_consumo());
        if let Err(fallo) = &respuesta {
            self.ultimo_fallo = fallo.to_string();
        }
        respuesta
    }

    /// Un motor en pie que no contesta, como puede pasar en un equipo muy cargado, no se ha caído.
    fn sigue_en_pie_sin_contestar(&mut self) -> bool {
        self.interno.comprobar_salud() == EstadoServidor::NoDisponible
            && self.interno.sigue_escuchando()
    }
}

impl Motor for MotorMedido {
    fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
        self.responder_vigilando(conversacion, &Vigilancia::ninguna())
    }

    fn responder_vigilando(
        &mut self,
        conversacion: &[Mensaje],
        vigilancia: &Vigilancia,
    ) -> Resultado<Respuesta> {
        *self.sin_motor.borrow_mut() = None;
        loop {
            let respuesta = self.pedir(conversacion, vigilancia);
            // El encargo sigue hasta su plazo, sin gastar los reintentos del ciclo.
            if !matches!(respuesta, Err(Error::MotorSinRespuesta(_)))
                || !self.sigue_en_pie_sin_contestar()
            {
                return respuesta;
            }
            if let Some(motivo) = (vigilancia.cortar)() {
                return Err(motivo.into());
            }
            std::thread::sleep(vigilancia.mirar_cada);
        }
    }

    /// El ciclo la pregunta tras un fallo, y con un motor que no está disponible corta el encargo.
    /// Uno en pie que no contesta se da por no listo todavía, para que se le vuelva a pedir.
    fn comprobar_salud(&mut self) -> EstadoServidor {
        let salud = self.interno.comprobar_salud();
        let fallo = &self.ultimo_fallo;
        let (salud, motivo) = match salud {
            EstadoServidor::Listo | EstadoServidor::Cargando => (salud, None),
            EstadoServidor::NoDisponible if self.interno.sigue_escuchando() => {
                (EstadoServidor::Cargando, None)
            }
            EstadoServidor::NoDisponible => (
                salud,
                Some(FalloDelMotor::Caida(mensajes::motivo_motor_caido(fallo))),
            ),
            EstadoServidor::RechazaLaClave | EstadoServidor::DeOtroUsuario => (
                salud,
                Some(FalloDelMotor::Configuracion(
                    mensajes::motivo_motor_que_no_es_el_suyo(fallo, salud),
                )),
            ),
        };
        *self.sin_motor.borrow_mut() = motivo;
        salud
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

/// Lo que deja un encargo, listo para comprobar y puntuar.
#[derive(Debug, Clone, PartialEq)]
pub struct Recogida {
    /// `false` si se pasó del tiempo máximo: cuenta como no entregado.
    pub a_tiempo: bool,
    /// Lo que publicó Programator en su buzón al atender el encargo.
    pub respuesta: String,
    /// Los ficheros que entregó con `escribir_propuesta`, ordenados.
    pub entregas: Vec<PathBuf>,
    pub consumo: ConsumoAcumulado,
    /// Tiempo de pared desde que se escribió el encargo hasta que se atendió.
    pub duracion: Duration,
    /// El motivo de cada vez que el motor se cayó con este encargo. Con una, lo demás es de la
    /// repetición, que salió; con dos, el encargo no se pudo hacer.
    pub caidas: Vec<String>,
}

impl Recogida {
    /// El motivo de la última caída, si el motor se cayó también al repetir el encargo.
    pub fn tumba_el_motor(&self) -> Option<&str> {
        (self.caidas.len() >= INTENTOS_CON_CAIDA)
            .then(|| self.caidas.last().map(String::as_str))
            .flatten()
    }

    /// La entrega con ese nombre de fichero, si la hay.
    pub fn entrega(&self, nombre: &str) -> Option<&Path> {
        self.entregas
            .iter()
            .find(|ruta| ruta.file_name().is_some_and(|n| n == nombre))
            .map(PathBuf::as_path)
    }
}

/// Deja la carpeta de trabajo de un encargo lista: canal vacío, ficheros de partida e
/// instrucciones. La carpeta no puede existir: así no hay restos de otro encargo.
pub fn preparar_carpeta(
    carpeta: &Path,
    encargo: &Encargo,
    preparacion: &Preparacion,
) -> Resultado<()> {
    if carpeta.exists() {
        return Err(Error::Banco(super::mensajes::carpeta_de_trabajo_ya_existe(
            carpeta,
        )));
    }
    crear_carpeta(&carpeta_del_canal(carpeta))?;
    let partida = encargo.carpeta.join(CARPETA_PARTIDA);
    if partida.is_dir() {
        copiar_arbol(&partida, carpeta)?;
    }
    let normas = ruta_de_las_normas(carpeta, preparacion.agente);
    if let Some(padre) = normas.parent() {
        crear_carpeta(padre)?;
    }
    escribir(&normas, preparacion.normas)
}

/// Pasa el encargo por el ciclo real en `carpeta`, que ya tiene que estar preparada.
///
/// 1. Una primera pasada con el canal vacío, que solo toma el punto de partida.
/// 2. El encargo, escrito en el buzón de quien encarga.
/// 3. Pasadas hasta que se atiende; mientras el motor carga, se espera `intervalo_segundos` de los
///    ajustes, como el bucle de `main`, y si se pasa del tiempo máximo se deja de esperar.
pub fn pasar_encargo(
    carpeta: &Path,
    encargo: &Encargo,
    preparacion: &Preparacion,
    ajustes: &Ajustes,
    asegurar_motor: &mut dyn FnMut() -> Resultado<EstadoMotor>,
    reloj: &mut dyn Reloj,
) -> Resultado<Recogida> {
    let acumulado = Rc::new(RefCell::new(ConsumoAcumulado::default()));
    let sin_motor = Rc::new(RefCell::new(None));
    let mut asegurar_medido = || match asegurar_motor() {
        Ok(EstadoMotor::Disponible(interno)) => {
            Ok(EstadoMotor::Disponible(Box::new(MotorMedido {
                interno,
                acumulado: Rc::clone(&acumulado),
                sin_motor: Rc::clone(&sin_motor),
                ultimo_fallo: String::new(),
            })))
        }
        Ok(EstadoMotor::Esperando) => Ok(EstadoMotor::Esperando),
        // La sesión deja el encargo pendiente y sigue: sin anotarlo aquí, parecería atendido.
        Err(fallo) => {
            sin_motor.borrow_mut().get_or_insert_with(|| {
                let motivo = mensajes::motivo_motor_sin_preparar(&fallo);
                match fallo {
                    Error::ConfiguracionDelMotor(_) => FalloDelMotor::Configuracion(motivo),
                    _ => FalloDelMotor::Caida(motivo),
                }
            });
            Err(fallo)
        }
    };

    // El buzón de quien encarga existe ya, solo con su encabezado, y Programator toma su foto
    // inicial como al arrancar: el encargo que se escribe después es lo único nuevo. Por su nombre
    // real: si la partida trae `Banco.md`, en Linux `banco.md` sería otro buzón al lado.
    let buzon = ruta_real_del_buzon(&carpeta_del_canal(carpeta), preparacion.buzon_que_encarga);
    let encabezado = encabezado_del_buzon(preparacion.buzon_que_encarga);
    escribir(&buzon, &encabezado)?;
    tomar_instantanea_inicial(carpeta, preparacion.agente)?;

    let enunciado = leer(&encargo.carpeta.join(NOMBRE_ENUNCIADO))?;
    let texto = texto_del_encargo(preparacion.agente, &encargo.ficha.id, &enunciado);
    escribir(
        &buzon,
        &format!(
            "{encabezado}\n\
             {texto}"
        ),
    )?;

    let inicio = reloj.transcurrido();
    // El tiempo máximo corta también el ciclo, no solo la cuenta del final: si no, una pasada
    // podría seguir llamando al motor mucho después del tope, y una sola respuesta larga, pasarlo
    // ella sola. El plazo va con el reloj inyectado, que en uso real es el de verdad, el que gasta
    // el motor; sin hora representable no hay plazo y solo se cuenta al final.
    let limites = Limites {
        plazo: reloj.plazo_dentro_de(preparacion.tiempo_maximo),
        ..ajustes.limites.clone()
    };
    let ajustes = &Ajustes {
        limites: &limites,
        ..*ajustes
    };
    let a_tiempo = loop {
        match ejecutar_pasada(carpeta, preparacion.agente, ajustes, &mut asegurar_medido)? {
            DesenlacePasada::Atendidos(_) => {
                // Menor, sin el igual: el plazo vence justo al llegar al tope, y lo que cortó no
                // puede contar como a tiempo.
                break reloj.transcurrido().saturating_sub(inicio) < preparacion.tiempo_maximo;
            }
            DesenlacePasada::MotorCargando => {
                if reloj.transcurrido().saturating_sub(inicio) > preparacion.tiempo_maximo {
                    break false;
                }
                reloj.esperar(Duration::from_secs(ajustes.intervalo_segundos));
            }
            otro => return Err(no_detectado(encargo, &otro)),
        }
    };
    let duracion = reloj.transcurrido().saturating_sub(inicio);

    let consumo = *acumulado.borrow();
    let caidas = match sin_motor.borrow_mut().take() {
        Some(FalloDelMotor::Configuracion(motivo)) => {
            return Err(Error::ConfiguracionDelMotor(motivo))
        }
        Some(FalloDelMotor::Caida(motivo)) => vec![motivo],
        None => Vec::new(),
    };
    Ok(Recogida {
        caidas,
        ..Recogida::de_la_carpeta(carpeta, preparacion.agente, a_tiempo, consumo, duracion)?
    })
}

impl Recogida {
    /// Lo que quedó en la carpeta de un encargo ya pasado, con lo que se midió al pasarlo.
    ///
    /// La respuesta y las entregas se leen siempre del disco, también al terminar una pasada: así
    /// `--banco-comprobar`, que las vuelve a leer otro día, recoge exactamente lo mismo.
    pub fn de_la_carpeta(
        carpeta: &Path,
        agente: &str,
        a_tiempo: bool,
        consumo: ConsumoAcumulado,
        duracion: Duration,
    ) -> Resultado<Self> {
        Ok(Self {
            a_tiempo,
            // Por su nombre real, el mismo en que publica el canal: si la partida trae
            // `Programator.md`, en Linux `programator.md` no existe y la respuesta saldría vacía.
            respuesta: leer_si_existe(&ruta_real_del_buzon(&carpeta_del_canal(carpeta), agente))?,
            entregas: ficheros_de(&carpeta.join(carpeta_de_candidatos(agente)))?,
            consumo,
            duracion,
            caidas: Vec::new(),
        })
    }
}

fn no_detectado(encargo: &Encargo, desenlace: &DesenlacePasada) -> Error {
    Error::Banco(super::mensajes::encargo_no_detectado(
        &encargo.ficha.id,
        desenlace,
    ))
}

fn ficheros_de(carpeta: &Path) -> Resultado<Vec<PathBuf>> {
    if !carpeta.is_dir() {
        return Ok(Vec::new());
    }
    let mut ficheros: Vec<PathBuf> = entradas(carpeta)?
        .into_iter()
        .filter(|ruta| ruta.is_file())
        .collect();
    ficheros.sort();
    Ok(ficheros)
}

#[cfg(test)]
mod pruebas {
    /// Si el buzón del banco empezara por «# banco», como la identidad sale solo de la cabecera,
    /// cada encargo de la tanda avisaría en la terminal de que no avisaría a quien encargó.
    #[test]
    fn el_buzon_del_banco_lleva_una_cabecera_de_la_que_sale_su_identidad() {
        let encabezado = encabezado_del_buzon("banco");

        let identidad = crate::protocolo::respuesta::identidad_del_buzon(&encabezado);

        // Con la regla de Gestor, «banco» sin número es «banco 1».
        assert_eq!(
            identidad.as_ref().map(|i| i.to_string()).as_deref(),
            Some("banco 1"),
            "{encabezado}"
        );
    }

    use super::*;
    use crate::arnes::ciclo::Limites;
    use crate::banco::ficha::FichaEncargo;
    use crate::config::Verificacion;
    use crate::motor::{MotivoParaCortar, MotorDoble, SolicitudHerramienta};

    use crate::reloj::RelojDeMentira;

    /// Un reloj que solo avanza cuando se espera o cuando lo adelanta un doble.
    fn reloj() -> RelojDeMentira {
        RelojDeMentira::default()
    }

    /// Un motor que tarda `cada_respuesta` en el reloj de mentira cada vez que responde.
    struct MotorQueTarda {
        interno: MotorDoble,
        reloj: RelojDeMentira,
        cada_respuesta: Duration,
    }

    impl Motor for MotorQueTarda {
        fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
            self.reloj.adelantar(self.cada_respuesta);
            self.interno.responder(conversacion)
        }

        fn contar_tokens(
            &mut self,
            conversacion: &[Mensaje],
            vigilancia: &Vigilancia,
        ) -> Resultado<Option<u32>> {
            self.interno.contar_tokens(conversacion, vigilancia)
        }
    }

    fn encargo_en(carpeta_temporal: &Path, id: &str, partida: &[(&str, &str)]) -> Encargo {
        let carpeta = carpeta_temporal.join("encargos").join(id);
        std::fs::create_dir_all(&carpeta).unwrap();
        std::fs::write(carpeta.join(NOMBRE_ENUNCIADO), "Escribe hola.rs.\n").unwrap();
        for (ruta, contenido) in partida {
            let destino = carpeta.join(CARPETA_PARTIDA).join(ruta);
            std::fs::create_dir_all(destino.parent().unwrap()).unwrap();
            std::fs::write(destino, contenido).unwrap();
        }
        let ficha: FichaEncargo = toml::from_str(&format!(
            "id = \"{id}\"\ntitulo = \"t\"\nfamilia = \"criterio\"\n"
        ))
        .unwrap();
        Encargo { ficha, carpeta }
    }

    fn preparacion() -> Preparacion<'static> {
        Preparacion {
            agente: "Programator",
            buzon_que_encarga: "banco",
            normas: "NORMAS DEL BANCO\n",
            tiempo_maximo: Duration::from_secs(900),
        }
    }

    fn pedir(nombre: &str, argumentos: serde_json::Value) -> Respuesta {
        Respuesta::Herramienta(SolicitudHerramienta {
            nombre: nombre.to_string(),
            argumentos,
        })
    }

    /// Da el motor una sola vez, como hace la sesión: se prepara una vez por pasada con encargos.
    fn motor_una_vez(motor: MotorDoble) -> impl FnMut() -> Resultado<EstadoMotor> {
        let mut motor = Some(motor);
        move || match motor.take() {
            Some(motor) => Ok(EstadoMotor::Disponible(Box::new(motor))),
            None => Err(Error::Banco("el motor se pidió dos veces".into())),
        }
    }

    fn pasar(
        carpeta_temporal: &Path,
        encargo: &Encargo,
        asegurar: &mut dyn FnMut() -> Resultado<EstadoMotor>,
        reloj: &mut dyn Reloj,
    ) -> Resultado<Recogida> {
        pasar_con_limites(
            carpeta_temporal,
            encargo,
            &Limites::default(),
            asegurar,
            reloj,
        )
    }

    fn pasar_con_limites(
        carpeta_temporal: &Path,
        encargo: &Encargo,
        limites: &Limites,
        asegurar: &mut dyn FnMut() -> Resultado<EstadoMotor>,
        reloj: &mut dyn Reloj,
    ) -> Resultado<Recogida> {
        let carpeta = carpeta_del_encargo(&carpeta_temporal.join("tanda"), &encargo.ficha.id, 42);
        preparar_carpeta(&carpeta, encargo, &preparacion())?;
        let verificacion = Verificacion::default();
        let ajustes = Ajustes::con_limites(limites, &verificacion, &crate::terminal::TerminalReal);
        pasar_encargo(&carpeta, encargo, &preparacion(), &ajustes, asegurar, reloj)
    }

    #[test]
    fn el_encargo_se_escribe_con_el_encabezado_del_protocolo() {
        assert_eq!(
            texto_del_encargo("Programator", "E03", "Haz esto.\n\n"),
            "## Para Programator: E03\n\nHaz esto.\n"
        );
    }

    #[test]
    fn un_doble_que_entrega_deja_su_fichero_en_la_recogida() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E03", &[]);
        let motor = MotorDoble::con_guion(vec![
            pedir(
                "escribir_propuesta",
                serde_json::json!({"nombre": "hola.rs", "contenido": "fn main() {}\n"}),
            ),
            pedir(
                "publicar",
                serde_json::json!({"texto": "Entregado hola.rs."}),
            ),
            Respuesta::Texto("Fin.".into()),
        ]);

        let recogida = pasar(
            carpeta.path(),
            &encargo,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        let entrega = recogida.entrega("hola.rs").expect("debería haber entrega");
        assert_eq!(std::fs::read_to_string(entrega).unwrap(), "fn main() {}\n");
        assert!(recogida.respuesta.contains("Entregado hola.rs."));
        assert!(recogida.a_tiempo);
    }

    /// Si la partida del encargo trae los buzones con mayúsculas, el banco escribe el encargo en el
    /// de quien encarga y lee la respuesta del de Programator por su nombre real: en Linux, con el
    /// nombre en minúsculas, la respuesta salía vacía y el encargo iba a un segundo buzón.
    #[test]
    fn con_buzones_con_mayusculas_en_la_partida_se_usan_los_de_verdad() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(
            carpeta.path(),
            "E01",
            &[
                (".gestor/canal/Programator.md", "# Bandeja de Programator\n"),
                (".gestor/canal/Banco.md", "# Bandeja de banco 1\n"),
            ],
        );
        let motor = MotorDoble::con_guion(vec![Respuesta::Texto("RESPUESTA-7c2.".into())]);

        let recogida = pasar(
            carpeta.path(),
            &encargo,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        assert!(
            recogida.respuesta.contains("RESPUESTA-7c2."),
            "{}",
            recogida.respuesta
        );
        let canal = carpeta_del_canal(&carpeta_del_encargo(
            &carpeta.path().join("tanda"),
            "E01",
            42,
        ));
        let mut buzones: Vec<String> = std::fs::read_dir(&canal)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| {
                n.eq_ignore_ascii_case("banco.md") || n.eq_ignore_ascii_case("programator.md")
            })
            .collect();
        buzones.sort();
        assert_eq!(buzones, ["Banco.md", "Programator.md"]);
    }

    #[test]
    fn un_doble_que_solo_responde_texto_deja_la_respuesta_y_ninguna_entrega() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let motor = MotorDoble::con_guion(vec![Respuesta::Texto("Mi opinión es esta.".into())]);

        let recogida = pasar(
            carpeta.path(),
            &encargo,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        assert!(recogida.entregas.is_empty());
        assert!(recogida.respuesta.contains("Mi opinión es esta."));
    }

    #[test]
    fn con_el_tiempo_maximo_agotado_el_ciclo_no_llega_a_llamar_al_motor() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta_temporal.path(), "E03", &[]);
        let motor = MotorDoble::con_guion(vec![pedir(
            "escribir_propuesta",
            serde_json::json!({"nombre": "hola.rs", "contenido": "fn main() {}\n"}),
        )]);
        let preparacion = Preparacion {
            tiempo_maximo: Duration::ZERO,
            ..preparacion()
        };
        let carpeta = carpeta_del_encargo(&carpeta_temporal.path().join("tanda"), "E03", 42);
        preparar_carpeta(&carpeta, &encargo, &preparacion).unwrap();
        let limites = Limites::default();
        let verificacion = Verificacion::default();
        let ajustes = Ajustes::con_limites(&limites, &verificacion, &crate::terminal::TerminalReal);

        let recogida = pasar_encargo(
            &carpeta,
            &encargo,
            &preparacion,
            &ajustes,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        assert!(recogida.entregas.is_empty(), "el motor no debió responder");
        assert!(
            recogida.respuesta.contains("se acabó el tiempo máximo"),
            "{}",
            recogida.respuesta
        );
    }

    /// El plazo del ciclo se lee del reloj inyectado, no de `Instant::now()`.
    /// Con el reloj de verdad, la primera respuesta no gasta tiempo y el modelo llegaría a entregar.
    #[test]
    fn el_plazo_del_ciclo_va_con_el_reloj_inyectado_y_corta_al_motor_que_tarda() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E03", &[]);
        let reloj = reloj();
        let motor = MotorQueTarda {
            interno: MotorDoble::con_guion(vec![
                pedir("listar", serde_json::json!({"ruta": "."})),
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "hola.rs", "contenido": "fn main() {}\n"}),
                ),
                Respuesta::Texto("Fin.".into()),
            ]),
            reloj: reloj.clone(),
            cada_respuesta: preparacion().tiempo_maximo + Duration::from_secs(1),
        };
        let mut motor = Some(motor);
        let mut asegurar = || match motor.take() {
            Some(m) => Ok(EstadoMotor::Disponible(Box::new(m) as Box<dyn Motor>)),
            None => Err(Error::Banco("dos veces".into())),
        };

        let recogida = pasar(carpeta.path(), &encargo, &mut asegurar, &mut reloj.clone()).unwrap();

        assert!(recogida.entregas.is_empty(), "el motor no debió seguir");
        assert!(
            recogida.respuesta.contains("se acabó el tiempo máximo"),
            "{}",
            recogida.respuesta
        );
        assert!(!recogida.a_tiempo);
    }

    /// Un motor que nunca termina de escribir: el reloj de mentira avanza un segundo cada vez que
    /// mira si tiene que cortar.
    struct MotorQueNoTermina {
        reloj: RelojDeMentira,
    }

    impl Motor for MotorQueNoTermina {
        fn responder(&mut self, _: &[Mensaje]) -> Resultado<Respuesta> {
            unreachable!("el banco tiene que llamar a responder_vigilando")
        }

        fn responder_vigilando(
            &mut self,
            _: &[Mensaje],
            vigilancia: &Vigilancia,
        ) -> Resultado<Respuesta> {
            let tope = preparacion().tiempo_maximo.as_secs();
            for _ in 0..=tope {
                match (vigilancia.cortar)() {
                    Some(MotivoParaCortar::FueraDePlazo) => return Err(Error::MotorFueraDePlazo),
                    Some(otro) => panic!("nadie canceló: {otro:?}"),
                    None => self.reloj.adelantar(Duration::from_secs(1)),
                }
            }
            panic!("nada cortó la respuesta al llegar al tope");
        }

        fn contar_tokens(&mut self, _: &[Mensaje], _: &Vigilancia) -> Resultado<Option<u32>> {
            Ok(None)
        }
    }

    /// Una sola respuesta que pasa del tiempo máximo se corta al llegar a él, no al terminar, y
    /// cuenta como no entregada.
    #[test]
    fn el_tiempo_maximo_corta_la_respuesta_en_marcha_y_no_cuenta_como_a_tiempo() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E03", &[]);
        let reloj = reloj();
        let mut motor = Some(MotorQueNoTermina {
            reloj: reloj.clone(),
        });
        let mut asegurar = || match motor.take() {
            Some(m) => Ok(EstadoMotor::Disponible(Box::new(m) as Box<dyn Motor>)),
            None => Err(Error::Banco("dos veces".into())),
        };

        let recogida = pasar(carpeta.path(), &encargo, &mut asegurar, &mut reloj.clone()).unwrap();

        assert_eq!(recogida.duracion, preparacion().tiempo_maximo);
        assert!(!recogida.a_tiempo);
        assert!(recogida.entregas.is_empty());
        assert!(
            recogida.respuesta.contains("se acabó el tiempo máximo"),
            "{}",
            recogida.respuesta
        );
    }

    /// Un motor que se cae a mitad deja dicho por qué no se hizo el encargo; uno que falla y sigue
    /// en pie, no: ahí el fallo es de la respuesta y el encargo cuenta. Si en su puerto contesta
    /// otro, o rechaza la clave, es un fallo de configuración y no una caída.
    #[test]
    fn el_motor_que_se_cae_a_mitad_deja_el_motivo_y_el_que_solo_falla_no() {
        for (salud, caida, configuracion) in [
            (EstadoServidor::NoDisponible, Some("se cayó"), None),
            (
                EstadoServidor::DeOtroUsuario,
                None,
                Some("no es de tu usuario"),
            ),
            (
                EstadoServidor::RechazaLaClave,
                None,
                Some("no acepta la clave"),
            ),
            (EstadoServidor::Listo, None, None),
            (EstadoServidor::Cargando, None, None),
        ] {
            let carpeta = tempfile::tempdir().unwrap();
            let encargo = encargo_en(carpeta.path(), "E01", &[]);
            // Sin guion, la primera respuesta ya falla.
            let motor = MotorDoble::con_guion(vec![]).con_salud_fija(salud);

            let pasado = pasar(
                carpeta.path(),
                &encargo,
                &mut motor_una_vez(motor),
                &mut reloj(),
            );

            let (dicho, motivo) = match pasado {
                Ok(recogida) => (recogida.caidas.first().cloned(), caida),
                Err(Error::ConfiguracionDelMotor(dicho)) => (Some(dicho), configuracion),
                Err(otro) => panic!("{salud:?}: {otro:?}"),
            };
            assert_eq!(dicho.is_some(), motivo.is_some(), "{salud:?}");
            if let (Some(dicho), Some(motivo)) = (dicho, motivo) {
                assert!(dicho.contains("guion del motor doble"), "{dicho}");
                assert!(dicho.contains(motivo), "{dicho}");
            }
        }
    }

    /// Un motor en pie que no contesta cuando se le pregunta cómo está: cada vez pasa un segundo.
    struct MotorParado {
        interno: MotorDoble,
        reloj: RelojDeMentira,
    }

    impl Motor for MotorParado {
        fn responder(&mut self, conversacion: &[Mensaje]) -> Resultado<Respuesta> {
            self.interno.responder(conversacion)
        }
        fn comprobar_salud(&mut self) -> EstadoServidor {
            self.reloj.esperar(Duration::from_secs(1));
            EstadoServidor::NoDisponible
        }
        fn sigue_escuchando(&mut self) -> bool {
            true
        }
        fn contar_tokens(&mut self, _: &[Mensaje], _: &Vigilancia) -> Resultado<Option<u32>> {
            Ok(None)
        }
    }

    /// Un motor en pie que no contesta no está caído: el encargo sigue hasta su plazo. Si acaba
    /// contestando, cuenta, aunque falle más veces de las que reintenta el ciclo; si no, queda fuera
    /// de plazo.
    #[test]
    fn un_motor_en_pie_que_no_contesta_no_se_da_por_caido_y_el_encargo_sigue_hasta_su_plazo() {
        let fallos = Limites::default().max_reintentos_motor + 5;
        for vuelve in [true, false] {
            let carpeta = tempfile::tempdir().unwrap();
            let encargo = encargo_en(carpeta.path(), "E01", &[]);
            let reloj = reloj();
            let mut guion: Vec<Resultado<Respuesta>> = (0..fallos)
                .map(|_| Err(Error::MotorSinRespuesta("se agotó la espera".into())))
                .collect();
            if vuelve {
                guion.push(Ok(Respuesta::Texto("Hecho.".into())));
            }
            // Agotado el guion, sigue fallando.
            let mut motor = Some(MotorParado {
                interno: MotorDoble::con_fallos(guion),
                reloj: reloj.clone(),
            });
            let mut asegurar = || match motor.take() {
                Some(m) => Ok(EstadoMotor::Disponible(Box::new(m) as Box<dyn Motor>)),
                None => Err(Error::Banco("dos veces".into())),
            };
            let limites = Limites {
                mirar_cancelacion_cada: Duration::ZERO,
                ..Limites::default()
            };

            let recogida = pasar_con_limites(
                carpeta.path(),
                &encargo,
                &limites,
                &mut asegurar,
                &mut reloj.clone(),
            )
            .unwrap();

            assert!(recogida.caidas.is_empty(), "{:?}", recogida.caidas);
            assert_eq!(recogida.a_tiempo, vuelve);
            assert_eq!(recogida.respuesta.contains("Hecho."), vuelve);
            if !vuelve {
                assert_eq!(recogida.duracion, preparacion().tiempo_maximo);
            }
        }
    }

    /// Tampoco si deja de contestar justo cuando el ciclo le pregunta cómo está.
    #[test]
    fn un_motor_que_deja_de_contestar_al_preguntarle_no_se_da_por_caido() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let motor = MotorDoble::con_fallos(vec![
            Err(Error::MotorSinRespuesta("se cortó".into())),
            Ok(Respuesta::Texto("Hecho.".into())),
        ])
        .con_salud(vec![EstadoServidor::Listo, EstadoServidor::NoDisponible])
        .sin_cerrarse();

        let recogida = pasar(
            carpeta.path(),
            &encargo,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        assert!(recogida.caidas.is_empty(), "{:?}", recogida.caidas);
        assert!(recogida.respuesta.contains("Hecho."), "{recogida:?}");
    }

    /// Sin motor no hay encargo: la sesión lo deja pendiente, y el banco no puede darlo por hecho.
    #[test]
    fn un_encargo_sin_motor_deja_el_motivo() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let mut asegurar = || Err(Error::MotorSinRespuesta("se cerró".into()));

        let recogida = pasar(carpeta.path(), &encargo, &mut asegurar, &mut reloj()).unwrap();

        assert!(recogida.caidas[0].contains("se cerró"), "{recogida:?}");
    }

    #[test]
    fn el_consumo_se_suma_a_lo_largo_de_varias_respuestas() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let gasto = |generados| {
            Some(Consumo {
                tokens_generados: Some(generados),
                ..Consumo::default()
            })
        };
        // `publicar` cierra el encargo: lo que va antes tiene que ser otra herramienta.
        let motor = MotorDoble::con_guion(vec![
            pedir("listar", serde_json::json!({"ruta": "."})),
            pedir("publicar", serde_json::json!({"texto": "Uno."})),
        ])
        .con_consumos(vec![gasto(10), gasto(5)]);

        let recogida = pasar(
            carpeta.path(),
            &encargo,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        assert_eq!(recogida.consumo.respuestas, 2);
        assert_eq!(recogida.consumo.respuestas_sin_consumo, 0);
        assert_eq!(recogida.consumo.total.tokens_generados, Some(15));
    }

    #[test]
    fn mientras_el_motor_carga_se_espera_y_luego_se_atiende() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let mut motor = Some(MotorDoble::con_guion(vec![Respuesta::Texto(
            "Hecho.".into(),
        )]));
        let mut veces = 0;
        let mut asegurar = || {
            veces += 1;
            if veces < 3 {
                return Ok(EstadoMotor::Esperando);
            }
            match motor.take() {
                Some(m) => Ok(EstadoMotor::Disponible(Box::new(m) as Box<dyn Motor>)),
                None => Err(Error::Banco("dos veces".into())),
            }
        };
        let mut reloj = reloj();

        let recogida = pasar(carpeta.path(), &encargo, &mut asegurar, &mut reloj).unwrap();

        assert_eq!(reloj.esperas(), 2);
        assert!(recogida.a_tiempo);
        assert!(recogida.respuesta.contains("Hecho."));
    }

    #[test]
    fn si_el_motor_no_termina_de_cargar_a_tiempo_no_se_entrega() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta.path(), "E01", &[]);
        let mut asegurar = || Ok(EstadoMotor::Esperando);

        let recogida = pasar(carpeta.path(), &encargo, &mut asegurar, &mut reloj()).unwrap();

        assert!(!recogida.a_tiempo);
        assert!(recogida.entregas.is_empty());
        assert!(recogida.duracion > Duration::from_secs(900));
    }

    #[test]
    fn la_carpeta_lleva_la_partida_y_las_normas_y_no_ve_nada_del_encargo_anterior() {
        let carpeta = tempfile::tempdir().unwrap();
        let primero = encargo_en(carpeta.path(), "U01", &[("src/Pedidos.cs", "class P {}")]);
        let segundo = encargo_en(carpeta.path(), "U02", &[]);
        let motor = |texto: &str| {
            MotorDoble::con_guion(vec![
                pedir(
                    "escribir_propuesta",
                    serde_json::json!({"nombre": "x.rs", "contenido": texto}),
                ),
                Respuesta::Texto("Fin.".into()),
            ])
        };

        let uno = pasar(
            carpeta.path(),
            &primero,
            &mut motor_una_vez(motor("uno")),
            &mut reloj(),
        )
        .unwrap();
        let dos = pasar(
            carpeta.path(),
            &segundo,
            &mut motor_una_vez(motor("dos")),
            &mut reloj(),
        )
        .unwrap();

        let carpeta_uno = carpeta_del_encargo(&carpeta.path().join("tanda"), "U01", 42);
        let carpeta_dos = carpeta_del_encargo(&carpeta.path().join("tanda"), "U02", 42);
        assert!(carpeta_uno.join("src/Pedidos.cs").is_file());
        assert!(!carpeta_dos.join("src/Pedidos.cs").exists());
        assert_eq!(
            std::fs::read_to_string(ruta_de_las_normas(&carpeta_dos, "Programator")).unwrap(),
            "NORMAS DEL BANCO\n"
        );
        assert_eq!(uno.entregas.len(), 1);
        assert_eq!(dos.entregas.len(), 1);
        assert_eq!(std::fs::read_to_string(&dos.entregas[0]).unwrap(), "dos\n");
    }

    #[test]
    fn una_carpeta_que_ya_existe_no_se_reutiliza() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta_temporal.path(), "E01", &[]);
        let carpeta = carpeta_temporal.path().join("ya-existe");
        std::fs::create_dir_all(&carpeta).unwrap();

        let error = preparar_carpeta(&carpeta, &encargo, &preparacion()).unwrap_err();

        assert!(error.to_string().contains("ya existe"));
    }

    /// El banco recoge las entregas de la carpeta del agente que se configuró, no de
    /// la de fábrica: con otro nombre, lo de `.gestor/candidatos/programator` no es suyo.
    #[test]
    fn recoge_las_entregas_del_agente_con_su_nombre_y_no_las_de_fabrica() {
        let carpeta = tempfile::tempdir().unwrap();
        let propias = carpeta.path().join(carpeta_de_candidatos("Cobalto"));
        let ajenas = carpeta.path().join(carpeta_de_candidatos("Programator"));
        std::fs::create_dir_all(&propias).unwrap();
        std::fs::create_dir_all(&ajenas).unwrap();
        std::fs::write(propias.join("suya.rs"), "fn main() {}\n").unwrap();
        std::fs::write(ajenas.join("ajena.rs"), "fn main() {}\n").unwrap();

        let recogida = Recogida::de_la_carpeta(
            carpeta.path(),
            "Cobalto",
            true,
            ConsumoAcumulado::default(),
            Duration::ZERO,
        )
        .unwrap();

        assert!(recogida.entrega("suya.rs").is_some());
        assert!(recogida.entrega("ajena.rs").is_none());
    }

    /// Lo que cuenta el motor de prueba: una cifra que la estimación por bytes de una
    /// conversación corta no da nunca.
    const TOKENS_CONTADOS: u32 = 4_321;

    /// El motor que mide el consumo del banco tiene que reenviar la cuenta de tokens al motor que
    /// envuelve: si no, el banco estimaría por bytes aunque el motor supiera contar.
    #[test]
    fn el_motor_medido_devuelve_la_cuenta_del_motor_que_envuelve() {
        let mut medido = MotorMedido {
            interno: Box::new(MotorDoble::con_guion(vec![]).con_cuenta(TOKENS_CONTADOS)),
            acumulado: Rc::new(RefCell::new(ConsumoAcumulado::default())),
            sin_motor: Rc::default(),
            ultimo_fallo: String::new(),
        };

        assert_eq!(
            medido.contar_tokens(&[], &Vigilancia::ninguna()).unwrap(),
            Some(TOKENS_CONTADOS)
        );
    }

    /// Una pasada del banco con un motor que sabe contar anota la ocupación contada por el
    /// motor, no la estimada.
    #[test]
    fn una_pasada_del_banco_con_un_motor_que_cuenta_usa_su_cuenta() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let encargo = encargo_en(carpeta_temporal.path(), "E01", &[]);
        let motor = MotorDoble::con_guion(vec![Respuesta::Texto("Hecho.".into())])
            .con_cuenta(TOKENS_CONTADOS);
        let carpeta = carpeta_del_encargo(&carpeta_temporal.path().join("tanda"), "E01", 42);
        preparar_carpeta(&carpeta, &encargo, &preparacion()).unwrap();
        let mentira = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let registro: std::sync::Arc<dyn crate::registro_tecnico::RegistroTecnico> =
            mentira.clone();
        let limites = Limites::default();
        let verificacion = Verificacion::default();
        let ajustes = Ajustes {
            registro: &registro,
            ..Ajustes::con_limites(&limites, &verificacion, &crate::terminal::TerminalReal)
        };

        pasar_encargo(
            &carpeta,
            &encargo,
            &preparacion(),
            &ajustes,
            &mut motor_una_vez(motor),
            &mut reloj(),
        )
        .unwrap();

        let lineas = mentira.lineas().join("\n");
        assert!(
            lineas.contains(&format!("tokens={TOKENS_CONTADOS} (contados)")),
            "{lineas}"
        );
    }
}
