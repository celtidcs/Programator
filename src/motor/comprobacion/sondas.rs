//! Las sondas de verdad de la comprobación del motor: lanzan `llama-server` con las mismas opciones
//! que el ciclo y le preguntan por HTTP. Lo que decide qué es un fallo está en el módulo padre.

use super::{
    causa_del_arranque, con_todo_el_reparto, ventana_de_las_propiedades, CausaDelFallo, Sondas,
    VentanaDelMotor, CAPAS_DE_LA_PRUEBA_DE_OPCIONES, OPCION_DE_AYUDA,
};
use crate::config::MotorConfig;
use crate::motor::clave::ClaveDelMotor;
use crate::motor::declaracion::{Declaracion, Parametro};
use crate::motor::proceso::{self, CopiaDeLaSalida, EstadoServidor, Reparto, ServidorLocal};
use crate::motor::topes::RamParaElModelo;
use crate::motor::ventana::ventana_de_cada_conversacion;
use crate::motor::{encaje, hardware, mensajes, Mensaje, Motor, MotorLlama, Papel, Vigilancia};
use crate::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
use crate::plataforma::ejecutable_danado::{
    le_falta_un_trozo_de_un_fichero, le_faltan_bibliotecas, lo_que_falta_en_el_sistema,
    motivo_de_no_lanzarse, murio_de_golpe,
};
use crate::plataforma::ejecutable_de_linux;
use crate::registro_tecnico::eventos::TipoDeRechazo;
use crate::registro_tecnico::{EventoTecnico, RegistroTecnico};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Cada cuánto se mira si el motor ya está listo mientras arranca.
const LATIDO_DEL_ARRANQUE: Duration = Duration::from_secs(1);

/// Lo que se espera, cuando el motor ya terminó, a que los hilos que leen su salida copien sus
/// últimas líneas: son las que dicen por qué terminó.
const ESPERA_A_LA_SALIDA: Duration = Duration::from_millis(500);

/// El plazo de `/props`, de la conexión a la respuesta: el motor ya está listo y contesta enseguida.
const PLAZO_DE_LAS_PROPIEDADES: Duration = Duration::from_secs(10);

/// El texto que se manda a tokenizar y a la petición de chat. No dice nada del usuario.
const TEXTO_DE_PRUEBA: &str = "Comprueba que el motor responde.";

/// La palabra que se repite para la petición que no cabe, y cuántas veces la ventana de una
/// conversación se repite: con el doble de palabras que celdas, ninguna tokenización la hace caber.
const PALABRA_DE_RELLENO: &str = "palabra ";
const VECES_LA_VENTANA: u64 = 2;

/// La herramienta que se declara en la petición de chat. No se ejecuta nunca: solo se mira la
/// forma de la respuesta.
fn herramienta_de_prueba() -> Declaracion {
    Declaracion {
        nombre: "anotar",
        para_que: "Anota un texto corto.",
        obligatorios: vec![Parametro {
            nombre: "texto",
            tipo: "string",
            para_que: "El texto que se anota.",
        }],
        opcionales: Vec::new(),
    }
}

/// El registro técnico de la comprobación: solo apunta qué líneas del motor pasaron el filtro.
#[derive(Debug, Default)]
pub struct LineasVistas(Mutex<Vec<(&'static str, &'static str)>>);

impl RegistroTecnico for LineasVistas {
    fn anotar(&self, evento: EventoTecnico) {
        if let EventoTecnico::LineaDelMotor {
            componente,
            funcion,
            ..
        } = evento
        {
            let mut vistas = self
                .0
                .lock()
                .unwrap_or_else(|envenenada| envenenada.into_inner());
            if !vistas.contains(&(componente, funcion)) {
                vistas.push((componente, funcion));
            }
        }
    }
}

/// Por qué un motor no llega ni a leer sus opciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoEmpieza {
    /// Lo que pasa y cómo reponer el motor, para la persona.
    pub motivo: String,
    /// Si es seguro que es de los ficheros o del sistema de este equipo: no hay nada que contarle al
    /// autor.
    pub es_de_sus_ficheros: bool,
}

/// Las sondas sobre un `llama-server` de verdad, lanzado con `config`.
pub struct SondasDelMotor<'a> {
    config: &'a MotorConfig,
    binario: &'a Path,
    modelo: &'a Path,
    clave: ClaveDelMotor,
    servidor: Option<ServidorLocal>,
    copia: CopiaDeLaSalida,
    vistas: Arc<LineasVistas>,
    no_empieza: Option<NoEmpieza>,
}

impl<'a> SondasDelMotor<'a> {
    pub fn nuevas(
        config: &'a MotorConfig,
        binario: &'a Path,
        modelo: &'a Path,
        clave: ClaveDelMotor,
    ) -> Self {
        Self {
            config,
            binario,
            modelo,
            clave,
            servidor: None,
            copia: CopiaDeLaSalida::default(),
            vistas: Arc::default(),
            no_empieza: None,
        }
    }

