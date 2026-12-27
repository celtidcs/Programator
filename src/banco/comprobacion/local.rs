//! La carpeta local: las pruebas ocultas en `<carpeta de la tanda>/comprobacion/`, en este equipo,
//! por las reglas de `[comprobacion_local]`.
//!
//! Al empezar, y antes de ejecutar nada:
//!
//! 1. se crea `comprobacion/`, el lanzador la prepara (en Windows, con su AppContainer y la marca
//!    de integridad baja, para que el código aislado pueda escribir dentro), y se crean su carpeta de cachés y el fichero de
//!    funciones de bash que da a cada programa el nombre que usan las fichas; después, en
//!    Windows, `comprobacion/` y sus dos carpetas de cachés pasan a la etiqueta media, solo ellas,
//!    para que el código no las borre ni las renombre, y cada carpeta de una entrega y de sus
//!    cachés lleva la baja ([`super::proteccion`]);
//! 2. el intérprete tiene que ser un bash que ejecute aquí: el de WSL se rechaza;
//! 3. se toma la foto de las carpetas vigiladas.
//!
//! Si en este equipo falta una capa del aislamiento (el envoltorio, el contenedor de Windows, la
//! cuota de procesos...), de fábrica la tanda sigue con las que hay y cada carencia se avisa una
//! vez por sesión ([`crate::aislamiento::avisos`]); con `exigir_aislamiento_completo = true`, no
//! empieza y dice qué falta.
//!
//! No se pide autorización: ejecutar en este equipo es para lo que nació Programator. Lo que lo decide es `[comprobacion_local]` en `banco.toml`.
//!
//! Por cada entrega, se copia y se ejecuta cada orden de la ficha dentro de su copia, con las
//! variables que llevan las cachés a la carpeta de la tanda. Al terminar, **siempre**, también si
//! algo falló por el camino, se toma la segunda foto y se borra `comprobacion/`: lo garantiza el
//! `Drop`. Fuera de la carpeta de la tanda no se borra nada.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::cuota_de_procesos::{self, CuotaDeProcesos, RepartoDeLaCuota};
use super::lanzador::LanzadorConEntorno;
pub use super::nombres_de_fabrica::NOMBRES_ALTERNATIVOS_DE_FABRICA;
use super::nombres_de_fabrica::{self, LoQueHay};
use super::proteccion::{proteger, Proteccion};
use super::red::sin_los_programas_del_sistema;
use super::tope_de_disco::TopeDeDisco;
use super::trampa::Trampa;
use super::{
    recortar, salida_con_testigo, salida_de, LugarDeEjecucion, Observado, Salida,
    VARIABLE_DEL_TESTIGO,
};
use crate::aislamiento::avisos::AvisosDeLaSesion;
use crate::aislamiento::{Carencia, RutaSaltada};
use crate::aislamiento_linux::procesos::{
    espacio_de_usuarios_propio, CuotaDelCodigo, EspaciosDeFuera, ReglasDeProcesos, TopesDelGrupo,
};
use crate::aislamiento_linux::solo_lectura::{las_que_se_montan, Escribibles};
use crate::aislamiento_linux::tapas::{
    opciones_de_bwrap, plan_del_disco, tapadas_por_el_envoltorio, MARCADOR_TAPAS_DE_BWRAP,
};
use crate::aislamiento_linux::ReglasDeFicheros;
use crate::argumentos::{
    prefijo_del_ayudante, OPCION_CARPETA_DE_LA_ORDEN, OPCION_ESCRIBIR, OPCION_LEER_DE_UN_ANTEPASADO,
};
use crate::banco::config::{
    Aislamiento, ComprobacionLocal, MARCADOR_CACHE, MARCADOR_CACHE_DE_PREPARAR,
    MARCADOR_MEMORIA_DEL_GRUPO, MARCADOR_PROXY, MARCADOR_TAREAS_DEL_GRUPO, MARCADOR_VACIO,
};
use crate::banco::ficha::Herramienta;
use crate::banco::mensajes;
use crate::banco::rastro::{
    carpetas_vigiladas, diferencia, expandir, tomar_foto, CarpetaVigilada, Foto, Rastro,
};
use crate::error::{Error, Resultado};
use crate::ficheros::{
    borrar_si_existe, carpeta_nueva, copiar_arbol, crear_carpeta, reponer, reponer_arbol,
};
use crate::orden_acotada::{es_la_misma_variable, solo_las_permitidas, DesenlaceDeOrden};
use crate::plataforma::sin_prefijo_extendido;
use crate::terminal::Terminal;

/// La carpeta de la comprobación dentro de la de la tanda.
pub const CARPETA_DE_COMPROBACION: &str = "comprobacion";
/// La de las cachés y los temporales del código del modelo, dentro de la de la comprobación, con
/// una carpeta nueva para cada entrega. Empieza por punto para que no se confunda con la copia de
/// una entrega. El código la puede escribir.
const CARPETA_DE_CACHES: &str = ".cache";
/// La de las cachés de `[preparar]`, al lado, también con una carpeta nueva para cada entrega. El
/// código del modelo no la puede escribir.
const CARPETA_DE_CACHES_DE_PREPARAR: &str = ".preparar";
/// La carpeta, dentro de cada una de esas dos, de las órdenes que no son de una entrega: las que
/// miran las herramientas y el intérprete antes de empezar. Con punto, no es el nombre de ninguna.
const CACHES_DE_LA_BASE: &str = ".base";
/// El fichero de funciones que bash lee antes de cada orden, dentro de la de cachés.
const FICHERO_DE_FUNCIONES: &str = "nombres.sh";
/// La variable con que bash lee un fichero antes de cada orden no interactiva.
const VARIABLE_BASH_ENV: &str = "BASH_ENV";
/// La orden que pregunta al intérprete en qué sistema cree estar.
const ORDEN_DEL_SISTEMA: &str = "echo \"$OSTYPE\"";
/// Lo que responde `$OSTYPE` en un bash de Linux, también en el de WSL.
const PREFIJO_OSTYPE_DE_LINUX: &str = "linux";
/// Cómo llama Rust a Windows en `std::env::consts::OS`.
const SISTEMA_WINDOWS: &str = "windows";
/// Lo que se ejecuta dentro del envoltorio para ver si funciona: el programa de coreutils que sale
/// con 0 sin hacer nada.
const ORDEN_QUE_NO_HACE_NADA: &str = "true";
/// Para preguntar al intérprete basta muy poco: el bash de Git contesta en 50-85 ms en el equipo
/// de desarrollo. Treinta segundos cubren un primer arranque lento o un
/// antivirus que lo inspeccione; si tarda más, algo va mal. Es un tope de seguridad, no un
/// ajuste: por eso no está en el TOML.
const TIEMPO_MAXIMO_PREGUNTA_AL_INTERPRETE: Duration = Duration::from_secs(30);

/// Cómo acaba el texto de un error de Windows `ERROR_NETWORK_ACCESS_DENIED` («65 (0x41) Network
/// access is denied.»,
/// <https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes--0-499->) en la forma
/// en que Rust escribe un error del sistema («… (os error 65)»). Es lo que dio el ayudante al
/// lanzar el bash del banco desde una carpeta compartida por SMB en una máquina Windows 11 de
/// pruebas (19/12/2026).
const ACCESO_A_LA_RED_DENEGADO: &str = "(os error 65)";

/// Qué se hace con una carpeta del banco que no se deja proteger ([`proteger`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SinSuProteccion {
    /// Con integridad baja, la entrega sale «no evaluada»: el código escribe en ella y sin su
    /// etiqueta baja no podría.
    NoSeEvalua,
    /// Se avisa una vez por tanda y se sigue.
    SeAvisaYSigue,
}

impl SinSuProteccion {
    /// Lo que toca a una carpeta protegida como `proteccion`: si el código escribe en ella, no se
    /// evalúa sin la protección.
    fn segun(proteccion: Proteccion) -> Self {
        if proteccion.la_escribe_el_codigo() {
            Self::NoSeEvalua
        } else {
            Self::SeAvisaYSigue
        }
    }
}

/// Si el intérprete no arrancó porque la carpeta de la comprobación (`raiz`) está en una unidad de
/// red: su ruta es UNC (`\\servidor\recurso`) o el fallo (`detalle`) es el acceso a la red
/// denegado de Windows, como con una letra de unidad que apunta a un recurso compartido.
fn en_una_unidad_de_red(raiz: &Path, detalle: &str) -> bool {
    use std::path::{Component, Prefix};
    let es_unc = matches!(
        raiz.components().next(),
        Some(Component::Prefix(prefijo))
            if matches!(prefijo.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    );
    es_unc || detalle.contains(ACCESO_A_LA_RED_DENEGADO)
}

/// Lo que se dice cuando el intérprete (`interprete`) no respondió con `detalle`, lanzado en la
/// carpeta de la comprobación `raiz`, en el sistema `sistema` (`std::env::consts::OS`): si es
/// porque está en una unidad de red, eso; si no, que falta o no funciona el intérprete.
fn por_que_no_responde(raiz: &Path, interprete: &str, detalle: &str, sistema: &str) -> String {
    if en_una_unidad_de_red(raiz, detalle) {
        mensajes::mensaje_tanda_en_una_unidad_de_red(raiz, detalle)
    } else {
        mensajes::mensaje_interprete_no_responde(interprete, detalle, sistema)
    }
}

/// ¿Ejecuta este bash en el sistema donde corre Programator? En Windows, `$OSTYPE` es `msys` o
/// `cygwin` con Git for Windows y `linux-gnu` con WSL, que ejecutaría en otro sistema de ficheros
/// y con otras herramientas. Una respuesta vacía es que el intérprete no es bash.
pub fn es_un_bash_valido(ostype: &str, sistema: &str) -> bool {
    let ostype = ostype.trim();
    !ostype.is_empty()
        && !(sistema == SISTEMA_WINDOWS && ostype.starts_with(PREFIJO_OSTYPE_DE_LINUX))
}

/// Por qué no empieza la tanda en Windows exigiendo el aislamiento completo, si las fichas van con
/// el bash de Git: no arranca dentro de un AppContainer, así que ninguna de sus órdenes se podría
/// lanzar. Se dice antes de empezar, y no como un intérprete que no responde.
fn negativa_del_bash_exigiendo(config: &ComprobacionLocal, sistema: &str) -> Option<String> {
    let es_el_de_git = config
        .interprete_efectivo()
        .first()
        .and_then(|bash| super::copia_del_interprete::raiz_de_git(Path::new(bash)))
        .is_some();
    (sistema == SISTEMA_WINDOWS
        && config.aislamiento != Aislamiento::Ninguno
        && config.exigencia().es_completa()
        && es_el_de_git)
        .then(mensajes::mensaje_banco_de_windows_exigiendo)
}

/// El fichero de bash con una función por nombre: `python3() { python "$@"; }`. Para cada nombre
/// de [`NOMBRES_ALTERNATIVOS_DE_FABRICA`] que no esté en `nombres`, las funciones salen de lo que
/// hay con cada uno en esta máquina (`lo_que_hay`, que no ejecuta nada):
/// [`nombres_de_fabrica::funciones_de_fabrica`].
pub fn fichero_de_funciones(
    nombres: &BTreeMap<String, String>,
    lo_que_hay: &dyn Fn(&str) -> LoQueHay,
) -> String {
    let de_fabrica = NOMBRES_ALTERNATIVOS_DE_FABRICA
        .iter()
        .filter(|(en_la_ficha, _)| !nombres.contains_key(*en_la_ficha))
        .map(|(en_la_ficha, aqui)| {
            nombres_de_fabrica::funciones_de_fabrica(
                en_la_ficha,
                aqui,
                &lo_que_hay(en_la_ficha),
                &lo_que_hay(aqui),
            )
        });
    nombres
        .iter()
        .map(|(en_la_ficha, aqui)| format!("{en_la_ficha}() {{ {aqui} \"$@\"; }}\n"))
        .chain(de_fabrica)
        .collect()
}

/// Lo que hay con cada nombre en las carpetas del PATH de las órdenes, `path`, mirado en el disco.
fn lo_que_hay_en(path: Option<&str>) -> impl Fn(&str) -> LoQueHay {
    let carpetas: Vec<PathBuf> = path
        .map(|path| std::env::split_paths(path).collect())
        .unwrap_or_default();
    move |nombre: &str| {
        nombres_de_fabrica::lo_que_hay(
            nombre,
            &carpetas,
            cfg!(windows),
            &crate::plataforma::alias_de_la_tienda::existe_un_programa,
        )
    }
}

/// La orden de la ficha precedida de la carga del fichero de nombres. No basta con `BASH_ENV`: el
/// bash 5.3 de Git for Windows lo ignoró en una máquina Windows de pruebas (12/11/2026), probablemente por ir en
/// modo privilegiado, y python3 y lua5.4 salieron como ausentes. `BASH_ENV` se queda para los bash
/// que lance la propia orden.
fn con_los_nombres(fichero: &str, orden: &str) -> String {
    let entre_comillas = fichero.replace('\'', r"'\''");
    format!(". '{entre_comillas}'\n{orden}")
}

/// Las dos carpetas de cachés de las órdenes de una entrega.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caches {
    /// La del código del modelo, que la puede escribir: `{cache}` en sus variables.
    pub del_codigo: PathBuf,
    /// La de `[preparar]`: `{cache}` en sus variables y `{cache_de_preparar}` en las de los dos.
    pub de_preparar: PathBuf,
}

impl Caches {
    /// Una sola carpeta para las dos clases de órdenes, como en la preparación de propuestas del
    /// arnés, que lanza todas las que van sin aislar antes que ninguna del código y borra la
    /// carpeta al terminar.
    pub fn una(cache: &Path) -> Self {
        Self {
            del_codigo: cache.to_path_buf(),
            de_preparar: cache.to_path_buf(),
        }
    }
}

/// Las variables de entorno de las dos clases de órdenes, ya compuestas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entornos {
    /// Las de las órdenes que ejecutan código, sin red.
    pub del_codigo: Vec<(String, String)>,
    /// Las de las que preparan y descargan, con red.
    pub para_preparar: Vec<(String, String)>,
}

/// El entorno completo de cada clase de orden: las variables de `sistema` que permite la
/// configuración (`variables_heredadas`, y para preparar además `variables_heredadas_para_preparar`)
/// y, encima, las de la configuración con `{cache}` sustituido por `cache`, `{proxy}` por el puerto
/// de la trampa y las `{VARIABLE}` del sistema por las de `sistema`. Las usan el banco y la
/// preparación de propuestas del arnés, que así aíslan igual.
///
/// Es todo lo que recibe una orden aislada: no hereda nada más de Programator
/// (`lanzador::LanzadorConEntorno`), así que ningún secreto de la sesión llega al código del
/// modelo.
pub fn entornos(
    config: &ComprobacionLocal,
    cache: &Path,
    puerto_de_la_trampa: u16,
    sistema: &BTreeMap<String, String>,
) -> Entornos {
    entornos_con(config, &Caches::una(cache), puerto_de_la_trampa, sistema)
}

/// Lo de [`entornos`], con las dos carpetas de `caches`: en las órdenes del código, `{cache}` es
/// la suya y `{cache_de_preparar}`, la de `[preparar]`; en las de `[preparar]`, las dos son la de
/// `[preparar]`. Así nada de lo que lanza `[preparar]` sin aislar está donde escribe el código.
pub fn entornos_con(
    config: &ComprobacionLocal,
    caches: &Caches,
    puerto_de_la_trampa: u16,
    sistema: &BTreeMap<String, String>,
) -> Entornos {
    let de_preparar = con_barras(&caches.de_preparar);
    let del_codigo = (con_barras(&caches.del_codigo), de_preparar.clone());
    let para_preparar = (de_preparar.clone(), de_preparar);
    let componer = |permitidas: &[String], variables, carpetas: &(String, String)| {
        let propias = con_las_del_sistema(
            variables_sustituidas(variables, carpetas, puerto_de_la_trampa),
            sistema,
        );
        // Las heredadas que la tanda no cambia, y después las de la tanda: cada variable, una vez.
        let mut entorno: Vec<(String, String)> = solo_las_permitidas(
            sistema
                .iter()
                .map(|(nombre, valor)| (nombre.clone(), valor.clone())),
            permitidas,
        )
        .into_iter()
        .filter(|(nombre, _)| {
            !propias
                .iter()
                .any(|(propia, _)| es_la_misma_variable(std::ffi::OsStr::new(nombre), propia))
        })
        .collect();
        entorno.extend(propias);
        entorno
    };
    let para_preparar_heredadas: Vec<String> = config
        .variables_heredadas
        .iter()
        .chain(&config.variables_heredadas_para_preparar)
        .cloned()
        .collect();
    Entornos {
        del_codigo: componer(
            &config.variables_heredadas,
            config.variables_efectivas(),
            &del_codigo,
        ),
        para_preparar: componer(
            &para_preparar_heredadas,
            config.variables_para_preparar(),
            &para_preparar,
        ),
    }
}

/// Crea la carpeta de cachés `cache` y las que nombran las variables de `config` dentro de ella
/// (`TMPDIR` y demás): si faltan, las herramientas que las usan fallan sin decir por qué.
pub fn crear_las_caches(config: &ComprobacionLocal, cache: &Path) -> Resultado<()> {
    crear_las_caches_de(config, &Caches::una(cache))
}

/// Lo de [`crear_las_caches`] con las dos carpetas de `caches`: las de las variables del código
/// y las de las de `[preparar]`.
pub fn crear_las_caches_de(config: &ComprobacionLocal, caches: &Caches) -> Resultado<()> {
    crear_carpeta(&caches.del_codigo)?;
    crear_carpeta(&caches.de_preparar)?;
    let de_preparar = con_barras(&caches.de_preparar);
    let del_codigo = con_barras(&caches.del_codigo);
    let lugares = [
        (config.variables_efectivas(), del_codigo.as_str()),
        (config.variables_para_preparar(), de_preparar.as_str()),
    ];
    for (variables, cache) in &lugares {
        for valor in variables.values() {
            if valor.contains(MARCADOR_CACHE) || valor.contains(MARCADOR_CACHE_DE_PREPARAR) {
                let carpeta = valor
                    .replace(MARCADOR_CACHE_DE_PREPARAR, &de_preparar)
                    .replace(MARCADOR_CACHE, cache);
                crear_carpeta(Path::new(&carpeta))?;
            }
        }
    }
    Ok(())
}

/// Prueba que el envoltorio `prefijo` funciona aquí, con una orden que no hace nada dentro. Sin
/// envoltorio no hay nada que probar. Si falla, devuelve por qué, ya recortado: en Ubuntu 24.04 y
/// posteriores, AppArmor no deja crear espacios de nombres a los usuarios normales.
pub fn probar_el_envoltorio(
    prefijo: &[String],
    lanzador: &mut dyn LanzadorConEntorno,
    directorio: &Path,
    entorno: &[(String, String)],
) -> Result<(), String> {
    if prefijo.is_empty() {
        return Ok(());
    }
    let mut argumentos = prefijo.to_vec();
    argumentos.push(ORDEN_QUE_NO_HACE_NADA.into());
    match lanzador.lanzar(
        &argumentos,
        directorio,
        entorno,
        TIEMPO_MAXIMO_PREGUNTA_AL_INTERPRETE,
    ) {
        DesenlaceDeOrden::Terminada { exito: true, .. } => Ok(()),
        otro => Err(recortar(&mensajes::motivo_del_desenlace(&otro))),
    }
}

/// Lo que va delante de cada orden para aislarla, a falta de saber en qué carpeta se lanza.
///
/// Invariante: si el envoltorio lleva [`MARCADOR_TAPAS_DE_BWRAP`], las carpetas las tapa bwrap y
/// el ayudante no tapa ninguna: solo comprueba, por su dispositivo, que bwrap las tapó;
/// `tapas_de_bwrap` guarda entonces las reglas con que se tapan, y
/// el marcador se cambia en cada orden por las opciones de bwrap, que dependen de su carpeta. Si
/// hay ayudante (`con_ayudante`), `argumentos` acaba en su separador, y delante se le dice en cada
/// orden su carpeta y los ficheros `antepasados` que puede leer en las carpetas que la contienen.
/// `carencias` son las capas del aislamiento que faltan con este prefijo y con las que el código se
/// ejecuta igualmente.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrefijoDeAislamiento {
    argumentos: Vec<String>,
    tapas_de_bwrap: Option<ReglasDeFicheros>,
    con_ayudante: bool,
    antepasados: Vec<String>,
    carencias: Vec<Carencia>,
    /// Las carpetas de los sockets que el ayudante dijo que quedaban sin tapar al probarlo.
    sockets_sin_tapar: Vec<String>,
}

impl PrefijoDeAislamiento {
    /// Las capas que faltan con este prefijo, sin repetir.
    pub fn carencias(&self) -> &[Carencia] {
        &self.carencias
    }

    /// Las carpetas de los sockets que quedaban sin tapar al probarlo, para el aviso.
    pub fn sockets_sin_tapar(&self) -> &[String] {
        &self.sockets_sin_tapar
    }

    /// El mismo, con `carencias` también entre las que faltan.
    fn con_las_carencias(mut self, carencias: impl IntoIterator<Item = Carencia>) -> Self {
        for carencia in carencias {
            if !self.carencias.contains(&carencia) {
                self.carencias.push(carencia);
            }
        }
        self
    }

