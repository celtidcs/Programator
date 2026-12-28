//! Ejecutar una orden externa sin shell y con un tiempo máximo.
//!
//! Lo usan la verificación de propuestas del arnés y las pruebas ocultas del banco de modelos.
//! Sin shell: el programa y sus argumentos van por separado, así que nada de lo que venga en un
//! argumento puede convertirse en otra orden.

use crate::arbol_de_procesos::{self, AlSoltar, Arbol};
use crate::plataforma::alias_de_la_tienda::{self, QueLanzar};
use crate::plataforma::ejecutable_danado::motivo_de_no_lanzarse;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Lo que rodea al proceso lanzado: qué se hace con él nada más lanzarlo y cómo se corta al
/// vencer el plazo. La de siempre, [`TodoElArbol`], mata al hijo y a todo lo que lanzó; el banco
/// tiene las suyas, que además vigilan lo que hace.
pub trait Contencion {
    /// Justo antes de lanzar, para preparar la orden.
    fn antes_de_lanzar(&mut self, _orden: &mut Command) {}
    /// Justo después de lanzar. Si falla, se mata al hijo y la orden no se lanzó.
    fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String>;
    /// Al vencer el plazo. El hijo todavía no se ha recogido.
    fn cortar(&mut self, hijo: &mut Child);
    /// Cuando el hijo ya terminó y antes de recogerlo y de leer lo que escribió. Un proceso que el
    /// hijo dejara vivo con la salida abierta retendría la lectura; la contención que lo tiene a
    /// mano lo mata aquí. Aunque no lo haga, la lectura no pasa del tiempo máximo.
    fn al_terminar(&mut self) {}
    /// En cada latido de la espera, mientras el hijo sigue en marcha. Para vigilar lo que hace.
    fn mientras_espera(&mut self) {}
    /// Si lo que vio vigilando obliga a cortar la orden sin esperar a que termine, el motivo. Se
    /// pregunta tras cada [`Contencion::mientras_espera`]; la orden acaba en
    /// [`DesenlaceDeOrden::Cortada`].
    fn motivo_para_cortar(&self) -> Option<String> {
        None
    }
}

/// Al cortar, mata al hijo y a todo lo que él lanzó (`arbol_de_procesos`); y cuando el hijo
/// termina por su cuenta, mata lo que dejara en marcha, para que no siga vivo ni retenga su salida.
#[derive(Default)]
pub struct TodoElArbol {
    arbol: Option<Arbol>,
}

impl Contencion for TodoElArbol {
    fn antes_de_lanzar(&mut self, orden: &mut Command) {
        arbol_de_procesos::preparar(orden);
    }

    fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
        let arbol =
            arbol_de_procesos::tras_lanzar(hijo, AlSoltar::Dejarlo).map_err(|e| e.to_string())?;
        self.arbol = Some(arbol);
        Ok(())
    }

    fn cortar(&mut self, hijo: &mut Child) {
        match &self.arbol {
            Some(arbol) => arbol.cortar(hijo),
            None => arbol_de_procesos::matar_con_lo_que_lanzo(hijo),
        }
    }

    fn al_terminar(&mut self) {
        if let Some(arbol) = &self.arbol {
            arbol.matar_lo_que_queda();
        }
    }
}

/// La contención de las órdenes que no piden otra.
fn contencion_por_defecto() -> TodoElArbol {
    TodoElArbol::default()
}

/// Cada cuánto se comprueba si la orden ya terminó, mientras se espera su tiempo máximo.
const LATIDO_ESPERA: Duration = Duration::from_millis(50);

/// Cuánto se espera a los hilos que leen la salida de un hijo ya cortado. Al morir el hijo, el
/// sistema cierra sus tuberías al momento y los lectores terminan en milisegundos; dos segundos son
/// margen de sobra. Si pasan, es que un proceso que lanzó el hijo sigue con la tubería abierta, y
/// ese hilo se deja: terminará cuando ese proceso la cierre.
const PLAZO_PARA_LOS_LECTORES: Duration = Duration::from_secs(2);

/// Cómo acabó una orden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesenlaceDeOrden {
    /// Terminó por sí sola. `exito` es que salió con código 0.
    Terminada {
        exito: bool,
        /// El código de salida; `None` si terminó por una señal.
        codigo: Option<i32>,
        estado: String,
        salida: String,
        errores: String,
    },
    /// Seguía en marcha al llegar al tiempo máximo y se cortó.
    Agotada,
    /// La contención la cortó antes de que terminara por algo que vio; el texto es el motivo.
    Cortada(String),
    /// No se pudo lanzar: el programa no existe o no se deja ejecutar.
    NoSeLanzo(String),
    /// Se lanzó, pero no se pudo esperar a que terminara.
    NoSePudoEsperar(String),
    /// Terminó, pero su salida no se pudo leer.
    SalidaIlegible(String),
}

/// Lo más que se guarda de cada salida de una orden (la normal y la de errores), en MiB, si
/// quien la lanza no dice otra cosa: 16 MiB. Lo que una orden escriba de más se lee igualmente,
/// para que no se quede bloqueada escribiendo, pero se descarta: el código del modelo podía hacer
/// crecer la memoria de Programator sin límite escribiendo sin parar (4 GB en 4 s, auditoría del
/// 19/12/2026). Las respuestas y los informes se quedan con mucho menos. Las órdenes del código del
/// modelo lo toman de `salida_maxima_mib` en `[comprobacion_local]`.
pub const SALIDA_MAXIMA_MIB_POR_DEFECTO: u64 = 16;

/// Lo que se lee de una salida de una vez: 64 KiB.
const TROZO_DE_LECTURA: usize = 64 * 1024;

/// Las variables con que los programas buscan dónde dejar sus temporales: `TEMP` y `TMP` en
/// Windows, `TMPDIR` en Linux y macOS.
const VARIABLES_DE_TEMPORALES: [&str; 3] = ["TEMP", "TMP", "TMPDIR"];

/// Ejecuta `programa` con `argumentos` en `directorio`, cortándolo si pasa de `tiempo_maximo`.
pub fn ejecutar_con_tope(
    programa: &str,
    argumentos: &[String],
    directorio: &Path,
    tiempo_maximo: Duration,
) -> DesenlaceDeOrden {
    let programa = match programa_sin_el_alias::<&str, &str>(programa, &[]) {
        Ok(programa) => programa,
        Err(negativa) => return negativa,
    };
    let nueva = match arbol_de_procesos::orden_nueva(&programa) {
        Ok(nueva) => nueva,
        Err(motivo) => return DesenlaceDeOrden::NoSeLanzo(motivo),
    };
    ejecutar(
        nueva,
        argumentos,
        directorio,
        tiempo_maximo,
        (&mut contencion_por_defecto(), salida_maxima_por_defecto()),
    )
}

/// [`SALIDA_MAXIMA_MIB_POR_DEFECTO`], en bytes.
fn salida_maxima_por_defecto() -> usize {
    en_bytes(SALIDA_MAXIMA_MIB_POR_DEFECTO)
}

/// `mib` MiB en bytes, sin pasar de lo que cabe en la memoria.
pub fn en_bytes(mib: u64) -> usize {
    usize::try_from(mib.saturating_mul(crate::unidades::BYTES_POR_MIB)).unwrap_or(usize::MAX)
}