    /// Si el motor no se pudo lanzar o no llegó a leer sus opciones, por qué y cómo reponerlo.
    pub fn por_que_no_empieza(&self) -> Option<&NoEmpieza> {
        self.no_empieza.as_ref()
    }

    /// Guarda por qué el motor no empieza y devuelve su causa de la lista.
    fn anotar_que_no_empieza(&mut self, motivo: String, es_de_sus_ficheros: bool) -> CausaDelFallo {
        self.no_empieza = Some(NoEmpieza {
            motivo,
            es_de_sus_ficheros,
        });
        CausaDelFallo::NoArranca
    }

    fn url(&self) -> String {
        crate::motor::url_local(self.config.puerto)
    }

    /// Un cliente del motor con la clave y los tiempos del TOML.
    fn cliente(&self) -> MotorLlama {
        let nombre = self
            .modelo
            .file_name()
            .map(|nombre| nombre.to_string_lossy().into_owned())
            .unwrap_or_default();
        MotorLlama::nuevo(&self.url(), &nombre)
            .con_tiempos_espera(
                Duration::from_secs(self.config.tiempo_lectura_segundos),
                Duration::from_secs(self.config.tiempo_escritura_segundos),
            )
            .con_tiempo_total(Duration::from_secs(
                self.config.tiempo_total_respuesta_segundos,
            ))
            .con_clave(Some(self.clave.clone()))
    }

    /// Lanza el motor con la línea del ciclo, con todas las opciones del reparto puestas
    /// ([`con_todo_el_reparto`]), y [`OPCION_DE_AYUDA`] al final: llama-server lee y valida cada
    /// opción con su valor y, si todas valen, termina con 0 sin cargar el modelo. Así se prueba que
    /// las acepta de verdad, también las que la configuración no usa, sin cargar el modelo con un
    /// reparto que no es el suyo.
    fn acepta_todas_las_opciones(&mut self) -> Result<(), CausaDelFallo> {
        let (probada, en_cpu) = con_todo_el_reparto(self.config);
        let mut linea = proceso::linea_de_arranque(
            &probada,
            self.binario,
            self.modelo,
            CAPAS_DE_LA_PRUEBA_DE_OPCIONES,
            en_cpu,
        )
        .into_iter();
        let programa = linea.next().ok_or(CausaDelFallo::NoArranca)?;
        let argumentos: Vec<String> = linea.chain([OPCION_DE_AYUDA.to_string()]).collect();
        let carpeta = self
            .binario
            .parent()
            .filter(|carpeta| !carpeta.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let desenlace = match ejecutable_de_linux::comprobar(self.binario) {
            Ok(()) => ejecutar_con_tope(
                &programa,
                &argumentos,
                carpeta,
                Duration::from_secs(self.config.espera_de_carga_segundos),
            ),
            Err(causa) => DesenlaceDeOrden::NoSeLanzo(motivo_de_no_lanzarse(&causa)),
        };
        match desenlace {
            DesenlaceDeOrden::Terminada { exito: true, .. } => Ok(()),
            // No llegó a leer ninguna: sin sus bibliotecas no empieza.
            DesenlaceDeOrden::Terminada { codigo, .. }
                if le_faltan_bibliotecas(codigo) || le_falta_un_trozo_de_un_fichero(codigo) =>
            {
                Err(self.anotar_que_no_empieza(mensajes::motor_sin_bibliotecas(self.binario), true))
            }
            // Tampoco: se cayó antes de contestar, dañado o por algo del equipo.
            DesenlaceDeOrden::Terminada { codigo, .. } if murio_de_golpe(codigo) => {
                let motivo = mensajes::motor_que_muere_al_empezar(self.binario);
                Err(self.anotar_que_no_empieza(motivo, false))
            }
            DesenlaceDeOrden::Terminada { errores, .. } => {
                match lo_que_falta_en_el_sistema(&errores, Path::new(&programa)) {
                    Some(dicho) => {
                        let motivo = mensajes::motor_para_otro_sistema(self.binario, dicho);
                        Err(self.anotar_que_no_empieza(motivo, true))
                    }
                    // Terminó con error al leer las opciones: alguna no la acepta.
                    None => Err(CausaDelFallo::OpcionRechazada),
                }
            }
            DesenlaceDeOrden::NoSeLanzo(motivo) => {
                Err(self.anotar_que_no_empieza(mensajes::no_se_lanzo(self.binario, &motivo), true))
            }
            _ => Err(CausaDelFallo::NoArranca),
        }
    }

    /// Por qué terminó el motor, según las últimas líneas que escribió.
    fn causa_de_la_salida(&self) -> CausaDelFallo {
        std::thread::sleep(ESPERA_A_LA_SALIDA);
        let lineas = self
            .copia
            .lock()
            .map(|lineas| lineas.clone())
            .unwrap_or_default();
        causa_del_arranque(&lineas)
    }
}

impl Sondas for SondasDelMotor<'_> {
    fn aceptar_opciones(&mut self) -> Result<(), CausaDelFallo> {
        self.acepta_todas_las_opciones()
    }