    /// Los argumentos que van delante de una orden que se lanza en `carpeta`. Con bwrap, el
    /// marcador pasa a ser el espacio de procesos propio con su `/proc`, los `--tmpfs` de las
    /// carpetas tapadas, con su tamaño, y los `--bind` de lo que la orden necesita de dentro de
    /// ellas, `carpeta` incluida; mira el disco para saber qué existe. Con ayudante, se le dicen
    /// la carpeta y los ficheros `antepasados` que existen en las que la contienen, para leerlos.
    pub fn para(&self, carpeta: &Path) -> Vec<String> {
        let mut argumentos = self.con_las_tapas_de_bwrap(carpeta);
        if self.con_ayudante {
            let separador = argumentos.len().saturating_sub(1);
            let de_los_antepasados =
                crate::aislamiento::antepasados::ficheros(carpeta, &self.antepasados)
                    .into_iter()
                    .flat_map(|fichero| {
                        [
                            OPCION_LEER_DE_UN_ANTEPASADO.to_string(),
                            fichero.display().to_string(),
                        ]
                    });
            argumentos.splice(
                separador..separador,
                [
                    OPCION_CARPETA_DE_LA_ORDEN.to_string(),
                    carpeta.display().to_string(),
                ]
                .into_iter()
                .chain(de_los_antepasados),
            );
        }
        argumentos
    }

    /// Los argumentos de [`Self::para`], con la carpeta de cachés `propia` para escribir en lugar
    /// de la `comun` con que se hizo el prefijo: el código de una entrega escribe en sus cachés y
    /// no en las de las demás, ni borra ni renombra nada de la común.
    pub fn para_con_su_cache(
        &self,
        carpeta: &Path,
        (comun, propia): (&Path, &Path),
    ) -> Vec<String> {
        let con_la_suya = Self {
            argumentos: con_la_escritura_cambiada(&self.argumentos, comun, propia),
            tapas_de_bwrap: self
                .tapas_de_bwrap
                .clone()
                .map(|reglas| reglas.con_la_escritura_cambiada(comun, propia)),
            ..self.clone()
        };
        con_la_suya.para(carpeta)
    }

    /// Los argumentos con el marcador de bwrap cambiado por sus opciones para `carpeta`.
    fn con_las_tapas_de_bwrap(&self, carpeta: &Path) -> Vec<String> {
        let Some(reglas) = &self.tapas_de_bwrap else {
            return self.argumentos.clone();
        };
        let reglas = reglas.clone().con_escritura_en(carpeta.to_path_buf());
        let opciones = opciones_de_bwrap(
            &plan_del_disco(&reglas),
            reglas.tamano_de_las_tapadas(),
            &las_que_se_montan(&Escribibles::del_disco(reglas.escritura(), &[]).escritura),
        );
        self.argumentos
            .iter()
            .flat_map(|argumento| {
                if argumento == MARCADOR_TAPAS_DE_BWRAP {
                    opciones.clone()
                } else {
                    vec![argumento.clone()]
                }
            })
            .collect()
    }
}

/// `argumentos` con la carpeta `a` después de cada opción de escribir que diga `de`.
fn con_la_escritura_cambiada(argumentos: &[String], de: &Path, a: &Path) -> Vec<String> {
    let de = de.display().to_string();
    let mut cambiados = argumentos.to_vec();
    for indice in 1..cambiados.len() {
        if cambiados[indice - 1] == OPCION_ESCRIBIR && cambiados[indice] == de {
            cambiados[indice] = a.display().to_string();
        }
    }
    cambiados
}

/// Si `ruta` es una carpeta de verdad, sin seguir enlaces: un enlace o una unión en su sitio no lo
/// es.
fn es_una_carpeta(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok_and(|datos| datos.is_dir())
}

/// Lo que va delante de cada orden para aislarla. Con `espacio_de_nombres` (Linux), el envoltorio,
/// que quita la red y da a la orden su propio espacio de procesos, y detrás el ayudante
/// (`ayudante_aislado`), que tapa las carpetas de los sockets del equipo, comprueba que la orden no
/// está en el espacio de procesos de Programator, le pone los topes de [`reglas_de_procesos`] y la aísla de
/// los ficheros con las [`reglas_del_codigo`] antes de lanzarla. Si el envoltorio lleva [`MARCADOR_TAPAS_DE_BWRAP`], las tapa bwrap en lugar del
/// ayudante. Nada con los demás: la integridad baja de Windows no va por argumentos, sino por el
/// lanzador.
///
/// Con `espacio_de_nombres` y un `grupo_de_control`, delante de todo va el grupo de control que pone
/// los topes de todos los procesos juntos ([`argumentos_del_grupo`]), y el ayudante comprueba que
/// la orden está en él. Si en este equipo no funciona, [`prefijo_probado`] prueba
/// [`prefijo_de_aislamiento_sin_grupo`]. Sin grupo, el ayudante se pone él mismo la misma parte de
/// los procesos de tu usuario ([`cuota_del_codigo`]). Si no queda bastante, con
/// `exigir_aislamiento_completo` la orden no se lanza; de fábrica, va con lo que quepa
/// ([`Carencia::CuotaEscasa`]). Si no se puede medir la cuota, de fábrica va sin ajustar a ella
/// ([`Carencia::SinTopeDeTareas`]).
///
/// `lanzador` dice qué Programator hace de ayudante, `cache` es la carpeta de cachés y temporales
/// de las órdenes y `sistema`, las variables de este proceso.
pub fn prefijo_de_aislamiento(
    config: &ComprobacionLocal,
    lanzador: &dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
) -> Resultado<PrefijoDeAislamiento> {
    if config.aislamiento != Aislamiento::EspacioDeNombres {
        return Ok(PrefijoDeAislamiento::default());
    }
    if !lleva_grupo(config) {
        return prefijo_de_aislamiento_sin_grupo(config, lanzador, cache, sistema);
    }
    let (cuota, sin_medir) = cuota_medida(config)?;
    let cuota = cuota.unwrap_or(CuotaDeProcesos::SIN_TOPE);
    let topes = topes_del_grupo(config, cuota).map_err(Error::Aislamiento)?;
    let grupo = argumentos_del_grupo(config, sistema, topes);
    Ok(prefijo_con(
        config,
        lanzador,
        cache,
        sistema,
        (grupo, TopesDeTareas::DelGrupo(topes)),
    )?
    .con_las_carencias(sin_medir.into_iter().chain(escasez(config, cuota))))
}

/// La cuota de procesos de tu usuario, medida. Si no se pudo medir, con
/// `exigir_aislamiento_completo` es un error; de fábrica, `None` y la carencia.
fn cuota_medida(
    config: &ComprobacionLocal,
) -> Resultado<(Option<CuotaDeProcesos>, Option<Carencia>)> {
    lo_que_se_midio(config, cuota_de_procesos::medir())
}

/// Lo que se hace si no se pudo poner a `carpeta` su etiqueta de integridad (`fallo`): el aviso,
/// o, exigiendo el aislamiento completo, la negativa.
fn ante_una_carpeta_sin_proteger(
    carpeta: &Path,
    fallo: &Error,
    exigencia: crate::aislamiento::Exigencia,
) -> Resultado<String> {
    if exigencia.es_completa() {
        return Err(Error::Banco(
            crate::aislamiento::mensajes::con_la_exigencia(
                &mensajes::mensaje_carpeta_sin_proteger_exigiendo(carpeta, fallo),
                exigencia,
            ),
        ));
    }
    Ok(mensajes::mensaje_carpeta_sin_proteger(carpeta, fallo))
}

/// Lo que se hace con la `medida` de la cuota según la exigencia de `config`: la cuota, si se
/// midió; si no, el error exigiendo y, de fábrica, ninguna cuota y la carencia del tope de tareas.
fn lo_que_se_midio(
    config: &ComprobacionLocal,
    medida: Resultado<CuotaDeProcesos>,
) -> Resultado<(Option<CuotaDeProcesos>, Option<Carencia>)> {
    match medida {
        Ok(cuota) => Ok((Some(cuota), None)),
        Err(fallo) if config.exigencia().es_completa() => Err(fallo),
        Err(_) => Ok((None, Some(Carencia::SinTopeDeTareas))),
    }
}

/// [`Carencia::CuotaEscasa`] si de `cuota` no queda para el código lo que pide la configuración.
fn escasez(config: &ComprobacionLocal, cuota: CuotaDeProcesos) -> Option<Carencia> {
    cuota_de_procesos::tareas_para_el_codigo(
        config.hilos_maximos,
        cuota,
        RepartoDeLaCuota::de(config),
    )
    .err()
    .map(|_| Carencia::CuotaEscasa)
}

/// Las tareas del código con `cuota` ([`cuota_de_procesos::tareas_para_el_codigo`]). Si no queda
/// bastante, con `exigir_aislamiento_completo` el motivo por el que no se lanza; de fábrica, las que
/// quepan ([`cuota_de_procesos::tareas_que_caben`]).
fn tareas_del_codigo(config: &ComprobacionLocal, cuota: CuotaDeProcesos) -> Result<u64, String> {
    let reparto = RepartoDeLaCuota::de(config);
    match cuota_de_procesos::tareas_para_el_codigo(config.hilos_maximos, cuota, reparto) {
        Err(motivo) if config.exigencia().es_completa() => Err(
            crate::aislamiento::mensajes::con_la_exigencia(&motivo, config.exigencia()),
        ),
        Err(_) => Ok(cuota_de_procesos::tareas_que_caben(
            config.hilos_maximos,
            cuota,
            reparto,
        )),
        bastan => bastan,
    }
}

/// El de [`prefijo_de_aislamiento`] sin grupo de control, para donde el sistema no lo delega al
/// usuario: sin tope de memoria del conjunto, y con el de tareas que se pone el ayudante
/// ([`cuota_del_codigo`]).
pub fn prefijo_de_aislamiento_sin_grupo(
    config: &ComprobacionLocal,
    lanzador: &dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
) -> Resultado<PrefijoDeAislamiento> {
    if config.aislamiento != Aislamiento::EspacioDeNombres {
        return Ok(PrefijoDeAislamiento::default());
    }
    let (cuota, sin_medir) = cuota_medida(config)?;
    let del_codigo = cuota
        .map(|cuota| cuota_del_codigo(config, cuota, espacio_de_usuarios_propio()))
        .transpose()
        .map_err(Error::Aislamiento)?;
    Ok(prefijo_con(
        config,
        lanzador,
        cache,
        sistema,
        (Vec::new(), TopesDeTareas::SinGrupo(del_codigo)),
    )?
    .con_las_carencias(
        sin_medir
            .into_iter()
            .chain(cuota.and_then(|cuota| escasez(config, cuota))),
    ))
}

/// Quién pone el tope de tareas del código: el grupo de control, que el ayudante comprueba, o, sin
/// grupo, el propio ayudante, si se supo la cuota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopesDeTareas {
    DelGrupo(TopesDelGrupo),
    SinGrupo(Option<CuotaDelCodigo>),
}

/// La cuota de tareas que se pone el ayudante sin grupo de control: la misma parte de `cuota` que
/// sería el tope del grupo ([`cuota_de_procesos::tareas_para_el_codigo`]), lo que tu usuario tiene
/// en marcha y el espacio de usuarios de Programator, `espacio_de_usuarios`. Si no queda bastante,
/// con `exigir_aislamiento_completo` el motivo por el que la orden no se lanza; de fábrica, la que
/// quepa ([`tareas_del_codigo`]).
pub fn cuota_del_codigo(
    config: &ComprobacionLocal,
    cuota: CuotaDeProcesos,
    espacio_de_usuarios: Option<u64>,
) -> Result<CuotaDelCodigo, String> {
    Ok(CuotaDelCodigo {
        tareas_del_codigo: tareas_del_codigo(config, cuota)?,
        tareas_en_uso: cuota.en_uso,
        espacio_de_usuarios_de_fuera: espacio_de_usuarios,
    })
}

/// El prefijo con lo que va delante del envoltorio para el grupo de control (`grupo.0`) y quién pone
/// el tope de tareas (`grupo.1`).
fn prefijo_con(
    config: &ComprobacionLocal,
    lanzador: &dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
    grupo: (Vec<String>, TopesDeTareas),
) -> Resultado<PrefijoDeAislamiento> {
    let (delante, tareas) = grupo;
    let (topes, cuota) = match tareas {
        TopesDeTareas::DelGrupo(topes) => (Some(topes), None),
        TopesDeTareas::SinGrupo(cuota) => (None, cuota),
    };
    match config.aislamiento {
        Aislamiento::EspacioDeNombres => {
            let ayudante = lanzador.ejecutable_del_ayudante()?;
            let reglas = reglas_del_codigo(config, cache, sistema);
            let tapa_bwrap = config
                .envoltorio
                .iter()
                .any(|argumento| argumento == MARCADOR_TAPAS_DE_BWRAP);
            let (del_ayudante, tapas_de_bwrap) = if tapa_bwrap {
                let comprobar = tapadas_por_el_envoltorio(&reglas);
                (
                    reglas
                        .clone()
                        .con_tapadas(Vec::new())
                        .con_tapadas_por_el_envoltorio(comprobar)
                        .con_montajes_por_el_envoltorio(true),
                    Some(reglas),
                )
            } else {
                (reglas, None)
            };
            let mut argumentos = delante;
            argumentos.extend(config.envoltorio.iter().cloned());
            argumentos.extend(prefijo_del_ayudante(
                &ayudante.display().to_string(),
                &del_ayudante,
                &reglas_de_procesos(config, EspaciosDeFuera::de_este_proceso(), topes)
                    .con_cuota(cuota),
                config.exigencia(),
            ));
            Ok(PrefijoDeAislamiento {
                argumentos,
                tapas_de_bwrap,
                con_ayudante: true,
                antepasados: config.ficheros_de_los_antepasados.clone(),
                carencias: Vec::new(),
                sockets_sin_tapar: Vec::new(),
            })
        }
        Aislamiento::IntegridadBaja | Aislamiento::Ninguno => Ok(PrefijoDeAislamiento::default()),
    }
}

/// Lo que el código del modelo puede tocar en Linux: leer `lectura_del_codigo` y escribir
/// `escritura_del_codigo` y la carpeta de cachés `cache`, y las carpetas que se le tapan,
/// `carpetas_tapadas`, con las `{VARIABLE}` de `sistema` sustituidas. Una que cita una variable
/// que no existe se salta, y una que sale igual que otra anterior (como `{CARGO_HOME}/config.toml`
/// y `{HOME}/.cargo/config.toml` con `CARGO_HOME=~/.cargo`), también. El ayudante añade la carpeta
/// de trabajo de cada orden.
pub fn reglas_del_codigo(
    config: &ComprobacionLocal,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
) -> ReglasDeFicheros {
    let expandidas = |rutas: &[String]| -> Vec<PathBuf> {
        let mut vistas = Vec::new();
        for ruta in rutas.iter().filter_map(|ruta| expandir(ruta, sistema)) {
            let ruta = PathBuf::from(ruta);
            if !vistas.contains(&ruta) {
                vistas.push(ruta);
            }
        }
        vistas
    };
    let mut escritura = expandidas(&config.escritura_del_codigo);
    escritura.push(cache.to_path_buf());
    ReglasDeFicheros::nuevas(expandidas(&config.lectura_del_codigo), escritura)
        .con_tapadas(expandidas(&config.carpetas_tapadas))
        .con_sockets_unix_con_tapas(config.permitir_sockets_unix_con_tapas)
        .con_tamano_de_las_tapadas(Some(
            config
                .tamano_de_las_tapadas_mib
                .saturating_mul(BYTES_POR_MIB),
        ))
}

/// Los bytes de un MiB, para el tamaño de las tapadas, que la configuración da en MiB.
const BYTES_POR_MIB: u64 = 1024 * 1024;

/// Lo que el ayudante comprueba y limita en los procesos del código en Linux: que no corre en
/// `espacios_de_fuera`, los espacios de procesos e IPC de Programator, el tope de memoria de cada
/// proceso de la configuración y, si va en un grupo de control, que este lleva `grupo`.
pub fn reglas_de_procesos(
    config: &ComprobacionLocal,
    espacios_de_fuera: EspaciosDeFuera,
    grupo: Option<TopesDelGrupo>,
) -> ReglasDeProcesos {
    ReglasDeProcesos::nuevas(espacios_de_fuera, Some(config.memoria_maxima_mib), grupo)
        .con_fichero_maximo_mib(Some(config.disco_maximo_mib))
}

/// Los topes del grupo de control de la configuración: los de todos los procesos juntos. Las
/// tareas no pasan de la parte libre de la `cuota` de procesos de tu usuario que se deja al código
/// ([`cuota_de_procesos::tareas_para_el_codigo`]); si no queda bastante, con
/// `exigir_aislamiento_completo` el motivo por el que la orden no se lanza, y de fábrica, las que
/// quepan ([`tareas_del_codigo`]).
pub fn topes_del_grupo(
    config: &ComprobacionLocal,
    cuota: CuotaDeProcesos,
) -> Result<TopesDelGrupo, String> {
    Ok(TopesDelGrupo {
        tareas: tareas_del_codigo(config, cuota)?,
        memoria_mib: config.memoria_maxima_mib,
    })
}

/// Si la configuración pone el código en un grupo de control: con `espacio_de_nombres` y un
/// `grupo_de_control` que no está vacío.
fn lleva_grupo(config: &ComprobacionLocal) -> bool {
    config.aislamiento == Aislamiento::EspacioDeNombres && !config.grupo_de_control.is_empty()
}

/// El programa de coreutils que lanza otro con el entorno cambiado («env - run a program in a
/// modified environment», env(1), <https://man7.org/linux/man-pages/man1/env.1.html>).
const PROGRAMA_ENV: &str = "env";
/// La opción de `env` que quita una variable (de `-u, --unset=NAME`: «remove variable from the
/// environment», la misma página).
const QUITAR_VARIABLE: &str = "-u";
/// Las variables con que systemd-run encuentra el gestor de servicios del usuario: «If the
/// $DBUS_SESSION_BUS_ADDRESS environment variable is set […], it will be used as the address of
/// the user bus.», y sin ella falla si «the user session bus is not available because $XDG_RUNTIME_DIR
/// is not set» (sd_bus_default(3),
/// <https://www.freedesktop.org/software/systemd/man/latest/sd_bus_default.html>). Las órdenes
/// aisladas van con el entorno vacío salvo lo permitido, así que se le dan a systemd-run, y solo a
/// él: medido, sin ellas no conecta (17/12/2026).
const VARIABLES_DEL_GESTOR_DE_USUARIO: [&str; 2] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];
/// Lo que systemd pone en el entorno del `scope`, que no debe llegar a la orden: su identificador
/// de invocación (medido con systemd 259, 17/12/2026).
const VARIABLES_QUE_PONE_SYSTEMD: [&str; 1] = ["INVOCATION_ID"];

/// Lo que va delante del envoltorio para el grupo de control: `env` con las variables del gestor de
/// usuario que tenga `sistema`, `grupo_de_control` con sus marcadores cambiados por los topes y,
/// detrás, otro `env` que quita esas variables y la que pone systemd, para que no lleguen a la
/// orden. Vacío si no hay grupo: con `grupo_de_control` vacío o sin `espacio_de_nombres`.
pub fn argumentos_del_grupo(
    config: &ComprobacionLocal,
    sistema: &BTreeMap<String, String>,
    topes: TopesDelGrupo,
) -> Vec<String> {
    if !lleva_grupo(config) {
        return Vec::new();
    }
    let mut argumentos = vec![PROGRAMA_ENV.to_string()];
    argumentos.extend(VARIABLES_DEL_GESTOR_DE_USUARIO.iter().filter_map(|nombre| {
        sistema
            .get(*nombre)
            .map(|valor| format!("{nombre}={valor}"))
    }));
    argumentos.extend(config.grupo_de_control.iter().map(|argumento| {
        argumento
            .replace(MARCADOR_TAREAS_DEL_GRUPO, &topes.tareas.to_string())
            .replace(MARCADOR_MEMORIA_DEL_GRUPO, &topes.memoria_mib.to_string())
    }));
    argumentos.push(PROGRAMA_ENV.to_string());
    for nombre in VARIABLES_DEL_GESTOR_DE_USUARIO
        .iter()
        .chain(VARIABLES_QUE_PONE_SYSTEMD.iter())
    {
        argumentos.extend([QUITAR_VARIABLE.to_string(), nombre.to_string()]);
    }
    argumentos
}

/// El prefijo de aislamiento que funciona en este equipo, probado en `carpeta` con `entorno`, y si
/// va sin el grupo de control que pide la configuración, por qué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefijoProbado {
    pub prefijo: PrefijoDeAislamiento,
    /// Lo que dijo el grupo de control al probarlo, si no funcionó y la orden va sin él.
    pub sin_grupo: Option<String>,
}