/// Como [`ejecutar_con_tope`], pero **sin heredar el entorno** de Programator: la orden recibe
/// solo las variables de `entorno` y, encima, las de temporales apuntando a `directorio`.
///
/// Es para la verificación de propuestas, que corre en la máquina de quien usa Programator. Sin
/// heredar nada, ninguna variable con un secreto puede acabar en la salida del comprobador, que
/// llega al modelo (`Command::env_clear`: «prevents inheriting any parent process environment
/// variables», <https://doc.rust-lang.org/std/process/struct.Command.html>). Y con los temporales
/// dentro, un compilador que escribiera en el temporal del sistema no deja restos fuera del
/// proyecto.
pub fn ejecutar_con_tope_solo_con_este_entorno(
    programa: &str,
    argumentos: &[String],
    directorio: &Path,
    tiempo_maximo: Duration,
    entorno: &[(OsString, OsString)],
) -> DesenlaceDeOrden {
    let programa = match programa_sin_el_alias(programa, entorno) {
        Ok(programa) => programa,
        Err(negativa) => return negativa,
    };
    let mut nueva = match arbol_de_procesos::orden_nueva(&programa) {
        Ok(nueva) => nueva,
        Err(motivo) => return DesenlaceDeOrden::NoSeLanzo(motivo),
    };
    nueva.orden.env_clear();
    nueva
        .orden
        .envs(entorno.iter().map(|(nombre, valor)| (nombre, valor)));
    nueva.orden.envs(
        VARIABLES_DE_TEMPORALES
            .iter()
            .map(|variable| (variable, directorio.as_os_str())),
    );
    ejecutar(
        nueva,
        argumentos,
        directorio,
        tiempo_maximo,
        (&mut contencion_por_defecto(), salida_maxima_por_defecto()),
    )
}

/// Como [`ejecutar_con_tope`], con estas variables de entorno añadidas a las que ya hay.
pub fn ejecutar_con_tope_y_entorno(
    programa: &str,
    argumentos: &[String],
    directorio: &Path,
    tiempo_maximo: Duration,
    entorno: &[(String, String)],
) -> DesenlaceDeOrden {
    ejecutar_con_tope_entorno_y_contencion(
        programa,
        argumentos,
        directorio,
        tiempo_maximo,
        EntornoDeLaOrden::EncimaDelHeredado(entorno),
        &mut contencion_por_defecto(),
        salida_maxima_por_defecto(),
    )
}

/// De dónde salen las variables de entorno de una orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntornoDeLaOrden<'a> {
    /// Las de Programator, con estas encima. Para lo que Programator lanza por su cuenta, como las
    /// herramientas que preparan una copia, que pueden necesitar el proxy o las credenciales de
    /// quien lo usa.
    EncimaDelHeredado(&'a [(String, String)]),
    /// Solo estas: la orden no hereda nada de Programator. Para el código del modelo aislado, que
    /// no puede ver los secretos de la sesión (un `GH_TOKEN`, una clave de nube); quien llama pone
    /// aquí lo que la orden necesita, como el `PATH`.
    SoloEste(&'a [(String, String)]),
}

/// Como [`ejecutar_con_tope_y_entorno`], con el entorno que diga `entorno` y otra [`Contencion`]
/// alrededor del hijo, y como mucho `salida_maxima` bytes guardados de cada salida: los últimos, y
/// delante, lo que se descartó ([`mensaje_salida_recortada`]). La entrada estándar del hijo va por
/// una tubería, para que la contención pueda escribirle.
pub fn ejecutar_con_tope_entorno_y_contencion(
    programa: &str,
    argumentos: &[String],
    directorio: &Path,
    tiempo_maximo: Duration,
    entorno: EntornoDeLaOrden,
    contencion: &mut dyn Contencion,
    salida_maxima: usize,
) -> DesenlaceDeOrden {
    let (EntornoDeLaOrden::EncimaDelHeredado(variables) | EntornoDeLaOrden::SoloEste(variables)) =
        entorno;
    let programa = match programa_sin_el_alias(programa, variables) {
        Ok(programa) => programa,
        Err(negativa) => return negativa,
    };
    let mut nueva = match arbol_de_procesos::orden_nueva(&programa) {
        Ok(nueva) => nueva,
        Err(motivo) => return DesenlaceDeOrden::NoSeLanzo(motivo),
    };
    aplicar_entorno(&mut nueva.orden, entorno);
    ejecutar(
        nueva,
        argumentos,
        directorio,
        tiempo_maximo,
        (contencion, salida_maxima),
    )
}

/// Lo que se lanza en lugar de `programa`: él mismo, salvo si es un nombre que, en Windows, lleva
/// primero a un alias de la Tienda de Microsoft ([`alias_de_la_tienda`]), porque lanzarlo deja un
/// registro del instalador de aplicaciones que no se borra. Entonces, el programa de verdad que
/// haya detrás con ese nombre, por su ruta completa, y si no hay ninguno, la negativa (`Err`).
/// `variables_de_la_orden` son las que se le ponen a la orden, por si traen su PATH. Lo usan todas
/// las de este módulo y el lanzador aislado del banco, que lanza a través del ayudante.
pub fn programa_sin_el_alias<N: AsRef<OsStr>, V: AsRef<OsStr>>(
    programa: &str,
    variables_de_la_orden: &[(N, V)],
) -> Result<String, DesenlaceDeOrden> {
    if !cfg!(windows) {
        return Ok(programa.to_string());
    }
    let carpetas = carpetas_donde_busca_windows(
        path_entre(variables_de_la_orden).as_deref(),
        std::env::current_exe()
            .ok()
            .and_then(|propio| propio.parent().map(Path::to_path_buf)),
        std::env::var_os(VARIABLE_DE_LA_CARPETA_DE_WINDOWS).as_deref(),
        std::env::var_os(VARIABLE_DEL_PATH).as_deref(),
    );
    match alias_de_la_tienda::que_lanzar(
        programa,
        &carpetas,
        true,
        &alias_de_la_tienda::existe_un_programa,
    ) {
        QueLanzar::ElMismo => Ok(programa.to_string()),
        QueLanzar::Otro(ruta) => Ok(ruta.display().to_string()),
        QueLanzar::Nada => Err(DesenlaceDeOrden::NoSeLanzo(
            alias_de_la_tienda::mensaje_no_se_lanza_el_alias(programa),
        )),
    }
}

/// La variable con las carpetas donde se buscan los programas.
const VARIABLE_DEL_PATH: &str = "PATH";

/// La variable con la carpeta de Windows (`C:\Windows`), de la que cuelga la del sistema.
const VARIABLE_DE_LA_CARPETA_DE_WINDOWS: &str = "SystemRoot";

/// La carpeta del sistema dentro de la de Windows.
const CARPETA_DEL_SISTEMA: &str = "System32";

/// Dónde busca `Command` de Rust en Windows un programa dado por nombre, en su orden: «1. The
/// child’s PATH, if explicitly set via env. 2. The directory of the current executable. 3. The
/// system directory (GetSystemDirectoryW). 4. The Windows directory (GetWindowsDirectoryW). 5. The
/// parent process’s PATH.» (<https://doc.rust-lang.org/std/process/struct.Command.html>). Las
/// carpetas del sistema y de Windows salen de `SystemRoot`, sin llamar a la API.
fn carpetas_donde_busca_windows(
    path_de_la_orden: Option<&OsStr>,
    del_ejecutable: Option<PathBuf>,
    carpeta_de_windows: Option<&OsStr>,
    path_propio: Option<&OsStr>,
) -> Vec<PathBuf> {
    let partir = |path: Option<&OsStr>| -> Vec<PathBuf> {
        path.map(|path| std::env::split_paths(path).collect())
            .unwrap_or_default()
    };
    let de_windows: Vec<PathBuf> = carpeta_de_windows
        .map(|carpeta| {
            let carpeta = PathBuf::from(carpeta);
            vec![carpeta.join(CARPETA_DEL_SISTEMA), carpeta]
        })
        .unwrap_or_default();
    partir(path_de_la_orden)
        .into_iter()
        .chain(del_ejecutable)
        .chain(de_windows)
        .chain(partir(path_propio))
        .collect()
}

/// El valor del PATH entre `variables`, con la regla de mayúsculas del sistema.
fn path_entre<N: AsRef<OsStr>, V: AsRef<OsStr>>(variables: &[(N, V)]) -> Option<OsString> {
    variables
        .iter()
        .find(|(nombre, _)| es_la_misma_variable(nombre.as_ref(), VARIABLE_DEL_PATH))
        .map(|(_, valor)| valor.as_ref().to_os_string())
}

/// Pone las variables de `entorno`, también las vacías: una vacía no es lo mismo que ninguna, y
/// cargo, por ejemplo, solo deja de usar el `rustc-wrapper` de su configuración si
/// `CARGO_BUILD_RUSTC_WRAPPER` está puesta y vacía (máquina Linux de pruebas, 12/11/2026). Con
/// [`EntornoDeLaOrden::SoloEste`], antes se vacía el heredado (`Command::env_clear`).
fn aplicar_entorno(orden: &mut Command, entorno: EntornoDeLaOrden) {
    let variables = match entorno {
        EntornoDeLaOrden::EncimaDelHeredado(variables) => variables,
        EntornoDeLaOrden::SoloEste(variables) => {
            orden.env_clear();
            variables
        }
    };
    orden.envs(variables.iter().map(|(nombre, valor)| (nombre, valor)));
}

/// Las variables de entorno de este proceso, por nombre: de ellas toman el comprobador y el código
/// aislado las que permite la configuración, y con ellas se completan las rutas con `{VARIABLE}`.
///
/// Solo las que son texto: en Linux, una variable puede llevar cualquier byte, y `std::env::vars`
/// aborta con ella («While iterating, the returned iterator will panic if any key or value in the
/// environment is not valid unicode.», <https://doc.rust-lang.org/std/env/fn.vars.html>). Las
/// demás se dejan fuera, como cualquier variable que la configuración no permite: ninguna orden
/// aislada las recibe.
pub fn variables_del_sistema() -> std::collections::BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(nombre, valor)| Some((nombre.into_string().ok()?, valor.into_string().ok()?)))
        .collect()
}