    fn arrancar(&mut self) -> Result<(), CausaDelFallo> {
        // Otro motor en el puerto contestaría por el que se comprueba.
        if proceso::hay_servidor_url(&self.url(), None) != EstadoServidor::NoDisponible {
            return Err(CausaDelFallo::PuertoOcupado);
        }
        let gpu = hardware::describir_gpu();
        // Quien empieza la comprobación ya miró que con esta configuración se carga
        // (`por_que_no_se_puede_empezar`); si entre tanto cambió la tarjeta, no se lanza nada.
        let ram = RamParaElModelo::nueva(self.config, hardware::describir_ram());
        let resolucion = encaje::resolver(self.config, self.modelo, gpu.as_ref(), None, ram)
            .map_err(|_| CausaDelFallo::NoArranca)?;
        let reparto = Reparto {
            capas_gpu: resolucion.capas,
            en_cpu: resolucion.en_cpu,
            vram_libre_antes: gpu.map(|g| g.vram_libre),
            capas_del_modelo: None,
        };
        let servidor = ServidorLocal::arrancar_copiando_la_salida(
            self.config,
            self.binario,
            self.modelo,
            reparto,
            &self.clave,
            Arc::clone(&self.vistas) as Arc<dyn RegistroTecnico>,
            Arc::clone(&self.copia),
        )
        .map_err(|_| CausaDelFallo::NoArranca)?;
        self.servidor = Some(servidor);

        let limite = Instant::now() + Duration::from_secs(self.config.espera_de_carga_segundos);
        loop {
            if proceso::hay_servidor_url(&self.url(), Some(&self.clave)) == EstadoServidor::Listo {
                return Ok(());
            }
            if !self
                .servidor
                .as_ref()
                .is_some_and(ServidorLocal::sigue_vivo)
            {
                return Err(self.causa_de_la_salida());
            }
            if Instant::now() >= limite {
                return Err(CausaDelFallo::NoQuedaListo);
            }
            std::thread::sleep(LATIDO_DEL_ARRANQUE);
        }
    }

    fn tokenizar(&mut self) -> Result<u32, CausaDelFallo> {
        match self.cliente().contar_tokens(
            &[Mensaje::nuevo(Papel::Usuario, TEXTO_DE_PRUEBA)],
            &Vigilancia::ninguna(),
        ) {
            Ok(Some(tokens)) => Ok(tokens),
            _ => Err(CausaDelFallo::TokenizacionFallida),
        }
    }

    fn ventana(&mut self) -> Result<VentanaDelMotor, CausaDelFallo> {
        propiedades_de(&self.url(), &self.clave)
            .as_ref()
            .and_then(ventana_de_las_propiedades)
            .ok_or(CausaDelFallo::VentanaDistinta)
    }

    fn conversar(&mut self) -> Result<(), CausaDelFallo> {
        self.cliente()
            .con_herramientas(vec![herramienta_de_prueba()])
            .responder(&[Mensaje::nuevo(Papel::Usuario, TEXTO_DE_PRUEBA)])
            .map(|_| ())
            .map_err(|_| CausaDelFallo::FormaDeRespuestaDistinta)
    }

    fn desbordar(&mut self) -> Result<Option<TipoDeRechazo>, CausaDelFallo> {
        let ventana = ventana_de_cada_conversacion(
            u64::from(self.config.contexto),
            u64::from(self.config.paralelo),
        )
        .ok_or(CausaDelFallo::VentanaDistinta)?;
        let veces = usize::try_from(ventana.saturating_mul(VECES_LA_VENTANA))
            .map_err(|_| CausaDelFallo::VentanaDistinta)?;
        let mut cliente = self.cliente();
        let respuesta = cliente.responder(&[Mensaje::nuevo(
            Papel::Usuario,
            PALABRA_DE_RELLENO.repeat(veces),
        )]);
        Ok(match respuesta {
            Ok(_) => None,
            Err(_) => cliente.ultimo_rechazo().map(|rechazo| rechazo.tipo),
        })
    }

    fn lineas_vistas(&mut self) -> Vec<(&'static str, &'static str)> {
        self.vistas
            .0
            .lock()
            .map(|vistas| vistas.clone())
            .unwrap_or_default()
    }
}

