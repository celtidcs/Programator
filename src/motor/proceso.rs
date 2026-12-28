//! Ciclo de vida de `llama-server`.
//!
//! Si ya hay un servidor escuchando en el puerto, se reutiliza y no se mata al terminar: puede ser
//! del usuario. El que arranca Programator sí es suyo, y lo cierra al salir.
//!
//! Aquí vive `ServidorLocal`, el proceso propio que se cierra al soltarlo. El resto se reparte por
//! submódulos: la línea de argumentos (`linea_de_arranque`), el sondeo del puerto (`salud`), lo
//! instalado en el disco (`instalacion`) y el cierre ante Ctrl+C (`cierre`).

mod cierre;
pub mod dueno_del_puerto;
mod instalacion;
mod linea_de_arranque;
mod salida;
mod salud;

pub use cierre::{anotar_el_cierre_en, registrar_cierre_ordenado};
pub use instalacion::{revisar_con_su_respuesta, revisar_motor, MotorInstalado};
pub use salud::{
    alguien_escucha, hay_servidor, hay_servidor_url, sin_sitio_libre, EstadoServidor,
    CABECERA_DE_LA_CLAVE,
};

use crate::arbol_de_procesos::{self, AlSoltar};
use crate::config::MotorConfig;
use crate::error::{Error, Resultado};
use crate::motor::clave::{ClaveDelMotor, VARIABLE_DE_LA_CLAVE};
use crate::motor::encaje::{CapasPedidas, RepartoMedido};
use crate::motor::mensajes;
use crate::plataforma::ejecutable_danado::{self, motivo_de_no_lanzarse};
use crate::plataforma::ejecutable_de_linux;
use crate::registro_tecnico::eventos::Identificador;
use crate::registro_tecnico::{EventoTecnico, RegistroIntercambiable, RegistroTecnico};
use cierre::{matar_y_esperar, registrar_para_cierre_ordenado, tomar_hijo, Compartido};
pub use linea_de_arranque::linea_de_arranque;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Cuántas veces mira el hilo de la salida si el motor terminó, una vez cerrada su salida de
/// errores, y cuánto espera entre una mirada y la siguiente: cerrar la salida y terminar no son
/// el mismo instante. Veinte miradas cada cincuenta milisegundos son un segundo como mucho,
/// elegido al escribir la 1.5.0 sin medirlo: de sobra para que el sistema recoja un proceso que
/// ya cerró sus tuberías, y poco para un hilo que no hace nada más. Si se agota sin verlo
/// terminado, lo anota quien lo suelte (`ServidorLocal::drop`).
const VECES_QUE_SE_MIRA_SI_TERMINO: u32 = 20;
const ESPERA_ENTRE_MIRADAS: Duration = Duration::from_millis(50);

/// Cómo se anota que el motor terminó por su cuenta, una sola vez: lo puede ver el hilo que lee
/// su salida o quien suelta el `ServidorLocal` (la pasada que lo encuentra muerto lo suelta, y
/// se queda con el proceso antes de que el hilo lo mire).
#[derive(Debug, Clone)]
struct Terminacion {
    registro: RegistroIntercambiable,
    lanzado: Instant,
    /// Con qué terminó; vacío mientras nadie lo ha visto terminado.
    estado: Arc<OnceLock<ExitStatus>>,
}

impl Terminacion {
    fn nueva(registro: RegistroIntercambiable) -> Self {
        Self {
            registro,
            lanzado: Instant::now(),
            estado: Arc::default(),
        }
    }

    /// Anota cómo terminó el motor, si nadie lo anotó antes.
    fn anotar(&self, estado: ExitStatus) {
        if self.estado.set(estado).is_err() {
            return;
        }
        self.registro.anotar(EventoTecnico::MotorTerminado {
            codigo: estado.code(),
            senal: crate::plataforma::senal_de_salida(&estado),
            vivo: self.lanzado.elapsed(),
        });
    }
}

/// Cómo se reparte el modelo al lanzarlo: las capas en la GPU y lo que se deja en la CPU, ya
/// resueltos por `encaje`, la VRAM libre, en bytes, medida justo antes, y las capas que tiene el
/// modelo, si se pudieron leer de su cabecera (solo para el registro técnico).
#[derive(Debug, Clone, Copy)]
pub struct Reparto {
    pub capas_gpu: CapasPedidas,
    pub en_cpu: crate::motor::encaje::EnCpu,
    pub vram_libre_antes: Option<u64>,
    pub capas_del_modelo: Option<u32>,
}

/// El evento del registro técnico de un motor recién lanzado con `modelo` y `reparto`: del modelo,
/// solo el nombre de su fichero. Del reparto, lo mismo que dice el historial de encaje.
fn evento_del_arranque(config: &MotorConfig, modelo: &Path, reparto: &Reparto) -> EventoTecnico {
    let medido = RepartoMedido::de(config, reparto.en_cpu);
    let tipo = |cache: Option<String>| cache.as_deref().map(Identificador::de);
    EventoTecnico::MotorArrancado {
        modelo: Identificador::de(&modelo.to_string_lossy()),
        capas_en_tarjeta: reparto.capas_gpu.numero(),
        capas_del_modelo: reparto.capas_del_modelo,
        expertos_en_ram: medido.expertos_en_cpu,
        ffn_en_ram: medido.ffn_en_cpu,
        cache_en_ram: medido.cache_en_cpu,
        patrones_en_ram: medido.tensores_en_cpu.len(),
        cache_k: tipo(medido.cache_k),
        cache_v: tipo(medido.cache_v),
    }
}