/// De `padre`, las variables cuyo nombre está en `permitidas`, con su valor. En Windows los
/// nombres no distinguen mayúsculas (`Path` es `PATH`); en los demás sistemas, sí. Lo usan el
/// comprobador y el código del modelo aislado, que no heredan nada más de Programator.
pub fn solo_las_permitidas<N: AsRef<std::ffi::OsStr>, V>(
    padre: impl IntoIterator<Item = (N, V)>,
    permitidas: &[String],
) -> Vec<(N, V)> {
    padre
        .into_iter()
        .filter(|(nombre, _)| {
            permitidas
                .iter()
                .any(|permitida| es_la_misma_variable(nombre.as_ref(), permitida))
        })
        .collect()
}

/// Si `nombre` es la variable `permitida`, con la regla de mayúsculas del sistema.
pub fn es_la_misma_variable(nombre: &std::ffi::OsStr, permitida: &str) -> bool {
    let Some(nombre) = nombre.to_str() else {
        return false;
    };
    if cfg!(windows) {
        nombre.eq_ignore_ascii_case(permitida)
    } else {
        nombre == permitida
    }
}

fn ejecutar(
    nueva: arbol_de_procesos::OrdenNueva,
    argumentos: &[String],
    directorio: &Path,
    tiempo_maximo: Duration,
    (contencion, salida_maxima): (&mut dyn Contencion, usize),
) -> DesenlaceDeOrden {
    let arbol_de_procesos::OrdenNueva { mut orden, aviso } = nueva;
    contencion.antes_de_lanzar(&mut orden);
    let hijo = orden
        .args(argumentos)
        .current_dir(directorio)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut hijo = match hijo {
        Ok(h) => h,
        Err(e) => return DesenlaceDeOrden::NoSeLanzo(motivo_de_no_lanzarse(&e)),
    };
    if let Err(motivo) = contencion.tras_lanzar(&mut hijo) {
        let _ = hijo.kill();
        let _ = hijo.wait();
        return DesenlaceDeOrden::NoSeLanzo(motivo);
    }
    // Lo que la contención no se quedó para escribir se cierra: el hijo lee el final al momento,
    // como con la entrada nula de antes.
    drop(hijo.stdin.take());

    // Las dos salidas se leen mientras se espera, cada una en su hilo. Si nadie las leyera, una
    // orden que escribe más de lo que cabe en la tubería se quedaría bloqueada escribiendo y
    // acabaría cortada por tiempo sin tener nada malo (un `cargo test` con errores lo hace).
    let lector_salida = hijo
        .stdout
        .take()
        .map(|origen| leer_en_otro_hilo(origen, salida_maxima));
    let lector_errores = hijo
        .stderr
        .take()
        .map(|origen| leer_en_otro_hilo(origen, salida_maxima));

    // Sin límite si el tope no cabe en un `Instant`: sumarlo entraría en pánico.
    let limite = Instant::now().checked_add(tiempo_maximo);
    // Se mira si terminó sin recogerlo: así la contención mata lo que dejó en marcha mientras su
    // pid y su grupo siguen siendo suyos (`arbol_de_procesos`).
    let consultar = || arbol_de_procesos::termino_sin_recoger(&mut hijo);
    if let FinDeLaEspera::SinTerminar(interrupcion) = esperar(consultar, limite, contencion) {
        return cerrar_sin_terminar(
            interrupcion,
            &mut hijo,
            contencion,
            [lector_salida, lector_errores],
        );
    }
    contencion.al_terminar();
    let estado = match hijo.wait() {
        Ok(estado) => estado,
        Err(e) => return DesenlaceDeOrden::NoSePudoEsperar(e.to_string()),
    };

    let plazo = lo_que_queda(limite).max(PLAZO_PARA_LOS_LECTORES);
    let (salida, errores) = match recoger_las_dos(lector_salida, lector_errores, plazo) {
        Ok(leidas) => leidas,
        Err(motivo) => return DesenlaceDeOrden::SalidaIlegible(motivo),
    };
    // Con vigía (Linux), que el programa no exista no falla al lanzar: lo dice el vigía en su
    // aviso, que la orden no puede escribir. Ni el código de salida ni la salida de errores
    // cuentan: esos los puede fabricar la orden.
    if let Some(motivo) = aviso
        .as_ref()
        .and_then(arbol_de_procesos::aviso::Aviso::motivo)
    {
        return DesenlaceDeOrden::NoSeLanzo(motivo);
    }
    DesenlaceDeOrden::Terminada {
        exito: estado.success(),
        codigo: estado.code(),
        estado: estado.to_string(),
        salida,
        errores,
    }
}

