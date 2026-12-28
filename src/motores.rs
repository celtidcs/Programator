//! Los motores del ciclo: qué modelo atiende cada encargo y cómo se prepara su `llama-server`.
//!
//! Junta las piezas que ya existen por separado: la línea `Clase:` del encargo
//! (`arnes::clase_pedida`), la elección por el registro de modelos (`revision::eleccion`) y la
//! preparación del motor (`motores::preparar`). La pasada solo ve el rasgo [`Motores`].
//!
//! Lo que se mide (registro, tarjeta, ficheros de la carpeta de modelos) se lee una vez al crear
//! [`MotoresDelCiclo`], al principio de cada pasada; lo que se decide con esas medidas está en
//! funciones puras, probadas aparte.

mod decision_de_la_carga;
pub mod preparar;

use crate::arnes::clase_pedida::{clase_pedida, mensaje_clase_desconocida, ClasePedida};
use crate::arnes::espacio::ruta_del_encaje_historico;
use crate::arnes::sesion::{Espera, EstadoMotor, ModeloPedido, Motores, Preparacion, SinModelo};
use crate::config::{Config, MotorConfig};
use crate::error::Resultado;
use crate::motor::encaje::RepartoMedido;
use crate::motor::encaje_historico::{self, Memoria};
use crate::motor::fichero_de_modelo;
use crate::motor::gguf;
use crate::motor::hardware::{describir_gpu, Memorias};
use crate::motor::modelo_entero::por_que_no_esta_entero;
use crate::motor::proceso::{hay_servidor, EstadoServidor, ServidorLocal};
use crate::motores::decision_de_la_carga::por_que_no_se_atiende;
use crate::motores::preparar::{
    asegurar_motor_para, esperar_motor_para, medida_que_vale, medida_registrada, PedidoDeMotor,
};
use crate::protocolo::Encargo;
use crate::registro::con_sus_tandas::leer_para_decidir;
use crate::registro::{mensajes, modelo};
use crate::reloj::RelojReal;
use crate::revision::donde_se_cargan::DondeSeCargan;
use crate::revision::eleccion::{elegir_modelo, Eleccion, ModeloEnUso};
use crate::revision::mensajes::mensaje_del_suplente;
use crate::revision::motor_del_equipo::MotorDelEquipo;
use crate::terminal::Terminal;
use crate::unidades::BYTES_POR_MIB;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Los motores de una pasada del ciclo, con el servidor propio que vive mientras dura el programa.
pub struct MotoresDelCiclo<'a> {
    config: &'a Config,
    servidor: &'a RefCell<Option<ServidorLocal>>,
    registro: modelo::Registro,
    tarjeta: Option<String>,
    en_modelos: Vec<(String, u64)>,
    /// El motor instalado: un modelo que no carga no se elige para ninguna clase. Se le pregunta
    /// su compilación solo si hace falta elegir.
    motor: MotorDelEquipo,
    /// La carpeta de trabajo, dentro de la que va `historial`.
    carpeta: PathBuf,
    /// Dónde se anota la línea de memoria de cada encargo.
    historial: PathBuf,
    /// Por dónde se avisa de lo que no impide atender: un registro ilegible, una memoria sin anotar.
    terminal: &'a dyn Terminal,
    /// El registro técnico de la sesión, para la salida del motor que se arranque.
    registro_tecnico: std::sync::Arc<dyn crate::registro_tecnico::RegistroTecnico>,
}