/// Cuántas líneas de la salida del motor guarda [`ServidorLocal::arrancar_copiando_la_salida`]:
/// las últimas, que es donde llama-server explica por qué se detiene. Doscientas bastan para el
/// error y su contexto sin crecer sin fin con un motor que lleva horas escribiendo.
pub const LINEAS_COPIADAS: usize = 200;

/// Las últimas líneas de la salida de un motor, compartidas con los hilos que la leen.
pub type CopiaDeLaSalida = Arc<Mutex<Vec<String>>>;

/// Adónde va cada línea de la salida del motor, además del registro técnico.
#[derive(Debug, Clone)]
enum Eco {
    /// A la terminal, por la misma salida por la que la escribió el motor.
    Terminal,
    /// A una copia en memoria, sin pasar por la terminal.
    Copia(CopiaDeLaSalida),
}

impl Eco {
    fn pasar<W: std::io::Write>(&self, linea: &str, terminal: impl FnOnce() -> W) {
        match self {
            Eco::Terminal => salida::escribir_sin_fallar(&mut terminal(), linea),
            Eco::Copia(copia) => {
                // Un hilo que entró en pánico con la copia tomada no puede dejar de leer el motor.
                let mut lineas = copia
                    .lock()
                    .unwrap_or_else(|envenenada| envenenada.into_inner());
                if lineas.len() >= LINEAS_COPIADAS {
                    lineas.remove(0);
                }
                lineas.push(linea.to_string());
            }
        }
    }
}

/// Un `llama-server` lanzado por Programator, que se cierra al soltarlo.
#[derive(Debug)]
pub struct ServidorLocal {
    hijo: Compartido,
    modelo: PathBuf,
    capas_gpu: CapasPedidas,
    /// Lo que se pidió dejar en la CPU al lanzarlo.
    en_cpu: crate::motor::encaje::EnCpu,
    vram_libre_antes: Option<u64>,
    vram_ocupada_mib: Option<u64>,
    /// Dónde se anota lo que pasa con este motor: lo comparten los hilos que leen su salida, y se
    /// puede cambiar por otro registro con [`Self::fijar_registro`]. Lleva también cuándo se lanzó.
    terminacion: Terminacion,
    /// Si ya se anotó que estaba listo: solo se anota la primera vez.
    listo_anotado: bool,
    /// Lo que el motor dijo no reconocer del modelo al cargarlo y la causa de la lista que dijo;
    /// lo escriben los hilos que leen su salida.
    mas_nuevo: salida::LoQueDijoCompartido,
    /// El árbol del motor que lanzó Programator, para que al soltarlo no quede vivo nada de lo que
    /// el motor lanzara. En Linux lo mata `matar_y_esperar`; en Windows muere al soltar este campo,
    /// después de `drop`, y también si Programator termina de golpe. `None` en un proceso que se
    /// envolvió ya lanzado.
    _arbol: Option<crate::arbol_de_procesos::Arbol>,
}

impl ServidorLocal {
    /// Lanza el servidor. Si el binario no existe, falla nombrando la ruta buscada.
    ///
    /// `capas_gpu` es la resolución ya calculada por `encaje::resolver`, no `config.capas_gpu`:
    /// ver la documentación de `linea_de_arranque`; `en_cpu`, igual, con `"auto"` ya resuelto.
    /// `vram_libre_antes` es la VRAM libre, en
    /// bytes, medida justo antes de lanzarlo; con ella se calcula después lo que ocupa. `clave` es
    /// la que exigirá el motor en cada petición. A `registro` va lo que deja pasar el filtro de su
    /// salida (`salida`).
    pub fn arrancar(
        config: &MotorConfig,
        binario: &Path,
        modelo: &Path,
        reparto: Reparto,
        clave: &ClaveDelMotor,
        registro: Arc<dyn RegistroTecnico>,
    ) -> Resultado<Self> {
        Self::lanzar(
            config,
            binario,
            modelo,
            reparto,
            clave,
            registro,
            Eco::Terminal,
        )
    }

    /// Como [`Self::arrancar`], pero sin pasar la salida del motor a la terminal: sus líneas van a
    /// `copia`, con las [`LINEAS_COPIADAS`] últimas como mucho, para que quien comprueba el motor
    /// lea por qué no arrancó sin enseñar nada de lo que escribe.
    pub fn arrancar_copiando_la_salida(
        config: &MotorConfig,
        binario: &Path,
        modelo: &Path,
        reparto: Reparto,
        clave: &ClaveDelMotor,
        registro: Arc<dyn RegistroTecnico>,
        copia: CopiaDeLaSalida,
    ) -> Resultado<Self> {
        Self::lanzar(
            config,
            binario,
            modelo,
            reparto,
            clave,
            registro,
            Eco::Copia(copia),
        )
    }

    fn lanzar(
        config: &MotorConfig,
        binario: &Path,
        modelo: &Path,
        reparto: Reparto,
        clave: &ClaveDelMotor,
        registro: Arc<dyn RegistroTecnico>,
        eco: Eco,
    ) -> Resultado<Self> {
        let Reparto {
            capas_gpu,
            en_cpu,
            vram_libre_antes,
            ..
        } = reparto;
        if !binario.exists() {
            return Err(Error::ConfiguracionDelMotor(mensajes::sin_binario(binario)));
        }

        // La línea de arranque empieza siempre por el binario: se lanza el binario con el resto.
        // Antes se partía la lista y su rama vacía, que no puede darse, repetía el texto de «no se
        // encontró el binario».
        let argumentos = linea_de_arranque(config, binario, modelo, capas_gpu, en_cpu);
        let mut orden = orden_del_motor(binario, &argumentos, clave);
        arbol_de_procesos::preparar(&mut orden);
        orden.stdout(Stdio::piped()).stderr(Stdio::piped());
        let hijo = ejecutable_de_linux::comprobar(binario)
            .and_then(|()| orden.spawn())
            .map_err(|e| {
                let motivo = motivo_de_no_lanzarse(&e);
                Error::MotorQueNoEmpieza(mensajes::no_se_lanzo(binario, &motivo))
            })?;
        let arbol = match arbol_de_procesos::tras_lanzar(&hijo, AlSoltar::Matarlo) {
            Ok(arbol) => arbol,
            Err(e) => {
                matar_y_esperar(hijo);
                return Err(e);
            }
        };

        registro.anotar(evento_del_arranque(config, modelo, &reparto));
        let mut servidor = Self::envolver_escuchando(
            hijo,
            binario,
            modelo,
            capas_gpu,
            vram_libre_antes,
            registro,
            eco,
        );
        servidor.en_cpu = en_cpu;
        servidor._arbol = Some(arbol);
        registrar_para_cierre_ordenado(&servidor.hijo);
        Ok(servidor)
    }