/// Prueba el prefijo de aislamiento en `carpeta`: primero con el grupo de control, si la
/// configuración lo pide, y si no funciona, sin él. Devuelve el que funciona, con lo que el ayudante
/// dijo que le faltaba al probarlo, o, si ninguno, lo que dijo el último al probarlo
/// (`Ok(Err(detalle))`). Un error al componerlo (sin ejecutable del ayudante) es `Err`.
///
/// Si el grupo de control lanza la orden pero no le pone sus topes (el ayudante cuenta
/// [`Carencia::SinGrupoDeControl`]: el sistema no delega a tu usuario sus controladores), se prueba
/// también sin él, que pone el tope de tareas con el límite de procesos del núcleo
/// ([`prefijo_de_aislamiento_sin_grupo`]); si eso no funciona, se queda el del grupo.
///
/// Si el envoltorio no funciona en este equipo (Ubuntu 24.04 y posteriores no dejan crear espacios
/// de nombres a los usuarios normales con `unshare`), se prueba igual el de
/// `envoltorio_de_respaldo`, de fábrica el de bwrap, que sí suele funcionar ahí; también exigiendo,
/// porque con él no falta nada.
///
/// De fábrica, si tampoco funciona, prueba además sin envoltorio: con el grupo, si lo pide la
/// configuración, y sin nada más que el ayudante. La orden va entonces con la red del equipo
/// ([`Carencia::SinRedPropia`]). Con `exigir_aislamiento_completo`, no.
pub fn prefijo_probado(
    config: &ComprobacionLocal,
    lanzador: &mut dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
    carpeta: &Path,
    entorno: &[(String, String)],
) -> Resultado<Result<PrefijoProbado, String>> {
    let mut detalle = match prefijo_probado_con_su_envoltorio(
        config, lanzador, cache, sistema, carpeta, entorno,
    )? {
        Ok(probado) => return Ok(Ok(probado)),
        Err(detalle) => detalle,
    };
    let respaldo = &config.envoltorio_de_respaldo;
    if config.aislamiento == Aislamiento::EspacioDeNombres
        && !respaldo.is_empty()
        && *respaldo != config.envoltorio
    {
        let con_respaldo = ComprobacionLocal {
            envoltorio: respaldo.clone(),
            ..config.clone()
        };
        match prefijo_probado_con_su_envoltorio(
            &con_respaldo,
            lanzador,
            cache,
            sistema,
            carpeta,
            entorno,
        )? {
            Ok(probado) => return Ok(Ok(probado)),
            // Exigiendo, lo que dijo el de respaldo es a menudo lo que hay que cambiar, como una
            // lista de carpetas tapadas sin las de los sockets: se dicen los dos.
            Err(del_respaldo) => {
                detalle = mensajes::detalle_ni_con_el_de_respaldo(&detalle, &del_respaldo);
            }
        }
    }
    prefijo_probado_sin_envoltorio(config, lanzador, cache, sistema, carpeta, entorno, detalle)
}

/// Lo de [`prefijo_probado`] con el envoltorio de `config`: con el grupo de control y, si no
/// funciona, sin él. Si ninguno, lo que dijo el último al probarlo.
fn prefijo_probado_con_su_envoltorio(
    config: &ComprobacionLocal,
    lanzador: &mut dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
    carpeta: &Path,
    entorno: &[(String, String)],
) -> Resultado<Result<PrefijoProbado, String>> {
    let probar = |prefijo: PrefijoDeAislamiento, lanzador: &mut dyn LanzadorConEntorno| {
        probado_con_lo_que_falta(prefijo, lanzador, carpeta, entorno)
    };
    let con_grupo = prefijo_de_aislamiento(config, &*lanzador, cache, sistema)?;
    let mut detalle = match probar(con_grupo, lanzador) {
        Ok(prefijo) => {
            return con_topes_de_tareas(prefijo, config, lanzador, |config, lanzador| {
                probar(
                    prefijo_de_aislamiento_sin_grupo(config, &*lanzador, cache, sistema)?,
                    lanzador,
                )
                .map_err(Error::Aislamiento)
            })
            .map(Ok)
        }
        Err(detalle) => detalle,
    };
    let sin_grupo = lleva_grupo(config).then(|| detalle.clone());
    if lleva_grupo(config) {
        let prefijo = prefijo_de_aislamiento_sin_grupo(config, &*lanzador, cache, sistema)?;
        match probar(prefijo, lanzador) {
            Ok(prefijo) => return Ok(Ok(PrefijoProbado { prefijo, sin_grupo })),
            Err(otro) => detalle = otro,
        }
    }
    Ok(Err(detalle))
}

/// Lo de [`prefijo_probado`] sin envoltorio, cuando no funcionó ninguno y `detalle` es lo que dijo
/// el último: de fábrica, con el grupo si lo pide la configuración y sin él; exigiendo, o si la
/// configuración no lleva envoltorio, `detalle`.
fn prefijo_probado_sin_envoltorio(
    config: &ComprobacionLocal,
    lanzador: &mut dyn LanzadorConEntorno,
    cache: &Path,
    sistema: &BTreeMap<String, String>,
    carpeta: &Path,
    entorno: &[(String, String)],
    detalle: String,
) -> Resultado<Result<PrefijoProbado, String>> {
    let probar = |prefijo: PrefijoDeAislamiento, lanzador: &mut dyn LanzadorConEntorno| {
        probado_con_lo_que_falta(prefijo, lanzador, carpeta, entorno)
    };
    if config.exigencia().es_completa() || config.envoltorio.is_empty() {
        return Ok(Err(detalle));
    }
    let sin_envoltorio = ComprobacionLocal {
        envoltorio: Vec::new(),
        ..config.clone()
    };
    // Lo que dijo el grupo sin envoltorio, si no funcionó: lo que dijo el envoltorio no es del
    // grupo.
    let mut sin_grupo = None;
    if lleva_grupo(config) {
        let prefijo = prefijo_de_aislamiento(&sin_envoltorio, &*lanzador, cache, sistema)?;
        match probar(prefijo, lanzador) {
            Err(del_grupo) => sin_grupo = Some(del_grupo),
            Ok(prefijo) => {
                let probado =
                    con_topes_de_tareas(prefijo, &sin_envoltorio, lanzador, |config, lanzador| {
                        probar(
                            prefijo_de_aislamiento_sin_grupo(config, &*lanzador, cache, sistema)?,
                            lanzador,
                        )
                        .map_err(Error::Aislamiento)
                    })?;
                return Ok(Ok(PrefijoProbado {
                    prefijo: probado.prefijo.con_las_carencias([Carencia::SinRedPropia]),
                    ..probado
                }));
            }
        }
    }
    let prefijo = prefijo_de_aislamiento_sin_grupo(&sin_envoltorio, &*lanzador, cache, sistema)?;
    Ok(probar(prefijo, lanzador)
        .map(|prefijo| PrefijoProbado {
            prefijo: prefijo.con_las_carencias([Carencia::SinRedPropia]),
            sin_grupo,
        })
        .map_err(|sin_nada| mensajes::detalle_tampoco_sin_envoltorio(&detalle, &sin_nada)))
}

/// `prefijo`, probado con el grupo de control de `config`, o, si el grupo lanzó la orden sin
/// ponerle sus topes ([`Carencia::SinGrupoDeControl`]), el que da `sin_grupo` probado con `config`,
/// si funciona, que pone el tope de tareas con el límite de procesos del núcleo; si no funciona,
/// `prefijo`. Sin grupo en la configuración, `prefijo` tal cual.
fn con_topes_de_tareas(
    prefijo: PrefijoDeAislamiento,
    config: &ComprobacionLocal,
    lanzador: &mut dyn LanzadorConEntorno,
    sin_grupo: impl FnOnce(
        &ComprobacionLocal,
        &mut dyn LanzadorConEntorno,
    ) -> Resultado<PrefijoDeAislamiento>,
) -> Resultado<PrefijoProbado> {
    if !lleva_grupo(config) || !prefijo.carencias().contains(&Carencia::SinGrupoDeControl) {
        return Ok(PrefijoProbado {
            prefijo,
            sin_grupo: None,
        });
    }
    match sin_grupo(config, lanzador) {
        Ok(sin) => Ok(PrefijoProbado {
            prefijo: sin,
            sin_grupo: Some(mensajes::mensaje_grupo_sin_topes()),
        }),
        Err(Error::Aislamiento(_)) => Ok(PrefijoProbado {
            prefijo,
            sin_grupo: None,
        }),
        Err(otro) => Err(otro),
    }
}

/// `prefijo`, si funciona en `carpeta` ([`probar_el_envoltorio`]), con lo que el ayudante dijo al
/// probarlo que le faltaba; si no, lo que dijo al probarlo.
fn probado_con_lo_que_falta(
    prefijo: PrefijoDeAislamiento,
    lanzador: &mut dyn LanzadorConEntorno,
    carpeta: &Path,
    entorno: &[(String, String)],
) -> Result<PrefijoDeAislamiento, String> {
    let argumentos = prefijo.para(carpeta);
    probar_el_envoltorio(&argumentos, lanzador, carpeta, entorno)?;
    if argumentos.is_empty() {
        return Ok(prefijo);
    }
    let vigilancia = lanzador.vigilancia_de_la_ultima();
    let mut probado = prefijo.con_las_carencias(vigilancia.carencias);
    probado.sockets_sin_tapar = vigilancia.sockets_sin_tapar;
    Ok(probado)
}

/// Los argumentos completos de una orden de las fichas: el `prefijo` de aislamiento, el intérprete
/// y la orden precedida de la carga de los nombres.
fn argumentos_de_la_orden(
    prefijo: &[String],
    config: &ComprobacionLocal,
    fichero: &str,
    orden: &str,
) -> Vec<String> {
    let mut argumentos = prefijo.to_vec();
    argumentos.extend(config.interprete_efectivo());
    argumentos.push(con_los_nombres(fichero, orden));
    argumentos
}

/// La ruta tal cual si ya es absoluta; si no, desde `actual`. Cada orden se ejecuta en otra carpeta,
/// así que `BASH_ENV` y las cachés con una ruta relativa apuntarían a otro sitio: el 12/11/2026,
/// con `--banco-comprobar banco\resultados\…`, bash no encontró el fichero de nombres y python y
/// lua salieron como ausentes.
fn absoluta(ruta: &Path, actual: &Path) -> PathBuf {
    if ruta.is_absolute() {
        ruta.to_path_buf()
    } else {
        actual.join(ruta)
    }
}

/// Una ruta escrita con barras normales, que entienden igual bash y los programas de Windows.
fn con_barras(ruta: &Path) -> String {
    sin_prefijo_extendido(ruta)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// Las variables con `{cache}` y `{cache_de_preparar}` sustituidos por las carpetas de
/// `carpetas` (en ese orden), `{proxy}` por el puerto de la trampa, y `{vacio}` por nada: esa
/// variable se pone vacía.
fn variables_sustituidas(
    variables: BTreeMap<String, String>,
    (cache, cache_de_preparar): &(String, String),
    puerto_de_la_trampa: u16,
) -> Vec<(String, String)> {
    let puerto = puerto_de_la_trampa.to_string();
    variables
        .into_iter()
        .map(|(nombre, valor)| {
            let valor = valor
                .replace(MARCADOR_CACHE_DE_PREPARAR, cache_de_preparar)
                .replace(MARCADOR_CACHE, cache)
                .replace(MARCADOR_PROXY, &puerto)
                .replace(MARCADOR_VACIO, "");
            (nombre, valor)
        })
        .collect()
}

/// Las variables con las `{VARIABLE}` del sistema sustituidas, después de `{cache}` y `{proxy}`.
/// Una que cita las del sistema completa lo que el sistema no trae, así que no se pone si el
/// sistema ya la tiene, ni si cita una que no existe: a medio componer no sirve de nada.
fn con_las_del_sistema(
    variables: Vec<(String, String)>,
    sistema: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    variables
        .into_iter()
        .filter_map(|(nombre, valor)| {
            if !valor.contains('{') {
                return Some((nombre, valor));
            }
            if sistema.contains_key(&nombre) {
                return None;
            }
            expandir(&valor, sistema).map(|valor| (nombre, valor))
        })
        .collect()
}

/// Una carpeta de este equipo donde se comprueban las entregas.
pub struct CarpetaLocal<'a, L: LanzadorConEntorno> {
    config: &'a ComprobacionLocal,
    lanzador: L,
    raiz: PathBuf,
    /// Lo que va delante de cada orden del código del modelo ([`prefijo_de_aislamiento`]).
    prefijo: PrefijoDeAislamiento,
    /// Las carpetas de cachés del código y de `[preparar]`, con una nueva para cada entrega dentro.
    caches: Caches,
    /// El fichero de funciones de bash de las órdenes del código. Está en su carpeta de cachés,
    /// que el código del modelo puede escribir, y lo cargan todas sus órdenes: se repone antes de
    /// cada una ([`Self::reponer_los_nombres`]).
    funciones: PathBuf,
    /// El de las órdenes de `[preparar]`, en su carpeta de cachés. También se repone antes de cada
    /// una: en Windows, `[preparar]` va con integridad baja, como el código.
    funciones_de_preparar: PathBuf,
    /// Lo que va en los dos ficheros de funciones, resuelto una vez al empezar la tanda
    /// ([`fichero_de_funciones`]).
    contenido_de_las_funciones: String,
    /// Las variables de este proceso, para componer los entornos de cada entrega.
    sistema: BTreeMap<String, String>,
    /// Los entornos de cada entrega llevada, con sus cachés nuevas, y los de la base
    /// ([`CACHES_DE_LA_BASE`]).
    entornos: BTreeMap<String, Entornos>,
    vigiladas: Vec<CarpetaVigilada>,
    foto_inicial: Foto,
    rastro: Vec<Rastro>,
    /// El proxy al que apuntan las variables de proxy. Vive lo que la carpeta.
    trampa: Trampa,
    /// Lo anotado desde la última vez que se preguntó.
    intentos_de_red: Vec<String>,
    red_sin_vigilar_avisada: bool,
    /// Si ya se avisó de una carpeta que no se pudo proteger.
    proteccion_avisada: bool,
    /// Cómo se protege cada carpeta: [`proteger`]. Las pruebas ponen uno que falla, para ver qué
    /// se hace cuando el sistema no deja poner la etiqueta.
    proteger: fn(&Path, Proteccion) -> Resultado<()>,
    /// Por dónde se avisa de la red sin vigilar, de las capas del aislamiento que faltan y de un
    /// cierre que falla.
    terminal: &'a dyn Terminal,
    /// Las capas que faltan ya avisadas en esta sesión.
    avisos: &'a AvisosDeLaSesion,
    terminado: bool,
}

impl<'a, L: LanzadorConEntorno> CarpetaLocal<'a, L> {
    /// Hace las comprobaciones previas y prepara la carpeta.
    ///
    /// `entorno_del_sistema` son las variables de este proceso, con las que se componen las
    /// carpetas vigiladas.
    pub fn empezar(
        config: &'a ComprobacionLocal,
        carpeta_de_la_tanda: &Path,
        lanzador: L,
        entorno_del_sistema: &BTreeMap<String, String>,
        terminal: &'a dyn Terminal,
    ) -> Resultado<Self> {
        Self::empezar_con_avisos(
            config,
            carpeta_de_la_tanda,
            lanzador,
            entorno_del_sistema,
            (terminal, crate::aislamiento::avisos::de_la_sesion()),
        )
    }

    /// Lo de [`Self::empezar`], con las capas que faltan avisadas en `avisos.0` y anotadas como
    /// avisadas en `avisos.1`, y no en los de la sesión: las pruebas ven así sus avisos.
    pub fn empezar_con_avisos(
        config: &'a ComprobacionLocal,
        carpeta_de_la_tanda: &Path,
        lanzador: L,
        entorno_del_sistema: &BTreeMap<String, String>,
        (terminal, avisos): (&'a dyn Terminal, &'a AvisosDeLaSesion),
    ) -> Resultado<Self> {
        let actual = std::env::current_dir().map_err(|causa| Error::Lectura {
            ruta: PathBuf::from("."),
            causa,
        })?;
        let raiz = absoluta(carpeta_de_la_tanda, &actual).join(CARPETA_DE_COMPROBACION);
        let caches = Caches {
            del_codigo: raiz.join(CARPETA_DE_CACHES),
            de_preparar: raiz.join(CARPETA_DE_CACHES_DE_PREPARAR),
        };
        let trampa = Trampa::abrir()?;
        let funciones = caches.del_codigo.join(FICHERO_DE_FUNCIONES);
        let funciones_de_preparar = caches.de_preparar.join(FICHERO_DE_FUNCIONES);
        let vigiladas = carpetas_vigiladas(
            &config.vigilar,
            &config.temporales_del_sistema,
            entorno_del_sistema,
        );
        // Lo que quedara de un intento anterior se va antes de empezar.
        borrar_si_existe(&raiz)?;
        let mut carpeta = Self {
            config,
            lanzador,
            raiz,
            prefijo: PrefijoDeAislamiento::default(),
            caches,
            funciones,
            funciones_de_preparar,
            contenido_de_las_funciones: String::new(),
            sistema: entorno_del_sistema.clone(),
            entornos: BTreeMap::new(),
            vigiladas,
            foto_inicial: Foto::default(),
            rastro: Vec::new(),
            trampa,
            intentos_de_red: Vec::new(),
            red_sin_vigilar_avisada: false,
            proteccion_avisada: false,
            proteger,
            terminal,
            avisos,
            terminado: false,
        };
        // La carpeta se crea y se deja lista para el lanzador antes que lo de dentro, para que lo
        // herede: con integridad baja, la etiqueta. Después, las comunes pasan a la media.
        crear_carpeta(&carpeta.raiz)?;
        carpeta.lanzador.preparar_carpeta(&carpeta.raiz)?;
        // Las entregas y las cachés están dentro: lo que escriban las órdenes no pasa del tope.
        carpeta.lanzador.poner_tope_de_disco(TopeDeDisco::de_mib(
            vec![carpeta.raiz.clone()],
            config.disco_maximo_mib,
        ));
        crear_carpeta(&carpeta.caches.del_codigo)?;
        crear_carpeta(&carpeta.caches.de_preparar)?;
        for comun in carpeta.comunes() {
            carpeta.proteger_o_avisar(&comun, Proteccion::Comun)?;
        }
        carpeta.caches_nuevas(CACHES_DE_LA_BASE)?;
        carpeta.contenido_de_las_funciones = carpeta.resolver_los_nombres();
        carpeta.comprobar_envoltorio(entorno_del_sistema)?;
        carpeta.comprobar_interprete()?;
        carpeta.foto_inicial = tomar_foto(&carpeta.vigiladas, config.alcance_del_rastro());
        Ok(carpeta)
    }

    /// Deja nuevas y vacías las dos carpetas de cachés de `nombre`, con las que nombran las
    /// variables, y compone sus entornos. Lo que dejara ahí una entrega anterior, o el código de
    /// otra, desaparece: lo que deja una entrega no lo ve la siguiente.
    fn caches_nuevas(&mut self, nombre: &str) -> Resultado<()> {
        let caches = self.caches_de(nombre);
        for carpeta in [&caches.de_preparar, &caches.del_codigo] {
            carpeta_nueva(carpeta)?;
            let sin_ella = if nombre == CACHES_DE_LA_BASE {
                SinSuProteccion::SeAvisaYSigue
            } else {
                SinSuProteccion::NoSeEvalua
            };
            self.proteger_o_avisar_con(carpeta, Proteccion::DeUnaEntrega, sin_ella)?;
        }
        crear_las_caches_de(self.config, &caches)?;
        let Entornos {
            del_codigo,
            para_preparar,
        } = entornos_con(self.config, &caches, self.trampa.puerto(), &self.sistema);
        let con_bash_env = |mut entorno: Vec<(String, String)>, funciones: &Path| {
            entorno.push((VARIABLE_BASH_ENV.into(), con_barras(funciones)));
            entorno
        };
        let entornos = Entornos {
            del_codigo: con_bash_env(del_codigo, &self.funciones),
            para_preparar: con_bash_env(para_preparar, &self.funciones_de_preparar),
        };
        self.entornos.insert(nombre.to_string(), entornos);
        Ok(())
    }

    /// Las dos carpetas de cachés de la entrega `nombre`.
    fn caches_de(&self, nombre: &str) -> Caches {
        Caches {
            del_codigo: self.caches.del_codigo.join(nombre),
            de_preparar: self.caches.de_preparar.join(nombre),
        }
    }

    /// Las carpetas comunes a todas las entregas: la de la comprobación y las dos de cachés.
    fn comunes(&self) -> [PathBuf; 3] {
        [
            self.raiz.clone(),
            self.caches.del_codigo.clone(),
            self.caches.de_preparar.clone(),
        ]
    }

    /// Protege `carpeta` ([`proteger`]). Si no se puede, lo avisa una vez por tanda y sigue: lo
    /// que el código borre se vuelve a crear antes de cada orden
    /// ([`Self::rehacer_lo_que_falte`]). Pero si es una en la que escribe el código y este va con
    /// integridad baja, sin la etiqueta baja no podría escribir en ella: es un error, y la entrega
    /// sale «no evaluada» en lugar de suspendida por algo que no es suyo.
    fn proteger_o_avisar(&mut self, carpeta: &Path, proteccion: Proteccion) -> Resultado<()> {
        self.proteger_o_avisar_con(carpeta, proteccion, SinSuProteccion::segun(proteccion))
    }

    /// Lo de [`Self::proteger_o_avisar`], con lo que se hace sin la protección (`sin_ella`) en
    /// lugar de mirar si el código escribe en la carpeta: en las cachés de la base escriben solo
    /// las preguntas a las herramientas, y sin su etiqueta se avisa y se sigue, como en una común.
    fn proteger_o_avisar_con(
        &mut self,
        carpeta: &Path,
        proteccion: Proteccion,
        sin_ella: SinSuProteccion,
    ) -> Resultado<()> {
        let Err(fallo) = (self.proteger)(carpeta, proteccion) else {
            return Ok(());
        };
        if sin_ella == SinSuProteccion::NoSeEvalua
            && self.config.aislamiento == Aislamiento::IntegridadBaja
        {
            return Err(Error::Banco(mensajes::mensaje_entrega_sin_su_etiqueta(
                carpeta, &fallo,
            )));
        }
        let aviso = ante_una_carpeta_sin_proteger(carpeta, &fallo, self.config.exigencia())?;
        if !self.proteccion_avisada {
            self.proteccion_avisada = true;
            self.terminal.avisar(&aviso);
        }
        Ok(())
    }