impl<'a> MotoresDelCiclo<'a> {
    /// Lee el registro, mide la tarjeta y lista la carpeta de modelos. Nada de esto impide
    /// atender: sin registro o sin carpeta, todo va al modelo por defecto.
    pub fn nuevo(
        config: &'a Config,
        servidor: &'a RefCell<Option<ServidorLocal>>,
        carpeta: &Path,
        terminal: &'a dyn Terminal,
    ) -> Self {
        let registro = leer_para_decidir(config).unwrap_or_else(|fallo| {
            terminal.avisar(&mensajes::mensaje_registro_ilegible(&fallo));
            modelo::Registro::default()
        });
        let en_modelos = DondeSeCargan::de(config)
            .modelos_con_tamano()
            .unwrap_or_default();
        Self {
            config,
            servidor,
            registro,
            tarjeta: describir_gpu().map(|gpu| gpu.nombre),
            en_modelos,
            motor: MotorDelEquipo::de_la_configuracion(config),
            carpeta: carpeta.to_path_buf(),
            historial: ruta_del_encaje_historico(carpeta, &config.agente.nombre),
            terminal,
            registro_tecnico: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        }
    }

    /// El registro técnico de la sesión, al que va la salida del motor que se arranque. Sin él,
    /// uno nulo.
    pub fn con_registro_tecnico(
        mut self,
        registro: std::sync::Arc<dyn crate::registro_tecnico::RegistroTecnico>,
    ) -> Self {
        self.registro_tecnico = registro;
        self
    }

    /// Si contesta en el puerto un servidor que no arrancó este proceso.
    fn hay_un_servidor_ajeno(&self) -> bool {
        self.servidor.borrow().is_none()
            && matches!(
                hay_servidor(
                    self.config.motor.puerto,
                    crate::motor::clave::vigente(self.config).as_ref()
                ),
                EstadoServidor::Listo
            )
    }
}