    /// Como [`Self::desde_hijo`], y además escucha su salida: dos hilos que la pasan a la terminal
    /// y al registro, y que, si el motor termina por su cuenta, anotan su código de salida.
    fn envolver_escuchando(
        mut hijo: Child,
        binario: &Path,
        modelo: &Path,
        capas_gpu: CapasPedidas,
        vram_libre_antes: Option<u64>,
        registro: Arc<dyn RegistroTecnico>,
        eco: Eco,
    ) -> Self {
        let salida = hijo.stdout.take();
        let errores = hijo.stderr.take();
        let servidor = Self::desde_hijo(hijo, modelo, capas_gpu, vram_libre_antes);
        servidor.fijar_registro(registro);
        if let Some(salida) = salida {
            let registro = servidor.terminacion.registro.clone();
            let eco = eco.clone();
            let mas_nuevo = Arc::clone(&servidor.mas_nuevo);
            let programa = binario.to_path_buf();
            std::thread::spawn(move || {
                salida::escuchar(
                    std::io::BufReader::new(salida),
                    &mut |linea| eco.pasar(linea, || std::io::stdout().lock()),
                    &registro,
                    &mas_nuevo,
                    &programa,
                );
            });
        }
        if let Some(errores) = errores {
            let hijo = Arc::clone(&servidor.hijo);
            let terminacion = servidor.terminacion.clone();
            let mas_nuevo = Arc::clone(&servidor.mas_nuevo);
            let programa = binario.to_path_buf();
            std::thread::spawn(move || {
                salida::escuchar(
                    std::io::BufReader::new(errores),
                    &mut |linea| eco.pasar(linea, || std::io::stderr().lock()),
                    &terminacion.registro,
                    &mas_nuevo,
                    &programa,
                );
                anotar_si_termino(&hijo, &terminacion);
            });
        }
        servidor
    }

    /// Solo para las pruebas de quien prepara el motor: envuelve un proceso ya lanzado, sin
    /// escuchar su salida ni registrarlo para el cierre ordenado.
    #[cfg(test)]
    pub(crate) fn de_prueba(hijo: Child, modelo: &Path) -> Self {
        Self::desde_hijo(hijo, modelo, CapasPedidas::Fijas(0), None)
    }

    /// Desde ahora, lo que se anote de este motor, también lo de los hilos que leen su salida, va
    /// a `registro`. Lo usa la pasada que reutiliza un motor que lanzó otro con el registro nulo,
    /// como la revisión de modelos.
    pub fn fijar_registro(&self, registro: Arc<dyn RegistroTecnico>) {
        self.terminacion.registro.fijar(registro);
    }

    /// Envuelve un proceso ya lanzado. No lo registra para el cierre ordenado: eso es de
    /// `arrancar`, y así las pruebas no pisan el registro compartido.
    fn desde_hijo(
        hijo: Child,
        modelo: &Path,
        capas_gpu: CapasPedidas,
        vram_libre_antes: Option<u64>,
    ) -> Self {
        Self {
            hijo: Arc::new(Mutex::new(Some(hijo))),
            modelo: modelo.to_path_buf(),
            capas_gpu,
            en_cpu: crate::motor::encaje::EnCpu::default(),
            vram_libre_antes,
            vram_ocupada_mib: None,
            terminacion: Terminacion::nueva(RegistroIntercambiable::nuevo(Arc::clone(
                crate::registro_tecnico::nulo(),
            ))),
            listo_anotado: false,
            mas_nuevo: Arc::default(),
            _arbol: None,
        }
    }

    /// Solo para las pruebas: hace como si el motor hubiera dicho al cargar que no reconoce algo
    /// del modelo.
    #[cfg(test)]
    pub(crate) fn anotar_modelo_mas_nuevo(
        &self,
        falta: crate::motor::compatibilidad::ModeloMasNuevo,
    ) {
        if let Ok(mut guardado) = self.mas_nuevo.lock() {
            guardado.mas_nuevo = Some(falta);
        }
    }

    /// Solo para las pruebas: hace como si el motor hubiera escrito una línea con `causa`.
    #[cfg(test)]
    pub(crate) fn anotar_causa(&self, causa: crate::motor::comprobacion::CausaDelFallo) {
        if let Ok(mut guardado) = self.mas_nuevo.lock() {
            guardado.causa = Some(causa);
        }
    }

    /// Solo para las pruebas: hace como si se hubiera leído `texto` de la salida del motor, o de lo que
    /// escribe el cargador del sistema al lanzarlo.
    #[cfg(test)]
    pub(crate) fn oir(&self, texto: &str) {
        for linea in texto.lines() {
            salida::anotar_lo_que_dice(&self.mas_nuevo, linea, Path::new("llama-server"));
        }
    }