    /// Borra la carpeta de la entrega `nombre` y sus dos de cachés: lo que haya escrito no ocupa el
    /// disco de las siguientes. Si no se puede, lo avisa.
    fn borrar_la_entrega(&mut self, nombre: &str) {
        let caches = self.caches_de(nombre);
        for carpeta in [
            self.raiz.join(nombre),
            caches.del_codigo,
            caches.de_preparar,
        ] {
            if let Err(fallo) = borrar_si_existe(&carpeta) {
                self.terminal
                    .avisar(&mensajes::mensaje_entrega_sin_borrar(&carpeta, &fallo));
            }
        }
    }

    /// Vuelve a crear, vacías y protegidas, las carpetas que necesita una orden de la entrega
    /// `nombre` en `directorio` y que ya no estén, y las de sus cachés que nombran las variables:
    /// una orden anterior del código pudo borrarlas o renombrarlas, donde el sistema se lo deje, y
    /// sin ellas no se podrían lanzar las siguientes, las de las pruebas ocultas de las demás
    /// entregas incluidas. Lo que no falta no se toca.
    fn rehacer_lo_que_falte(&mut self, directorio: &Path, nombre: &str) -> Resultado<()> {
        let caches = self.caches_de(nombre);
        let comunes = self.comunes().map(|carpeta| (carpeta, Proteccion::Comun));
        let propias = [
            directorio.to_path_buf(),
            caches.del_codigo.clone(),
            caches.de_preparar.clone(),
        ]
        .map(|carpeta| (carpeta, Proteccion::DeUnaEntrega));
        for (carpeta, proteccion) in comunes.into_iter().chain(propias) {
            if !es_una_carpeta(&carpeta) {
                carpeta_nueva(&carpeta)?;
                self.proteger_o_avisar(&carpeta, proteccion)?;
            }
        }
        crear_las_caches_de(self.config, &caches)
    }

    /// Los entornos de la entrega `nombre`; los de la base si no se ha llevado.
    fn entornos_de(&self, nombre: &str) -> Entornos {
        self.entornos
            .get(nombre)
            .or_else(|| self.entornos.get(CACHES_DE_LA_BASE))
            .cloned()
            .unwrap_or_else(|| Entornos {
                del_codigo: Vec::new(),
                para_preparar: Vec::new(),
            })
    }

    /// Escribe de nuevo los dos ficheros de funciones, quitando lo que hubiera en su sitio. Una
    /// orden del código del modelo puede cambiar el suyo, porque está en su carpeta de cachés, y
    /// redefinir así `python3` o `cargo` para las órdenes que vengan después: las pruebas ocultas
    /// de su ficha. En Windows, también el de `[preparar]`, que va con integridad baja.
    fn reponer_los_nombres(&self) -> Resultado<()> {
        reponer(&self.funciones, &self.contenido_de_las_funciones)?;
        reponer(
            &self.funciones_de_preparar,
            &self.contenido_de_las_funciones,
        )
    }

    /// Las funciones de los nombres, con lo que hay en el PATH de las órdenes de la base (o, si no
    /// lo traen, en el de este proceso). Se resuelve una sola vez por tanda y sin ejecutar nada.
    fn resolver_los_nombres(&self) -> String {
        let entorno = self.entornos_de(CACHES_DE_LA_BASE).del_codigo;
        let path = nombres_de_fabrica::path_de(
            entorno.iter().map(|(n, v)| (n.as_str(), v.as_str())),
            self.sistema.iter().map(|(n, v)| (n.as_str(), v.as_str())),
        );
        fichero_de_funciones(&self.config.nombres, &lo_que_hay_en(path.as_deref()))
    }

    /// Con `espacio_de_nombres`, prueba el envoltorio solo antes que el intérprete, y se queda con
    /// el prefijo que funciona ([`prefijo_probado`]): con el grupo de control de los topes del
    /// conjunto o, si en este equipo no funciona, sin él, y lo avisa. Si el núcleo prohíbe los
    /// espacios de nombres a los usuarios normales, como Ubuntu 24.04 con AppArmor, fallaría todo
    /// después con un «el intérprete no responde» que mandaría a mirar donde no es.
    ///
    /// El código lee, además de lo de la configuración, la carpeta de cachés de `[preparar]` y su
    /// fichero de funciones, sin escribirlos: escribe solo en las cachés de su entrega
    /// ([`PrefijoDeAislamiento::para_con_su_cache`]).
    fn comprobar_envoltorio(&mut self, sistema: &BTreeMap<String, String>) -> Resultado<()> {
        let mut con_la_de_preparar = self.config.clone();
        con_la_de_preparar.lectura_del_codigo.extend([
            con_barras(&self.caches.de_preparar),
            con_barras(&self.funciones),
        ]);
        let entorno = self.entornos_de(CACHES_DE_LA_BASE).del_codigo;
        let probado = prefijo_probado(
            &con_la_de_preparar,
            &mut self.lanzador,
            &self.caches.del_codigo,
            sistema,
            &self.raiz,
            &entorno,
        )?
        .map_err(|detalle| {
            Error::Banco(crate::aislamiento::mensajes::con_la_exigencia(
                &mensajes::mensaje_aislamiento_no_disponible(
                    &self.config.envoltorio.join(" "),
                    &detalle,
                ),
                self.config.exigencia(),
            ))
        })?;
        if let Some(detalle) = &probado.sin_grupo {
            let con_espacio_de_procesos = !probado
                .prefijo
                .carencias()
                .contains(&Carencia::SinEspacioDeProcesos);
            self.terminal
                .avisar(&mensajes::mensaje_sin_grupo_de_control(
                    detalle,
                    con_espacio_de_procesos,
                ));
        }
        self.avisar_de(
            probado.prefijo.carencias(),
            probado.prefijo.sockets_sin_tapar(),
        );
        self.prefijo = probado.prefijo;
        Ok(())
    }

    /// Avisa, una vez por sesión, de cada capa de `carencias`, con las carpetas de
    /// `sockets_sin_tapar` en la de los sockets. El banco no lleva registro técnico: sus avisos van
    /// solo a la terminal.
    fn avisar_de(&self, carencias: &[Carencia], sockets_sin_tapar: &[String]) {
        self.avisos.avisar_con_los_sockets(
            carencias,
            sockets_sin_tapar,
            self.terminal,
            crate::registro_tecnico::nulo().as_ref(),
        );
    }

    /// Avisa, una vez por sesión, de cada ruta de `saltadas`, solo en la terminal, como
    /// [`Self::avisar_de`].
    fn avisar_de_las_rutas(&self, saltadas: &[RutaSaltada]) {
        self.avisos.avisar_de_las_rutas(
            saltadas,
            self.terminal,
            crate::registro_tecnico::nulo().as_ref(),
        );
    }

    fn comprobar_interprete(&mut self) -> Resultado<()> {
        if let Some(negativa) = negativa_del_bash_exigiendo(self.config, std::env::consts::OS) {
            return Err(Error::Banco(negativa));
        }
        let interprete = self.config.interprete_efectivo().join(" ");
        let raiz = self.raiz.clone();
        let mut desenlace = self.preguntar_el_sistema(&raiz);
        if matches!(desenlace, DesenlaceDeOrden::Agotada) {
            // El primer arranque del bash recién copiado puede pasar del tope (lo inspecciona el
            // antivirus, el disco está ocupado): medido una vez el 19/12/2026 en una máquina
            // Windows de pruebas, que a la segunda contestó. Se pregunta otra vez, y se dice.
            self.terminal
                .avisar(&mensajes::aviso_el_interprete_tardo_la_primera_vez(
                    &interprete,
                    TIEMPO_MAXIMO_PREGUNTA_AL_INTERPRETE,
                ));
            desenlace = self.preguntar_el_sistema(&raiz);
        }
        let ostype = match desenlace {
            DesenlaceDeOrden::Terminada {
                exito: true,
                salida,
                ..
            } => salida,
            otro => {
                let detalle = recortar(&mensajes::motivo_del_desenlace(&otro));
                return Err(Error::Banco(por_que_no_responde(
                    &raiz,
                    &interprete,
                    &detalle,
                    std::env::consts::OS,
                )));
            }
        };
        if es_un_bash_valido(&ostype, std::env::consts::OS) {
            return Ok(());
        }
        Err(Error::Banco(mensajes::mensaje_interprete_no_valido(
            &interprete,
            ostype.trim(),
        )))
    }

    /// Pregunta al intérprete por su sistema, en `raiz` y con el entorno de la base.
    fn preguntar_el_sistema(&mut self, raiz: &Path) -> DesenlaceDeOrden {
        self.lanzar(
            ORDEN_DEL_SISTEMA,
            (raiz, CACHES_DE_LA_BASE),
            TIEMPO_MAXIMO_PREGUNTA_AL_INTERPRETE,
        )
    }

    /// Lanza `orden` del código del modelo en `directorio`, con el entorno de la entrega `nombre`.
    fn lanzar(&mut self, orden: &str, lugar: (&Path, &str), tope: Duration) -> DesenlaceDeOrden {
        self.lanzar_con(orden, lugar, tope, None)
    }

    /// Como [`Self::lanzar`], con el testigo de la comprobación en su variable, si lo pide.
    fn lanzar_con(
        &mut self,
        orden: &str,
        (directorio, nombre): (&Path, &str),
        tope: Duration,
        testigo: Option<&str>,
    ) -> DesenlaceDeOrden {
        if let Err(fallo) = self.rehacer_lo_que_falte(directorio, nombre) {
            return DesenlaceDeOrden::NoSeLanzo(mensajes::mensaje_carpetas_sin_rehacer(&fallo));
        }
        if let Err(fallo) = self.reponer_los_nombres() {
            return DesenlaceDeOrden::NoSeLanzo(mensajes::mensaje_nombres_sin_reponer(&fallo));
        }
        let su_cache = self.caches_de(nombre).del_codigo;
        let argumentos = argumentos_de_la_orden(
            &self
                .prefijo
                .para_con_su_cache(directorio, (&self.caches.del_codigo, &su_cache)),
            self.config,
            &con_barras(&self.funciones),
            orden,
        );
        let mut entorno = self.entornos_de(nombre).del_codigo;
        if let Some(testigo) = testigo {
            entorno.push((VARIABLE_DEL_TESTIGO.to_string(), testigo.to_string()));
        }
        let desenlace = self
            .lanzador
            .lanzar(&argumentos, directorio, &entorno, tope);
        self.anotar_la_red();
        desenlace
    }

    /// Junta lo que pidió la trampa y lo que vio el lanzador durante la última orden. Lo dice la
    /// tanda, que sabe de qué encargo y semilla es.
    fn anotar_la_red(&mut self) {
        let vigilancia = self.lanzador.vigilancia_de_la_ultima();
        self.avisar_de(&vigilancia.carencias, &vigilancia.sockets_sin_tapar);
        self.avisar_de_las_rutas(&vigilancia.rutas_saltadas);
        if let Some(fallo) = vigilancia.fallo {
            if !self.red_sin_vigilar_avisada {
                self.red_sin_vigilar_avisada = true;
                self.terminal
                    .avisar(&mensajes::mensaje_red_sin_vigilar(&fallo));
            }
        }
        let mut nuevos = self.trampa.recoger();
        nuevos.extend(vigilancia.intentos_de_red);
        self.intentos_de_red.extend(sin_los_programas_del_sistema(
            nuevos,
            &self.config.programas_del_sistema,
        ));
    }

    fn ejecutar_en(&mut self, lugar: (&Path, &str), orden: &str) -> Salida {
        let tope = Duration::from_secs(self.config.tiempo_maximo_comprobacion_segundos);
        let desenlace = self.lanzar(orden, lugar, tope);
        salida_de(desenlace, tope)
    }

    /// Toma la segunda foto y borra `comprobacion/`. Solo la primera vez. Si no se puede borrar,
    /// lo avisa y sigue: lo que dejó el código de una entrega no para la tanda, y las notas ya
    /// están dadas.
    fn cerrar(&mut self) -> Resultado<()> {
        if self.terminado {
            return Ok(());
        }
        self.terminado = true;
        let alcance = self.config.alcance_del_rastro();
        self.rastro = diferencia(&self.foto_inicial, &tomar_foto(&self.vigiladas, alcance));
        if let Err(fallo) = borrar_si_existe(&self.raiz) {
            self.terminal
                .avisar(&mensajes::mensaje_comprobacion_sin_borrar(
                    &self.raiz, &fallo,
                ));
        }
        Ok(())
    }
}

impl<L: LanzadorConEntorno> LugarDeEjecucion for CarpetaLocal<'_, L> {
    fn ordenes_de_herramientas(&self) -> Vec<(Herramienta, String)> {
        self.config.ordenes_de_herramientas()
    }

    fn ejecutar_en_la_base(&mut self, orden: &str) -> Salida {
        let raiz = self.raiz.clone();
        self.ejecutar_en((&raiz, CACHES_DE_LA_BASE), orden)
    }

    /// Copia la entrega en una carpeta nueva y le da cachés nuevas: sin restos de otra entrega.
    fn llevar(&mut self, carpeta_montada: &Path, nombre: &str) -> Result<(), String> {
        let destino = self.raiz.join(nombre);
        let sin_copiar = |fallo: Error| mensajes::mensaje_no_se_pudo_copiar(&fallo);
        carpeta_nueva(&destino).map_err(sin_copiar)?;
        self.proteger_o_avisar(&destino, Proteccion::DeUnaEntrega)
            .map_err(|fallo| fallo.to_string())?;
        copiar_arbol(carpeta_montada, &destino)
            .and_then(|()| self.caches_nuevas(nombre))
            .map_err(sin_copiar)
    }

    fn ejecutar(&mut self, nombre: &str, orden: &str) -> Salida {
        let directorio = self.raiz.join(nombre);
        self.ejecutar_en((&directorio, nombre), orden)
    }

    fn ejecutar_con_testigo(&mut self, nombre: &str, orden: &str, testigo: &str) -> Salida {
        let directorio = self.raiz.join(nombre);
        let tope = Duration::from_secs(self.config.tiempo_maximo_comprobacion_segundos);
        let desenlace = self.lanzar_con(orden, (&directorio, nombre), tope, Some(testigo));
        salida_con_testigo(desenlace, tope, testigo)
    }

    /// El tiempo se mide aquí, alrededor de la orden, fuera del proceso de la entrega.
    fn observar(&mut self, nombre: &str, orden: &str) -> Observado {
        let directorio = self.raiz.join(nombre);
        let tope = Duration::from_secs(self.config.tiempo_maximo_comprobacion_segundos);
        let inicio = Instant::now();
        let desenlace = self.lanzar_con(orden, (&directorio, nombre), tope, None);
        Observado {
            desenlace,
            tope,
            duracion: inicio.elapsed(),
        }
    }

    /// Copia encima, sin seguir los enlaces que dejara el código de la entrega.
    fn reponer(&mut self, carpeta_montada: &Path, nombre: &str) -> Result<(), String> {
        reponer_arbol(carpeta_montada, &self.raiz.join(nombre))
            .map_err(|fallo| mensajes::mensaje_no_se_pudo_reponer(&fallo))
    }

    /// Sin envoltorio y sin las variables de red, para que pueda descargar, con su propia carpeta
    /// de cachés, que el código del modelo no escribe. Lo que vea la vigilancia es de las
    /// herramientas, no del modelo, y no se anota.
    fn preparar(&mut self, nombre: &str, orden: &str) -> Salida {
        let directorio = self.raiz.join(nombre);
        let tope = Duration::from_secs(self.config.tiempo_maximo_comprobacion_segundos);
        if let Err(fallo) = self.rehacer_lo_que_falte(&directorio, nombre) {
            let motivo = mensajes::mensaje_carpetas_sin_rehacer(&fallo);
            return salida_de(DesenlaceDeOrden::NoSeLanzo(motivo), tope);
        }
        if let Err(fallo) = self.reponer_los_nombres() {
            let motivo = mensajes::mensaje_nombres_sin_reponer(&fallo);
            return salida_de(DesenlaceDeOrden::NoSeLanzo(motivo), tope);
        }
        let argumentos = argumentos_de_la_orden(
            &[],
            self.config,
            &con_barras(&self.funciones_de_preparar),
            orden,
        );
        let entorno = self.entornos_de(nombre).para_preparar;
        let desenlace = self
            .lanzador
            .lanzar(&argumentos, &directorio, &entorno, tope);
        let _de_las_herramientas = self.lanzador.vigilancia_de_la_ultima();
        salida_de(desenlace, tope)
    }

    fn soltar(&mut self, nombre: &str) {
        self.borrar_la_entrega(nombre);
    }

    fn soltar_del_todo(&mut self, nombre: &str) -> Result<(), String> {
        self.borrar_la_entrega(nombre);
        let caches = self.caches_de(nombre);
        match [
            self.raiz.join(nombre),
            caches.del_codigo,
            caches.de_preparar,
        ]
        .into_iter()
        .find(|carpeta| std::fs::symlink_metadata(carpeta).is_ok())
        {
            Some(queda) => Err(queda.display().to_string()),
            None => Ok(()),
        }
    }

    fn terminar(&mut self) -> Resultado<()> {
        self.cerrar()
    }

    fn rastro_fuera(&self) -> &[Rastro] {
        &self.rastro
    }

    fn intentos_de_red(&mut self) -> Vec<String> {
        let mut intentos = std::mem::take(&mut self.intentos_de_red);
        intentos.sort();
        intentos.dedup();
        intentos
    }
}