/// Por qué se dejó de esperar a un hijo que no había terminado.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Interrupcion {
    /// Llegó el tiempo máximo.
    Vencio,
    /// El sistema no dejó preguntar por el hijo; el texto es su motivo.
    Fallo(String),
    /// La contención pidió cortar; el texto es su motivo.
    PorLaContencion(String),
}

/// Cómo acabó la espera.
#[derive(Debug)]
enum FinDeLaEspera {
    /// El hijo terminó; todavía no se ha recogido.
    Termino,
    SinTerminar(Interrupcion),
}

/// Espera con tope. `Child` no sabe esperar con límite por sí solo, y una orden colgada no puede
/// colgar un arnés pensado para vivir días. `consultar` dice si el hijo terminó, sin recogerlo;
/// `limite`, `None` para no tener límite.
fn esperar(
    mut consultar: impl FnMut() -> std::io::Result<bool>,
    limite: Option<Instant>,
    contencion: &mut dyn Contencion,
) -> FinDeLaEspera {
    loop {
        match consultar() {
            Ok(true) => return FinDeLaEspera::Termino,
            Ok(false) if limite.is_some_and(|limite| Instant::now() >= limite) => {
                return FinDeLaEspera::SinTerminar(Interrupcion::Vencio);
            }
            Ok(false) => {
                contencion.mientras_espera();
                if let Some(motivo) = contencion.motivo_para_cortar() {
                    return FinDeLaEspera::SinTerminar(Interrupcion::PorLaContencion(motivo));
                }
                std::thread::sleep(LATIDO_ESPERA);
            }
            Err(e) => return FinDeLaEspera::SinTerminar(Interrupcion::Fallo(e.to_string())),
        }
    }
}

/// Lo que se hace con un hijo al que se dejó de esperar sin que terminara, venciera el plazo o
/// fallara la espera: se corta por la contención, se recoge y se recogen sus lectores. Así,
/// aunque falle la espera, no queda el hijo vivo ni los lectores sueltos.
fn cerrar_sin_terminar(
    interrupcion: Interrupcion,
    hijo: &mut Child,
    contencion: &mut dyn Contencion,
    lectores: [Option<Lector>; 2],
) -> DesenlaceDeOrden {
    contencion.cortar(hijo);
    let _ = hijo.wait();
    // Lo que no se recoja en el plazo es de un nieto que sigue con la tubería abierta: ese hilo
    // termina solo cuando el nieto la cierre, y esperarlo colgaría a quien llamó.
    let _ = recoger_con_plazo(lectores, PLAZO_PARA_LOS_LECTORES);
    match interrupcion {
        Interrupcion::Vencio => DesenlaceDeOrden::Agotada,
        Interrupcion::Fallo(motivo) => DesenlaceDeOrden::NoSePudoEsperar(motivo),
        Interrupcion::PorLaContencion(motivo) => DesenlaceDeOrden::Cortada(motivo),
    }
}

/// Espera a que terminen los lectores, como mucho `plazo` entre todos, y recoge los que hayan
/// terminado. Devuelve cuántos quedaron sin recoger.
fn recoger_con_plazo(lectores: [Option<Lector>; 2], plazo: Duration) -> usize {
    let siguen = esperar_a_los_lectores(&lectores, plazo);
    for lector in lectores.into_iter().flatten() {
        if lector.is_finished() {
            let _ = lector.join();
        }
    }
    siguen
}

/// Espera, como mucho `plazo`, a que terminen todos los lectores. Devuelve cuántos siguen.
fn esperar_a_los_lectores(lectores: &[Option<Lector>], plazo: Duration) -> usize {
    let limite = Instant::now().checked_add(plazo);
    loop {
        let siguen = lectores
            .iter()
            .flatten()
            .filter(|lector| !lector.is_finished())
            .count();
        if siguen == 0 || limite.is_some_and(|limite| Instant::now() >= limite) {
            return siguen;
        }
        std::thread::sleep(LATIDO_ESPERA);
    }
}

/// Las dos salidas de una orden que terminó, esperando como mucho `plazo` a sus lectores. Si
/// alguno sigue leyendo al pasar el plazo, algo que la orden dejó en marcha retiene su salida:
/// esperarlo pasaría del tiempo máximo, así que es un error.
fn recoger_las_dos(
    salida: Option<Lector>,
    errores: Option<Lector>,
    plazo: Duration,
) -> Result<(String, String), String> {
    let lectores = [salida, errores];
    if esperar_a_los_lectores(&lectores, plazo) > 0 {
        return Err(mensaje_salida_retenida());
    }
    let [salida, errores] = lectores;
    Ok((recoger(salida)?, recoger(errores)?))
}

/// Lo que queda hasta `limite`; nada si ya pasó, y sin fin si no hay límite.
fn lo_que_queda(limite: Option<Instant>) -> Duration {
    limite.map_or(Duration::MAX, |limite| {
        limite.saturating_duration_since(Instant::now())
    })
}

/// La orden terminó, pero algo que dejó en marcha sigue con su salida abierta.
fn mensaje_salida_retenida() -> String {
    "la orden terminó, pero algo que dejó en marcha sigue con su salida abierta al llegar al \
     tiempo máximo"
        .to_string()
}

type Lector = std::thread::JoinHandle<std::io::Result<Leido>>;

/// Lo que se guardó de una salida: sus últimos bytes y cuántos de antes se descartaron.
#[derive(Debug, Default, PartialEq, Eq)]
struct Leido {
    bytes: Vec<u8>,
    descartados: u64,
}

fn leer_en_otro_hilo<R: Read + Send + 'static>(origen: R, maximo: usize) -> Lector {
    std::thread::spawn(move || leer_con_tope(origen, maximo))
}

/// Lee `origen` hasta el final y guarda solo sus últimos `maximo` bytes: lo que se guarda no pasa
/// nunca del doble de `maximo` más un trozo, escriba lo que escriba la orden.
fn leer_con_tope<R: Read>(mut origen: R, maximo: usize) -> std::io::Result<Leido> {
    let mut leido = Leido::default();
    let mut trozo = vec![0u8; TROZO_DE_LECTURA];
    loop {
        let n = match origen.read(&mut trozo) {
            Ok(0) => break,
            Ok(n) => n,
            Err(fallo) if fallo.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(fallo) => return Err(fallo),
        };
        leido.bytes.extend_from_slice(&trozo[..n]);
        if leido.bytes.len() > maximo.saturating_mul(2) {
            descartar_lo_de_antes(&mut leido, maximo);
        }
    }
    descartar_lo_de_antes(&mut leido, maximo);
    Ok(leido)
}

/// Deja en `leido` solo sus últimos `maximo` bytes, y cuenta los que quita.
fn descartar_lo_de_antes(leido: &mut Leido, maximo: usize) {
    let sobran = leido.bytes.len().saturating_sub(maximo);
    if sobran > 0 {
        leido.bytes.drain(..sobran);
        leido.descartados = leido
            .descartados
            .saturating_add(u64::try_from(sobran).unwrap_or(u64::MAX));
    }
}

/// Espera a que el hilo termine de leer y da el texto; sin hilo, texto vacío. Si se descartó algo,
/// el texto empieza diciéndolo.
fn recoger(lector: Option<Lector>) -> Result<String, String> {
    let Some(lector) = lector else {
        return Ok(String::new());
    };
    match lector.join() {
        Ok(Ok(leido)) => Ok(texto_de(&leido)),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(mensaje_lector_con_panico()),
    }
}