    /// Lo que dijo el motor que explica por qué se cerró.
    fn lo_que_dijo(&self) -> salida::LoQueDijo {
        self.mas_nuevo
            .lock()
            .map(|guardado| guardado.clone())
            .unwrap_or_else(|envenenado| envenenado.into_inner().clone())
    }

    /// Lo que el motor dijo no reconocer del modelo al cargarlo, si lo dijo: un modelo más nuevo
    /// que él.
    pub fn modelo_mas_nuevo(&self) -> Option<crate::motor::compatibilidad::ModeloMasNuevo> {
        self.lo_que_dijo().mas_nuevo
    }

    /// La causa de la lista cerrada que dijo el motor, si dijo una: una opción que no acepta, por
    /// ejemplo.
    pub fn causa_de_la_lista(&self) -> Option<crate::motor::comprobacion::CausaDelFallo> {
        self.lo_que_dijo().causa
    }

    /// Lo que dijo el cargador del sistema si terminó sin llegar a empezar porque pide uno más nuevo.
    /// Un motor que se cayó de golpe, o que dijo otra causa, sí empezó: esa línea sería de una biblioteca
    /// de la que puede prescindir.
    pub fn pide_un_sistema_mas_nuevo(&self) -> Option<String> {
        let dicho = self.lo_que_dijo();
        dicho
            .falta_en_el_sistema
            .filter(|_| dicho.causa.is_none() && !self.murio_de_golpe())
    }

    /// Si terminó sin llegar a empezar porque falta o está dañada alguna de sus bibliotecas.
    pub fn le_faltan_bibliotecas(&self) -> bool {
        let codigo = self.terminacion.estado.get().and_then(ExitStatus::code);
        ejecutable_danado::le_faltan_bibliotecas(codigo)
    }

    /// Si terminó de golpe, por un fallo que el sistema cortó, y no saliendo él. Mientras no se sepa
    /// cómo terminó, no.
    pub fn murio_de_golpe(&self) -> bool {
        let estado = self.terminacion.estado.get();
        estado.is_some_and(|estado| ejecutable_danado::murio_de_golpe(estado.code()))
    }

    /// Anota en el registro técnico cuánto pasó desde que se lanzó hasta que Programator lo vio
    /// listo; solo la primera vez. Lo llama quien lo comprueba antes de usarlo, así que la cifra
    /// incluye la espera hasta esa comprobación.
    pub fn anotar_que_esta_listo(&mut self) {
        if self.listo_anotado {
            return;
        }
        self.listo_anotado = true;
        self.terminacion.registro.anotar(EventoTecnico::MotorListo {
            tardo: self.terminacion.lanzado.elapsed(),
        });
    }

    /// Si el proceso sigue vivo. Un `llama-server` recién lanzado puede no escuchar aún en el
    /// puerto: esto distingue «todavía arrancando» de «se murió».
    ///
    /// Si lo ve terminado, mata lo que quedara de su árbol, lo recoge, anota cómo terminó y lo saca
    /// del hueco: un proceso ya recogido no puede quedarse donde alguien pueda volver a mandarle
    /// una señal, porque su pid puede ser ya de otro.
    pub fn sigue_vivo(&self) -> bool {
        let mut guardia = match self.hijo.lock() {
            Ok(guardia) => guardia,
            Err(envenenado) => envenenado.into_inner(),
        };
        let Some(hijo) = guardia.as_mut() else {
            return false;
        };
        match arbol_de_procesos::recoger_si_termino(hijo) {
            Ok(None) => true,
            Ok(Some(estado)) => {
                guardia.take();
                self.terminacion.anotar(estado);
                false
            }
            Err(_) => false,
        }
    }

    /// El fichero del modelo con el que se lanzó.
    pub fn modelo(&self) -> &Path {
        &self.modelo
    }

    /// Las capas que se pidieron a la GPU al lanzarlo.
    pub fn capas_gpu(&self) -> CapasPedidas {
        self.capas_gpu
    }

    /// Las capas cuyos expertos y FFN se pidieron dejar en la CPU al lanzarlo.
    pub fn en_cpu(&self) -> crate::motor::encaje::EnCpu {
        self.en_cpu
    }

    /// La VRAM libre, en bytes, justo antes de lanzarlo; `None` si no se pudo medir.
    pub fn vram_libre_antes(&self) -> Option<u64> {
        self.vram_libre_antes
    }

    /// La VRAM que ocupa una vez cargado, en MiB; `None` hasta que se mide al quedar listo.
    pub fn vram_ocupada_mib(&self) -> Option<u64> {
        self.vram_ocupada_mib
    }

    /// Anota la VRAM que ocupa, medida al pasar de cargando a listo.
    pub fn anotar_vram_ocupada(&mut self, mib: Option<u64>) {
        self.vram_ocupada_mib = mib;
    }
}

impl Drop for ServidorLocal {
    /// Lo para y espera a que salga. Si ya había terminado por su cuenta (la pasada que lo
    /// encuentra muerto lo suelta), antes anota cómo terminó, por si el hilo de su salida no llegó
    /// a verlo.
    fn drop(&mut self) {
        if let Some(mut hijo) = tomar_hijo(&self.hijo) {
            match arbol_de_procesos::recoger_si_termino(&mut hijo) {
                Ok(Some(estado)) => self.terminacion.anotar(estado),
                Ok(None) | Err(_) => matar_y_esperar(hijo),
            }
        }
    }
}