/// La respuesta de `/props` en `url_base`, con la clave, o `None` si no contesta con JSON.
fn propiedades_de(url_base: &str, clave: &ClaveDelMotor) -> Option<serde_json::Value> {
    let agente: ureq::Agent = crate::red::configuracion()
        .timeout_global(Some(PLAZO_DE_LAS_PROPIEDADES))
        .build()
        .into();
    agente
        .get(&format!("{url_base}{}", crate::motor::RUTA_PROPIEDADES))
        .header(proceso::CABECERA_DE_LA_CLAVE, &clave.cabecera())
        .call()
        .ok()?
        .into_body()
        .read_json()
        .ok()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::comprobacion::{Estado, Punto};
    use crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable;
    use crate::red::puerto_sin_escucha::PuertoSinEscucha;

    /// Un servidor local que contesta una sola petición con `cuerpo` y devuelve la petición que
    /// recibió, cabeceras incluidas.
    fn servidor_de_una_respuesta(
        estado: u16,
        cuerpo: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{BufRead, BufReader, Write};
        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", escucha.local_addr().unwrap().port());
        let hilo = std::thread::spawn(move || {
            let (conexion, _) = escucha.accept().unwrap();
            let mut lector = BufReader::new(conexion);
            let mut peticion = String::new();
            loop {
                let mut linea = String::new();
                lector.read_line(&mut linea).unwrap();
                if linea.trim_end().is_empty() {
                    break;
                }
                peticion.push_str(&linea);
            }
            let respuesta = format!(
                "HTTP/1.1 {estado} X\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                cuerpo.len()
            );
            lector.get_mut().write_all(respuesta.as_bytes()).unwrap();
            peticion
        });
        (url, hilo)
    }

    /// `/props` se pide con la clave, y de su respuesta sale la ventana.
    #[test]
    fn la_ventana_se_lee_de_las_propiedades_con_la_clave() {
        let (url, hilo) = servidor_de_una_respuesta(
            200,
            r#"{"default_generation_settings":{"n_ctx":512},"total_slots":2,"model_path":"x"}"#,
        );
        let clave = ClaveDelMotor::de_texto("secreta");
        let propiedades = propiedades_de(&url, &clave).unwrap();
        let peticion = hilo.join().unwrap();
        assert!(peticion.starts_with("GET /props "), "{peticion}");
        assert!(peticion.contains("Bearer secreta"), "{peticion}");
        assert_eq!(
            ventana_de_las_propiedades(&propiedades),
            Some(VentanaDelMotor {
                por_conversacion: 512,
                conversaciones: 2
            })
        );
    }

    #[test]
    fn unas_propiedades_que_no_son_json_no_dan_ventana() {
        let (url, hilo) = servidor_de_una_respuesta(401, "{}");
        assert_eq!(propiedades_de(&url, &ClaveDelMotor::de_texto("c")), None);
        hilo.join().unwrap();
    }

    /// Una respuesta del servidor de mentira: código, tipo de contenido y cuerpo.
    type RespuestaDeMentira = (u16, &'static str, String);

    const JSON: &str = "application/json";
    const FLUJO: &str = "text/event-stream";

    /// Un servidor local que contesta una petición por cada respuesta, en orden, y devuelve las
    /// peticiones que recibió, cuerpo incluido. Lee el cuerpo entero antes de contestar: cerrar
    /// con datos sin leer cortaría la conexión antes de que el cliente lea la respuesta.
    fn servidor_de_respuestas(
        respuestas: Vec<RespuestaDeMentira>,
    ) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        let hilo = std::thread::spawn(move || {
            let mut peticiones = Vec::new();
            for (estado, tipo, cuerpo) in respuestas {
                let (conexion, _) = escucha.accept().unwrap();
                let mut lector = BufReader::new(conexion);
                let mut peticion = String::new();
                let mut largo = 0;
                loop {
                    let mut linea = String::new();
                    lector.read_line(&mut linea).unwrap();
                    if linea.trim_end().is_empty() {
                        break;
                    }
                    if let Some(valor) = linea.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        largo = valor.trim().parse().unwrap();
                    }
                    peticion.push_str(&linea);
                }
                let mut leido = vec![0u8; largo];
                lector.read_exact(&mut leido).unwrap();
                peticion.push_str(&String::from_utf8_lossy(&leido));
                let respuesta = format!(
                    "HTTP/1.1 {estado} X\r\nContent-Type: {tipo}\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                    cuerpo.len()
                );
                lector.get_mut().write_all(respuesta.as_bytes()).unwrap();
                peticiones.push(peticion);
            }
            peticiones
        });
        (puerto, hilo)
    }

    /// Unas sondas que hablan con el servidor de mentira del `puerto`, con una ventana pequeña
    /// para que la petición que no cabe no pese.
    fn con_las_sondas<T>(puerto: u16, sondear: impl FnOnce(&mut SondasDelMotor) -> T) -> T {
        let mut config = configuracion_de_prueba();
        config.puerto = puerto;
        config.contexto = 512;
        config.paralelo = 2;
        let modelo = Path::new("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, modelo, modelo, ClaveDelMotor::de_texto("c"));
        sondear(&mut sondas)
    }

    fn json(estado: u16, cuerpo: &str) -> RespuestaDeMentira {
        (estado, JSON, cuerpo.to_string())
    }

    /// La cuenta de tokens pide la plantilla y luego `/tokenize`, y cuenta la lista que vuelve.
    #[test]
    fn la_tokenizacion_cuenta_la_lista_de_tokens() {
        let (puerto, hilo) = servidor_de_respuestas(vec![
            json(200, r#"{"prompt":"hola"}"#),
            json(200, r#"{"tokens":[1,2,3]}"#),
        ]);
        assert_eq!(con_las_sondas(puerto, |s| s.tokenizar()), Ok(3));
        let peticiones = hilo.join().unwrap();
        assert!(peticiones[0].starts_with("POST /apply-template "));
        assert!(peticiones[1].starts_with("POST /tokenize "));
        assert!(peticiones[1].contains("Bearer c"), "{}", peticiones[1]);
    }

    #[test]
    fn una_tokenizacion_sin_lista_de_tokens_falla() {
        let (puerto, hilo) = servidor_de_respuestas(vec![
            json(200, r#"{"prompt":"hola"}"#),
            json(200, r#"{"n_tokens":3}"#),
        ]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.tokenizar()),
            Err(CausaDelFallo::TokenizacionFallida)
        );
        hilo.join().unwrap();
    }

    #[test]
    fn una_tokenizacion_rechazada_falla() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(404, r#"{"error":{}}"#)]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.tokenizar()),
            Err(CausaDelFallo::TokenizacionFallida)
        );
        hilo.join().unwrap();
    }

    /// La conversación declara la herramienta de prueba y acepta una llamada a ella en streaming.
    #[test]
    fn una_llamada_a_la_herramienta_en_streaming_tiene_la_forma_esperada() {
        let flujo = [
            r#"data: {"choices":[{"finish_reason":null,"delta":{"tool_calls":[{"index":0,"id":"l1","type":"function","function":{"name":"anotar","arguments":"{\"texto\":\"hola\"}"}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
            "data: [DONE]",
        ]
        .map(|trozo| format!("{trozo}\n\n"))
        .concat();
        let (puerto, hilo) = servidor_de_respuestas(vec![(200, FLUJO, flujo)]);
        assert_eq!(con_las_sondas(puerto, |s| s.conversar()), Ok(()));
        let peticion = hilo.join().unwrap().remove(0);
        assert!(peticion.starts_with("POST /v1/chat/completions "));
        // El cuerpo va sangrado: se busca el nombre, no el par entero.
        assert!(peticion.contains(r#""anotar""#), "{peticion}");
    }

    #[test]
    fn una_respuesta_sin_la_forma_de_una_conversacion_falla() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(200, r#"{"resultado":"hola"}"#)]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.conversar()),
            Err(CausaDelFallo::FormaDeRespuestaDistinta)
        );
        hilo.join().unwrap();
    }

    /// La petición que no cabe pide el doble de la ventana de una conversación y devuelve el
    /// tipo del rechazo.
    #[test]
    fn la_peticion_que_no_cabe_devuelve_el_desbordamiento_reconocido() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(
            400,
            r#"{"error":{"code":400,"message":"no cabe","type":"exceed_context_size_error"}}"#,
        )]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.desbordar()),
            Ok(Some(TipoDeRechazo::VentanaDesbordada))
        );
        let peticion = hilo.join().unwrap().remove(0);
        // 512 de contexto en 2 conversaciones son 256 por conversación; el doble, 512 palabras.
        assert_eq!(peticion.matches(PALABRA_DE_RELLENO).count(), 512);
    }

    #[test]
    fn un_rechazo_de_otro_tipo_se_devuelve_tal_cual() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(
            400,
            r#"{"error":{"code":400,"message":"mal","type":"invalid_request_error"}}"#,
        )]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.desbordar()),
            Ok(Some(TipoDeRechazo::PeticionInvalida))
        );
        hilo.join().unwrap();
    }

    #[test]
    fn un_rechazo_de_tipo_desconocido_no_se_toma_por_desbordamiento() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(
            500,
            r#"{"error":{"code":500,"message":"?","type":"tipo_inventado"}}"#,
        )]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.desbordar()),
            Ok(Some(TipoDeRechazo::Otro))
        );
        hilo.join().unwrap();
    }

    #[test]
    fn una_peticion_demasiado_grande_que_se_acepta_no_tiene_rechazo() {
        let flujo = [
            r#"data: {"choices":[{"finish_reason":"stop","delta":{"content":"vale"}}]}"#,
            "data: [DONE]",
        ]
        .map(|trozo| format!("{trozo}\n\n"))
        .concat();
        let (puerto, hilo) = servidor_de_respuestas(vec![(200, FLUJO, flujo)]);
        assert_eq!(con_las_sondas(puerto, |s| s.desbordar()), Ok(None));
        hilo.join().unwrap();
    }

    /// Las líneas que pasan al registro se apuntan una vez cada una.
    #[test]
    fn las_lineas_vistas_se_apuntan_sin_repetir() {
        let vistas = LineasVistas::default();
        for _ in 0..2 {
            vistas.anotar(EventoTecnico::LineaDelMotor {
                marca: None,
                nivel: 'I',
                componente: "srv",
                funcion: "load_model",
                campos: Vec::new(),
                modelo: None,
            });
        }
        vistas.anotar(EventoTecnico::LineasDelMotorOmitidas { cuantas: 3 });
        assert_eq!(*vistas.0.lock().unwrap(), vec![("srv", "load_model")]);
    }

    /// Un motor que rechaza una opción se detiene y dice por qué: la comprobación lo lee de su
    /// salida. El motor de mentira es un guion que escribe lo mismo que llama-server.
    #[test]
    fn un_motor_que_rechaza_una_opcion_se_reconoce() {
        let carpeta = tempfile::tempdir().unwrap();
        let binario = guion_que_falla(carpeta.path(), "error: invalid argument: --n-cpu-ffn");
        let modelo = carpeta.path().join("m.gguf");
        std::fs::write(&modelo, b"no es un gguf").unwrap();
        let mut config = configuracion_de_prueba();
        let libre = puerto_libre();
        config.puerto = libre.numero();
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        assert_eq!(sondas.arrancar(), Err(CausaDelFallo::OpcionRechazada));
    }

    /// Un motor que solo rechaza una opción del reparto, que la configuración de fábrica no pide,
    /// tampoco pasa: la comprobación prueba todas las del reparto.
    #[test]
    fn un_motor_que_rechaza_una_opcion_del_reparto_no_pasa_aunque_la_configuracion_no_la_use() {
        let carpeta = tempfile::tempdir().unwrap();
        let binario = guion_que_rechaza(carpeta.path(), "--n-cpu-moe");
        let modelo = carpeta.path().join("m.gguf");
        std::fs::write(&modelo, b"no es un gguf").unwrap();
        let mut config = configuracion_de_prueba();
        let libre = puerto_libre();
        config.puerto = libre.numero();
        assert_eq!(config.reparto, crate::config::RepartoDeMemoria::default());
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        assert_eq!(
            sondas.aceptar_opciones(),
            Err(CausaDelFallo::OpcionRechazada)
        );
    }

    /// Las opciones del reparto que solo pone la configuración de prueba (la caché en la CPU, el
    /// modo de carga y los tensores en la CPU) también se prueban: con la configuración de fábrica
    /// ninguna sale en la línea del ciclo, y un motor que rechace cualquiera de ellas no pasa.
    #[test]
    fn se_prueban_las_opciones_que_solo_pone_la_configuracion_de_prueba() {
        for opcion in ["--no-kv-offload", "--load-mode", "--override-tensor"] {
            let carpeta = tempfile::tempdir().unwrap();
            let binario = guion_que_rechaza(carpeta.path(), opcion);
            let modelo = carpeta.path().join("m.gguf");
            std::fs::write(&modelo, b"no es un gguf").unwrap();
            let mut config = configuracion_de_prueba();
            let libre = puerto_libre();
            config.puerto = libre.numero();
            let mut sondas =
                SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
            assert_eq!(
                sondas.aceptar_opciones(),
                Err(CausaDelFallo::OpcionRechazada),
                "{opcion}"
            );
        }
    }

    /// Un motor que acepta todas las opciones con `--help` y termina con 0 pasa el primer punto;
    /// sin `--help` no carga nada y termina con 1, así que el arranque falla después.
    #[test]
    fn un_motor_que_acepta_las_opciones_pasa_el_primer_punto() {
        let carpeta = tempfile::tempdir().unwrap();
        let binario = guion_que_solo_acepta_la_ayuda(carpeta.path());
        let modelo = carpeta.path().join("m.gguf");
        std::fs::write(&modelo, b"no es un gguf").unwrap();
        let mut config = configuracion_de_prueba();
        let libre = puerto_libre();
        config.puerto = libre.numero();
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        let comprobacion = crate::motor::comprobacion::comprobar(&mut sondas, 1_024, 1);
        assert_eq!(comprobacion.puntos[0], (Punto::Opciones, Estado::Bien));
        assert_eq!(
            comprobacion.puntos[1],
            (Punto::Salud, Estado::Falla(CausaDelFallo::NoArranca))
        );
    }

    /// Con un binario que no existe, la tabla no dice que aceptó las opciones: falla ahí.
    #[test]
    fn un_binario_que_no_existe_falla_en_las_opciones() {
        let carpeta = tempfile::tempdir().unwrap();
        let mut config = configuracion_de_prueba();
        let libre = puerto_libre();
        config.puerto = libre.numero();
        let binario = carpeta.path().join("no-existe");
        let modelo = carpeta.path().join("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        let comprobacion = crate::motor::comprobacion::comprobar(&mut sondas, 1_024, 1);
        assert_eq!(
            comprobacion.puntos[0],
            (Punto::Opciones, Estado::Falla(CausaDelFallo::NoArranca))
        );
        assert_eq!(comprobacion.puntos[1], (Punto::Salud, Estado::SinMirar));
    }

    /// Unas sondas con ese motor y un modelo de mentira, y lo que contesta el primer punto.
    fn las_opciones_de(binario: &Path) -> (Result<(), CausaDelFallo>, Option<NoEmpieza>) {
        let config = configuracion_de_prueba();
        let modelo = binario.with_file_name("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, binario, &modelo, ClaveDelMotor::de_texto("c"));
        let resultado = sondas.aceptar_opciones();
        (resultado, sondas.por_que_no_empieza().cloned())
    }

    /// Un motor de mentira que termina con `codigo` sin decir nada.
    fn guion_que_sale_con(carpeta: &Path, codigo: i32) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = (carpeta.join("motor.cmd"), format!("@exit {codigo}\r\n"));
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!("#!/bin/sh\nexit {codigo}\n"),
        );
        escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// Un motor sin sus bibliotecas, o que se cae al empezar, no llega a leer las opciones: no es
    /// que rechace una, que haría descartar la compilación a la primera, y se dice cómo reponerlo.
    #[test]
    fn un_motor_que_no_empieza_no_es_que_rechace_una_opcion() {
        #[cfg(windows)]
        let (sin_bibliotecas, caido) = (
            windows_sys::Win32::Foundation::STATUS_DLL_NOT_FOUND,
            windows_sys::Win32::Foundation::STATUS_ACCESS_VIOLATION,
        );
        #[cfg(not(windows))]
        let (sin_bibliotecas, caido) = (127, 128 + 11);
        for (codigo, dice, es_de_sus_ficheros) in [
            (sin_bibliotecas, "falta alguna de las bibliotecas", true),
            (caido, "se cayó nada más empezar", false),
        ] {
            let carpeta = tempfile::tempdir().unwrap();
            let (resultado, no_empieza) =
                las_opciones_de(&guion_que_sale_con(carpeta.path(), codigo));
            assert_eq!(resultado, Err(CausaDelFallo::NoArranca), "{codigo}");
            let no_empieza = no_empieza.unwrap();
            assert!(no_empieza.motivo.contains(dice), "{no_empieza:?}");
            assert!(
                no_empieza.motivo.contains("--motor-anterior"),
                "{no_empieza:?}"
            );
            assert_eq!(no_empieza.es_de_sus_ficheros, es_de_sus_ficheros);
        }

        // Uno que rechaza una opción no está dañado.
        let rechaza = tempfile::tempdir().unwrap();
        let (_, no_empieza) = las_opciones_de(&guion_que_rechaza(rechaza.path(), "--n-cpu-moe"));
        assert_eq!(no_empieza, None);
    }

    /// En Linux, uno con una biblioteca cortada, que muere con `SIGBUS` (128 más 7), y uno que pide un
    /// sistema más nuevo tampoco rechazan una opción, y no hay nada que contarle al autor.
    #[test]
    #[cfg(target_os = "linux")]
    fn un_motor_con_una_biblioteca_cortada_o_de_otro_sistema_no_rechaza_una_opcion() {
        let falta = "motor: /lib/libc.so.6: version `GLIBC_2.99' not found (required by motor)";
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("mi: motor");
        std::fs::create_dir(&carpeta).unwrap();
        for (nombre, orden, dice) in [
            (
                "cortada",
                "exit 135".to_string(),
                "falta alguna de las bibliotecas",
            ),
            (
                "otro",
                format!("echo \"{}\" >&2; exit 1", falta.replace('`', "\\`")),
                falta,
            ),
            (
                "dos-puntos",
                "echo \"$0: ${0%/*}/libf.so: version \\`V1' not found (required by $0)\" >&2; exit 1"
                    .to_string(),
                "version `V1' not found (required by ",
            ),
            (
                "guion",
                "m=${0%/*}/el-de-verdad; echo \"$m: ${0%/*}/libf.so: version \\`V1' not found \
                 (required by $m)\" >&2; exit 1"
                    .to_string(),
                "el-de-verdad: ",
            ),
        ] {
            let motor = carpeta.join(nombre);
            escribir_guion_ejecutable(&motor, &format!("#!/bin/sh\n{orden}\n"));
            let (resultado, no_empieza) = las_opciones_de(&motor);
            assert_eq!(resultado, Err(CausaDelFallo::NoArranca), "{nombre}");
            let no_empieza = no_empieza.unwrap();
            assert!(no_empieza.motivo.contains(dice), "{no_empieza:?}");
            assert!(no_empieza.es_de_sus_ficheros, "{no_empieza:?}");
        }
    }

    /// Un `llama-server` dañado o de otro procesador no arranca, y se dice que lo está y cómo
    /// reponerlo.
    #[test]
    fn un_motor_danado_dice_que_lo_esta() {
        use crate::plataforma::ejecutable_danado::pruebas_apoyo::ejecutables_danados;
        let reponer = if cfg!(windows) {
            "-Rehacer -SinModelo"
        } else {
            "--rehacer --sin-modelo"
        };
        let carpeta = tempfile::tempdir().unwrap();
        for danado in ejecutables_danados(carpeta.path()) {
            let (resultado, no_empieza) = las_opciones_de(&danado);
            assert_eq!(resultado, Err(CausaDelFallo::NoArranca), "{danado:?}");
            let no_empieza = no_empieza.unwrap();
            assert!(no_empieza.es_de_sus_ficheros, "{danado:?}");
            let motivo = no_empieza.motivo;
            assert!(motivo.contains("dañado o incompleto"), "{motivo}");
            assert!(motivo.contains(reponer), "{motivo}");
        }
    }

    /// Con otro servidor en el puerto no se lanza nada: contestaría él por el motor.
    #[test]
    fn con_el_puerto_ocupado_no_se_arranca() {
        // Un servidor que contesta 503 en `/health`, como un llama-server que carga.
        let (puerto, hilo) = servidor_de_respuestas(vec![json(503, "{}")]);
        let carpeta = tempfile::tempdir().unwrap();
        let mut config = configuracion_de_prueba();
        config.puerto = puerto;
        let binario = carpeta.path().join("no-existe");
        let modelo = carpeta.path().join("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        assert_eq!(sondas.arrancar(), Err(CausaDelFallo::PuertoOcupado));
        hilo.join().unwrap();
    }

    /// Si `/props` no contesta con la ventana, la causa es la ventana, no otra.
    #[test]
    fn sin_propiedades_la_causa_es_la_ventana() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(500, r#"{"error":{}}"#)]);
        assert_eq!(
            con_las_sondas(puerto, |s| s.ventana()),
            Err(CausaDelFallo::VentanaDistinta)
        );
        hilo.join().unwrap();
    }

    /// Con un contexto que no es múltiplo de 256 y dos conversaciones, la petición que no cabe
    /// pide el doble de la ventana que reparte llama.cpp: 513 pasa a 768, 384 por conversación,
    /// que se redondea a 512; el doble, 1 024 palabras.
    #[test]
    fn la_peticion_que_no_cabe_usa_la_ventana_redondeada() {
        let (puerto, hilo) = servidor_de_respuestas(vec![json(
            400,
            r#"{"error":{"code":400,"message":"no cabe","type":"exceed_context_size_error"}}"#,
        )]);
        let mut config = configuracion_de_prueba();
        config.puerto = puerto;
        config.contexto = 513;
        config.paralelo = 2;
        let modelo = Path::new("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, modelo, modelo, ClaveDelMotor::de_texto("c"));
        assert_eq!(
            sondas.desbordar(),
            Ok(Some(TipoDeRechazo::VentanaDesbordada))
        );
        let peticion = hilo.join().unwrap().remove(0);
        assert_eq!(peticion.matches(PALABRA_DE_RELLENO).count(), 1_024);
    }

    #[test]
    fn un_binario_que_no_existe_no_arranca() {
        let carpeta = tempfile::tempdir().unwrap();
        let mut config = configuracion_de_prueba();
        let libre = puerto_libre();
        config.puerto = libre.numero();
        let binario = carpeta.path().join("no-existe");
        let modelo = carpeta.path().join("m.gguf");
        let mut sondas =
            SondasDelMotor::nuevas(&config, &binario, &modelo, ClaveDelMotor::de_texto("c"));
        assert_eq!(sondas.arrancar(), Err(CausaDelFallo::NoArranca));
    }

    fn configuracion_de_prueba() -> MotorConfig {
        let config: crate::config::Config =
            toml::from_str("[motor]\nmodelo = \"m.gguf\"\nespera_de_carga_segundos = 20\n")
                .unwrap();
        config.motor
    }

    /// Un puerto donde no escucha nadie, reservado mientras viva lo que devuelve: se guarda en la
    /// prueba con `let` para que dure hasta el final (`red::puerto_sin_escucha`).
    fn puerto_libre() -> PuertoSinEscucha {
        PuertoSinEscucha::reservar()
    }

    /// Un guion que hace como llama-server con una opción que no tiene: si entre sus argumentos
    /// está `opcion`, lo dice y termina con 1; si no, termina con 0, como con `--help`.
    fn guion_que_rechaza(carpeta: &Path, opcion: &str) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            format!(
                "@echo %* | findstr /C:\"{opcion}\" >nul && (\r\n\
                 @echo error: invalid argument: {opcion} 1>&2\r\n\
                 @exit /b 1\r\n)\r\n@exit /b 0\r\n"
            ),
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = '{opcion}' ]; then\n    \
                 echo 'error: invalid argument: {opcion}' >&2\n    exit 1\n  fi\ndone\nexit 0\n"
            ),
        );
        escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// Un guion que termina con 0 si entre sus argumentos está `--help`, como llama-server cuando
    /// acepta todas las opciones, y con 1 sin escribir nada si no.
    fn guion_que_solo_acepta_la_ayuda(carpeta: &Path) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            "@echo %* | findstr /C:\"--help\" >nul && (\r\n@exit /b 0\r\n)\r\n@exit /b 1\r\n",
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = '--help' ]; then\n    \
             exit 0\n  fi\ndone\nexit 1\n",
        );
        escribir_guion_ejecutable(&ruta, guion);
        ruta
    }

    /// Un guion que escribe `texto` en la salida de errores y termina con 1, sin mirar sus
    /// argumentos.
    fn guion_que_falla(carpeta: &Path, texto: &str) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            format!("@echo {texto} 1>&2\r\n@exit /b 1\r\n"),
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!("#!/bin/sh\necho '{texto}' >&2\nexit 1\n"),
        );
        escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }
}