/// El texto de lo leído, con el aviso delante si se descartó algo.
fn texto_de(leido: &Leido) -> String {
    let texto = String::from_utf8_lossy(&leido.bytes);
    if leido.descartados == 0 {
        return texto.into_owned();
    }
    format!(
        "{}\n{texto}",
        mensaje_salida_recortada(leido.descartados, leido.bytes.len())
    )
}

/// El aviso de una salida de la que se descartaron `descartados` bytes y se guardaron los últimos
/// `guardados`.
pub fn mensaje_salida_recortada(descartados: u64, guardados: usize) -> String {
    format!(
        "[Programator: la orden escribió más de lo que se guarda; se descartaron sus primeros \
         {descartados} bytes y siguen los últimos {guardados} (salida_maxima_mib)]"
    )
}

/// El hilo que leía una salida de la orden terminó con un pánico.
fn mensaje_lector_con_panico() -> String {
    "el hilo que leía la salida terminó con un pánico".to_string()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::ffi::OsStr;

    /// Lo leído de una salida entera, sin nada descartado.
    fn leido_entero(bytes: Vec<u8>) -> Leido {
        Leido {
            bytes,
            descartados: 0,
        }
    }

    #[test]
    fn una_variable_vacia_se_pone_vacia() {
        let mut orden = Command::new("programa");

        let variables = [
            ("RUSTC_WRAPPER".into(), String::new()),
            ("TEMP".into(), "/tanda/tmp".into()),
        ];
        aplicar_entorno(&mut orden, EntornoDeLaOrden::EncimaDelHeredado(&variables));

        let entorno: Vec<_> = orden.get_envs().collect();
        assert!(entorno.contains(&(OsStr::new("RUSTC_WRAPPER"), Some(OsStr::new("")))));
        assert!(entorno.contains(&(OsStr::new("TEMP"), Some(OsStr::new("/tanda/tmp")))));
    }

    /// Las carpetas donde se mira si un nombre es el alias de la Tienda van en el orden de
    /// `Command` en Windows: el PATH de la orden, la carpeta del ejecutable, la del sistema, la de
    /// Windows y el PATH propio.
    #[test]
    fn las_carpetas_van_en_el_orden_de_windows() {
        let path_de_la_orden = std::env::join_paths(["/orden/a", "/orden/b"]).unwrap();
        let path_propio = std::env::join_paths(["/propio"]).unwrap();

        let carpetas = carpetas_donde_busca_windows(
            Some(&path_de_la_orden),
            Some(PathBuf::from("/programator")),
            Some(OsStr::new("/windows")),
            Some(&path_propio),
        );

        let esperadas: Vec<PathBuf> = [
            "/orden/a",
            "/orden/b",
            "/programator",
            "/windows/System32",
            "/windows",
            "/propio",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(carpetas, esperadas);
        assert!(carpetas_donde_busca_windows(None, None, None, None).is_empty());
    }

    /// El PATH de las variables de una orden, con la regla de mayúsculas del sistema.
    #[test]
    fn el_path_de_las_variables_de_la_orden() {
        let variables = [("HOME", "/h"), ("PATH", "/p")];
        assert_eq!(path_entre(variables.as_slice()), Some(OsString::from("/p")));
        assert_eq!(path_entre([("HOME", "/h")].as_slice()), None);
        assert_eq!(
            path_entre([("Path", "/w")].as_slice()),
            cfg!(windows).then(|| OsString::from("/w"))
        );
    }

    /// En Windows, un nombre que en el PATH de la orden lleva a una carpeta `WindowsApps` no se
    /// lanza si no hay otro: sale `NoSeLanzo` con el porqué, y no el error de un programa que no
    /// arranca (el alias de mentira está vacío). Si detrás hay un programa de verdad con ese nombre
    /// (aquí, una copia de `whoami.exe`), se lanza ese. Con la ruta completa del alias, se intenta
    /// lanzar el alias. El nombre no está en ninguna otra carpeta de la máquina. El porqué no lleva
    /// la carpeta del alias, que en una máquina de verdad está dentro de la del usuario, ni ninguna
    /// otra ruta.
    #[cfg(windows)]
    #[test]
    fn el_alias_de_la_tienda_no_se_lanza_por_nombre() {
        const NOMBRE: &str = "programator-prueba-del-alias";
        let carpeta = tempfile::tempdir().unwrap();
        let alias = carpeta.path().join("Microsoft").join("WindowsApps");
        let de_verdad = carpeta.path().join("de-verdad");
        std::fs::create_dir_all(&alias).unwrap();
        std::fs::create_dir_all(&de_verdad).unwrap();
        let del_alias = alias.join(format!("{NOMBRE}.exe"));
        std::fs::write(&del_alias, b"").unwrap();
        let sistema = std::env::var_os(VARIABLE_DE_LA_CARPETA_DE_WINDOWS).unwrap();
        std::fs::copy(
            Path::new(&sistema)
                .join(CARPETA_DEL_SISTEMA)
                .join("whoami.exe"),
            de_verdad.join(format!("{NOMBRE}.exe")),
        )
        .unwrap();
        let lanzar = |programa: &str, carpetas: &[&Path]| {
            let path = std::env::join_paths(carpetas).unwrap();
            ejecutar_con_tope_solo_con_este_entorno(
                programa,
                &[],
                carpeta.path(),
                Duration::from_secs(10),
                &[(OsString::from("PATH"), path)],
            )
        };

        let solo_el_alias = lanzar(NOMBRE, &[&alias]);
        let con_uno_detras = lanzar(NOMBRE, &[&alias, &de_verdad]);
        let por_ruta = lanzar(&del_alias.display().to_string(), &[&alias]);

        let carpeta_de_la_prueba = carpeta.path().display().to_string();
        assert!(
            matches!(&solo_el_alias, DesenlaceDeOrden::NoSeLanzo(m)
                if m.contains("alias de WindowsApps")
                    && !m.contains(&carpeta_de_la_prueba)
                    && !m.contains(['\\', '/'])),
            "{solo_el_alias:?}"
        );
        assert!(
            matches!(&con_uno_detras, DesenlaceDeOrden::Terminada { .. }),
            "{con_uno_detras:?}"
        );
        assert!(
            matches!(&por_ruta, DesenlaceDeOrden::NoSeLanzo(m) if !m.contains("alias de WindowsApps")),
            "{por_ruta:?}"
        );
    }
    use crate::plataforma::ordenes_de_prueba::{eco_de_variable, eco_y_codigo, volcar_fichero};

    fn ejecutar(orden: &[String], directorio: &Path, tope: Duration) -> DesenlaceDeOrden {
        ejecutar_con_tope(&orden[0], &orden[1..], directorio, tope)
    }

    /// Un tope enorme no hace entrar en pánico la suma con `Instant::now()`.
    #[test]
    fn con_un_tope_enorme_la_orden_termina_sin_panico() {
        let carpeta = tempfile::tempdir().unwrap();

        let desenlace = ejecutar(&eco_y_codigo("hola", 0), carpeta.path(), Duration::MAX);

        assert!(
            matches!(desenlace, DesenlaceDeOrden::Terminada { exito: true, .. }),
            "{desenlace:?}"
        );
    }

    #[test]
    fn una_orden_que_sale_con_cero_termina_con_exito_y_deja_su_salida() {
        let carpeta = tempfile::tempdir().unwrap();

        let desenlace = ejecutar(
            &eco_y_codigo("hola", 0),
            carpeta.path(),
            Duration::from_secs(30),
        );

        match desenlace {
            DesenlaceDeOrden::Terminada { exito, salida, .. } => {
                assert!(exito);
                assert!(salida.contains("hola"));
            }
            otro => panic!("{otro:?}"),
        }
    }

    #[test]
    fn la_orden_ve_las_variables_de_entorno_que_se_le_pasan() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = eco_de_variable("PROGRAMATOR_PRUEBA");

        let desenlace = ejecutar_con_tope_y_entorno(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(30),
            &[("PROGRAMATOR_PRUEBA".into(), "valor-de-prueba".into())],
        );

        match desenlace {
            DesenlaceDeOrden::Terminada { exito, salida, .. } => {
                assert!(exito);
                assert!(salida.contains("valor-de-prueba"), "{salida}");
            }
            otro => panic!("{otro:?}"),
        }
    }

    /// Con un entorno dado, la orden no hereda nada más: la carpeta del usuario, que el proceso de
    /// las pruebas sí tiene, no le llega si no está en la lista.
    #[test]
    fn solo_con_este_entorno_la_orden_no_hereda_lo_demas() {
        let carpeta = tempfile::tempdir().unwrap();
        let heredada = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let valor = std::env::var(heredada).unwrap();
        assert!(!valor.is_empty());
        let dadas: Vec<(OsString, OsString)> = ["PATH", "SystemRoot"]
            .iter()
            .filter_map(|nombre| Some((OsString::from(nombre), std::env::var_os(nombre)?)))
            .chain([("PROGRAMATOR_DADA".into(), "dada".into())])
            .collect();
        let orden = eco_de_variable(heredada);
        let dada = eco_de_variable("PROGRAMATOR_DADA");

        let sin_heredar = ejecutar_con_tope_solo_con_este_entorno(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(30),
            &dadas,
        );
        let con_la_dada = ejecutar_con_tope_solo_con_este_entorno(
            &dada[0],
            &dada[1..],
            carpeta.path(),
            Duration::from_secs(30),
            &dadas,
        );

        match (sin_heredar, con_la_dada) {
            (
                DesenlaceDeOrden::Terminada { salida, .. },
                DesenlaceDeOrden::Terminada { salida: dada, .. },
            ) => {
                assert!(!salida.contains(&valor), "{salida}");
                assert!(dada.contains("dada"), "{dada}");
            }
            otro => panic!("{otro:?}"),
        }
    }

    #[test]
    fn una_orden_que_sale_con_uno_termina_sin_exito() {
        let carpeta = tempfile::tempdir().unwrap();

        let desenlace = ejecutar(
            &eco_y_codigo("mal", 1),
            carpeta.path(),
            Duration::from_secs(30),
        );

        assert!(matches!(
            desenlace,
            DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                ..
            }
        ));
    }

    /// Anota lo que le pasa y, si se le pide, falla tras lanzar.
    #[derive(Default)]
    struct ContencionDePrueba {
        fallar: bool,
        cortes: usize,
        terminadas: usize,
        latidos: usize,
        /// A partir de cuántos latidos pide cortar; `None`, nunca.
        cortar_tras_latidos: Option<usize>,
    }

    impl Contencion for ContencionDePrueba {
        fn motivo_para_cortar(&self) -> Option<String> {
            self.cortar_tras_latidos
                .filter(|latidos| self.latidos >= *latidos)
                .map(|_| "vio algo".to_string())
        }

        fn tras_lanzar(&mut self, _hijo: &mut Child) -> Result<(), String> {
            if self.fallar {
                Err("sin Job".into())
            } else {
                Ok(())
            }
        }

        fn cortar(&mut self, hijo: &mut Child) {
            self.cortes += 1;
            let _ = hijo.kill();
        }

        fn al_terminar(&mut self) {
            self.terminadas += 1;
        }

        fn mientras_espera(&mut self) {
            self.latidos += 1;
        }
    }

    #[test]
    fn cuando_el_hijo_termina_se_avisa_a_la_contencion_y_al_cortar_no() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = eco_y_codigo("hola", 0);
        let mut contencion = ContencionDePrueba::default();

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(30),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );

        assert!(matches!(desenlace, DesenlaceDeOrden::Terminada { .. }));
        assert_eq!((contencion.terminadas, contencion.cortes), (1, 0));
    }

    #[test]
    fn si_la_contencion_falla_la_orden_no_se_lanzo() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = eco_y_codigo("hola", 0);
        let mut contencion = ContencionDePrueba {
            fallar: true,
            ..ContencionDePrueba::default()
        };

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(30),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );

        assert_eq!(desenlace, DesenlaceDeOrden::NoSeLanzo("sin Job".into()));
    }

    /// Si la contención pide cortar, la orden se corta en ese latido, mucho antes del plazo, y el
    /// desenlace lleva su motivo.
    #[test]
    fn si_la_contencion_pide_cortar_se_corta_sin_esperar_al_plazo() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut contencion = ContencionDePrueba {
            cortar_tras_latidos: Some(2),
            ..ContencionDePrueba::default()
        };
        let inicio = Instant::now();

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(60),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );

        assert_eq!(desenlace, DesenlaceDeOrden::Cortada("vio algo".into()));
        assert_eq!((contencion.latidos, contencion.cortes), (2, 1));
        assert!(
            inicio.elapsed() < Duration::from_secs(20),
            "{:?}",
            inicio.elapsed()
        );
    }

    #[test]
    fn al_vencer_el_plazo_corta_la_contencion() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut contencion = ContencionDePrueba::default();

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_millis(300),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );

        assert_eq!(desenlace, DesenlaceDeOrden::Agotada);
        assert_eq!((contencion.cortes, contencion.terminadas), (1, 0));
        // 300 ms de espera con latidos de 50 dan varios; basta con que se avise mientras espera.
        assert!(contencion.latidos > 0);
    }

    /// La contención de siempre, que además pide cortar en cuanto aparece `fichero`: así el corte
    /// llega cuando el nieto ya existe, por lenta que arranque la orden.
    struct CortaCuandoAparezca<'a> {
        fichero: &'a Path,
        dentro: TodoElArbol,
    }

    impl Contencion for CortaCuandoAparezca<'_> {
        fn antes_de_lanzar(&mut self, orden: &mut Command) {
            self.dentro.antes_de_lanzar(orden);
        }

        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            self.dentro.tras_lanzar(hijo)
        }

        fn cortar(&mut self, hijo: &mut Child) {
            self.dentro.cortar(hijo);
        }

        fn al_terminar(&mut self) {
            self.dentro.al_terminar();
        }

        fn mientras_espera(&mut self) {
            self.dentro.mientras_espera();
        }

        fn motivo_para_cortar(&self) -> Option<String> {
            self.fichero
                .exists()
                .then(|| "ya está el nieto".to_string())
        }
    }

    /// Al cortar una orden, muere también lo que ella lanzó: un `cargo test` cortado por tiempo no
    /// puede dejar sus pruebas corriendo.
    #[test]
    fn al_cortar_una_orden_no_queda_vivo_lo_que_ella_lanzo() {
        use crate::plataforma::ordenes_de_prueba::{
            esperar_a_que_muera, lanzar_un_nieto_que_tarda, matar_proceso, nieto_anotado,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = lanzar_un_nieto_que_tarda(&fichero);
        let mut contencion = CortaCuandoAparezca {
            fichero: &fichero,
            dentro: contencion_por_defecto(),
        };

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            Duration::from_secs(60),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );

        assert_eq!(
            desenlace,
            DesenlaceDeOrden::Cortada("ya está el nieto".into())
        );
        let nieto = nieto_anotado(&fichero);
        let murio = esperar_a_que_muera(nieto, Duration::from_secs(5));
        if !murio {
            matar_proceso(nieto);
        }
        assert!(murio, "el nieto {nieto} sigue vivo tras cortar la orden");
    }

    /// Una orden que termina dejando un nieto vivo con la salida abierta vuelve en cuanto termina,
    /// sin esperar al nieto ni pasar del tiempo máximo, y el nieto no queda vivo. Antes, la
    /// lectura de su salida esperaba lo que viviera el nieto (30 s con un tope de 5 s).
    ///
    /// El margen se mide frente a lo que vive el nieto, no con un tope fijo: el tiempo máximo es su
    /// vida entera y la orden tiene que volver antes de la mitad. Si esperara al nieto, volvería al
    /// acabar él o la cortaría el tiempo máximo, y fallaría igual.
    #[test]
    fn una_orden_que_termina_dejando_un_nieto_vuelve_a_tiempo_y_el_nieto_muere() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            deja_un_nieto_y_termina, pids_anotados, vivos_tras, VIDA_DEL_NIETO_S,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = deja_un_nieto_y_termina(&fichero);
        let vida_del_nieto = Duration::from_secs(VIDA_DEL_NIETO_S);
        let inicio = Instant::now();

        let desenlace = ejecutar(&orden, carpeta.path(), vida_del_nieto);
        let tardo = inicio.elapsed();
        let vivos = vivos_tras(&pids_anotados(&fichero), Duration::from_secs(5));

        assert!(
            matches!(desenlace, DesenlaceDeOrden::Terminada { exito: true, .. }),
            "{desenlace:?}"
        );
        assert!(
            tardo < vida_del_nieto / 2,
            "tardó {tardo:?}, y el nieto vive {vida_del_nieto:?}"
        );
        assert_eq!(pids_anotados(&fichero).len(), 1, "no anotó el nieto");
        assert!(vivos.is_empty(), "el nieto {vivos:?} sigue vivo");
    }

    /// Lo único que escapa al árbol en Linux sin vigía, un proceso que se sale del grupo con
    /// `setsid` y se queda sin padre, puede retener la salida de la orden: aun así, la orden vuelve
    /// al llegar a su tiempo máximo y dice que su salida quedó retenida, en vez de esperar lo que
    /// viva él. El proceso de fuera anota su pid ya fuera del grupo y `sh` no termina hasta verlo
    /// anotado: si `sh` terminara antes del `setsid`, matar el grupo lo alcanzaría todavía dentro.
    #[cfg(target_os = "linux")]
    #[test]
    fn una_salida_retenida_por_algo_fuera_del_arbol_no_pasa_del_tiempo_maximo() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            esperar_anotados, pids_anotados, vivos_tras,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("fuera.pid");
        let orden: Vec<String> = vec![
            "sh".into(),
            "-c".into(),
            "setsid sh -c 'echo $$ > \"$0.tmp\" && mv \"$0.tmp\" \"$0\" && exec sleep 30' \"$0\" & \
             while [ ! -e \"$0\" ]; do sleep 0.01; done"
                .into(),
            fichero.display().to_string(),
        ];
        let tope = Duration::from_secs(3);
        let inicio = Instant::now();

        let desenlace = ejecutar(&orden, carpeta.path(), tope);
        let tardo = inicio.elapsed();
        esperar_anotados(&fichero, 1, Duration::from_secs(5));
        let fuera = pids_anotados(&fichero);
        vivos_tras(&fuera, Duration::ZERO);

        assert_eq!(
            desenlace,
            DesenlaceDeOrden::SalidaIlegible(mensaje_salida_retenida())
        );
        assert!(
            tardo < tope + Duration::from_secs(5),
            "tardó {tardo:?} con un tope de {tope:?}"
        );
        assert_eq!(fuera.len(), 1, "no anotó el proceso de fuera");
    }

    /// La contención de siempre, que pide cortar cuando el árbol de prueba ya está entero.
    struct CortaCuandoEsteElArbol<'a> {
        pids: &'a Path,
        huerfano: &'a Path,
        esperados: usize,
        dentro: TodoElArbol,
    }

    impl Contencion for CortaCuandoEsteElArbol<'_> {
        fn antes_de_lanzar(&mut self, orden: &mut Command) {
            self.dentro.antes_de_lanzar(orden);
        }

        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            self.dentro.tras_lanzar(hijo)
        }

        fn cortar(&mut self, hijo: &mut Child) {
            self.dentro.cortar(hijo);
        }

        fn al_terminar(&mut self) {
            self.dentro.al_terminar();
        }

        fn motivo_para_cortar(&self) -> Option<String> {
            use crate::arbol_de_procesos::pruebas_del_arbol::pids_anotados;
            let entero = pids_anotados(self.pids).len() >= self.esperados
                && !pids_anotados(self.huerfano).is_empty();
            entero.then(|| "árbol entero".to_string())
        }
    }

    /// Al cortar una orden muere su árbol entero: hijos, nietos, bisnietos, el que salió del grupo
    /// con `setsid` y el que quedó huérfano mientras la orden seguía viva (`( sleep 63 & )`), que
    /// en Linux se escapaba del recorrido.
    #[test]
    fn al_cortar_una_orden_muere_su_arbol_entero_tambien_el_huerfano() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            arbol_con_un_huerfano, lo_que_queda, PLAZO_PARA_EL_ARBOL,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let (pids, huerfano) = (carpeta.path().join("pids"), carpeta.path().join("huerfano"));
        let (orden, esperados) = arbol_con_un_huerfano(carpeta.path(), &pids, &huerfano);
        let mut contencion = CortaCuandoEsteElArbol {
            pids: &pids,
            huerfano: &huerfano,
            esperados,
            dentro: contencion_por_defecto(),
        };

        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            PLAZO_PARA_EL_ARBOL,
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            salida_maxima_por_defecto(),
        );
        let (anotados, vivos, huerfano_vivo) = lo_que_queda(&pids, &huerfano);

        assert_eq!(desenlace, DesenlaceDeOrden::Cortada("árbol entero".into()));
        assert_eq!(anotados.len(), esperados, "{anotados:?}");
        assert!(vivos.is_empty(), "vivos tras cortar: {vivos:?}");
        assert!(!huerfano_vivo, "el huérfano sigue vivo tras cortar");
    }

    /// Si no se puede esperar al hijo, no se devuelve el error dejándolo vivo: se corta y se
    /// recoge.
    #[test]
    fn si_no_se_puede_esperar_al_hijo_se_corta_y_se_recoge() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut hijo = Command::new(&orden[0])
            .args(&orden[1..])
            .current_dir(carpeta.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut contencion = ContencionDePrueba::default();
        // Un lector que tarda un poco en terminar, como el de una tubería que se está cerrando:
        // al volver, cerrar_sin_terminar tiene que haberlo esperado. Sin esta parte, soltar los
        // lectores sin esperarlos pasaría la suite.
        let leido = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marca = std::sync::Arc::clone(&leido);
        let lector: Lector = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            marca.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(leido_entero(Vec::new()))
        });

        let desenlace = cerrar_sin_terminar(
            Interrupcion::Fallo("sin respuesta".into()),
            &mut hijo,
            &mut contencion,
            [Some(lector), None],
        );
        let lector_recogido = leido.load(std::sync::atomic::Ordering::SeqCst);
        let sigue_vivo = matches!(hijo.try_wait(), Ok(None));
        if sigue_vivo {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }

        assert_eq!(
            desenlace,
            DesenlaceDeOrden::NoSePudoEsperar("sin respuesta".into())
        );
        assert_eq!(contencion.cortes, 1);
        assert!(!sigue_vivo, "el hijo quedó vivo");
        assert!(lector_recogido, "volvió sin esperar al lector");
    }

    #[test]
    fn la_espera_que_falla_lo_dice_con_su_motivo() {
        let mut contencion = ContencionDePrueba::default();

        let fin = esperar(
            || Err(std::io::Error::other("sin respuesta")),
            None,
            &mut contencion,
        );

        assert!(
            matches!(&fin, FinDeLaEspera::SinTerminar(Interrupcion::Fallo(m)) if m == "sin respuesta"),
            "{fin:?}"
        );
    }

    /// Un lector que termina se recoge; uno que sigue bloqueado (un nieto que sostiene la tubería)
    /// se deja al pasar el plazo, sin colgar a quien espera. El que termina ya ha terminado al
    /// empezar a esperar: con la máquina cargada, un hilo recién lanzado puede tardar más que el
    /// plazo en correr, y entonces la prueba lo contaba como abandonado (4 de 50 pasadas en
    /// Windows a 64 hilos).
    #[test]
    fn los_lectores_se_recogen_con_plazo_y_sin_colgarse() {
        let terminado: Lector = std::thread::spawn(|| Ok(leido_entero(Vec::new())));
        let limite = Instant::now() + Duration::from_secs(30);
        while !terminado.is_finished() {
            assert!(Instant::now() < limite, "el lector que termina no terminó");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (suelta, espera) = std::sync::mpsc::channel::<()>();
        let bloqueado: Lector = std::thread::spawn(move || {
            let _ = espera.recv();
            Ok(leido_entero(Vec::new()))
        });
        let plazo = Duration::from_millis(300);
        let inicio = Instant::now();

        let abandonados = recoger_con_plazo([Some(terminado), Some(bloqueado)], plazo);
        let tardo = inicio.elapsed();
        drop(suelta);

        assert_eq!(abandonados, 1);
        assert!(tardo >= plazo, "no esperó el plazo: {tardo:?}");
        assert!(tardo < Duration::from_secs(5), "se colgó: {tardo:?}");
    }

    /// Las dos salidas se recogen si sus lectores terminan en el plazo; si uno sigue retenido, es
    /// un error que lo dice, sin esperar más del plazo.
    #[test]
    fn las_dos_salidas_se_recogen_en_el_plazo_o_se_dice_que_quedaron_retenidas() {
        let salida: Lector = std::thread::spawn(|| Ok(leido_entero(b"hola".to_vec())));
        let errores: Lector = std::thread::spawn(|| Ok(leido_entero(b"mal".to_vec())));
        let leidas = recoger_las_dos(Some(salida), Some(errores), Duration::from_secs(5));
        assert_eq!(leidas, Ok(("hola".to_string(), "mal".to_string())));

        let (suelta, espera) = std::sync::mpsc::channel::<()>();
        let retenido: Lector = std::thread::spawn(move || {
            let _ = espera.recv();
            Ok(leido_entero(Vec::new()))
        });
        let inicio = Instant::now();
        let leidas = recoger_las_dos(Some(retenido), None, Duration::from_millis(300));
        let tardo = inicio.elapsed();
        drop(suelta);
        assert_eq!(leidas, Err(mensaje_salida_retenida()));
        assert!(tardo < Duration::from_secs(5), "{tardo:?}");
    }

    #[test]
    fn lo_que_queda_no_pasa_de_cero_y_sin_limite_no_tiene_fin() {
        assert_eq!(lo_que_queda(None), Duration::MAX);
        assert_eq!(lo_que_queda(Some(Instant::now())), Duration::ZERO);
        let dentro_de_un_rato = Instant::now() + Duration::from_secs(60);
        assert!(lo_que_queda(Some(dentro_de_un_rato)) > Duration::from_secs(50));
    }

    #[test]
    fn sin_lectores_pendientes_no_se_espera_el_plazo() {
        let terminado: Lector = std::thread::spawn(|| Ok(leido_entero(Vec::new())));
        let inicio = Instant::now();

        let abandonados = recoger_con_plazo([Some(terminado), None], Duration::from_secs(30));

        assert_eq!(abandonados, 0);
        assert!(inicio.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn un_programa_que_no_existe_no_se_lanza() {
        let carpeta = tempfile::tempdir().unwrap();

        let desenlace = ejecutar_con_tope(
            "programa-que-no-existe-en-ninguna-parte",
            &[],
            carpeta.path(),
            Duration::from_secs(5),
        );

        assert!(matches!(desenlace, DesenlaceDeOrden::NoSeLanzo(_)));
    }

    /// De una salida mayor que el tope se guardan solo los últimos bytes, y se cuenta lo
    /// descartado; lo guardado no pasa nunca del doble del tope más un trozo.
    #[test]
    fn de_una_salida_mayor_que_el_tope_se_guardan_los_ultimos_bytes() {
        let entrada: Vec<u8> = (0..1_000_000u32).map(|i| b'a' + (i % 26) as u8).collect();
        let leido = leer_con_tope(std::io::Cursor::new(&entrada), 1000).unwrap();
        assert_eq!(leido.bytes, entrada[entrada.len() - 1000..]);
        assert_eq!(leido.descartados, 999_000);
        let entera = leer_con_tope(std::io::Cursor::new(&entrada[..500]), 1000).unwrap();
        assert_eq!(entera.bytes, entrada[..500]);
        assert_eq!(entera.descartados, 0);
        // Entre el tope y su doble, lo de más se quita al terminar de leer.
        let poco_mas = leer_con_tope(std::io::Cursor::new(&entrada[..1500]), 1000).unwrap();
        assert_eq!(poco_mas.bytes, entrada[500..1500]);
        assert_eq!(poco_mas.descartados, 500);
        let texto = texto_de(&leido);
        assert!(texto.starts_with("[Programator:"), "{texto}");
        assert!(texto.contains("999000"), "{texto}");
        assert_eq!(texto_de(&entera).len(), 500);
    }

    /// Con la salida en tuberías que nadie lee, una orden que escribe más de lo que cabe en la
    /// tubería se bloquea y acaba cortada por tiempo aunque no tenga nada malo.
    #[test]
    fn una_orden_que_escribe_mucho_no_se_queda_bloqueada() {
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("grande.txt");
        let linea = "0123456789".repeat(10);
        let contenido = format!("{linea}\n").repeat(10_000);
        std::fs::write(&fichero, &contenido).unwrap();
        let ruta = fichero.display().to_string();
        let orden: Vec<String> = volcar_fichero()
            .into_iter()
            .map(|a| a.replace("{fichero}", &ruta))
            .collect();

        let desenlace = ejecutar(&orden, carpeta.path(), Duration::from_secs(20));

        match desenlace {
            DesenlaceDeOrden::Terminada { exito, salida, .. } => {
                assert!(exito);
                assert!(salida.len() >= contenido.len());
            }
            otro => panic!("{otro:?}"),
        }
    }
}