impl Motores for MotoresDelCiclo<'_> {
    fn modelo_para(&self, encargo: &Encargo) -> ModeloPedido {
        let clase = clase_pedida(&encargo.texto);
        let carpeta = self
            .config
            .resolver(&self.config.revision.carpeta_de_modelos);
        let se_cargan = DondeSeCargan::de(self.config);
        let lo_carga = |nombre: &str| se_cargan.lo_carga(&self.motor, &self.en_modelos, nombre);
        let por_defecto = self
            .config
            .ruta_del_modelo()
            .map(|modelo| ruta_del_modelo(&modelo.ruta));
        let en_uso = self.config.nombre_del_modelo();
        // El que ya está cargado atiende aunque se haya borrado su fichero, y un servidor ajeno
        // atiende con el suyo.
        let falta = self.config.falta_el_modelo()
            && (por_defecto.is_none() || self.cargado() != por_defecto)
            && !self.hay_un_servidor_ajeno();
        let eleccion = elegir_modelo(
            &self.registro,
            &clase,
            self.tarjeta.as_deref(),
            &self.en_modelos,
            en_uso
                .as_deref()
                .map(|nombre| ModeloEnUso { nombre, falta }),
            &lo_carga,
        );
        modelo_pedido(
            &eleccion,
            &clase,
            |nombre| {
                // Las notas del configurado son las del suyo, no las de otro con el mismo nombre.
                if let Some(ruta) = se_cargan.el_configurado(nombre) {
                    return Some(ruta_del_modelo(ruta));
                }
                fichero_del_modelo(&self.en_modelos, nombre)
                    .map(|fichero| ruta_del_modelo(&carpeta.join(fichero)))
            },
            por_defecto,
        )
    }

    /// Solo si el proceso sigue vivo: uno que se cerró no tiene nada cargado.
    fn cargado(&self) -> Option<String> {
        self.servidor
            .borrow()
            .as_ref()
            .filter(|s| s.sigue_vivo())
            .map(|s| ruta_del_modelo(s.modelo()))
    }

    fn preparar(&mut self, modelo: Option<&str>, espera: Espera) -> Resultado<Preparacion> {
        let config = self.config;
        // Antes de lanzar nada: si el modelo pedido falta o no cabe, no se intenta. El que ya está
        // cargado no se vuelve a pesar, y con un servidor ajeno respondiendo se usa ese, tenga el
        // modelo que tenga.
        let por_pesar = modelo.filter(|m| self.cargado().as_deref() != Some(*m));
        if let Some(ruta) = por_pesar.filter(|_| !self.hay_un_servidor_ajeno()) {
            let equipo = Memorias::medir();
            if let Some(sin_modelo) = sin_modelo_por(&config.motor, Path::new(ruta), &equipo) {
                return Ok(Preparacion::SinModelo(sin_modelo));
            }
        }
        let pedido = PedidoDeMotor {
            modelo,
            muestreo: &config.muestreo,
            medida: &|ruta, tarjeta| medida_registrada(config, ruta, tarjeta, self.terminal),
            terminal: self.terminal,
            registro: std::sync::Arc::clone(&self.registro_tecnico),
        };
        let mut servidor = self.servidor.borrow_mut();
        let preparado = if espera == Espera::HastaElTope {
            let tope = Duration::from_secs(config.motor.espera_de_carga_segundos);
            let reloj = &mut RelojReal::desde_ahora();
            match esperar_motor_para(config, &pedido, &mut servidor, tope, reloj)? {
                Some(preparado) => preparado,
                None => return Ok(Preparacion::TiempoAgotado),
            }
        } else {
            asegurar_motor_para(config, &pedido, &mut servidor)?
        };
        Ok(match preparado.estado {
            EstadoMotor::Disponible(motor) => Preparacion::Listo {
                motor,
                procedencia: preparado.procedencia,
            },
            EstadoMotor::Esperando => Preparacion::Cargando,
        })
    }

    fn tras_el_encargo(&mut self) -> Option<String> {
        let memoria = {
            let servidor = self.servidor.borrow();
            let propio = servidor.as_ref()?;
            let modelo = nombre_del_fichero(propio.modelo());
            Memoria {
                capas: propio.capas_gpu().numero(),
                reparto: RepartoMedido::de(&self.config.motor, propio.en_cpu()),
                medida: self.tarjeta.as_deref().and_then(|tarjeta| {
                    medida_que_vale(
                        self.registro.clone(),
                        &self.config.motor.reparto,
                        propio.modelo(),
                        tarjeta,
                    )
                }),
                capas_totales: capas_del_modelo(propio.modelo()),
                libre_antes_mib: propio.vram_libre_antes().map(|b| b / BYTES_POR_MIB),
                motor_mib: propio.vram_ocupada_mib(),
                libre_despues_mib: describir_gpu().map(|gpu| gpu.vram_libre / BYTES_POR_MIB),
                modelo,
            }
        };
        let linea = encaje_historico::linea_de_memoria(&memoria);
        let marca = crate::protocolo::marca_de_tiempo_actual();
        if let Err(fallo) = encaje_historico::registrar(
            &self.carpeta,
            &self.historial,
            &format!("{marca} · {linea}"),
        ) {
            self.terminal
                .avisar(&encaje_historico::mensaje_fallo_registrar(
                    &self.historial,
                    &fallo,
                ));
        }
        Some(match encaje_historico::aviso_menos_capas(&memoria) {
            Some(aviso) => format!("{linea}\n\n{aviso}"),
            None => linea,
        })
    }
}

/// La ruta de un modelo como texto, con un solo separador: la pasada compara estos textos para
/// agrupar los encargos y para saber si su modelo es el cargado, y en Windows
/// `modelos/devstral.gguf` (del TOML) y `modelos\devstral.gguf` (de la carpeta) son el mismo.
fn ruta_del_modelo(ruta: &Path) -> String {
    ruta.components().collect::<PathBuf>().display().to_string()
}

/// El nombre del modelo tal como lo conoce el registro.
fn nombre_del_fichero(ruta: &Path) -> String {
    fichero_de_modelo::nombre_de_modelo(ruta).unwrap_or_else(|| ruta.display().to_string())
}

/// Las capas del modelo, de su cabecera GGUF. Si no se deja leer, no se sabe.
fn capas_del_modelo(ruta: &Path) -> Option<u32> {
    gguf::leer_modelo(ruta)
        .ok()?
        .metadatos
        .numero_capas
        .and_then(|capas| u32::try_from(capas).ok())
}