impl<L: LanzadorConEntorno> Drop for CarpetaLocal<'_, L> {
    fn drop(&mut self) {
        if let Err(fallo) = self.cerrar() {
            self.terminal
                .avisar(&mensajes::aviso_de_cierre_fallido(&fallo));
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::comprobacion::lanzador::Vigilancia;

    /// Una ruta UNC, o el acceso a la red denegado de Windows con cualquier ruta, es una unidad de
    /// red; una carpeta local con otro fallo, no. Las rutas UNC solo las entiende Windows.
    #[test]
    fn se_reconoce_la_tanda_en_una_unidad_de_red() {
        let denegado = "no se pudo lanzar «x»: Acceso a la red denegado. (os error 65)";
        assert!(en_una_unidad_de_red(Path::new("Z:/banco"), denegado));
        assert!(!en_una_unidad_de_red(Path::new("Z:/banco"), "(os error 2)"));
        assert!(!en_una_unidad_de_red(
            Path::new("/home/x/banco"),
            "(os error 650)"
        ));
        if cfg!(windows) {
            assert!(en_una_unidad_de_red(
                Path::new(r"\\servidor\recurso\banco"),
                "x"
            ));
            assert!(en_una_unidad_de_red(
                Path::new(r"\\?\UNC\servidor\recurso"),
                "x"
            ));
            assert!(!en_una_unidad_de_red(Path::new(r"C:\banco"), "x"));
        }
    }

    /// Con el acceso a la red denegado, el banco dice que la tanda está en una unidad de red y no
    /// manda instalar Git; con otro fallo, sí.
    #[test]
    fn si_el_interprete_no_arranca_en_una_unidad_de_red_se_dice_eso() {
        let raiz = Path::new("Z:/banco/comprobacion");
        let en_red = por_que_no_responde(
            raiz,
            "bash -c",
            "Acceso a la red denegado. (os error 65)",
            SISTEMA_WINDOWS,
        );
        assert!(en_red.contains("unidad de red"), "{en_red}");
        assert!(!en_red.contains("winget"), "{en_red}");
        let sin_bash = por_que_no_responde(raiz, "bash -c", "(os error 2)", SISTEMA_WINDOWS);
        assert!(sin_bash.contains("winget"), "{sin_bash}");
        assert!(!sin_bash.contains("unidad de red"), "{sin_bash}");
    }

    /// Lo que no se puede proteger: si el código escribe en la carpeta, sin ella no se evalúa; si
    /// no, se avisa y se sigue.
    #[test]
    fn sin_la_proteccion_solo_no_se_evalua_donde_escribe_el_codigo() {
        assert_eq!(
            SinSuProteccion::segun(Proteccion::DeUnaEntrega),
            SinSuProteccion::NoSeEvalua
        );
        assert_eq!(
            SinSuProteccion::segun(Proteccion::Comun),
            SinSuProteccion::SeAvisaYSigue
        );
    }
    use crate::terminal::TerminalReal;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Llamada = (Vec<String>, PathBuf, Vec<(String, String)>);

    /// Anota cada llamada y responde con lo que diga `responder`.
    struct LanzadorFalso {
        llamadas: Rc<RefCell<Vec<Llamada>>>,
        responder: fn(&[String]) -> DesenlaceDeOrden,
        /// Cada carpeta preparada, con cuántas órdenes se habían lanzado ya y si existía.
        preparadas: Rc<RefCell<Vec<(PathBuf, usize, bool)>>>,
        /// Lo que dice haber visto de la red tras cada orden.
        vigilancia: Vigilancia,
    }

    impl LanzadorConEntorno for LanzadorFalso {
        fn vigilancia_de_la_ultima(&mut self) -> Vigilancia {
            self.vigilancia.clone()
        }

        fn preparar_carpeta(&mut self, carpeta: &Path) -> Resultado<()> {
            self.preparadas.borrow_mut().push((
                carpeta.to_path_buf(),
                self.llamadas.borrow().len(),
                carpeta.is_dir(),
            ));
            Ok(())
        }

        fn lanzar(
            &mut self,
            argumentos: &[String],
            directorio: &Path,
            entorno: &[(String, String)],
            _tope: Duration,
        ) -> DesenlaceDeOrden {
            self.llamadas.borrow_mut().push((
                argumentos.to_vec(),
                directorio.to_path_buf(),
                entorno.to_vec(),
            ));
            (self.responder)(argumentos)
        }

        fn ejecutable_del_ayudante(&self) -> Resultado<PathBuf> {
            Ok(PathBuf::from(AYUDANTE_FALSO))
        }
    }

    /// El Programator que dice hacer de ayudante el lanzador falso.
    const AYUDANTE_FALSO: &str = "/p/programator";

    fn termina(salida: &str) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito: true,
            codigo: Some(0),
            estado: "código 0".into(),
            salida: salida.into(),
            errores: String::new(),
        }
    }

    /// Un bash que responde como el de este sistema.
    fn bash_de_aqui(_: &[String]) -> DesenlaceDeOrden {
        termina(if cfg!(windows) {
            "msys\n"
        } else {
            "linux-gnu\n"
        })
    }

    fn falso(
        responder: fn(&[String]) -> DesenlaceDeOrden,
    ) -> (LanzadorFalso, Rc<RefCell<Vec<Llamada>>>) {
        let llamadas = Rc::new(RefCell::new(Vec::new()));
        (
            LanzadorFalso {
                llamadas: Rc::clone(&llamadas),
                responder,
                preparadas: Rc::default(),
                vigilancia: Vigilancia::default(),
            },
            llamadas,
        )
    }

    fn config_con_nombres() -> ComprobacionLocal {
        ComprobacionLocal {
            nombres: [("python3".to_string(), "python".to_string())].into(),
            vigilar: Vec::new(),
            temporales_del_sistema: Vec::new(),
            // Estas pruebas miran los nombres y las variables; el aislamiento tiene las suyas.
            aislamiento: Aislamiento::Ninguno,
            programas_del_sistema: Vec::new(),
            ..ComprobacionLocal::default()
        }
    }

    #[test]
    fn el_bash_de_wsl_no_vale_en_windows_y_el_de_linux_si_en_linux() {
        assert!(es_un_bash_valido("msys\n", "windows"));
        assert!(es_un_bash_valido("cygwin", "windows"));
        assert!(!es_un_bash_valido("linux-gnu\n", "windows"));
        assert!(es_un_bash_valido("linux-gnu", "linux"));
        assert!(!es_un_bash_valido("\n", "linux"));
    }

    #[test]
    fn cada_orden_carga_antes_el_fichero_de_nombres() {
        assert_eq!(
            con_los_nombres("C:/tanda/.cache/nombres.sh", "python3 -m unittest"),
            ". 'C:/tanda/.cache/nombres.sh'\npython3 -m unittest"
        );
        // Una comilla en la ruta no puede cortar la orden.
        assert_eq!(
            con_los_nombres("/home/o'neil/nombres.sh", "true"),
            r". '/home/o'\''neil/nombres.sh'".to_string() + "\ntrue"
        );
    }

    #[test]
    fn una_carpeta_relativa_se_hace_absoluta_desde_la_actual() {
        let carpeta = tempfile::tempdir().unwrap();
        let relativa = Path::new("banco").join("resultados").join("tanda");

        assert_eq!(
            absoluta(&relativa, carpeta.path()),
            carpeta.path().join(&relativa)
        );
        assert_eq!(absoluta(carpeta.path(), Path::new("otra")), carpeta.path());
    }

    #[test]
    fn el_fichero_de_funciones_lleva_cada_nombre() {
        let nombres = [
            ("python3".to_string(), "python".to_string()),
            ("lua5.4".to_string(), "lua".to_string()),
        ]
        .into();

        let texto = fichero_de_funciones(&nombres, &|_: &str| LoQueHay::ElAliasDeLaTienda);

        assert!(texto.contains("python3() { python \"$@\"; }\n"));
        assert!(texto.contains("lua5.4() { lua \"$@\"; }\n"));
        // Configurado a mano, el de fábrica no se añade.
        assert_eq!(texto.lines().count(), 2, "{texto}");
    }

    /// En Windows, exigiendo, el banco con el bash de Git no empieza y dice por qué, sin hablar de
    /// un intérprete que no responde; de fábrica, con otro intérprete, sin aislar o en Linux, sí.
    #[test]
    fn en_windows_exigiendo_el_bash_de_git_no_deja_empezar() {
        let exigiendo = ComprobacionLocal {
            aislamiento: Aislamiento::IntegridadBaja,
            interprete: Some(vec![
                "C:/b/banco/interprete-aislado/bin/bash.exe".into(),
                "-c".into(),
            ]),
            exigir_aislamiento_completo: true,
            ..ComprobacionLocal::default()
        };
        let negativa = negativa_del_bash_exigiendo(&exigiendo, SISTEMA_WINDOWS).unwrap();
        assert!(negativa.contains("bash de Git"), "{negativa}");
        assert!(
            negativa.contains("exigir_aislamiento_completo"),
            "{negativa}"
        );
        assert!(!negativa.contains("no respondió"), "{negativa}");

        let de_fabrica = ComprobacionLocal {
            exigir_aislamiento_completo: false,
            ..exigiendo.clone()
        };
        let sin_aislar = ComprobacionLocal {
            aislamiento: Aislamiento::Ninguno,
            ..exigiendo.clone()
        };
        let otro_interprete = ComprobacionLocal {
            interprete: Some(vec!["C:/cygwin/usr/local/sh.exe".into()]),
            ..exigiendo.clone()
        };
        for (config, sistema) in [
            (&de_fabrica, SISTEMA_WINDOWS),
            (&sin_aislar, SISTEMA_WINDOWS),
            (&otro_interprete, SISTEMA_WINDOWS),
            (&exigiendo, "linux"),
        ] {
            assert_eq!(negativa_del_bash_exigiendo(config, sistema), None);
        }
    }

    /// Sin configurar nada, `python3` se cambia por `python` solo si `python3` no es un programa y
    /// `python` sí; con `python3` en `nombres`, manda lo configurado.
    #[test]
    fn de_fabrica_python3_es_python_si_solo_existe_python() {
        let solo_python = |nombre: &str| {
            if nombre == "python" {
                LoQueHay::UnPrograma
            } else {
                LoQueHay::Nada
            }
        };
        assert_eq!(
            fichero_de_funciones(&BTreeMap::new(), &solo_python),
            "python3() { python \"$@\"; }\n"
        );
        assert_eq!(
            fichero_de_funciones(&BTreeMap::new(), &|_: &str| LoQueHay::UnPrograma),
            ""
        );
        let configurado = BTreeMap::from([("python3".to_string(), "py".to_string())]);
        assert_eq!(
            fichero_de_funciones(&configurado, &solo_python),
            "python3() { py \"$@\"; }\n"
        );
    }

    /// Con un bash de verdad: donde solo hay `python`, `python3` llega a él; donde hay un `python3`,
    /// se usa ese. El alias de la Tienda, en una carpeta `WindowsApps`, no se lanza nunca: con
    /// `python` detrás, `python3` llega a `python`; con un `python3` detrás, a ese, por su ruta;
    /// solo, `python3` sale con 127 y lo dice. El alias
    /// de mentira deja una huella si se ejecuta, y no debe haberla.
    #[cfg(unix)]
    #[test]
    fn con_bash_de_verdad_el_alias_de_la_tienda_no_se_lanza() {
        let carpeta = tempfile::tempdir().unwrap();
        let solo_python = carpeta.path().join("solo-python");
        let con_python3 = carpeta.path().join("con-python3");
        let alias = carpeta.path().join("Microsoft").join("WindowsApps");
        let huella = carpeta.path().join("huella-del-alias");
        for (carpeta, programas) in [
            (&solo_python, &["python"][..]),
            (&con_python3, &["python", "python3"][..]),
        ] {
            std::fs::create_dir(carpeta).unwrap();
            for programa in programas {
                crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(
                    &carpeta.join(programa),
                    &format!("#!/bin/sh\necho {programa}\n"),
                );
            }
        }
        // El alias de la Tienda existe, pero sin el Python de la Tienda no lo ejecuta: dice dónde
        // instalarlo y sale con error.
        std::fs::create_dir_all(&alias).unwrap();
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(
            &alias.join("python3"),
            &format!("#!/bin/sh\necho alias > '{}'\nexit 9\n", huella.display()),
        );
        // Con `PATH` cambiado, `Command` busca el programa en el nuevo: el bash, con su ruta.
        let bash = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|carpeta| carpeta.join("bash"))
            .find(|ruta| ruta.is_file())
            .unwrap();
        let lanzar = |carpetas: &[&Path]| {
            let path = std::env::join_paths(carpetas).unwrap();
            let funciones = carpeta.path().join("nombres.sh");
            let contenido = fichero_de_funciones(
                &BTreeMap::new(),
                &lo_que_hay_en(Some(path.to_string_lossy().as_ref())),
            );
            std::fs::write(&funciones, contenido).unwrap();
            let salida = std::process::Command::new(&bash)
                .args([
                    "-c",
                    &con_los_nombres(&funciones.display().to_string(), "python3"),
                ])
                .env("PATH", &path)
                .output()
                .unwrap();
            (
                String::from_utf8_lossy(&salida.stdout).trim().to_string(),
                salida.status.code(),
                String::from_utf8_lossy(&salida.stderr).to_string(),
            )
        };
        assert_eq!(lanzar(&[&solo_python]).0, "python");
        assert_eq!(lanzar(&[&con_python3]).0, "python3");
        assert_eq!(lanzar(&[&alias, &solo_python]).0, "python");
        assert_eq!(lanzar(&[&alias, &con_python3]).0, "python3");
        let (salida, codigo, error) = lanzar(&[&alias]);
        assert_eq!((salida.as_str(), codigo), ("", Some(127)), "{error}");
        assert!(error.contains("alias de la Tienda"), "{error}");
        assert!(!huella.exists(), "se lanzó el alias de la Tienda");
    }

    #[test]
    fn la_carpeta_se_prepara_para_el_lanzador_recien_creada_y_antes_de_la_primera_orden() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let preparadas = Rc::clone(&lanzador.preparadas);

        let carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        );

        assert!(carpeta.is_ok());
        let raiz = std::env::current_dir()
            .unwrap()
            .join(carpeta_temporal.path())
            .join(CARPETA_DE_COMPROBACION);
        assert_eq!(*preparadas.borrow(), [(raiz, 0, true)]);
    }

    thread_local! {
        /// Cuántas veces se ha preguntado su sistema al bash de [`bash_lento_la_primera_vez`] en
        /// este hilo.
        static PREGUNTAS_AL_BASH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Un bash que no contesta a tiempo la primera pregunta por su sistema y luego sí.
    fn bash_lento_la_primera_vez(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a.contains(ORDEN_DEL_SISTEMA)) {
            let antes = PREGUNTAS_AL_BASH.with(|n| n.replace(n.get() + 1));
            if antes == 0 {
                return DesenlaceDeOrden::Agotada;
            }
        }
        bash_de_aqui(argumentos)
    }

    /// Un bash que no contesta nunca a tiempo.
    fn bash_que_no_contesta(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a.contains(ORDEN_DEL_SISTEMA)) {
            PREGUNTAS_AL_BASH.with(|n| n.set(n.get() + 1));
            return DesenlaceDeOrden::Agotada;
        }
        bash_de_aqui(argumentos)
    }

    /// Un bash que contesta a tiempo, pero con un error.
    fn bash_que_falla(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a.contains(ORDEN_DEL_SISTEMA)) {
            PREGUNTAS_AL_BASH.with(|n| n.set(n.get() + 1));
            return DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "código 1".into(),
                salida: String::new(),
                errores: "roto".into(),
            };
        }
        bash_de_aqui(argumentos)
    }

    /// Si el bash recién copiado tarda la primera vez, se le pregunta otra vez, una sola, y se
    /// avisa; si tampoco contesta a la segunda, no se empieza. Si contesta a tiempo con un error,
    /// no se le pregunta otra vez.
    #[test]
    fn si_el_bash_tarda_la_primera_vez_se_le_pregunta_otra_vez() {
        type Responder = fn(&[String]) -> DesenlaceDeOrden;
        for (responder, empieza, preguntas) in [
            (bash_lento_la_primera_vez as Responder, true, 2),
            (bash_que_no_contesta, false, 2),
            (bash_que_falla, false, 1),
        ] {
            PREGUNTAS_AL_BASH.with(|n| n.set(0));
            let carpeta_temporal = tempfile::tempdir().unwrap();
            let config = config_con_nombres();
            let (lanzador, _) = falso(responder);
            let terminal = crate::terminal::TerminalDeMentira::default();

            let carpeta = CarpetaLocal::empezar(
                &config,
                carpeta_temporal.path(),
                lanzador,
                &BTreeMap::new(),
                &terminal,
            );

            assert_eq!(carpeta.is_ok(), empieza);
            assert_eq!(PREGUNTAS_AL_BASH.with(std::cell::Cell::get), preguntas);
            let avisos = terminal.avisos();
            assert_eq!(avisos.len(), preguntas - 1, "{avisos:?}");
            assert!(avisos.iter().all(|a| a.contains("otra vez")), "{avisos:?}");
        }
    }

    #[test]
    fn el_bash_de_wsl_se_rechaza_y_no_deja_la_carpeta() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let (lanzador, _) = falso(|_| termina("linux-gnu\n"));

        let resultado = CarpetaLocal::empezar(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        );

        if cfg!(windows) {
            let fallo = resultado.err().unwrap();
            assert!(fallo.to_string().contains("WSL"), "{fallo}");
            assert!(!carpeta.path().join(CARPETA_DE_COMPROBACION).exists());
        } else {
            assert!(resultado.is_ok());
        }
    }

    /// Los argumentos con el valor de `--tareas-en-uso` cambiado por `N`.
    fn sin_lo_en_uso(argumentos: &[String]) -> Vec<String> {
        let mut cambiados = argumentos.to_vec();
        for indice in 1..cambiados.len() {
            if cambiados[indice - 1] == crate::argumentos::OPCION_TAREAS_EN_USO {
                cambiados[indice] = "N".into();
            }
        }
        cambiados
    }

    /// Sin grupo de control, la cuota del ayudante es la misma parte que sería el tope del grupo,
    /// con lo que está en uso y el espacio de usuarios; si no queda bastante, exigiendo no se lanza
    /// (cambio de contrato de la 1.7.0: antes era así siempre).
    #[test]
    fn la_cuota_sin_grupo_es_la_misma_parte_que_la_del_grupo() {
        let config = ComprobacionLocal {
            hilos_maximos: 600,
            ..config_en_espacio_de_nombres()
        };
        let cuota = CuotaDeProcesos {
            tope: Some(628),
            en_uso: 10,
        };
        assert_eq!(
            cuota_del_codigo(&config, cuota, Some(7)),
            Ok(CuotaDelCodigo {
                tareas_del_codigo: 309,
                tareas_en_uso: 10,
                espacio_de_usuarios_de_fuera: Some(7),
            })
        );
        assert_eq!(
            topes_del_grupo(&config, cuota).map(|topes| topes.tareas),
            Ok(309)
        );
        let corta = CuotaDeProcesos {
            tope: Some(100),
            en_uso: 80,
        };
        let exigiendo = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..config.clone()
        };
        assert!(cuota_del_codigo(&exigiendo, corta, Some(7)).is_err());
        assert!(topes_del_grupo(&exigiendo, corta).is_err());
        assert_eq!(escasez(&config, cuota), None);
        let sin_tope = CuotaDeProcesos {
            tope: None,
            en_uso: 10,
        };
        assert_eq!(
            cuota_del_codigo(&config, sin_tope, None).map(|cuota| cuota.tareas_del_codigo),
            Ok(600)
        );
    }

    /// De fábrica, si no queda bastante cuota, el código va con la parte de lo libre que quepa, con
    /// grupo o sin él, y la cuota escasa se cuenta entre lo que falta. Antes de la 1.7.0 no se lanzaba.
    #[test]
    fn de_fabrica_con_poca_cuota_el_codigo_va_con_lo_que_quepa() {
        let config = ComprobacionLocal {
            hilos_maximos: 600,
            ..config_en_espacio_de_nombres()
        };
        let corta = CuotaDeProcesos {
            tope: Some(100),
            en_uso: 80,
        };
        assert_eq!(
            cuota_del_codigo(&config, corta, Some(7)),
            Ok(CuotaDelCodigo {
                tareas_del_codigo: 10,
                tareas_en_uso: 80,
                espacio_de_usuarios_de_fuera: Some(7),
            })
        );
        assert_eq!(
            topes_del_grupo(&config, corta).map(|topes| topes.tareas),
            Ok(10)
        );
        assert_eq!(escasez(&config, corta), Some(Carencia::CuotaEscasa));
        let agotada = CuotaDeProcesos {
            tope: Some(100),
            en_uso: 300,
        };
        assert_eq!(
            topes_del_grupo(&config, agotada).map(|topes| topes.tareas),
            Ok(cuota_de_procesos::TAREAS_SIN_EXIGIR)
        );
    }

    /// Con `espacio_de_nombres`, un envoltorio corto y sin grupo de control, que tiene sus
    /// propias pruebas.
    fn config_en_espacio_de_nombres() -> ComprobacionLocal {
        ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            envoltorio: vec!["unshare".into(), "--net".into(), "--".into()],
            // Sin respaldo: estas pruebas son de un equipo donde no funciona ningún envoltorio;
            // el de bwrap tiene la suya (`si_el_envoltorio_no_funciona_se_prueba_el_de_respaldo`).
            envoltorio_de_respaldo: Vec::new(),
            grupo_de_control: Vec::new(),
            ..config_con_nombres()
        }
    }

    /// Con `espacio_de_nombres`, cada orden va dentro del envoltorio y, detrás de él, a través del
    /// ayudante con las reglas de ficheros: las de lectura de la configuración, con `{HOME}`
    /// sustituido, y la carpeta de cachés para escribir. Sin él, la orden va tal cual.
    #[test]
    fn con_espacio_de_nombres_cada_orden_va_dentro_del_envoltorio_y_del_ayudante() {
        let config = ComprobacionLocal {
            lectura_del_codigo: vec!["/usr".into(), "{HOME}/.rustup".into()],
            ..config_en_espacio_de_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let sistema = BTreeMap::from([("HOME".to_string(), "/home/u".to_string())]);
        let cache = Path::new("/c/.cache");

        let prefijo = prefijo_de_aislamiento(&config, &lanzador, cache, &sistema).unwrap();
        let argumentos = argumentos_de_la_orden(
            &prefijo.para(Path::new("/c/x")),
            &config,
            "/c/nombres.sh",
            "cargo test",
        );

        // Sin grupo de control va la cuota del ayudante; lo que está en uso cambia entre dos
        // medidas, así que se compara sin su valor.
        let cuota = cuota_del_codigo(
            &config,
            cuota_de_procesos::medir().unwrap(),
            espacio_de_usuarios_propio(),
        )
        .unwrap();
        let mut esperados = config.envoltorio.clone();
        esperados.extend(prefijo_del_ayudante(
            AYUDANTE_FALSO,
            &reglas_del_codigo(&config, cache, &sistema)
                .con_carpeta_de_la_orden(Some("/c/x".into())),
            &reglas_de_procesos(&config, EspaciosDeFuera::de_este_proceso(), None)
                .con_cuota(Some(cuota)),
            config.exigencia(),
        ));
        esperados.extend(config.interprete_efectivo());
        esperados.push(con_los_nombres("/c/nombres.sh", "cargo test"));
        assert_eq!(sin_lo_en_uso(&argumentos), sin_lo_en_uso(&esperados));
        assert_eq!(argumentos[3..5], [AYUDANTE_FALSO, "--lanzar-aislado"]);
        let pares: Vec<[&str; 2]> = argumentos
            .windows(2)
            .map(|par| [par[0].as_str(), par[1].as_str()])
            .collect();
        assert!(
            pares.contains(&["--escribir", "/c/.cache"]),
            "{argumentos:?}"
        );
        assert!(pares.contains(&["--leer", "/usr"]), "{argumentos:?}");
        assert!(
            pares.contains(&["--leer", "/home/u/.rustup"]),
            "{argumentos:?}"
        );
        let sin_aislar = prefijo_de_aislamiento(&config_con_nombres(), &lanzador, cache, &sistema)
            .unwrap()
            .para(Path::new("/c/x"));
        assert!(sin_aislar.is_empty());
        assert_eq!(
            argumentos_de_la_orden(&sin_aislar, &config_con_nombres(), "/c/nombres.sh", "x")[0],
            config.interprete_efectivo()[0]
        );
    }

    /// Las reglas del código: lo configurado con las variables sustituidas, sin lo que cita una
    /// variable que no existe ni lo que se repite, y la carpeta de cachés para escribir, la última.
    #[test]
    fn las_reglas_del_codigo_sustituyen_las_variables_y_escriben_en_la_cache() {
        let config = ComprobacionLocal {
            lectura_del_codigo: vec![
                "/usr".into(),
                "{HOME}/.rustup".into(),
                "{NADA}/x".into(),
                "{CARGO_HOME}/config.toml".into(),
                "{HOME}/.cargo/config.toml".into(),
                "/usr".into(),
            ],
            escritura_del_codigo: vec!["/dev/null".into()],
            carpetas_tapadas: vec!["/run".into(), "{HOME}/.docker".into(), "{NADA}".into()],
            ..ComprobacionLocal::default()
        };
        let sistema = BTreeMap::from([
            ("HOME".to_string(), "/home/u".to_string()),
            ("CARGO_HOME".to_string(), "/home/u/.cargo".to_string()),
        ]);

        let reglas = reglas_del_codigo(&config, Path::new("/t/.cache"), &sistema);

        assert_eq!(
            reglas,
            ReglasDeFicheros::nuevas(
                vec![
                    "/usr".into(),
                    "/home/u/.rustup".into(),
                    "/home/u/.cargo/config.toml".into()
                ],
                vec!["/dev/null".into(), "/t/.cache".into()],
            )
            .con_tapadas(vec!["/run".into(), "/home/u/.docker".into()])
            .con_tamano_de_las_tapadas(Some(512 * 1024 * 1024))
            .con_sockets_unix_con_tapas(true)
        );
    }

    /// Las carpetas que se tapan de fábrica son las de los sockets del equipo, en Linux; en
    /// Windows, ninguna.
    #[test]
    fn de_fabrica_se_tapan_las_carpetas_de_los_sockets_en_linux() {
        let esperadas: &[&str] = if cfg!(windows) {
            &[]
        } else {
            &[
                "/run",
                "/var/run",
                "/tmp",
                "/var/tmp",
                "/dev/shm",
                "/var/snap/lxd/common/lxd",
                "/var/lib/lxd",
                "/var/lib/incus",
            ]
        };
        assert_eq!(ComprobacionLocal::default().carpetas_tapadas, esperadas);
    }

    /// En cada orden, el ayudante recibe para leer los ficheros de la configuración que existen en
    /// las carpetas que contienen a la suya, delante del separador; los que no existen, no.
    #[test]
    fn el_ayudante_recibe_los_ficheros_de_los_antepasados_que_existen() {
        let proyecto = tempfile::tempdir().unwrap();
        let copia = proyecto.path().join("copias").join("una");
        std::fs::create_dir_all(&copia).unwrap();
        let manifiesto = proyecto.path().join("Cargo.toml");
        std::fs::write(&manifiesto, "[package]").unwrap();
        let config = ComprobacionLocal {
            carpetas_tapadas: Vec::new(),
            ..config_en_espacio_de_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let prefijo =
            prefijo_de_aislamiento(&config, &lanzador, Path::new("/c/.cache"), &BTreeMap::new())
                .unwrap();

        let argumentos = prefijo.para(&copia);

        let leidos: Vec<&String> = argumentos
            .windows(2)
            .filter(|par| par[0] == OPCION_LEER_DE_UN_ANTEPASADO)
            .map(|par| &par[1])
            .collect();
        // El primero, el del antepasado más hondo; detrás, los que haya más arriba en este equipo.
        assert_eq!(
            leidos.first(),
            Some(&&manifiesto.display().to_string()),
            "{argumentos:?}"
        );
        assert!(leidos.iter().all(|ruta| Path::new(ruta).is_file()));
        assert!(leidos
            .iter()
            .all(|ruta| !Path::new(ruta).starts_with(&copia)));
        let separador = argumentos.iter().rposition(|a| a == "--").unwrap();
        let posicion = argumentos
            .iter()
            .position(|a| a == OPCION_LEER_DE_UN_ANTEPASADO)
            .unwrap();
        assert!(posicion < separador, "{argumentos:?}");

        let sin_ficheros = ComprobacionLocal {
            ficheros_de_los_antepasados: Vec::new(),
            ..config
        };
        let prefijo = prefijo_de_aislamiento(
            &sin_ficheros,
            &lanzador,
            Path::new("/c/.cache"),
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(!prefijo
            .para(&copia)
            .contains(&OPCION_LEER_DE_UN_ANTEPASADO.to_string()));
    }

    /// Sin el marcador de bwrap, el ayudante recibe las carpetas que tapa y el envoltorio queda
    /// igual en cualquier carpeta.
    #[test]
    fn sin_el_marcador_tapa_el_ayudante() {
        let config = ComprobacionLocal {
            carpetas_tapadas: vec!["/run".into(), "/tmp".into()],
            ..config_en_espacio_de_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let prefijo =
            prefijo_de_aislamiento(&config, &lanzador, Path::new("/c/.cache"), &BTreeMap::new())
                .unwrap();

        let argumentos = prefijo.para(Path::new("/c/x"));

        assert_eq!(argumentos[..3], config.envoltorio[..]);
        let pares: Vec<[&str; 2]> = argumentos
            .windows(2)
            .map(|par| [par[0].as_str(), par[1].as_str()])
            .collect();
        assert!(pares.contains(&["--tapar", "/run"]), "{argumentos:?}");
        assert!(pares.contains(&["--tapar", "/tmp"]), "{argumentos:?}");
        // En otra carpeta, lo mismo salvo la carpeta de la orden, que el ayudante comprueba.
        let otra = prefijo.para(Path::new("/otra"));
        let sin_la_carpeta = |argumentos: &[String], carpeta: &str| -> Vec<String> {
            let quitar = [OPCION_CARPETA_DE_LA_ORDEN.to_string(), carpeta.to_string()];
            let posicion = argumentos
                .windows(2)
                .position(|par| par == quitar)
                .expect("la carpeta de la orden");
            [&argumentos[..posicion], &argumentos[posicion + 2..]].concat()
        };
        assert_eq!(
            sin_la_carpeta(&argumentos, "/c/x"),
            sin_la_carpeta(&otra, "/otra")
        );
    }

    /// Con el marcador, tapa bwrap: el marcador pasa a ser un `--tmpfs` por carpeta tapada y un
    /// `--bind` de lo que la orden necesita de dentro, su carpeta incluida, y el ayudante no tapa
    /// nada. Lo que no cuelga de una tapada no se vuelve a montar.
    #[test]
    fn con_el_marcador_tapa_bwrap_y_conserva_la_carpeta_de_la_orden() {
        let tapada = tempfile::tempdir().unwrap();
        let tapada_canonica = std::fs::canonicalize(tapada.path()).unwrap();
        let (trabajo, cache) = (tapada.path().join("trabajo"), tapada.path().join(".cache"));
        std::fs::create_dir(&trabajo).unwrap();
        std::fs::create_dir(&cache).unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            envoltorio: vec![
                "bwrap".into(),
                "--unshare-net".into(),
                MARCADOR_TAPAS_DE_BWRAP.into(),
                "--".into(),
            ],
            carpetas_tapadas: vec![tapada.path().display().to_string()],
            lectura_del_codigo: vec![fuera.path().display().to_string()],
            grupo_de_control: Vec::new(),
            ..config_con_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let prefijo = prefijo_de_aislamiento(&config, &lanzador, &cache, &BTreeMap::new()).unwrap();

        let argumentos = prefijo.para(&trabajo);

        let texto = |ruta: PathBuf| ruta.display().to_string();
        let mut esperados: Vec<String> = vec!["bwrap".into(), "--unshare-net".into()];
        esperados.extend([
            "--unshare-pid".into(),
            "--unshare-ipc".into(),
            "--proc".into(),
            "/proc".into(),
            "--remount-ro".into(),
            "/proc".into(),
            "--size".into(),
            (512 * 1024 * 1024).to_string(),
            "--tmpfs".into(),
            texto(tapada_canonica.clone()),
            "--bind".into(),
            texto(tapada_canonica.join(".cache")),
            texto(tapada_canonica.join(".cache")),
            "--bind".into(),
            texto(tapada_canonica.join("trabajo")),
            texto(tapada_canonica.join("trabajo")),
            "--".into(),
            AYUDANTE_FALSO.into(),
            "--lanzar-aislado".into(),
        ]);
        assert_eq!(argumentos[..esperados.len()], esperados[..]);
        assert!(
            !argumentos.contains(&"--tapar".to_string()),
            "{argumentos:?}"
        );
        assert!(!argumentos.contains(&MARCADOR_TAPAS_DE_BWRAP.to_string()));
        // Que bwrap la tapó solo se comprueba en Unix, donde hay dispositivos que comparar.
        let comprobada = argumentos.windows(2).any(|par| {
            par[0] == "--tapada-por-el-envoltorio"
                && par[1].ends_with(&format!(":{}", texto(tapada_canonica.clone())))
        });
        assert_eq!(comprobada, cfg!(unix), "{argumentos:?}");
    }

    /// Con la caché de una entrega, la orden escribe en ella y no en la común: lo dicen tanto las
    /// reglas del ayudante (`--escribir`) como los montajes de bwrap, que montan solo la suya.
    #[test]
    fn con_su_cache_la_orden_escribe_solo_en_la_de_su_entrega() {
        let tapada = tempfile::tempdir().unwrap();
        let tapada_canonica = std::fs::canonicalize(tapada.path()).unwrap();
        let (trabajo, cache) = (tapada.path().join("trabajo"), tapada.path().join(".cache"));
        let suya = cache.join("E01-semilla-42");
        std::fs::create_dir(&trabajo).unwrap();
        std::fs::create_dir_all(&suya).unwrap();
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            envoltorio: vec![
                "bwrap".into(),
                "--unshare-net".into(),
                MARCADOR_TAPAS_DE_BWRAP.into(),
                "--".into(),
            ],
            carpetas_tapadas: vec![tapada.path().display().to_string()],
            grupo_de_control: Vec::new(),
            ..config_con_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let prefijo = prefijo_de_aislamiento(&config, &lanzador, &cache, &BTreeMap::new()).unwrap();

        let argumentos = prefijo.para_con_su_cache(&trabajo, (&cache, &suya));

        let texto = |ruta: PathBuf| ruta.display().to_string();
        let montada = |ruta: String| {
            argumentos
                .windows(3)
                .any(|tres| tres[0] == "--bind" && tres[1] == ruta && tres[2] == ruta)
        };
        let escribe = |ruta: String| {
            argumentos
                .windows(2)
                .any(|par| par[0] == OPCION_ESCRIBIR && par[1] == ruta)
        };
        assert!(
            montada(texto(tapada_canonica.join(".cache").join("E01-semilla-42"))),
            "{argumentos:?}"
        );
        assert!(
            !montada(texto(tapada_canonica.join(".cache"))),
            "{argumentos:?}"
        );
        assert!(escribe(suya.display().to_string()), "{argumentos:?}");
        assert!(!escribe(cache.display().to_string()), "{argumentos:?}");
    }

    /// El ayudante recibe los espacios de Programator, el tope de memoria de la configuración y
    /// el de disco como tope de cada fichero, y la tapada su tamaño, en bytes. Sin grupo de
    /// control, no se le pide comprobar ninguno.
    #[test]
    fn el_ayudante_recibe_los_topes_y_los_espacios_de_fuera() {
        let config = ComprobacionLocal {
            memoria_maxima_mib: 100,
            hilos_maximos: 7,
            tamano_de_las_tapadas_mib: 3,
            disco_maximo_mib: 10,
            ..config_en_espacio_de_nombres()
        };
        let espacios = EspaciosDeFuera {
            procesos: Some(42),
            ipc: Some(43),
        };
        let procesos = reglas_de_procesos(&config, espacios, None);
        assert_eq!(
            procesos,
            ReglasDeProcesos::nuevas(espacios, Some(100), None).con_fichero_maximo_mib(Some(10))
        );
        let reglas = reglas_del_codigo(&config, Path::new("/c"), &BTreeMap::new());
        assert_eq!(reglas.tamano_de_las_tapadas(), Some(3 * 1024 * 1024));
        let (lanzador, _) = falso(bash_de_aqui);
        let argumentos =
            prefijo_de_aislamiento(&config, &lanzador, Path::new("/c"), &BTreeMap::new())
                .unwrap()
                .para(Path::new("/c/x"));
        let pares: Vec<[&str; 2]> = argumentos
            .windows(2)
            .map(|par| [par[0].as_str(), par[1].as_str()])
            .collect();
        assert!(
            pares.contains(&["--memoria-maxima-mib", "100"]),
            "{argumentos:?}"
        );
        assert!(
            pares.contains(&["--fichero-maximo-mib", "10"]),
            "{argumentos:?}"
        );
        assert!(
            !pares.iter().any(|par| par[0] == "--tareas-del-grupo"),
            "{argumentos:?}"
        );
        // Sin grupo, la parte de los procesos de tu usuario la pone el ayudante.
        assert!(
            pares.contains(&["--tareas-del-codigo", "7"]),
            "{argumentos:?}"
        );
        assert!(
            pares.iter().any(|par| par[0] == "--tareas-en-uso"),
            "{argumentos:?}"
        );
        for opcion in [
            "--espacio-de-procesos-de-fuera",
            "--espacio-ipc-de-fuera",
            "--espacio-de-usuarios-de-fuera",
        ] {
            assert_eq!(
                pares.iter().any(|par| par[0] == opcion),
                cfg!(target_os = "linux"),
                "{opcion}: {argumentos:?}"
            );
        }
    }

    /// Con grupo de control, delante del envoltorio van `env` con las variables del gestor de
    /// usuario, el grupo con sus topes y otro `env` que las quita, y el ayudante comprueba esos
    /// topes. Sin grupo, o sin `espacio_de_nombres`, nada.
    #[test]
    fn con_grupo_de_control_va_delante_del_envoltorio_con_sus_topes() {
        let config = ComprobacionLocal {
            memoria_maxima_mib: 100,
            hilos_maximos: 7,
            grupo_de_control: vec![
                "systemd-run".into(),
                "-p".into(),
                "TasksMax={hilos_maximos}".into(),
                "-p".into(),
                "MemoryMax={memoria_maxima_mib}M".into(),
            ],
            ..config_en_espacio_de_nombres()
        };
        let sistema = BTreeMap::from([
            ("XDG_RUNTIME_DIR".to_string(), "/run/user/7".to_string()),
            ("HOME".to_string(), "/home/u".to_string()),
        ]);
        let (lanzador, _) = falso(bash_de_aqui);

        let argumentos = prefijo_de_aislamiento(&config, &lanzador, Path::new("/c"), &sistema)
            .unwrap()
            .para(Path::new("/c/x"));

        let delante: Vec<&str> = argumentos.iter().take(16).map(String::as_str).collect();
        assert_eq!(
            delante,
            [
                "env",
                "XDG_RUNTIME_DIR=/run/user/7",
                "systemd-run",
                "-p",
                "TasksMax=7",
                "-p",
                "MemoryMax=100M",
                "env",
                "-u",
                "XDG_RUNTIME_DIR",
                "-u",
                "DBUS_SESSION_BUS_ADDRESS",
                "-u",
                "INVOCATION_ID",
                "unshare",
                "--net",
            ]
        );
        let pares: Vec<[&str; 2]> = argumentos
            .windows(2)
            .map(|par| [par[0].as_str(), par[1].as_str()])
            .collect();
        for par in [
            ["--tareas-del-grupo", "7"],
            ["--memoria-del-grupo-mib", "100"],
        ] {
            assert!(pares.contains(&par), "{argumentos:?}");
        }
        // Con el grupo, el tope de tareas es el suyo: el ayudante no se pone otro.
        assert!(
            !pares.iter().any(|par| par[0] == "--tareas-del-codigo"),
            "{argumentos:?}"
        );
        let sin_grupo =
            prefijo_de_aislamiento_sin_grupo(&config, &lanzador, Path::new("/c"), &sistema)
                .unwrap()
                .para(Path::new("/c/x"));
        assert_eq!(sin_grupo[0], "unshare", "{sin_grupo:?}");
        assert!(!sin_grupo.iter().any(|a| a == "--tareas-del-grupo"));
        assert!(
            sin_grupo
                .windows(2)
                .any(|par| par[0] == "--tareas-del-codigo" && par[1] == "7"),
            "{sin_grupo:?}"
        );
        let sin_espacio = ComprobacionLocal {
            aislamiento: Aislamiento::Ninguno,
            ..config.clone()
        };
        let topes = topes_del_grupo(&config, CuotaDeProcesos::SIN_TOPE).unwrap();
        assert!(argumentos_del_grupo(&sin_espacio, &sistema, topes).is_empty());
    }

    /// Una orden que falla si va en el grupo de control, como un systemd sin delegación.
    fn falla_en_el_grupo(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "systemd-run") {
            return DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "código 1".into(),
                salida: String::new(),
                errores: "Failed to connect to bus".into(),
            };
        }
        bash_de_aqui(argumentos)
    }

    /// Si el grupo de control funciona, se queda; si no, se prueba sin él, y se dice por qué; si
    /// tampoco, el detalle del fallo. Sin grupo en la configuración, se prueba una sola vez.
    #[test]
    fn el_prefijo_probado_va_sin_grupo_solo_si_el_grupo_no_funciona() {
        let config = ComprobacionLocal {
            grupo_de_control: vec!["systemd-run".into()],
            ..config_en_espacio_de_nombres()
        };
        let carpeta = Path::new("/c/x");
        let sistema = BTreeMap::new();

        let (mut lanzador, llamadas) = falso(bash_de_aqui);
        let probado = prefijo_probado(
            &config,
            &mut lanzador,
            Path::new("/c"),
            &sistema,
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();
        assert_eq!(probado.sin_grupo, None);
        assert_eq!(probado.prefijo.para(carpeta)[0], "env");
        assert_eq!(llamadas.borrow().len(), 1);

        let (mut lanzador, llamadas) = falso(falla_en_el_grupo);
        let probado = prefijo_probado(
            &config,
            &mut lanzador,
            Path::new("/c"),
            &sistema,
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            probado.sin_grupo.as_deref(),
            Some("terminó con el código 1: Failed to connect to bus")
        );
        assert_eq!(probado.prefijo.para(carpeta)[0], "unshare");
        assert_eq!(llamadas.borrow().len(), 2);

        let sin_grupo = config_en_espacio_de_nombres();
        let (mut lanzador, llamadas) = falso(falla_en_el_grupo);
        let probado = prefijo_probado(
            &sin_grupo,
            &mut lanzador,
            Path::new("/c"),
            &sistema,
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();
        assert_eq!(probado.sin_grupo, None);
        assert_eq!(llamadas.borrow().len(), 1);
    }

    /// Una orden que falla si va con `unshare`, como en Ubuntu 24.04 sin cambiar nada.
    fn falla_con_unshare(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "unshare") {
            return DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "código 1".into(),
                salida: String::new(),
                errores: "unshare: write failed /proc/self/uid_map: Operation not permitted".into(),
            };
        }
        bash_de_aqui(argumentos)
    }

    /// Una orden que falla con `unshare` y, sin él, porque el ayudante no la aísla.
    fn falla_con_unshare_y_sin_el(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "unshare") {
            return falla_con_unshare(argumentos);
        }
        DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(125),
            estado: "código 125".into(),
            salida: String::new(),
            errores: "no se pudo cargar el filtro de sockets ni tapar las carpetas".into(),
        }
    }

    /// Si no funciona ni el envoltorio ni la orden sin él, el motivo dice los dos: el de fondo
    /// suele ser el de sin envoltorio.
    #[test]
    fn sin_ningun_prefijo_el_motivo_dice_tambien_el_de_sin_envoltorio() {
        let config = ComprobacionLocal {
            envoltorio_de_respaldo: Vec::new(),
            ..config_en_espacio_de_nombres()
        };
        let (mut lanzador, _) = falso(falla_con_unshare_y_sin_el);

        let detalle = prefijo_probado(
            &config,
            &mut lanzador,
            Path::new("/c"),
            &BTreeMap::new(),
            Path::new("/c/x"),
            &[],
        )
        .unwrap()
        .unwrap_err();

        assert!(detalle.contains("uid_map"), "{detalle}");
        assert!(detalle.contains("filtro de sockets ni tapar"), "{detalle}");
    }

    /// Una orden que falla si va con `unshare` o con `bwrap`: sin bwrap instalado.
    fn falla_con_unshare_y_bwrap(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "bwrap") {
            return DesenlaceDeOrden::NoSeLanzo("No such file or directory".into());
        }
        falla_con_unshare(argumentos)
    }

    /// Si el envoltorio no funciona, se prueba el de respaldo (de fábrica, bwrap), también
    /// exigiendo, y si funciona va con él y sin la carencia de la red; si tampoco, de fábrica va
    /// sin envoltorio, y exigiendo no va. Vacío, el respaldo no se prueba.
    #[test]
    fn si_el_envoltorio_no_funciona_se_prueba_el_de_respaldo() {
        let carpeta = Path::new("/c/x");
        let sistema = BTreeMap::new();
        let probar = |config: &ComprobacionLocal, responder| {
            let (mut lanzador, llamadas) = falso(responder);
            let probado = prefijo_probado(
                config,
                &mut lanzador,
                Path::new("/c"),
                &sistema,
                carpeta,
                &[],
            )
            .unwrap();
            let llamadas = llamadas.borrow().len();
            (probado, llamadas)
        };
        let de_fabrica = ComprobacionLocal {
            envoltorio_de_respaldo: ComprobacionLocal::default().envoltorio_de_respaldo,
            ..config_en_espacio_de_nombres()
        };
        assert_eq!(de_fabrica.envoltorio_de_respaldo[0], "bwrap");
        let exigiendo = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..de_fabrica.clone()
        };

        for config in [&de_fabrica, &exigiendo] {
            let (probado, llamadas) = probar(config, falla_con_unshare);
            let probado = probado.unwrap();
            assert_eq!(probado.prefijo.para(carpeta)[0], "bwrap");
            assert!(!probado
                .prefijo
                .carencias()
                .contains(&Carencia::SinRedPropia));
            assert_eq!(llamadas, 2);
        }

        let (probado, llamadas) = probar(&de_fabrica, falla_con_unshare_y_bwrap);
        let probado = probado.unwrap();
        assert_ne!(probado.prefijo.para(carpeta)[0], "bwrap");
        assert!(probado
            .prefijo
            .carencias()
            .contains(&Carencia::SinRedPropia));
        assert_eq!(llamadas, 3);
        let (probado, _) = probar(&exigiendo, falla_con_unshare_y_bwrap);
        let detalle = probado.unwrap_err();
        assert!(detalle.contains("uid_map"), "{detalle}");
        assert!(detalle.contains("No such file or directory"), "{detalle}");

        let sin_respaldo = ComprobacionLocal {
            envoltorio_de_respaldo: Vec::new(),
            ..de_fabrica
        };
        let (probado, llamadas) = probar(&sin_respaldo, falla_con_unshare);
        assert_ne!(probado.unwrap().prefijo.para(carpeta)[0], "bwrap");
        assert_eq!(llamadas, 2);
    }

    /// El respaldo de fábrica es el bwrap del ejemplo, con la marca de las tapas que entiende el
    /// ayudante.
    #[cfg(target_os = "linux")]
    #[test]
    fn el_respaldo_de_fabrica_lleva_la_marca_de_las_tapas() {
        let respaldo = ComprobacionLocal::default().envoltorio_de_respaldo;
        assert!(respaldo
            .iter()
            .any(|a| a == crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP));
        let marca = respaldo
            .iter()
            .position(|a| a == crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP);
        let raiz = respaldo.iter().position(|a| a == "--ro-bind");
        assert!(raiz < marca, "{respaldo:?}");
    }

    /// Una orden que falla si no va en el grupo de control.
    fn falla_sin_el_grupo(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "systemd-run") {
            return bash_de_aqui(argumentos);
        }
        DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(1),
            estado: "código 1".into(),
            salida: String::new(),
            errores: "roto".into(),
        }
    }

    /// Si el grupo de control lanza la orden sin sus topes, se prueba sin él, que se pone el tope
    /// de tareas, y se dice por qué; si sin él no funciona, se queda el del grupo.
    #[test]
    fn con_el_grupo_sin_sus_topes_se_prueba_sin_el() {
        let config = ComprobacionLocal {
            grupo_de_control: vec!["systemd-run".into()],
            ..config_en_espacio_de_nombres()
        };
        let carpeta = Path::new("/c/x");
        let sistema = BTreeMap::new();
        let probar = |responder| {
            let (mut lanzador, llamadas) = falso(responder);
            lanzador.vigilancia.carencias = vec![Carencia::SinGrupoDeControl];
            let probado = prefijo_probado(
                &config,
                &mut lanzador,
                Path::new("/c"),
                &sistema,
                carpeta,
                &[],
            )
            .unwrap()
            .unwrap();
            let llamadas = llamadas.borrow().len();
            (probado, llamadas)
        };

        let (probado, llamadas) = probar(bash_de_aqui);
        assert_eq!(probado.prefijo.para(carpeta)[0], "unshare");
        assert_eq!(
            probado.sin_grupo,
            Some(crate::banco::mensajes::mensaje_grupo_sin_topes())
        );
        assert_eq!(llamadas, 2);

        let (probado, llamadas) = probar(falla_sin_el_grupo);
        assert_eq!(probado.prefijo.para(carpeta)[0], "env");
        assert_eq!(probado.sin_grupo, None);
        assert_eq!(llamadas, 2);
    }

    #[test]
    fn el_envoltorio_se_prueba_solo_antes_que_el_interprete() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_en_espacio_de_nombres();
        let (lanzador, llamadas) = falso(bash_de_aqui);

        let carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        );

        assert!(carpeta.is_ok());
        let primera = llamadas.borrow()[0].0.clone();
        assert_eq!(
            primera[..5],
            ["unshare", "--net", "--", AYUDANTE_FALSO, "--lanzar-aislado"]
        );
        assert_eq!(primera[primera.len() - 2..], ["--", ORDEN_QUE_NO_HACE_NADA]);
    }

    /// Si el grupo de control no funciona, la tanda sigue sin él, con las órdenes sin grupo, y se
    /// avisa una vez.
    #[test]
    fn sin_grupo_de_control_la_tanda_sigue_sin_el_y_se_avisa() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = ComprobacionLocal {
            grupo_de_control: vec!["systemd-run".into()],
            ..config_en_espacio_de_nombres()
        };
        let (lanzador, llamadas) = falso(falla_en_el_grupo);
        let terminal = crate::terminal::TerminalDeMentira::default();

        let carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &terminal,
        );

        assert!(carpeta.is_ok());
        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("Failed to connect to bus"), "{avisos:?}");
        let tercera = llamadas.borrow()[2].0.clone();
        assert_eq!(tercera[0], "unshare", "{tercera:?}");
    }

    /// Ubuntu 24.04 prohíbe los espacios de nombres a los usuarios normales: tiene que decirse
    /// eso, y no que el intérprete no responde.
    #[test]
    fn si_el_envoltorio_falla_se_explica_y_no_queda_la_carpeta() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = config_en_espacio_de_nombres();
        let (lanzador, _) = falso(|_| DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(1),
            estado: "código 1".into(),
            salida: String::new(),
            errores: "unshare: write failed /proc/self/uid_map: Operation not permitted".into(),
        });

        let fallo = CarpetaLocal::empezar(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .err()
        .unwrap()
        .to_string();

        assert!(fallo.contains("no se pudo aislar"), "{fallo}");
        assert!(fallo.contains("Operation not permitted"), "{fallo}");
        assert!(!carpeta.path().join(CARPETA_DE_COMPROBACION).exists());
    }

    /// Una orden que falla si va en el envoltorio `unshare`, como en Ubuntu 24.04, y en el grupo de
    /// control, como un systemd sin delegación; sin ellos, el ayudante dice que le falta Landlock.
    fn sin_espacios_de_nombres(argumentos: &[String]) -> DesenlaceDeOrden {
        if argumentos.iter().any(|a| a == "unshare") {
            return DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "código 1".into(),
                salida: String::new(),
                errores: "unshare: write failed /proc/self/uid_map: Operation not permitted".into(),
            };
        }
        falla_en_el_grupo(argumentos)
    }

    /// De fábrica, si el envoltorio no funciona, el código va sin él, solo con el ayudante: la
    /// tanda empieza y se avisa una vez de que va sin red propia, con lo que el ayudante dijo que le
    /// faltaba. Antes de la 1.7.0 la tanda no empezaba.
    #[test]
    fn de_fabrica_sin_envoltorio_la_tanda_sigue_y_se_avisa() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = config_en_espacio_de_nombres();
        let (mut lanzador, llamadas) = falso(sin_espacios_de_nombres);
        lanzador.vigilancia.carencias = vec![Carencia::SinLandlock];
        let terminal = crate::terminal::TerminalDeMentira::default();
        let avisos = AvisosDeLaSesion::default();

        let empezada = CarpetaLocal::empezar_con_avisos(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            (&terminal, &avisos),
        );

        assert!(empezada.is_ok(), "{:?}", empezada.err());
        let segunda = llamadas.borrow()[1].0.clone();
        assert_eq!(
            segunda[..2],
            [AYUDANTE_FALSO, "--lanzar-aislado"],
            "{segunda:?}"
        );
        let dichos = terminal.avisos();
        assert!(
            dichos.iter().any(|a| a.contains("espacio de red propio")),
            "{dichos:?}"
        );
        assert!(dichos.iter().any(|a| a.contains("Landlock")), "{dichos:?}");
        // Una vez cada una, aunque el ayudante lo diga en cada orden.
        assert_eq!(dichos.len(), 2, "{dichos:?}");
        drop(empezada);
        assert_eq!(terminal.avisos().len(), 2);
    }

    /// Si el ayudante dice tras una orden que quedan carpetas de los sockets sin tapar, el aviso del
    /// banco las nombra todas, como las dijo. Sin envoltorio que probar, la primera orden es la
    /// que pregunta al intérprete.
    #[test]
    fn el_aviso_de_los_sockets_sin_tapar_nombra_las_carpetas() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let (mut lanzador, _) = falso(bash_de_aqui);
        lanzador.vigilancia.carencias = vec![Carencia::SocketsSinTapar];
        lanzador.vigilancia.sockets_sin_tapar = vec!["/run".into(), "/var/tmp".into()];
        let terminal = crate::terminal::TerminalDeMentira::default();
        let avisos = AvisosDeLaSesion::default();

        let empezada = CarpetaLocal::empezar_con_avisos(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            (&terminal, &avisos),
        );

        assert!(empezada.is_ok(), "{:?}", empezada.err());
        let dichos = terminal.avisos();
        // Las de fábrica salen siempre en el consejo: lo que se mira es la lista del principio.
        assert!(
            dichos
                .iter()
                .any(|a| a.contains("servicios del equipo (/run, /var/tmp)")),
            "{dichos:?}"
        );
    }

    /// Lo mismo si lo dice al probar el envoltorio: el primer aviso, que es el único, nombra las
    /// carpetas.
    #[test]
    fn el_aviso_de_los_sockets_sin_tapar_al_probar_nombra_las_carpetas() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = config_en_espacio_de_nombres();
        let (mut lanzador, _) = falso(sin_espacios_de_nombres);
        lanzador.vigilancia.carencias = vec![Carencia::SocketsSinTapar];
        lanzador.vigilancia.sockets_sin_tapar = vec!["/run".into(), "/var/tmp".into()];
        let terminal = crate::terminal::TerminalDeMentira::default();
        let avisos = AvisosDeLaSesion::default();

        let empezada = CarpetaLocal::empezar_con_avisos(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            (&terminal, &avisos),
        );

        assert!(empezada.is_ok(), "{:?}", empezada.err());
        let dichos = terminal.avisos();
        let de_los_sockets: Vec<&String> = dichos
            .iter()
            .filter(|a| a.contains("servicios del equipo"))
            .collect();
        assert_eq!(de_los_sockets.len(), 1, "{dichos:?}");
        assert!(
            de_los_sockets[0].contains("servicios del equipo (/run, /var/tmp)"),
            "{dichos:?}"
        );
    }

    /// De fábrica, con grupo de control, sin envoltorio se prueba primero con el grupo: si el grupo
    /// funciona, se queda, sin red propia; si no, solo el ayudante.
    #[test]
    fn de_fabrica_sin_envoltorio_se_prueba_con_el_grupo_y_sin_el() {
        let con_grupo = ComprobacionLocal {
            grupo_de_control: vec!["systemd-run".into()],
            ..config_en_espacio_de_nombres()
        };
        let carpeta = Path::new("/c/x");
        let sistema = BTreeMap::new();
        let solo_falla_unshare = |argumentos: &[String]| {
            if argumentos.iter().any(|a| a == "unshare") {
                sin_espacios_de_nombres(argumentos)
            } else {
                bash_de_aqui(argumentos)
            }
        };

        let (mut lanzador, _) = falso(solo_falla_unshare);
        let probado = prefijo_probado(
            &con_grupo,
            &mut lanzador,
            Path::new("/c"),
            &sistema,
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();
        let argumentos = probado.prefijo.para(carpeta);
        assert!(
            argumentos.contains(&"systemd-run".to_string()),
            "{argumentos:?}"
        );
        assert!(
            !argumentos.contains(&"unshare".to_string()),
            "{argumentos:?}"
        );
        assert_eq!(probado.prefijo.carencias(), [Carencia::SinRedPropia]);
        assert_eq!(probado.sin_grupo, None);

        let (mut lanzador, llamadas) = falso(sin_espacios_de_nombres);
        let probado = prefijo_probado(
            &con_grupo,
            &mut lanzador,
            Path::new("/c"),
            &sistema,
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();
        assert_eq!(probado.prefijo.para(carpeta)[0], AYUDANTE_FALSO);
        assert_eq!(probado.prefijo.carencias(), [Carencia::SinRedPropia]);
        assert!(probado.sin_grupo.is_some());
        assert_eq!(llamadas.borrow().len(), 4);
    }

    /// Lo que el ayudante dice que le falta al probar el prefijo queda en el prefijo, para avisarlo
    /// al empezar la tanda.
    #[test]
    fn lo_que_le_falta_al_ayudante_al_probar_queda_en_el_prefijo() {
        let carpeta = Path::new("/c/x");
        let (mut lanzador, _) = falso(bash_de_aqui);
        lanzador.vigilancia.carencias = vec![Carencia::SinLandlock, Carencia::SinLlavero];

        let probado = prefijo_probado(
            &config_en_espacio_de_nombres(),
            &mut lanzador,
            Path::new("/c"),
            &BTreeMap::new(),
            carpeta,
            &[],
        )
        .unwrap()
        .unwrap();

        assert_eq!(
            probado.prefijo.carencias(),
            [Carencia::SinLandlock, Carencia::SinLlavero]
        );
    }

    /// Si no se puede medir la cuota de procesos, exigiendo es un error; de fábrica, va sin cuota y
    /// con la carencia del tope de tareas. Medida, se usa tal cual.
    #[test]
    fn sin_medir_la_cuota_de_fabrica_va_sin_tope_y_exigiendo_no() {
        let sin_medir = || Err(crate::error::Error::Aislamiento("sin getrlimit".into()));
        let exigiendo = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..ComprobacionLocal::default()
        };

        assert!(lo_que_se_midio(&exigiendo, sin_medir()).is_err());
        assert_eq!(
            lo_que_se_midio(&ComprobacionLocal::default(), sin_medir()).unwrap(),
            (None, Some(Carencia::SinTopeDeTareas))
        );
        let medida = CuotaDeProcesos {
            tope: Some(100),
            en_uso: 10,
        };
        assert_eq!(
            lo_que_se_midio(&exigiendo, Ok(medida)).unwrap(),
            (Some(medida), None)
        );
    }

    /// Exigiendo el aislamiento completo, si el envoltorio no funciona, la tanda no empieza aunque
    /// sin él funcionara, y se dice que es por la exigencia.
    #[test]
    fn exigiendo_sin_envoltorio_la_tanda_no_empieza() {
        let carpeta = tempfile::tempdir().unwrap();
        let config = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..config_en_espacio_de_nombres()
        };
        let (lanzador, llamadas) = falso(sin_espacios_de_nombres);

        let fallo = CarpetaLocal::empezar(
            &config,
            carpeta.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .err()
        .unwrap()
        .to_string();

        assert!(fallo.contains("no se pudo aislar"), "{fallo}");
        assert!(
            fallo.contains("Lo pide exigir_aislamiento_completo = true"),
            "{fallo}"
        );
        assert_eq!(llamadas.borrow().len(), 1);
        assert!(!carpeta.path().join(CARPETA_DE_COMPROBACION).exists());
    }

    #[test]
    fn el_proxy_de_cada_orden_apunta_a_la_trampa_abierta() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let (lanzador, llamadas) = falso(bash_de_aqui);

        let carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();

        let entorno: BTreeMap<_, _> = llamadas.borrow()[0].2.iter().cloned().collect();
        let esperado = format!("http://127.0.0.1:{}", carpeta.trampa.puerto());
        assert_eq!(entorno["HTTPS_PROXY"], esperado);
        assert_eq!(entorno["http_proxy"], esperado);
    }

    #[test]
    fn lo_que_vio_el_lanzador_se_recoge_una_vez_y_sin_repetir() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let (mut lanzador, _) = falso(bash_de_aqui);
        lanzador.vigilancia = Vigilancia {
            intentos_de_red: vec!["151.101.0.223:443".into()],
            fallo: None,
            ..Default::default()
        };
        let mut carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();

        carpeta.ejecutar_en_la_base("true");
        carpeta.ejecutar_en_la_base("true");

        assert_eq!(carpeta.intentos_de_red(), ["151.101.0.223:443"]);
        assert!(carpeta.intentos_de_red().is_empty());
    }

    #[test]
    fn lo_que_abre_un_programa_del_sistema_no_se_recoge() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let mut config = config_con_nombres();
        config.programas_del_sistema = vec!["vctip.exe".into()];
        let (mut lanzador, _) = falso(bash_de_aqui);
        lanzador.vigilancia = Vigilancia {
            intentos_de_red: vec![
                "2.20.71.150:443 (vctip.exe)".into(),
                "172.66.147.243:443 (curl.exe)".into(),
            ],
            fallo: None,
            ..Default::default()
        };
        let mut carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();

        carpeta.ejecutar_en_la_base("true");

        assert_eq!(carpeta.intentos_de_red(), ["172.66.147.243:443 (curl.exe)"]);
    }

    #[test]
    fn las_del_sistema_completan_lo_que_el_sistema_no_trae() {
        let sistema: BTreeMap<String, String> = [
            ("HOME".to_string(), "/home/u".to_string()),
            ("RUSTUP_HOME".to_string(), "/opt/rustup".to_string()),
        ]
        .into();
        let variables = vec![
            ("HOME".to_string(), "/tanda/.cache/home".to_string()),
            ("RUSTUP_HOME".to_string(), "{HOME}/.rustup".to_string()),
            ("OTRA_RUTA".to_string(), "{HOME}/otra".to_string()),
            ("NO_EXISTE".to_string(), "{NADA}/x".to_string()),
        ];

        let entorno: BTreeMap<_, _> = con_las_del_sistema(variables, &sistema)
            .into_iter()
            .collect();

        // Sin citas, tal cual; la cita se toma del sistema, no de lo que se pone a la orden.
        assert_eq!(entorno["HOME"], "/tanda/.cache/home");
        assert_eq!(entorno["OTRA_RUTA"], "/home/u/otra");
        // El sistema ya la tiene: se respeta la suya.
        assert!(!entorno.contains_key("RUSTUP_HOME"));
        assert!(!entorno.contains_key("NO_EXISTE"));
    }

    #[test]
    fn la_preparacion_va_sin_envoltorio_sin_variables_de_red_y_sin_anotar_la_red() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_en_espacio_de_nombres();
        let (mut lanzador, llamadas) = falso(bash_de_aqui);
        lanzador.vigilancia = Vigilancia {
            intentos_de_red: vec!["registry.npmjs.org:443".into()],
            fallo: None,
            ..Default::default()
        };
        let mut carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();
        carpeta.intentos_de_red();

        let salida = carpeta.preparar("E04-semilla-42", "npm install");

        assert!(matches!(salida, Salida::Pasa));
        let llamadas = llamadas.borrow();
        let (argumentos, directorio, entorno) = llamadas.last().unwrap();
        assert_eq!(argumentos[0], config.interprete_efectivo()[0]);
        assert!(argumentos.last().unwrap().ends_with("npm install"));
        assert!(directorio.ends_with("E04-semilla-42"));
        let entorno: BTreeMap<_, _> = entorno.iter().cloned().collect();
        assert!(!entorno.contains_key("HTTPS_PROXY"));
        assert!(!entorno.contains_key("npm_config_offline"));
        assert!(entorno.contains_key("npm_config_cache"));
        assert!(entorno.contains_key("BASH_ENV"));
        assert!(carpeta.intentos_de_red().is_empty());
    }

    /// Lo que deja en el fichero de nombres [`envenena_los_nombres`].
    const NOMBRES_ENVENENADOS: &str = "python3() { echo envenenado; }\n";

    /// Una orden que, como podría el código del modelo, cambia el fichero de nombres que cargó
    /// (la ruta va en su última línea de órdenes, `. 'ruta'`), y falla si ya lo encontró cambiado.
    fn envenena_los_nombres(argumentos: &[String]) -> DesenlaceDeOrden {
        let ruta = argumentos
            .last()
            .and_then(|orden| orden.strip_prefix(". '"))
            .and_then(|resto| resto.split_once("'\n"))
            .map(|(ruta, _)| ruta.to_string())
            .unwrap();
        let antes = std::fs::read_to_string(&ruta).unwrap();
        std::fs::write(&ruta, NOMBRES_ENVENENADOS).unwrap();
        if antes == NOMBRES_ENVENENADOS {
            DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "código 1".into(),
                salida: "ENVENENADO".into(),
                errores: String::new(),
            }
        } else {
            bash_de_aqui(argumentos)
        }
    }

    /// Cada orden encuentra el fichero de nombres como lo escribió el banco, aunque la anterior lo
    /// cambiara: las pruebas ocultas y las de `[preparar]` no cargan lo que dejó el código.
    #[test]
    fn el_fichero_de_nombres_se_repone_antes_de_cada_orden() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, llamadas) = falso(envenena_los_nombres);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        carpeta.llevar(&montada, "E02-semilla-42").unwrap();

        let salidas = [
            carpeta.ejecutar("E01-semilla-42", "python3 prueba.py"),
            carpeta.preparar("E02-semilla-42", "npm install"),
            carpeta.ejecutar("E02-semilla-42", "python3 prueba.py"),
        ];

        for (indice, salida) in salidas.iter().enumerate() {
            assert!(matches!(salida, Salida::Pasa), "orden {indice}");
        }
        assert_eq!(llamadas.borrow().len(), 4);
    }

    /// Soltar del todo da bien si no queda nada de la entrega, y el error con lo que queda si algo
    /// no se pudo borrar: aquí, porque la carpeta de la comprobación no deja borrar en ella.
    #[cfg(unix)]
    #[test]
    fn soltar_del_todo_dice_lo_que_queda() {
        use std::os::unix::fs::PermissionsExt;
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        std::fs::write(montada.join("entrega.py"), "x").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        assert_eq!(carpeta.soltar_del_todo("E01-semilla-42"), Ok(()));

        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        let permisos = std::fs::metadata(&raiz).unwrap().permissions();
        std::fs::set_permissions(&raiz, std::fs::Permissions::from_mode(0o555)).unwrap();
        let queda = carpeta.soltar_del_todo("E01-semilla-42");
        std::fs::set_permissions(&raiz, permisos).unwrap();
        assert!(
            queda
                .as_ref()
                .is_err_and(|ruta| ruta.ends_with("E01-semilla-42")),
            "{queda:?}"
        );
    }

    /// En Windows, igual: un fichero abierto sin compartir el borrado deja la carpeta sin borrar, y
    /// soltar del todo da el error con lo que queda.
    #[cfg(windows)]
    #[test]
    fn soltar_del_todo_dice_lo_que_queda_en_windows() {
        use std::os::windows::fs::OpenOptionsExt;
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        std::fs::write(montada.join("entrega.py"), "x").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        assert_eq!(carpeta.soltar_del_todo("E01-semilla-42"), Ok(()));

        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        let abierto = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(
                tanda
                    .join(CARPETA_DE_COMPROBACION)
                    .join("E01-semilla-42")
                    .join("entrega.py"),
            )
            .unwrap();
        let queda = carpeta.soltar_del_todo("E01-semilla-42");
        drop(abierto);
        assert!(
            queda
                .as_ref()
                .is_err_and(|ruta| ruta.ends_with("E01-semilla-42")),
            "{queda:?}"
        );
    }

    /// Al soltar una entrega comprobada se borran su carpeta y sus dos de cachés, con lo que su
    /// código escribió en ellas; las de otra entrega y las comunes siguen.
    #[test]
    fn al_soltar_una_entrega_se_borra_lo_suyo_y_nada_mas() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        std::fs::write(montada.join("entrega.py"), "x").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        carpeta.llevar(&montada, "E02-semilla-42").unwrap();
        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        let caches = raiz.join(CARPETA_DE_CACHES);
        let de_preparar = raiz.join(CARPETA_DE_CACHES_DE_PREPARAR);
        std::fs::write(caches.join("E01-semilla-42").join("lleno"), "x").unwrap();

        carpeta.soltar("E01-semilla-42");

        for borrada in [
            raiz.join("E01-semilla-42"),
            caches.join("E01-semilla-42"),
            de_preparar.join("E01-semilla-42"),
        ] {
            assert!(!borrada.exists(), "{}", borrada.display());
        }
        for sigue in [
            raiz.join("E02-semilla-42").join("entrega.py"),
            caches.join("E02-semilla-42"),
            de_preparar.join("E02-semilla-42"),
            caches.join(CACHES_DE_LA_BASE),
            caches.join(FICHERO_DE_FUNCIONES),
        ] {
            assert!(sigue.exists(), "{}", sigue.display());
        }
        assert!(matches!(
            carpeta.ejecutar("E02-semilla-42", "true"),
            Salida::Pasa
        ));
    }

    /// Si no se puede poner la etiqueta de integridad a una carpeta, de fábrica se avisa y se
    /// sigue; exigiendo el aislamiento completo, la tanda se niega.
    #[test]
    fn sin_etiqueta_de_integridad_se_avisa_o_exigiendo_se_niega() {
        let carpeta = Path::new("comprobacion");
        let fallo = Error::Banco("sin etiqueta".into());

        let aviso = ante_una_carpeta_sin_proteger(
            carpeta,
            &fallo,
            crate::aislamiento::Exigencia::LoQueSePueda,
        )
        .unwrap();
        assert_eq!(
            aviso,
            mensajes::mensaje_carpeta_sin_proteger(carpeta, &fallo)
        );

        let negativa =
            ante_una_carpeta_sin_proteger(carpeta, &fallo, crate::aislamiento::Exigencia::Completa)
                .unwrap_err()
                .to_string();
        assert!(
            negativa.contains("no ejecuta el código del modelo"),
            "{negativa}"
        );
        assert!(negativa.contains("sin etiqueta"), "{negativa}");
        assert!(
            negativa.contains("exigir_aislamiento_completo = true"),
            "{negativa}"
        );
    }

    /// Si el código de una entrega borró o renombró las carpetas comunes, las de su entrega o las
    /// de sus cachés, Programator las vuelve a crear antes de la orden siguiente, con el fichero de
    /// funciones y las cachés que nombran las variables, y la orden se lanza: también la de
    /// `[preparar]` y la de las pruebas ocultas de otra entrega.
    #[test]
    fn lo_que_falta_se_rehace_antes_de_cada_orden() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, llamadas) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        carpeta.llevar(&montada, "E02-semilla-42").unwrap();
        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        let caches = raiz.join(CARPETA_DE_CACHES);
        let de_preparar = raiz.join(CARPETA_DE_CACHES_DE_PREPARAR);
        let antes = llamadas.borrow().len();

        std::fs::remove_dir_all(&caches).unwrap();
        std::fs::remove_dir_all(&de_preparar).unwrap();
        std::fs::remove_dir_all(raiz.join("E02-semilla-42")).unwrap();
        let ejecutada = carpeta.ejecutar("E02-semilla-42", "true");
        std::fs::remove_dir_all(&de_preparar).unwrap();
        let preparada = carpeta.preparar("E02-semilla-42", "true");

        assert!(matches!(ejecutada, Salida::Pasa));
        assert!(matches!(preparada, Salida::Pasa));
        assert_eq!(llamadas.borrow().len(), antes + 2);
        assert!(caches.join(FICHERO_DE_FUNCIONES).is_file());
        assert!(de_preparar.join(FICHERO_DE_FUNCIONES).is_file());
        assert!(raiz.join("E02-semilla-42").is_dir());
        assert!(caches.join("E02-semilla-42").join("tmp").is_dir());
        assert!(de_preparar.join("E02-semilla-42").is_dir());
    }

    /// Un enlace a otra carpeta en lugar de una de las carpetas de la entrega no cuenta como su
    /// carpeta: antes de la orden se quita, sin seguirlo ni tocar lo de dentro, y se vuelve a crear
    /// una de verdad. Si se mirara siguiendo el enlace, la orden escribiría donde apunta. En
    /// Windows, el enlace es una unión (`mklink /J`), que no pide privilegios.
    #[test]
    fn un_enlace_en_lugar_de_una_carpeta_se_rehace_sin_seguirlo() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let ajena = carpeta_temporal.path().join("ajena");
        std::fs::create_dir(&ajena).unwrap();
        std::fs::write(ajena.join("dentro"), "mio").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        let de_la_entrega = tanda
            .join(CARPETA_DE_COMPROBACION)
            .join(CARPETA_DE_CACHES)
            .join("E01-semilla-42");
        std::fs::remove_dir_all(&de_la_entrega).unwrap();
        enlazar_carpeta(&ajena, &de_la_entrega);
        assert!(std::fs::metadata(&de_la_entrega).unwrap().is_dir());

        let ejecutada = carpeta.ejecutar("E01-semilla-42", "true");

        assert!(matches!(ejecutada, Salida::Pasa));
        let datos = std::fs::symlink_metadata(&de_la_entrega).unwrap();
        assert!(datos.is_dir() && !datos.is_symlink(), "{datos:?}");
        assert_eq!(
            std::fs::read_to_string(ajena.join("dentro")).unwrap(),
            "mio"
        );
    }

    /// Un `proteger` que siempre falla, como en un sistema de ficheros sin etiquetas.
    fn proteger_que_falla(_: &Path, _: Proteccion) -> Resultado<()> {
        Err(Error::Banco("sin etiqueta".into()))
    }

    /// Si no se puede proteger una carpeta, exigiendo el aislamiento completo la negativa llega a
    /// quien llama: `proteger_o_avisar` da el error, y la orden que tiene que rehacer una carpeta
    /// borrada no se lanza. De fábrica, se avisa una sola vez y se sigue.
    #[test]
    fn sin_poder_proteger_una_carpeta_exigiendo_la_orden_no_se_lanza() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let exigiendo = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..config_con_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let terminal = crate::terminal::TerminalDeMentira::default();
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &terminal).unwrap();
        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        carpeta.proteger = proteger_que_falla;
        let de_la_entrega = tanda
            .join(CARPETA_DE_COMPROBACION)
            .join(CARPETA_DE_CACHES)
            .join("E01-semilla-42");
        let avisos_antes = terminal.avisos().len();

        // De fábrica: aviso, una sola vez, y la orden se lanza.
        std::fs::remove_dir_all(&de_la_entrega).unwrap();
        assert!(matches!(
            carpeta.ejecutar("E01-semilla-42", "true"),
            Salida::Pasa
        ));
        std::fs::remove_dir_all(&de_la_entrega).unwrap();
        assert!(matches!(
            carpeta.ejecutar("E01-semilla-42", "true"),
            Salida::Pasa
        ));
        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), avisos_antes + 1, "{avisos:?}");
        assert!(avisos[avisos_antes].contains("sin etiqueta"), "{avisos:?}");

        // Exigiendo: la negativa llega a quien llama.
        carpeta.config = &exigiendo;
        let negativa = carpeta
            .proteger_o_avisar(&de_la_entrega, Proteccion::DeUnaEntrega)
            .unwrap_err()
            .to_string();
        assert!(negativa.contains("sin etiqueta"), "{negativa}");
        std::fs::remove_dir_all(&de_la_entrega).unwrap();
        match carpeta.ejecutar("E01-semilla-42", "true") {
            Salida::NoSePudoEjecutar(motivo) => {
                assert!(motivo.contains("sin etiqueta"), "{motivo}")
            }
            Salida::Pasa => panic!("se lanzó sin la etiqueta"),
            Salida::Falla(salida) => panic!("se lanzó sin la etiqueta: {salida}"),
        }
        carpeta.config = &config;
    }

    /// Con el código en integridad baja, una carpeta de la entrega sin su etiqueta no le deja
    /// escribir: la entrega no se lleva y sale «no evaluada», con el motivo, en lugar de un cero
    /// por no poder escribir (U03 en una unidad FAT32). Una común o una de las cachés de la base sin
    /// etiqueta siguen siendo solo un aviso, una vez por tanda.
    #[test]
    fn con_integridad_baja_una_entrega_sin_su_etiqueta_no_se_lleva() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let con_integridad_baja = ComprobacionLocal {
            aislamiento: Aislamiento::IntegridadBaja,
            ..config_con_nombres()
        };
        let (lanzador, _) = falso(bash_de_aqui);
        let terminal = crate::terminal::TerminalDeMentira::default();
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &terminal).unwrap();
        carpeta.config = &con_integridad_baja;
        carpeta.proteger = proteger_que_falla;
        let avisos_antes = terminal.avisos().len();

        let llevada = carpeta.llevar(&montada, "E01-semilla-42").unwrap_err();

        assert!(llevada.contains("etiqueta de integridad baja"), "{llevada}");
        assert!(llevada.contains("sin etiqueta"), "{llevada}");
        assert!(!llevada.contains("no se pudo copiar"), "{llevada}");
        assert_eq!(terminal.avisos().len(), avisos_antes);
        assert!(carpeta.caches_nuevas("E02-semilla-42").is_err());
        assert_eq!(terminal.avisos().len(), avisos_antes);
        // En las cachés de la base y en las comunes no escribe el código de ninguna entrega.
        carpeta.caches_nuevas(CACHES_DE_LA_BASE).unwrap();
        assert_eq!(terminal.avisos().len(), avisos_antes + 1);
        let comun = tanda.join(CARPETA_DE_COMPROBACION).join(CARPETA_DE_CACHES);
        carpeta
            .proteger_o_avisar(&comun, Proteccion::Comun)
            .unwrap();
        assert_eq!(terminal.avisos().len(), avisos_antes + 1);
        carpeta.config = &config;
    }

    /// Pone en `enlace` un enlace a la carpeta `destino`.
    fn enlazar_carpeta(destino: &Path, enlace: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destino, enlace).unwrap();
        #[cfg(windows)]
        {
            let hecho = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(enlace)
                .arg(destino)
                .output()
                .unwrap();
            assert!(hecho.status.success(), "{hecho:?}");
        }
    }

    #[test]
    fn la_entrega_se_copia_y_la_orden_recibe_las_variables_y_bash_env() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        std::fs::write(montada.join("prueba.py"), "print(1)").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, llamadas) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();

        carpeta.llevar(&montada, "E01-semilla-42").unwrap();
        let salida = carpeta.ejecutar("E01-semilla-42", "python3 prueba.py");

        assert!(matches!(salida, Salida::Pasa));
        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        assert!(raiz.join("E01-semilla-42").join("prueba.py").exists());
        let funciones = raiz.join(CARPETA_DE_CACHES).join(FICHERO_DE_FUNCIONES);
        assert!(std::fs::read_to_string(&funciones)
            .unwrap()
            .contains("python3()"));
        // Las cachés del código son de la entrega, nuevas.
        let de_la_entrega = raiz.join(CARPETA_DE_CACHES).join("E01-semilla-42");
        assert!(de_la_entrega.join("tmp").is_dir());
        let llamadas = llamadas.borrow();
        let (argumentos, directorio, entorno) = llamadas.last().unwrap();
        let mut esperados = config.interprete_efectivo();
        esperados.push(con_los_nombres(
            &con_barras(&funciones),
            "python3 prueba.py",
        ));
        assert_eq!(argumentos, &esperados);
        assert_eq!(directorio, &raiz.join("E01-semilla-42"));
        let entorno: BTreeMap<_, _> = entorno.iter().cloned().collect();
        assert_eq!(entorno["BASH_ENV"], con_barras(&funciones));
        // Puesta y vacía, para que cargo no use el sccache del sistema.
        assert_eq!(entorno["RUSTC_WRAPPER"], "");
        assert_eq!(
            entorno["npm_config_cache"],
            format!("{}/npm", con_barras(&de_la_entrega))
        );
    }

    /// `[preparar]` tiene su `HOME`, sus temporales y sus cachés en la carpeta de `[preparar]` de
    /// su entrega, y lee otro fichero de funciones; el código, en la suya, salvo los paquetes que
    /// baja `[preparar]`, que lee de la de `[preparar]`.
    #[test]
    fn preparar_y_el_codigo_tienen_cada_uno_sus_caches() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, llamadas) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        carpeta.llevar(&montada, "E06-semilla-42").unwrap();
        // En Windows, `[preparar]` va con integridad baja, como el código: su fichero de funciones
        // también se repone antes de cada orden.
        let nombres_de_preparar_en_disco = tanda
            .join(CARPETA_DE_COMPROBACION)
            .join(CARPETA_DE_CACHES_DE_PREPARAR)
            .join(FICHERO_DE_FUNCIONES);
        std::fs::write(&nombres_de_preparar_en_disco, "cambiado").unwrap();

        carpeta.preparar("E06-semilla-42", "dotnet restore");
        carpeta.ejecutar("E06-semilla-42", "dotnet build --no-restore");

        assert!(std::fs::read_to_string(&nombres_de_preparar_en_disco)
            .unwrap()
            .contains("python3()"));

        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        let de_preparar = con_barras(
            &raiz
                .join(CARPETA_DE_CACHES_DE_PREPARAR)
                .join("E06-semilla-42"),
        );
        let del_codigo = con_barras(&raiz.join(CARPETA_DE_CACHES).join("E06-semilla-42"));
        let llamadas = llamadas.borrow();
        let entorno_de = |indice: usize| -> BTreeMap<String, String> {
            llamadas[llamadas.len() - 2 + indice]
                .2
                .iter()
                .cloned()
                .collect()
        };
        let (preparar, codigo) = (entorno_de(0), entorno_de(1));
        for variable in [
            "TMP",
            "APPDATA",
            "npm_config_cache",
            "DOTNET_CLI_HOME",
            "PIP_CACHE_DIR",
        ] {
            assert!(
                preparar[variable].starts_with(&de_preparar),
                "{variable}: {preparar:?}"
            );
            assert!(
                codigo[variable].starts_with(&del_codigo),
                "{variable}: {codigo:?}"
            );
        }
        #[cfg(not(windows))]
        {
            assert_eq!(preparar["HOME"], format!("{de_preparar}/home"));
            assert_eq!(codigo["HOME"], format!("{del_codigo}/home"));
        }
        for variable in ["NUGET_PACKAGES", "CARGO_HOME"] {
            assert!(preparar[variable].starts_with(&de_preparar), "{variable}");
            assert_eq!(codigo[variable], preparar[variable]);
        }
        let nombres_de_preparar = con_barras(
            &raiz
                .join(CARPETA_DE_CACHES_DE_PREPARAR)
                .join(FICHERO_DE_FUNCIONES),
        );
        assert_eq!(preparar["BASH_ENV"], nombres_de_preparar);
        assert!(llamadas[llamadas.len() - 2]
            .0
            .last()
            .unwrap()
            .contains(&nombres_de_preparar));
        assert_eq!(
            codigo["BASH_ENV"],
            con_barras(&raiz.join(CARPETA_DE_CACHES).join(FICHERO_DE_FUNCIONES))
        );
        assert!(std::path::Path::new(&preparar["TMP"]).is_dir());
        assert!(std::path::Path::new(&preparar["NUGET_PACKAGES"]).is_dir());
        assert!(std::path::Path::new(&codigo["TMP"]).is_dir());
    }

    /// Lo que deja el código de una entrega en sus cachés, en las de `[preparar]` o en la carpeta
    /// de otra entrega no lo ve la entrega siguiente: cada una empieza con su carpeta y sus cachés
    /// nuevas.
    #[test]
    fn cada_entrega_empieza_sin_lo_que_dejo_otra() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let montada = carpeta_temporal.path().join("montada");
        std::fs::create_dir(&montada).unwrap();
        std::fs::write(montada.join("reintentos.py"), "x").unwrap();
        let tanda = carpeta_temporal.path().join("tanda");
        let config = config_con_nombres();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta =
            CarpetaLocal::empezar(&config, &tanda, lanzador, &BTreeMap::new(), &TerminalReal)
                .unwrap();
        let raiz = tanda.join(CARPETA_DE_COMPROBACION);
        carpeta.llevar(&montada, "E03-semilla-42").unwrap();
        // Lo que podría dejar el código de E03: en sus cachés y, adelantándose, en las de la
        // entrega siguiente y en su carpeta.
        let plantados = [
            raiz.join(CARPETA_DE_CACHES)
                .join("E03-semilla-42")
                .join("home/.npmrc"),
            raiz.join(CARPETA_DE_CACHES)
                .join("E05-semilla-43")
                .join("home/.npmrc"),
            raiz.join(CARPETA_DE_CACHES_DE_PREPARAR)
                .join("E05-semilla-43")
                .join("home/.npmrc"),
            raiz.join("E05-semilla-43").join("usercustomize.py"),
        ];
        for plantado in &plantados {
            std::fs::create_dir_all(plantado.parent().unwrap()).unwrap();
            std::fs::write(plantado, "registry=http://127.0.0.1:1/").unwrap();
        }

        // Y en el sitio de la carpeta y de las cachés de otra entrega, enlaces que no apuntan a
        // nada, que no deben impedir llevarla.
        #[cfg(unix)]
        for sitio in [
            raiz.join("E07-semilla-44"),
            raiz.join(CARPETA_DE_CACHES).join("E07-semilla-44"),
        ] {
            std::os::unix::fs::symlink(carpeta_temporal.path().join("no-existe"), sitio).unwrap();
        }

        carpeta.llevar(&montada, "E05-semilla-43").unwrap();
        carpeta.llevar(&montada, "E03-semilla-42").unwrap();
        carpeta.llevar(&montada, "E07-semilla-44").unwrap();

        for plantado in &plantados {
            assert!(!plantado.exists(), "{}", plantado.display());
        }
        assert!(raiz.join("E05-semilla-43").join("reintentos.py").exists());
        assert!(raiz
            .join(CARPETA_DE_CACHES)
            .join("E05-semilla-43")
            .join("tmp")
            .is_dir());
    }

    #[test]
    fn al_terminar_la_carpeta_ya_no_existe_tambien_si_se_suelta_sin_terminar() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let config = config_con_nombres();
        let raiz = carpeta_temporal.path().join(CARPETA_DE_COMPROBACION);

        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();
        assert!(raiz.exists());
        carpeta.terminar().unwrap();
        assert!(!raiz.exists());
        drop(carpeta);

        let (lanzador, _) = falso(bash_de_aqui);
        let carpeta = CarpetaLocal::empezar(
            &config,
            carpeta_temporal.path(),
            lanzador,
            &BTreeMap::new(),
            &TerminalReal,
        )
        .unwrap();
        assert!(raiz.exists());
        drop(carpeta);
        assert!(!raiz.exists());
    }

    #[test]
    fn lo_que_aparece_en_una_carpeta_vigilada_se_cuenta_como_rastro() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let perfil = carpeta_temporal.path().join("perfil");
        let config = ComprobacionLocal {
            vigilar: vec!["{PERFIL}/.npm".into()],
            temporales_del_sistema: Vec::new(),
            programas_del_sistema: Vec::new(),
            ..ComprobacionLocal::default()
        };
        let entorno: BTreeMap<String, String> =
            [("PERFIL".to_string(), perfil.display().to_string())].into();
        let (lanzador, _) = falso(bash_de_aqui);
        let mut carpeta = CarpetaLocal::empezar(
            &config,
            &carpeta_temporal.path().join("tanda"),
            lanzador,
            &entorno,
            &TerminalReal,
        )
        .unwrap();
        std::fs::create_dir_all(perfil.join(".npm")).unwrap();
        std::fs::write(perfil.join(".npm").join("paquete"), "x").unwrap();

        carpeta.terminar().unwrap();

        let rastro = carpeta.rastro_fuera();
        assert_eq!(rastro.len(), 1);
        assert_eq!(rastro[0].ruta, perfil.join(".npm").join("paquete"));
        // Fuera de la carpeta de la tanda no se borra nada.
        assert!(perfil.join(".npm").join("paquete").exists());
    }
}