/// Anota en `terminacion` cómo terminó un motor que terminó por su cuenta. No anota nada si ya no
/// está en el hueco (lo soltó Programator, que lo anota él si había terminado solo) o si sigue vivo
/// tras mirar [`VECES_QUE_SE_MIRA_SI_TERMINO`] veces. Al verlo terminado mata lo que quedara de su
/// árbol, lo recoge y lo saca del hueco, y lo anota antes de soltar el hueco, como
/// [`ServidorLocal::sigue_vivo`]: quien lo encuentre vacío ya puede preguntar cómo terminó.
fn anotar_si_termino(hijo: &Compartido, terminacion: &Terminacion) {
    for _ in 0..VECES_QUE_SE_MIRA_SI_TERMINO {
        {
            let mut guardia = match hijo.lock() {
                Ok(guardia) => guardia,
                Err(envenenado) => envenenado.into_inner(),
            };
            match guardia.as_mut().map(arbol_de_procesos::recoger_si_termino) {
                None | Some(Err(_)) => return,
                Some(Ok(Some(estado))) => {
                    guardia.take();
                    terminacion.anotar(estado);
                    return;
                }
                Some(Ok(None)) => {}
            }
        }
        std::thread::sleep(ESPERA_ENTRE_MIRADAS);
    }
}