/// El fichero con que se carga el modelo de la carpeta que se llama `nombre`.
fn fichero_del_modelo<'m>(en_modelos: &'m [(String, u64)], nombre: &str) -> Option<&'m str> {
    en_modelos
        .iter()
        .map(|(fichero, _)| fichero.as_str())
        .find(|fichero| {
            fichero_de_modelo::nombre_de_modelo(Path::new(fichero)).is_some_and(|s| s == nombre)
        })
}

/// Lo que se pide para un encargo a partir de la elección: el fichero del ganador o, si no lo
/// hay (o no se encuentra), el modelo por defecto; el aviso de una clase que no existe; y si pidió
/// una clase válida.
fn modelo_pedido(
    eleccion: &Eleccion,
    clase: &ClasePedida,
    ruta_de: impl Fn(&str) -> Option<String>,
    por_defecto: Option<String>,
) -> ModeloPedido {
    let modelo = eleccion.modelo.as_deref().and_then(ruta_de).or(por_defecto);
    let de_la_clase = match clase {
        ClasePedida::Desconocida(escrita) => Some(mensaje_clase_desconocida(escrita)),
        _ => None,
    };
    let avisos: Vec<String> = de_la_clase
        .into_iter()
        .chain(mensaje_del_suplente(eleccion))
        .collect();
    let aviso = (!avisos.is_empty()).then(|| avisos.join("\n\n"));
    ModeloPedido {
        modelo,
        aviso,
        por_clase: matches!(clase, ClasePedida::Valida(_)),
    }
}