/// La orden que lanza el motor, sin lanzarla. `Command::new` ya pone el binario como primer
/// elemento de la línea del proceso, así que de la línea de arranque, que empieza por el binario,
/// solo se pasa lo que le sigue: repetirlo daría a `llama-server` su propia ruta como argumento.
///
/// La clave va en el entorno del hijo y no en la línea: los argumentos de un proceso los puede ver
/// cualquier usuario del equipo; su entorno, no.
///
/// En Linux el motor va ligado a Programator (`arbol_de_procesos::ligado`): si Programator muere
/// sin poder cerrarlo, con `kill -9`, el núcleo lo mata, en vez de dejarlo con el modelo en la
/// tarjeta. Sigue siendo el mismo `llama-server` con su línea, que es por lo que se reconoce.
fn orden_del_motor(binario: &Path, linea: &[String], clave: &ClaveDelMotor) -> Command {
    let mut orden = arbol_de_procesos::orden_ligada(binario.as_os_str());
    orden
        .args(linea.iter().skip(1))
        .env(VARIABLE_DE_LA_CLAVE, clave.texto());
    orden
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_orden_del_motor_no_repite_el_binario() {
        let binario = Path::new("herramientas/llama-server.exe");
        let linea = linea_de_arranque(
            &config_de_prueba(),
            binario,
            Path::new("m.gguf"),
            CapasPedidas::Fijas(99),
            crate::motor::encaje::EnCpu::default(),
        );

        let orden = orden_del_motor(binario, &linea, &ClaveDelMotor::de_texto("k"));
        let argumentos: Vec<_> = orden.get_args().collect();

        assert_eq!(orden.get_program(), binario.as_os_str());
        assert_eq!(argumentos.first(), Some(&std::ffi::OsStr::new("--model")));
        assert_eq!(argumentos.len(), linea.len() - 1);
    }

    #[test]
    fn el_hijo_recibe_la_clave_en_el_entorno_y_no_en_la_linea() {
        let binario = Path::new("herramientas/llama-server.exe");
        let linea = linea_de_arranque(
            &config_de_prueba(),
            binario,
            Path::new("m.gguf"),
            CapasPedidas::Fijas(99),
            crate::motor::encaje::EnCpu::default(),
        );
        let clave = ClaveDelMotor::de_texto("clave-de-prueba");

        let orden = orden_del_motor(binario, &linea, &clave);

        let entorno: Vec<_> = orden.get_envs().collect();
        assert_eq!(
            entorno,
            [(
                std::ffi::OsStr::new(VARIABLE_DE_LA_CLAVE),
                Some(std::ffi::OsStr::new("clave-de-prueba"))
            )]
        );
        assert!(!orden
            .get_args()
            .any(|argumento| argumento.to_string_lossy().contains("clave-de-prueba")));
    }

    /// La configuración del motor de las pruebas de este módulo y de sus submódulos.
    pub(super) fn config_de_prueba() -> crate::config::MotorConfig {
        crate::config::MotorConfig {
            binario: Some("herramientas/llama-server.exe".into()),
            modelo: Some("modelos/devstral.gguf".into()),
            puerto: 8080,
            contexto: 32768,
            capas_gpu: crate::config::CapasGpu::Fijas(99),
            margen_vram_mib: 1024,
            cache_kv: "q8_0".into(),
            paralelo: 1,
            empezar_en_frio: true,
            umbral_aviso_contexto: 70,
            bytes_por_token: 4,
            tope_novedades_porcentaje:
                crate::config::ventana::TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE,
            reserva_para_la_respuesta:
                crate::config::ventana::RESERVA_PARA_LA_RESPUESTA_POR_DEFECTO,
            tiempo_lectura_segundos: crate::config::tiempo_lectura_motor_segundos_por_defecto(),
            tiempo_escritura_segundos: crate::config::tiempo_escritura_motor_segundos_por_defecto(),
            tiempo_total_respuesta_segundos:
                crate::config::tiempo_total_respuesta_segundos_por_defecto(),
            soltar_modelo: crate::config::SoltarModelo::Auto,
            vram_maxima_mib: None,
            ram_maxima_mib: None,
            reserva_ram_mib: crate::config::RESERVA_RAM_POR_DEFECTO_MIB,
            espera_de_carga_segundos: crate::config::ESPERA_DE_CARGA_POR_DEFECTO_SEGUNDOS,
            atencion_rapida: crate::config::AtencionRapida::default(),
            clave: crate::config::ClaveConfigurada::Auto,
            reparto: Default::default(),
        }
    }

    /// El arranque anota las capas del modelo cuando se
    /// conocen, y del modelo solo el nombre del fichero.
    #[test]
    fn el_arranque_anota_las_capas_del_modelo_y_lo_que_va_a_la_ram() {
        let mut config = config_de_prueba();
        config.reparto.cache_en_cpu = true;
        config.reparto.tensores_en_cpu = vec!["blk.1.*exps".into(), "CENTINELA|x".into()];
        config.reparto.cache_v = Some("q4_0".into());
        let evento = evento_del_arranque(
            &config,
            std::path::Path::new("CENTINELA-RUTA/modelos/devstral-Q4_K_M.gguf"),
            &Reparto {
                capas_gpu: CapasPedidas::Fijas(31),
                en_cpu: crate::motor::encaje::EnCpu {
                    expertos: 5,
                    ffn: 2,
                },
                vram_libre_antes: None,
                capas_del_modelo: Some(40),
            },
        );
        let texto = crate::registro_tecnico::mensajes::texto_del_evento(&evento);
        assert_eq!(
            texto,
            "motor arrancado: modelo=devstral-Q4_K_M.gguf capas_en_tarjeta=31 capas_del_modelo=40 \
             expertos_en_ram=5 ffn_en_ram=2 cache_en_ram=sí patrones_en_ram=2 cache_k=- cache_v=q4_0"
        );
    }

    /// Sin el binario del motor, el fallo es del motor y sale antes de lanzar nada.
    #[test]
    fn sin_binario_el_fallo_es_del_motor() {
        let carpeta = tempfile::tempdir().unwrap();
        let binario = carpeta.path().join("no-existe-llama-server");

        let fallo = ServidorLocal::arrancar(
            &config_de_prueba(),
            &binario,
            &carpeta.path().join("m.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(0),
                en_cpu: crate::motor::encaje::EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("k"),
            Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .err()
        .unwrap();

        assert!(
            matches!(fallo, Error::ConfiguracionDelMotor(_)),
            "{fallo:?}"
        );
        assert!(
            fallo.to_string().starts_with("configuración inválida: "),
            "{fallo}"
        );
    }

    /// Un motor dañado no es un fallo de la configuración: el texto dice qué le pasa y cómo
    /// reponerlo, sin mandar a revisar «programator.toml». En Linux se ve en su cabecera, antes de
    /// lanzarlo.
    #[test]
    fn un_motor_danado_no_se_cuenta_como_fallo_de_la_configuracion() {
        let carpeta = tempfile::tempdir().unwrap();
        for binario in
            crate::plataforma::ejecutable_danado::pruebas_apoyo::ejecutables_danados(carpeta.path())
        {
            let fallo = ServidorLocal::arrancar(
                &config_de_prueba(),
                &binario,
                &carpeta.path().join("m.gguf"),
                Reparto {
                    capas_gpu: CapasPedidas::Fijas(0),
                    en_cpu: crate::motor::encaje::EnCpu::default(),
                    vram_libre_antes: None,
                    capas_del_modelo: None,
                },
                &ClaveDelMotor::de_texto("k"),
                Arc::new(crate::registro_tecnico::RegistroNulo),
            )
            .err()
            .unwrap();

            assert!(matches!(fallo, Error::MotorQueNoEmpieza(_)), "{fallo:?}");
            let texto = fallo.to_string();
            assert!(texto.starts_with("no se pudo lanzar"), "{texto}");
            assert!(texto.contains("dañado o incompleto"), "{texto}");
        }
    }

    #[test]
    fn arrancar_con_un_binario_inexistente_da_un_error_que_nombra_la_ruta() {
        let config = config_de_prueba();

        let fallo = ServidorLocal::arrancar(
            &config,
            std::path::Path::new("no/existe/llama-server.exe"),
            std::path::Path::new("x.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(99),
                en_cpu: crate::motor::encaje::EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("k"),
            Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap_err();

        assert!(
            fallo.to_string().contains("no/existe"),
            "el error decía: {fallo}"
        );
    }

    #[test]
    fn un_servidor_que_termino_no_sigue_vivo_y_uno_que_tarda_si() {
        let rapido = crate::plataforma::ordenes_de_prueba::eco_y_codigo("x", 0);
        let mut hijo = std::process::Command::new(&rapido[0])
            .args(&rapido[1..])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        hijo.wait().unwrap();
        let terminado =
            ServidorLocal::desde_hijo(hijo, Path::new("m.gguf"), CapasPedidas::Fijas(1), None);
        assert!(!terminado.sigue_vivo());

        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let hijo = std::process::Command::new(&lento[0])
            .args(&lento[1..])
            .spawn()
            .unwrap();
        let _guardia = MataAlSoltar(hijo.id());
        let vivo =
            ServidorLocal::desde_hijo(hijo, Path::new("m.gguf"), CapasPedidas::Fijas(1), None);
        assert!(vivo.sigue_vivo());
        assert_eq!(vivo.modelo(), Path::new("m.gguf"));
    }

    /// Un motor que se cae deja en el registro su código de salida.
    #[test]
    fn un_motor_que_se_cae_deja_su_codigo_de_salida() {
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("caido", 3);
        let hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let registro = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let _servidor = ServidorLocal::envolver_escuchando(
            hijo,
            Path::new("llama-server"),
            Path::new("m.gguf"),
            CapasPedidas::Fijas(1),
            None,
            Arc::clone(&registro) as Arc<dyn RegistroTecnico>,
            Eco::Terminal,
        );

        let limite = Instant::now() + Duration::from_secs(10);
        while Instant::now() < limite
            && !registro
                .lineas()
                .iter()
                .any(|l| l.contains("motor terminado"))
        {
            std::thread::sleep(Duration::from_millis(20));
        }

        let lineas = registro.lineas();
        let terminado = lineas
            .iter()
            .find(|l| l.contains("motor terminado"))
            .unwrap_or_else(|| panic!("{lineas:?}"));
        assert!(terminado.contains("codigo=3"), "{terminado}");
    }

    /// Con una copia, la salida del motor va a ella y no a la terminal, y se queda con las últimas
    /// líneas.
    #[test]
    fn la_salida_copiada_guarda_las_ultimas_lineas() {
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("ultima", 1);
        let hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let copia: CopiaDeLaSalida = Arc::default();
        let registro = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let _servidor = ServidorLocal::envolver_escuchando(
            hijo,
            Path::new("llama-server"),
            Path::new("m.gguf"),
            CapasPedidas::Fijas(1),
            None,
            Arc::clone(&registro) as Arc<dyn RegistroTecnico>,
            Eco::Copia(Arc::clone(&copia)),
        );

        let limite = Instant::now() + Duration::from_secs(10);
        while Instant::now() < limite && copia.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        // `cmd` deja el espacio de antes del `&` al final de la línea.
        let copiadas: Vec<String> = copia
            .lock()
            .unwrap()
            .iter()
            .map(|linea| linea.trim().to_string())
            .collect();
        assert_eq!(copiadas, ["ultima"]);

        let llena = Eco::Copia(Arc::default());
        for n in 0..=LINEAS_COPIADAS {
            llena.pasar(&n.to_string(), std::io::sink);
        }
        let Eco::Copia(lineas) = llena else {
            unreachable!()
        };
        let lineas = lineas.lock().unwrap();
        assert_eq!(lineas.len(), LINEAS_COPIADAS);
        assert_eq!(lineas[0], "1", "la primera se suelta");
    }

    /// Un motor que terminó solo y que Programator suelta antes de que el hilo de su salida lo
    /// vea (la pasada que lo encuentra muerto) deja igual su código, y en el último registro que
    /// se le fijó, no en el de quien lo lanzó.
    #[test]
    fn soltar_un_motor_que_termino_solo_anota_su_codigo_en_el_registro_fijado() {
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("caido", 3);
        let mut hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let limite = Instant::now() + Duration::from_secs(10);
        while hijo.try_wait().unwrap().is_none() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
        }
        let del_lanzamiento = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let de_la_sesion = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let servidor =
            ServidorLocal::desde_hijo(hijo, Path::new("m.gguf"), CapasPedidas::Fijas(1), None);
        servidor.fijar_registro(Arc::clone(&del_lanzamiento) as Arc<dyn RegistroTecnico>);
        servidor.fijar_registro(Arc::clone(&de_la_sesion) as Arc<dyn RegistroTecnico>);

        drop(servidor);

        assert!(del_lanzamiento.lineas().is_empty());
        let lineas = de_la_sesion.lineas();
        assert_eq!(lineas.len(), 1, "{lineas:?}");
        assert!(
            lineas[0].contains("motor terminado: codigo=3"),
            "{lineas:?}"
        );
    }

    /// Un motor que sigue vivo al soltarlo no se anota como terminado: lo paró Programator.
    #[test]
    fn soltar_un_motor_vivo_no_lo_anota_como_terminado() {
        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let hijo = std::process::Command::new(&lento[0])
            .args(&lento[1..])
            .spawn()
            .unwrap();
        let _guardia = MataAlSoltar(hijo.id());
        let registro = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let servidor =
            ServidorLocal::desde_hijo(hijo, Path::new("m.gguf"), CapasPedidas::Fijas(1), None);
        servidor.fijar_registro(Arc::clone(&registro) as Arc<dyn RegistroTecnico>);

        drop(servidor);

        assert!(registro.lineas().is_empty(), "{:?}", registro.lineas());
    }

    /// Al soltar un motor propio, muere también lo que él lanzó: un `binario` que es un guion que
    /// lanza `llama-server` no puede dejar el modelo cargado en la tarjeta y el puerto ocupado.
    #[test]
    fn al_soltar_el_motor_no_queda_vivo_lo_que_el_lanzo() {
        use crate::plataforma::ordenes_de_prueba::{
            esperar_a_que_muera, guion_que_lanza_un_nieto, matar_proceso, nieto_anotado,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let binario = guion_que_lanza_un_nieto(carpeta.path(), &fichero);
        let servidor = ServidorLocal::arrancar(
            &config_de_prueba(),
            &binario,
            Path::new("m.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(0),
                en_cpu: crate::motor::encaje::EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("k"),
            Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap();
        let limite = Instant::now() + Duration::from_secs(30);
        while !fichero.exists() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(50));
        }
        let nieto = nieto_anotado(&fichero);

        drop(servidor);

        let murio = esperar_a_que_muera(nieto, Duration::from_secs(5));
        if !murio {
            matar_proceso(nieto);
        }
        assert!(murio, "el nieto {nieto} sigue vivo tras soltar el motor");
    }

    fn arrancar_de_prueba(binario: &Path) -> ServidorLocal {
        ServidorLocal::arrancar(
            &config_de_prueba(),
            binario,
            Path::new("m.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(0),
                en_cpu: crate::motor::encaje::EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("k"),
            Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap()
    }

    /// Un guion que lanza la orden de n1 de [`arbol_con_un_huerfano`], para usarlo de binario.
    fn guion_del_arbol(carpeta: &Path, orden: &[String]) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            format!(
                "@{}\r\n",
                orden
                    .iter()
                    .map(|a| format!("\"{a}\""))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!("#!/bin/sh\nexec '{}'\n", orden.join("' '")),
        );
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// Al soltar un motor propio muere su árbol entero, también lo que quedó huérfano mientras el
    /// motor seguía vivo (`( sleep 63 & )`), que en Linux se escapaba.
    #[test]
    fn al_soltar_el_motor_muere_su_arbol_entero_tambien_el_huerfano() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            arbol_con_un_huerfano, esperar_anotados, lo_que_queda, pids_anotados,
            PLAZO_PARA_EL_ARBOL,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let (pids, huerfano) = (carpeta.path().join("pids"), carpeta.path().join("huerfano"));
        let (orden, esperados) = arbol_con_un_huerfano(carpeta.path(), &pids, &huerfano);
        let servidor = arrancar_de_prueba(&guion_del_arbol(carpeta.path(), &orden));
        esperar_anotados(&pids, esperados, PLAZO_PARA_EL_ARBOL);
        esperar_anotados(&huerfano, 1, PLAZO_PARA_EL_ARBOL);
        let antes = (pids_anotados(&pids).len(), pids_anotados(&huerfano).len());

        drop(servidor);

        let (anotados, vivos, huerfano_vivo) = lo_que_queda(&pids, &huerfano);
        assert_eq!(antes, (esperados, 1), "no se anotó todo antes de soltar");
        assert_eq!(anotados.len(), esperados, "{anotados:?}");
        assert!(vivos.is_empty(), "vivos tras soltar el motor: {vivos:?}");
        assert!(
            !huerfano_vivo,
            "el huérfano sigue vivo tras soltar el motor"
        );
    }

    /// Un motor que termina por su cuenta dejando un nieto en marcha: al verlo terminado o al
    /// soltarlo, el nieto no queda vivo.
    #[test]
    fn lo_que_deja_un_motor_que_termina_solo_no_queda_vivo() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            deja_un_nieto_y_termina, esperar_anotados, pids_anotados, vivos_tras,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = deja_un_nieto_y_termina(&fichero);
        let servidor = arrancar_de_prueba(&guion_del_arbol(carpeta.path(), &orden));
        esperar_anotados(&fichero, 1, Duration::from_secs(30));
        let limite = Instant::now() + Duration::from_secs(30);
        while servidor.sigue_vivo() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(50));
        }
        let termino = !servidor.sigue_vivo();

        drop(servidor);

        let vivos = vivos_tras(&pids_anotados(&fichero), Duration::from_secs(5));
        assert!(termino, "el motor de prueba no terminó");
        assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el nieto");
        assert!(vivos.is_empty(), "el nieto {vivos:?} sigue vivo");
    }

    /// Espera, hasta `plazo`, a que se cumpla `listo` sobre el hueco del motor, sin recoger al
    /// hijo ni tocar su árbol. Si se cumplió.
    #[cfg(target_os = "linux")]
    fn esperar_al_hueco(
        servidor: &ServidorLocal,
        plazo: Duration,
        listo: impl Fn(&mut Option<Child>) -> bool,
    ) -> bool {
        let limite = Instant::now() + plazo;
        loop {
            let cumplido = {
                let mut guardia = match servidor.hijo.lock() {
                    Ok(guardia) => guardia,
                    Err(envenenado) => envenenado.into_inner(),
                };
                listo(&mut guardia)
            };
            if cumplido || Instant::now() >= limite {
                return cumplido;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Un motor que termina solo con un nieto que le guarda la salida abierta (el hilo de su
    /// salida no llega a verlo terminado) y que Programator suelta sin haber mirado antes si
    /// seguía vivo: al soltarlo, el nieto muere con su grupo.
    #[cfg(target_os = "linux")]
    #[test]
    fn soltar_un_motor_que_termino_solo_mata_lo_que_dejo() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            deja_un_nieto_y_termina, esperar_anotados, pids_anotados, vivos_tras,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = deja_un_nieto_y_termina(&fichero);
        let servidor = arrancar_de_prueba(&guion_del_arbol(carpeta.path(), &orden));
        esperar_anotados(&fichero, 1, Duration::from_secs(30));
        let termino = esperar_al_hueco(&servidor, Duration::from_secs(30), |hueco| {
            hueco.as_mut().is_some_and(|hijo| {
                crate::arbol_de_procesos::termino_sin_recoger(hijo).unwrap_or(false)
            })
        });

        drop(servidor);

        let vivos = vivos_tras(&pids_anotados(&fichero), Duration::from_secs(5));
        assert!(termino, "el motor de prueba no terminó");
        assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el nieto");
        assert!(vivos.is_empty(), "el nieto {vivos:?} sigue vivo");
    }

    /// Un motor que termina solo dejando un nieto que no le guarda la salida: el hilo de su salida
    /// lo ve terminado y, al recogerlo, mata lo que dejó, sin esperar a que Programator lo suelte.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_hilo_de_la_salida_mata_lo_que_deja_un_motor_que_termina_solo() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            esperar_anotados, pids_anotados, vivos_tras,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden: Vec<String> = vec![
            "sh".into(),
            "-c".into(),
            "sleep 30 >/dev/null 2>&1 & echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0\"".into(),
            fichero.display().to_string(),
        ];
        let servidor = arrancar_de_prueba(&guion_del_arbol(carpeta.path(), &orden));
        esperar_anotados(&fichero, 1, Duration::from_secs(30));
        let recogido =
            esperar_al_hueco(&servidor, Duration::from_secs(30), |hueco| hueco.is_none());
        let vivos = vivos_tras(&pids_anotados(&fichero), Duration::from_secs(5));

        drop(servidor);

        assert!(recogido, "el hilo de la salida no recogió el motor");
        assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el nieto");
        assert!(vivos.is_empty(), "el nieto {vivos:?} sigue vivo");
    }

    /// Best-effort: mata el proceso de prueba por identificador aunque la prueba entre en pánico
    /// antes de llegar al final. Sin esto, un `assert!` fallido a mitad dejaría un proceso de
    /// sobra colgado en la máquina de quien ejecutó la suite.
    pub(super) struct MataAlSoltar(pub(super) u32);

    impl Drop for MataAlSoltar {
        fn drop(&mut self) {
            crate::plataforma::ordenes_de_prueba::matar_proceso(self.0);
        }
    }
}