/// Por qué no se atiende un encargo con el modelo de `ruta`, y si es porque el modelo no está
/// entero: le falta alguna parte o un fichero está cortado.
/// `None` si se intenta.
fn sin_modelo_por(config: &MotorConfig, ruta: &Path, equipo: &Memorias) -> Option<SinModelo> {
    let motivo = por_que_no_se_atiende(config, ruta, equipo)?;
    let incompleto = por_que_no_esta_entero(ruta).is_some();
    Some(SinModelo { motivo, incompleto })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::resultados::FilaDeDesempeno;
    use crate::revision::eleccion::Motivo;

    const FILA: FilaDeDesempeno = FilaDeDesempeno::Diagnostico;

    fn ganador(nombre: &str) -> Eleccion {
        Eleccion {
            modelo: Some(nombre.to_string()),
            motivo: Motivo::Ganador {
                fila: FILA,
                nota: 5.0,
            },
        }
    }

    fn ruta(nombre: &str) -> Option<String> {
        Some(format!("modelos/{nombre}.gguf"))
    }

    #[test]
    fn el_modelo_del_toml_y_el_de_la_carpeta_son_la_misma_ruta() {
        let raiz = Path::new("portable");
        assert_eq!(
            ruta_del_modelo(&raiz.join("modelos/devstral.gguf")),
            ruta_del_modelo(&raiz.join("modelos").join("devstral.gguf"))
        );
        assert_eq!(
            ruta_del_modelo(&raiz.join("./modelos/devstral.gguf")),
            ruta_del_modelo(&raiz.join("modelos").join("devstral.gguf"))
        );
    }

    /// De esto depende qué se le aconseja a quien encarga: completar el modelo o buscar otro.
    #[test]
    fn un_modelo_que_falta_y_uno_incompleto_no_se_confunden() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("p-00002-of-00002.gguf"), "").unwrap();
        let toml = "[motor]\nmodelo = \"m.gguf\"\n";
        let config = Config::interpretar(toml, Path::new("programator.toml")).unwrap();
        let sin_medir = Memorias {
            gpu: None,
            ram: None,
        };
        let por = |fichero: &str| {
            sin_modelo_por(&config.motor, &carpeta.path().join(fichero), &sin_medir)
        };
        let incompleto = por("p-00001-of-00002.gguf").unwrap();
        assert!(incompleto.incompleto);
        assert!(incompleto.motivo.contains("falta la parte 1 de 2"));
        std::fs::write(carpeta.path().join("cortado.gguf"), "GGUF").unwrap();
        let cortado = por("cortado.gguf").unwrap();
        assert!(cortado.incompleto);
        assert!(cortado.motivo.contains("no está entero"));
        assert!(cortado.motivo.contains("descargarlo"));
        let falta = por("no-esta.gguf").unwrap();
        assert!(!falta.incompleto);
        assert!(falta.motivo.contains("falta el fichero"));
    }

    #[test]
    fn el_nombre_del_modelo_es_su_fichero_sin_carpeta_ni_extension() {
        assert_eq!(
            nombre_del_fichero(Path::new("modelos/Devstral-Q4.gguf")),
            "Devstral-Q4"
        );
    }

    #[test]
    fn sin_fichero_legible_no_se_saben_las_capas_del_modelo() {
        assert_eq!(capas_del_modelo(Path::new("no/existe.gguf")), None);
    }

    #[test]
    fn el_fichero_del_modelo_se_busca_por_su_nombre_sin_extension() {
        let en_modelos = vec![("a.gguf".to_string(), 1), ("b-Q4.gguf".to_string(), 2)];
        assert_eq!(fichero_del_modelo(&en_modelos, "b-Q4"), Some("b-Q4.gguf"));
        assert_eq!(fichero_del_modelo(&en_modelos, "b"), None);
        let partido = vec![("p-00001-of-00002.gguf".to_string(), 3)];
        assert_eq!(
            fichero_del_modelo(&partido, "p"),
            Some("p-00001-of-00002.gguf")
        );
    }

    #[test]
    fn con_ganador_se_pide_su_fichero_y_se_marca_que_vino_por_clase() {
        let pedido = modelo_pedido(
            &ganador("rapido"),
            &ClasePedida::Valida(FILA),
            ruta,
            Some("defecto".into()),
        );
        assert_eq!(pedido.modelo.as_deref(), Some("modelos/rapido.gguf"));
        assert!(pedido.por_clase);
        assert_eq!(pedido.aviso, None);
    }

    /// Sin medidas ni modelos en la carpeta, y sin mirar la tarjeta del equipo.
    fn motores_de_prueba<'a>(
        config: &'a Config,
        servidor: &'a RefCell<Option<ServidorLocal>>,
        carpeta: &Path,
        terminal: &'a dyn Terminal,
    ) -> MotoresDelCiclo<'a> {
        MotoresDelCiclo {
            config,
            servidor,
            registro: modelo::Registro::default(),
            tarjeta: None,
            en_modelos: Vec::new(),
            motor: MotorDelEquipo::del_binario(None),
            carpeta: carpeta.to_path_buf(),
            historial: carpeta.join("historial.md"),
            terminal,
            registro_tecnico: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        }
    }

    /// La línea de memoria de la entrega y la del historial dicen lo que se pidió dejar en la RAM al
    /// lanzar el motor, que aquí es un guion que no hace nada.
    #[test]
    fn la_linea_de_memoria_dice_lo_que_el_motor_dejo_en_la_ram() {
        let carpeta = tempfile::tempdir().unwrap();
        let toml = "[motor]\nmodelo = \"m.gguf\"\ncache_en_cpu = true\n";
        let config = Config::interpretar(toml, Path::new("programator.toml")).unwrap();
        let (nombre, guion) = if cfg!(windows) {
            ("motor.cmd", "@exit 0\r\n")
        } else {
            ("motor.sh", "#!/bin/sh\nexit 0\n")
        };
        let binario = carpeta.path().join(nombre);
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&binario, guion);
        let motor = ServidorLocal::arrancar(
            &config.motor,
            &binario,
            Path::new("m.gguf"),
            crate::motor::proceso::Reparto {
                capas_gpu: crate::motor::encaje::CapasPedidas::Fijas(20),
                en_cpu: crate::motor::encaje::EnCpu {
                    expertos: 0,
                    ffn: 3,
                },
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &crate::motor::clave::ClaveDelMotor::de_texto("k"),
            std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();
        let servidor = RefCell::new(Some(motor));
        let mut motores = motores_de_prueba(&config, &servidor, carpeta.path(), &terminal);
        let linea = motores.tras_el_encargo().unwrap();
        let en_la_ram = "con la FFN de las 3 primeras capas y la caché en la RAM";
        assert!(linea.contains(en_la_ram), "{linea}");
        let historial = std::fs::read_to_string(carpeta.path().join("historial.md")).unwrap();
        assert!(historial.contains(en_la_ram), "{historial}");
    }

    /// Un encargo sin clase va al modelo de la configuración, escrito aquí con una parte cualquiera.
    #[test]
    fn el_modelo_por_defecto_es_el_fichero_con_que_se_carga() {
        let carpeta = tempfile::tempdir().unwrap();
        for parte in ["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"] {
            std::fs::write(carpeta.path().join(parte), "").unwrap();
        }
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"p-00002-of-00002.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();
        let sin_motor = RefCell::new(None);
        let motores = motores_de_prueba(&config, &sin_motor, carpeta.path(), &terminal);
        let pedido = motores.modelo_para(&Encargo {
            de: "codex.md".to_string(),
            texto: "Escribe una prueba".to_string(),
            forma: crate::protocolo::encargo::Forma::Linea,
            latido: None,
        });
        assert_eq!(
            pedido.modelo.map(PathBuf::from),
            Some(carpeta.path().join("p-00001-of-00002.gguf"))
        );
    }

    /// Sin el fichero del modelo por defecto atiende su suplente, con clase o sin ella, y se dice. Con
    /// el fichero en su sitio, él.
    #[test]
    fn si_falta_el_modelo_por_defecto_atiende_su_suplente_y_se_dice() {
        let carpeta = tempfile::tempdir().unwrap();
        let modelos = carpeta.path().join("modelos");
        std::fs::create_dir(&modelos).unwrap();
        let puerto = crate::red::puerto_sin_escucha::PuertoSinEscucha::reservar();
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(
            &toml,
            format!(
                "[motor]\nmodelo = \"modelos/a.gguf\"\npuerto = {}\n",
                puerto.numero()
            ),
        )
        .unwrap();
        let config = Config::cargar(&toml).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();
        let sin_motor = RefCell::new(None);
        let mut motores = motores_de_prueba(&config, &sin_motor, carpeta.path(), &terminal);
        for (nombre, nota) in [("c", 4.0), ("b", 5.0)] {
            let mut entrada = modelo::pruebas::entrada_de_ejemplo();
            entrada.nombre = nombre.into();
            entrada.retirado_el = None;
            entrada.encargos_evaluados = None;
            entrada.familias.criterio = Some(nota);
            for clase in &mut entrada.clase {
                clase.nota = Some(nota);
            }
            motores.tarjeta = Some(entrada.tarjeta.clone());
            motores.registro.modelo.push(entrada);
            motores.en_modelos.push((format!("{nombre}.gguf"), 1));
        }
        let pedir = |motores: &MotoresDelCiclo, texto: &str| {
            let pedido = motores.modelo_para(&Encargo {
                de: "codex.md".to_string(),
                texto: texto.to_string(),
                forma: crate::protocolo::encargo::Forma::Linea,
                latido: None,
            });
            let modelo = pedido.modelo.map(PathBuf::from);
            let nombre = modelo.and_then(|ruta| fichero_de_modelo::nombre_de_modelo(&ruta));
            (nombre, pedido.aviso)
        };
        for texto in ["Haz esto", "Haz esto\nClase: diagnóstico"] {
            let (atiende, aviso) = pedir(&motores, texto);
            assert_eq!(atiende.as_deref(), Some("b"), "{texto}");
            let aviso = aviso.unwrap();
            for esperado in ["«a»", "«b»", "provisional", "no se han podido comparar"] {
                assert!(aviso.contains(esperado), "{esperado}: {aviso}");
            }
        }
        std::fs::write(modelos.join("a.gguf"), "").unwrap();
        assert_eq!(pedir(&motores, "Haz esto"), (Some("a".to_string()), None));
    }

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre: cuenta la
    /// medida del suyo, y si gana la clase atiende el suyo. Si falta, el de la carpeta de modelos.
    #[test]
    fn si_el_configurado_gana_la_clase_atiende_su_fichero_y_no_otro_con_su_nombre() {
        let carpeta = tempfile::tempdir().unwrap();
        for (donde, contenido) in [("modelos", "uno"), ("otra", "uno más grande")] {
            std::fs::create_dir(carpeta.path().join(donde)).unwrap();
            std::fs::write(carpeta.path().join(donde).join("a.gguf"), contenido).unwrap();
        }
        let toml = carpeta.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"otra/a.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let terminal = crate::terminal::TerminalDeMentira::default();
        let sin_motor = RefCell::new(None);
        for (donde, pesa) in [("otra", 15), ("modelos", 3)] {
            let mut motores =
                MotoresDelCiclo::nuevo(&config, &sin_motor, carpeta.path(), &terminal);
            assert_eq!(motores.en_modelos, [("a.gguf".to_string(), pesa)]);
            let mut entrada = modelo::pruebas::entrada_de_ejemplo();
            entrada.nombre = "a".into();
            entrada.retirado_el = None;
            for clase in &mut entrada.clase {
                clase.nota = Some(4.0);
            }
            motores.tarjeta = Some(entrada.tarjeta.clone());
            motores.registro.modelo = vec![entrada];
            let pedido = motores.modelo_para(&Encargo {
                de: "codex.md".to_string(),
                texto: "Haz esto\nClase: diagnóstico".to_string(),
                forma: crate::protocolo::encargo::Forma::Linea,
                latido: None,
            });
            let esperado = carpeta.path().join(donde).join("a.gguf");
            assert_eq!(pedido.modelo.map(PathBuf::from), Some(esperado));
            let _ = std::fs::remove_file(carpeta.path().join("otra/a.gguf"));
        }
    }

    #[test]
    fn si_el_fichero_del_ganador_no_aparece_se_usa_el_de_por_defecto() {
        let pedido = modelo_pedido(
            &ganador("rapido"),
            &ClasePedida::Valida(FILA),
            |_| None,
            Some("defecto".into()),
        );
        assert_eq!(pedido.modelo.as_deref(), Some("defecto"));
    }

    #[test]
    fn una_clase_desconocida_va_al_de_por_defecto_con_su_aviso() {
        let eleccion = Eleccion {
            modelo: None,
            motivo: Motivo::ClaseDesconocida("astrologia".into()),
        };
        let pedido = modelo_pedido(
            &eleccion,
            &ClasePedida::Desconocida("astrologia".into()),
            ruta,
            Some("defecto".into()),
        );
        assert_eq!(pedido.modelo.as_deref(), Some("defecto"));
        assert!(!pedido.por_clase);
        assert!(pedido.aviso.unwrap().contains("astrologia"));
    }

    #[test]
    fn sin_clase_no_hay_aviso_ni_marca_de_clase() {
        let eleccion = Eleccion {
            modelo: None,
            motivo: Motivo::SinClase,
        };
        let pedido = modelo_pedido(
            &eleccion,
            &ClasePedida::Ninguna,
            ruta,
            Some("defecto".into()),
        );
        assert_eq!(pedido.modelo.as_deref(), Some("defecto"));
        assert!(!pedido.por_clase);
        assert_eq!(pedido.aviso, None);
    }
}
