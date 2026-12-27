//! Qué se le ha pedido a Programator en la línea de órdenes.
//!
//! Función pura sobre un vector de cadenas: no lee el entorno ni escribe en pantalla, para que
//! todas las combinaciones se puedan probar sin lanzar el programa.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::aislamiento::Exigencia;
use crate::aislamiento_linux::procesos::{
    CuotaDelCodigo, EspaciosDeFuera, ReglasDeProcesos, TopesDelGrupo,
};
use crate::aislamiento_linux::{ReglasDeFicheros, TapadaPorElEnvoltorio};
use crate::ayudante_aislado::EncierroDeWindows;

mod ayuda;
pub use ayuda::texto_de_ayuda;
#[cfg(test)]
use ayuda::{linea_de_uso, COLUMNA_DE_LA_DESCRIPCION};

/// Lo que el usuario ha pedido al invocar el ejecutable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Orden {
    /// Arrancar y entrar en el ciclo de trabajo, sobre la carpeta pedida si se pidió alguna.
    Ejecutar { ruta: Option<String> },
    /// Escribir el texto de ayuda y terminar, sin arrancar el ciclo.
    Ayuda,
    /// Escribir la versión del programa y terminar, sin arrancar el ciclo.
    Version,
    /// Escribir el estado de la máquina, el motor y el modelo, y terminar sin arrancar el ciclo.
    Diagnostico {
        /// Otro modelo en lugar del de la configuración, solo en esta ejecución.
        modelo: Option<String>,
    },
    /// Un argumento que no se reconoce: el primero de la lista, que es el único que se mira, para
    /// poder nombrarlo.
    NoEntendido(String),
    /// Pasar una tanda del banco de modelos con los encargos de esa carpeta.
    Banco {
        carpeta: String,
        /// Otro modelo en lugar del de la configuración, solo en esta tanda.
        modelo: Option<String>,
    },
    /// Hacer solo las pruebas ocultas de una tanda cuya fase con el modelo quedó en disco
    /// (`pasadas.toml`), sin volver a cargarlo.
    BancoComprobar { tanda: String },
    /// Rehacer el informe de una tanda ya pasada, con las rúbricas que se hayan puntuado.
    BancoInforme { resultados: String },
    /// Comparar dos tandas guardadas para saber si una es repetición de la otra.
    BancoComparar { tanda_a: String, tanda_b: String },
    /// Anotar en el registro de modelos lo que midió una tanda terminada.
    RegistroAnotar { tanda: String },
    /// Buscar en Hugging Face los modelos candidatos de la revisión mensual, y dejarlos en la
    /// carpeta del mes.
    RevisionBuscar,
    /// Escribir o reutilizar la tabla de modelos para este equipo.
    Modelos,
    /// Comparar el registro clase a clase y escribir qué modelos se quedan y cuáles se proponen
    /// para retirar.
    RevisionProponer,
    /// Anotar en el registro que se retira un modelo y borrar su fichero de la carpeta de modelos.
    RetirarModelo { fichero: String },
    /// Descargar un fichero de la última búsqueda o de la tabla de modelos a la carpeta de
    /// modelos, comprobando su huella.
    DescargarModelo {
        repositorio: String,
        fichero: String,
    },
    /// Comprobar que un `llama-server` atiende todo lo que Programator le pide, con un modelo, y
    /// escribir la tabla del resultado.
    ComprobarMotor { binario: String, modelo: String },
    /// Volver a la compilación del motor que había antes de la última puesta al día.
    MotorAnterior,
    /// Escribir las arquitecturas y los pre-tokenizadores que reconoce la compilación de llama.cpp
    /// cuyas fuentes están en la carpeta `fuentes`, como van en `motor/compatibles.toml`. La usa la
    /// comprobación diaria en GitHub y no sale en la ayuda (`motor::compilacion::fuentes`).
    ListasDelMotor { fuentes: String },
    /// Hacer de ayudante del aislamiento: lanzar `orden` en su `encierro` en Windows, o con las
    /// `reglas` de ficheros de Landlock en Linux. Lo usan la comprobación local
    /// y `preparar:`, y no sale en la ayuda (`ayudante_aislado`).
    LanzarAislado {
        /// En una caja: es lo más grande de la orden, y así no agranda las demás variantes.
        reglas: Box<ReglasDeFicheros>,
        /// Lo que comprueba y limita en los procesos de la orden (Linux).
        procesos: ReglasDeProcesos,
        /// Dónde corre la orden (Windows): en el AppContainer que ya creó Programator, fuera de
        /// cualquiera solo con integridad baja, o solo en el Job.
        encierro: Option<EncierroDeWindows>,
        /// Si falta una capa del aislamiento: lanzarla con lo que haya o no lanzarla.
        exigencia: Exigencia,
        orden: Vec<String>,
    },
    /// Hacer de vigía de `orden` en Linux, como hijo de Programator con pid `padre`. Lo usa cada
    /// orden acotada y no sale en la ayuda (`arbol_de_procesos::vigia`).
    /// Si no la lanza, lo escribe en `aviso` (`arbol_de_procesos::aviso`).
    VigilarOrden {
        padre: u32,
        aviso: Option<PathBuf>,
        orden: Vec<String>,
    },
    /// Lanzar `orden` ligada a su padre, el proceso con pid `padre`, en Linux: muere si él muere.
    /// Lo usan el motor y el vigía, y no sale en la ayuda (`arbol_de_procesos::ligado`).
    /// La orden va como el sistema la da, sin pasar a texto: en Linux una ruta son bytes y puede
    /// no ser UTF-8, como la del motor en una carpeta con un nombre así.
    /// Si no la lanza, lo escribe en `aviso`, si lo hay.
    LanzarLigado {
        padre: u32,
        aviso: Option<PathBuf>,
        orden: Vec<OsString>,
    },
    /// Una opción que necesita un valor y no lo trae detrás.
    ///
    /// Existe aparte de `NoEntendido` porque el remedio es distinto: ahí falta entender qué se
    /// pedía, y aquí se entendió perfectamente y falta el dato.
    FaltaValor(String),
}

/// Interpreta los argumentos, **sin** el nombre del ejecutable.
///
/// Un argumento desconocido no arranca el ciclo: un proceso que va a correr desatendido durante
/// días no debe ponerse en marcha porque no se entendió lo que se le pedía.
///
/// El primer argumento reconocible o irreconocible decide: se mira solo el primero, sin mirar
/// por delante. Así, tanto la ayuda como el primer desconocido ganan si van primero, y solo
/// entonces.
pub fn interpretar(argumentos: &[String]) -> Orden {
    match argumentos.first() {
        None => Orden::Ejecutar { ruta: None },
        // La ayuda gana a lo que venga detrás: quien pregunta, pregunta. Pero solo si es ella
        // la que aparece primero.
        Some(argumento) => match argumento.as_str() {
            OPCION_AYUDA | OPCION_AYUDA_CORTA => Orden::Ayuda,
            OPCION_VERSION => sin_sobrantes(argumentos, 1, Orden::Version),
            OPCION_DIAGNOSTICO => match opciones_con_valor(&argumentos[1..], &[OPCION_MODELO]) {
                Ok(mut leidas) => Orden::Diagnostico {
                    modelo: leidas.remove(OPCION_MODELO),
                },
                Err(orden) => *orden,
            },
            // El valor va detrás, y tiene que parecer una carpeta: cualquier cosa que empiece por
            // «--» es otra opción, no la carpeta que alguien olvidó escribir.
            OPCION_RUTA => match argumentos.get(1) {
                Some(valor) if !valor.starts_with(PREFIJO_DE_OPCION) => sin_sobrantes(
                    argumentos,
                    2,
                    Orden::Ejecutar {
                        ruta: Some(valor.clone()),
                    },
                ),
                _ => Orden::FaltaValor(OPCION_RUTA.to_string()),
            },
            OPCION_BANCO => match valor_tras(argumentos, 0) {
                Some(carpeta) => match opciones_con_valor(&argumentos[2..], &[OPCION_MODELO]) {
                    Ok(mut leidas) => Orden::Banco {
                        carpeta: carpeta.clone(),
                        modelo: leidas.remove(OPCION_MODELO),
                    },
                    Err(orden) => *orden,
                },
                None => Orden::FaltaValor(OPCION_BANCO.to_string()),
            },
            OPCION_BANCO_COMPROBAR => match valor_tras(argumentos, 0) {
                Some(tanda) => match argumentos.get(2) {
                    None => Orden::BancoComprobar {
                        tanda: tanda.clone(),
                    },
                    Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
                },
                None => Orden::FaltaValor(OPCION_BANCO_COMPROBAR.to_string()),
            },
            OPCION_BANCO_INFORME => match valor_tras(argumentos, 0) {
                Some(resultados) => sin_sobrantes(
                    argumentos,
                    2,
                    Orden::BancoInforme {
                        resultados: resultados.clone(),
                    },
                ),
                None => Orden::FaltaValor(OPCION_BANCO_INFORME.to_string()),
            },
            OPCION_BANCO_COMPARAR => match (valor_tras(argumentos, 0), valor_tras(argumentos, 1)) {
                (Some(tanda_a), Some(tanda_b)) => match argumentos.get(3) {
                    None => Orden::BancoComparar {
                        tanda_a: tanda_a.clone(),
                        tanda_b: tanda_b.clone(),
                    },
                    Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
                },
                _ => Orden::FaltaValor(OPCION_BANCO_COMPARAR.to_string()),
            },
            OPCION_REGISTRO_ANOTAR => match valor_tras(argumentos, 0) {
                Some(tanda) => match argumentos.get(2) {
                    None => Orden::RegistroAnotar {
                        tanda: tanda.clone(),
                    },
                    Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
                },
                None => Orden::FaltaValor(OPCION_REGISTRO_ANOTAR.to_string()),
            },
            OPCION_REVISION_BUSCAR => match argumentos.get(1) {
                None => Orden::RevisionBuscar,
                Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
            },
            OPCION_MODELOS => match argumentos.get(1) {
                None => Orden::Modelos,
                Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
            },
            OPCION_REVISION_PROPONER => match argumentos.get(1) {
                None => Orden::RevisionProponer,
                Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
            },
            OPCION_RETIRAR_MODELO => match valor_tras(argumentos, 0) {
                Some(fichero) => match argumentos.get(2) {
                    None => Orden::RetirarModelo {
                        fichero: fichero.clone(),
                    },
                    Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
                },
                None => Orden::FaltaValor(OPCION_RETIRAR_MODELO.to_string()),
            },
            OPCION_DESCARGAR_MODELO => match (valor_tras(argumentos, 0), valor_tras(argumentos, 1))
            {
                (Some(repositorio), Some(fichero)) => match argumentos.get(3) {
                    None => Orden::DescargarModelo {
                        repositorio: repositorio.clone(),
                        fichero: fichero.clone(),
                    },
                    Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
                },
                _ => Orden::FaltaValor(OPCION_DESCARGAR_MODELO.to_string()),
            },
            OPCION_COMPROBAR_MOTOR => {
                match (valor_tras(argumentos, 0), valor_tras(argumentos, 1)) {
                    (Some(binario), Some(modelo)) => sin_sobrantes(
                        argumentos,
                        3,
                        Orden::ComprobarMotor {
                            binario: binario.clone(),
                            modelo: modelo.clone(),
                        },
                    ),
                    _ => Orden::FaltaValor(OPCION_COMPROBAR_MOTOR.to_string()),
                }
            }
            OPCION_MOTOR_ANTERIOR => sin_sobrantes(argumentos, 1, Orden::MotorAnterior),
            OPCION_LISTAS_DEL_MOTOR => match valor_tras(argumentos, 0) {
                Some(fuentes) => sin_sobrantes(
                    argumentos,
                    2,
                    Orden::ListasDelMotor {
                        fuentes: fuentes.clone(),
                    },
                ),
                None => Orden::FaltaValor(OPCION_LISTAS_DEL_MOTOR.to_string()),
            },
            OPCION_LANZAR_AISLADO => orden_del_ayudante_leida(&argumentos[1..]),
            OPCION_VIGILAR_ORDEN => {
                let crudos: Vec<OsString> = argumentos.iter().map(OsString::from).collect();
                match padre_aviso_y_orden(&crudos) {
                    Some((padre, aviso, orden)) => Orden::VigilarOrden {
                        padre,
                        aviso,
                        orden: orden
                            .iter()
                            .map(|parte| parte.to_string_lossy().into_owned())
                            .collect(),
                    },
                    None => Orden::FaltaValor(OPCION_VIGILAR_ORDEN.to_string()),
                }
            }
            OPCION_LANZAR_LIGADO => {
                let crudos: Vec<OsString> = argumentos.iter().map(OsString::from).collect();
                orden_ligada_leida(&crudos)
            }
            otro => Orden::NoEntendido(otro.to_string()),
        },
    }
}

/// La orden oculta de la comprobación diaria del motor en GitHub.
const OPCION_LISTAS_DEL_MOTOR: &str = "--listas-del-motor";

/// La orden oculta del ayudante del aislamiento de Windows.
const OPCION_LANZAR_AISLADO: &str = "--lanzar-aislado";
/// La orden oculta del vigía de las órdenes en Linux.
const OPCION_VIGILAR_ORDEN: &str = "--vigilar-orden";
/// La orden oculta del lanzador ligado de Linux.
const OPCION_LANZAR_LIGADO: &str = "--lanzar-ligado";

/// Lo que sigue a una opción de la forma `<opción> <pid> -- <orden>`: el pid y la orden, que no
/// puede faltar.
fn padre_aviso_y_orden(argumentos: &[OsString]) -> Option<(u32, Option<PathBuf>, &[OsString])> {
    let padre = argumentos.get(1)?.to_str()?.parse::<u32>().ok()?;
    let (aviso, resto) =
        if argumentos.get(2).map(OsString::as_os_str) == Some(OsStr::new(OPCION_AVISO)) {
            (Some(PathBuf::from(argumentos.get(3)?)), &argumentos[4..])
        } else {
            (None, &argumentos[2..])
        };
    let (separador, orden) = resto.split_first()?;
    if separador.as_os_str() != OsStr::new(SEPARADOR_DE_LA_ORDEN) || orden.is_empty() {
        return None;
    }
    Some((padre, aviso, orden))
}
/// Delante del fichero donde el vigía o el lanzador ligado dicen que no lanzaron la orden.
const OPCION_AVISO: &str = "--aviso";
/// Lo que separa la opción de la orden que se lanza: lo que va detrás no son opciones de
/// Programator, aunque empiecen por «--».
const SEPARADOR_DE_LA_ORDEN: &str = "--";

/// Delante de cada ruta de lectura del ayudante.
const OPCION_LEER: &str = "--leer";
/// Delante de cada fichero de una carpeta que contiene a la de la orden que el ayudante deja leer
/// sin conservarlo dentro de una carpeta tapada (`aislamiento::antepasados`).
pub const OPCION_LEER_DE_UN_ANTEPASADO: &str = "--leer-de-un-antepasado";
/// Delante del nombre del AppContainer en que el ayudante lanza la orden (Windows).
const OPCION_CONTENEDOR: &str = "--contenedor";
/// Delante de [`SI`] si el ayudante lanza la orden fuera de cualquier AppContainer, solo con
/// integridad baja (Windows): la del bash de Git del banco.
const OPCION_SOLO_INTEGRIDAD_BAJA: &str = "--solo-integridad-baja";
/// Delante de [`SI`] si el ayudante lanza la orden solo en el Job, sin bajar su integridad
/// (Windows): la carpeta no se pudo marcar de integridad baja.
const OPCION_SOLO_JOB: &str = "--solo-job";
/// Delante de [`SI`] si, cuando falta una capa del aislamiento, el ayudante no lanza la orden
/// (`exigir_aislamiento_completo = true`).
const OPCION_EXIGIR_AISLAMIENTO_COMPLETO: &str = "--exigir-aislamiento-completo";
/// Delante de cada ruta de escritura del ayudante.
pub const OPCION_ESCRIBIR: &str = "--escribir";
/// Delante de cada carpeta que el ayudante tapa con una vacía.
const OPCION_TAPAR: &str = "--tapar";
/// Delante de cada carpeta que ya tapa el envoltorio, con su dispositivo de fuera
/// (`DISPOSITIVO:CARPETA`), para que el ayudante compruebe que lo está.
const OPCION_TAPADA_POR_EL_ENVOLTORIO: &str = "--tapada-por-el-envoltorio";
/// Delante de lo que puede ocupar cada carpeta tapada, en bytes.
const OPCION_TAMANO_DE_LAS_TAPADAS: &str = "--tamano-de-las-tapadas";
/// Delante del espacio de procesos de Programator, del que la orden tiene que estar fuera.
const OPCION_ESPACIO_DE_PROCESOS_DE_FUERA: &str = "--espacio-de-procesos-de-fuera";
/// Delante del espacio IPC de Programator, del que la orden tiene que estar fuera.
const OPCION_ESPACIO_IPC_DE_FUERA: &str = "--espacio-ipc-de-fuera";
/// Delante del tope de memoria de cada proceso de la orden, en MiB.
const OPCION_MEMORIA_MAXIMA_MIB: &str = "--memoria-maxima-mib";
/// Delante de lo más que puede ocupar cada fichero que escriba la orden, en MiB.
const OPCION_FICHERO_MAXIMO_MIB: &str = "--fichero-maximo-mib";
/// Delante del tope de tareas del grupo de control en que va la orden; con
/// [`OPCION_MEMORIA_DEL_GRUPO_MIB`], el ayudante comprueba que está en él.
const OPCION_TAREAS_DEL_GRUPO: &str = "--tareas-del-grupo";
/// Delante del tope de memoria de ese grupo de control, en MiB.
const OPCION_MEMORIA_DEL_GRUPO_MIB: &str = "--memoria-del-grupo-mib";
/// Delante de las tareas que se dejan al código cuando no va en un grupo de control; con
/// [`OPCION_TAREAS_EN_USO`], el ayudante se pone su tope de procesos (`CuotaDelCodigo`).
const OPCION_TAREAS_DEL_CODIGO: &str = "--tareas-del-codigo";
/// Delante de las tareas que tu usuario tenía en marcha al empezar.
pub const OPCION_TAREAS_EN_USO: &str = "--tareas-en-uso";
/// Delante del espacio de usuarios de Programator, para saber qué cuenta ese tope.
const OPCION_ESPACIO_DE_USUARIOS_DE_FUERA: &str = "--espacio-de-usuarios-de-fuera";
/// Delante de la carpeta en la que Programator lanza la orden.
pub const OPCION_CARPETA_DE_LA_ORDEN: &str = "--carpeta-de-la-orden";
/// Delante de [`SI`] si los montajes los hace el envoltorio (bwrap) y el ayudante solo los
/// comprueba.
const OPCION_MONTAJES_DEL_ENVOLTORIO: &str = "--montajes-del-envoltorio";
/// Delante de [`SI`] si, con las carpetas de los sockets tapadas, el filtro deja crear sockets
/// UNIX (`permitir_sockets_unix_con_tapas`).
const OPCION_SOCKETS_UNIX_CON_TAPAS: &str = "--sockets-unix-con-tapas";
/// El valor de una opción del ayudante que dice que sí.
const SI: u64 = 1;

/// Los argumentos con que Programator se lanza a sí mismo como ayudante para ejecutar `orden` en
/// el `encierro` con la `exigencia`, sin reglas de ficheros (Windows): lo contrario de lo que
/// [`interpretar`] reconoce como [`Orden::LanzarAislado`].
pub fn orden_del_ayudante(
    ejecutable: &str,
    encierro: &EncierroDeWindows,
    exigencia: Exigencia,
    orden: &[String],
) -> Vec<String> {
    let mut completa = prefijo_del_ayudante(
        ejecutable,
        &ReglasDeFicheros::default(),
        &ReglasDeProcesos::default(),
        exigencia,
    );
    // Delante del separador, que `prefijo_del_ayudante` deja el último.
    let separador = completa.len() - 1;
    let opcion = match encierro {
        EncierroDeWindows::Contenedor(nombre) => [OPCION_CONTENEDOR.to_string(), nombre.clone()],
        EncierroDeWindows::SoloIntegridadBaja => {
            [OPCION_SOLO_INTEGRIDAD_BAJA.to_string(), SI.to_string()]
        }
        EncierroDeWindows::SoloTrabajo => [OPCION_SOLO_JOB.to_string(), SI.to_string()],
    };
    completa.splice(separador..separador, opcion);
    completa.extend(orden.iter().cloned());
    completa
}

/// Lo que va delante de la orden para que el ayudante la lance con `reglas` y `procesos` (Linux) y
/// la `exigencia`: el ejecutable, la opción, cada ruta y cada valor con la suya y el separador. La
/// orden se añade detrás.
pub fn prefijo_del_ayudante(
    ejecutable: &str,
    reglas: &ReglasDeFicheros,
    procesos: &ReglasDeProcesos,
    exigencia: Exigencia,
) -> Vec<String> {
    let rutas = |opcion: &'static str, rutas: &[std::path::PathBuf]| {
        rutas
            .iter()
            .flat_map(move |ruta| [opcion.to_string(), ruta.display().to_string()])
            .collect::<Vec<_>>()
    };
    let mut prefijo = vec![ejecutable.to_string(), OPCION_LANZAR_AISLADO.to_string()];
    prefijo.extend(rutas(OPCION_LEER, reglas.lectura()));
    prefijo.extend(rutas(
        OPCION_LEER_DE_UN_ANTEPASADO,
        reglas.ficheros_de_los_antepasados(),
    ));
    prefijo.extend(rutas(OPCION_ESCRIBIR, reglas.escritura()));
    prefijo.extend(rutas(OPCION_TAPAR, reglas.tapadas()));
    prefijo.extend(
        reglas
            .tapadas_por_el_envoltorio()
            .iter()
            .flat_map(|tapada| {
                [
                    OPCION_TAPADA_POR_EL_ENVOLTORIO.to_string(),
                    tapada.como_texto(),
                ]
            }),
    );
    let valores = [
        (OPCION_TAMANO_DE_LAS_TAPADAS, reglas.tamano_de_las_tapadas()),
        (
            OPCION_ESPACIO_DE_PROCESOS_DE_FUERA,
            procesos.espacios_de_fuera().procesos,
        ),
        (
            OPCION_ESPACIO_IPC_DE_FUERA,
            procesos.espacios_de_fuera().ipc,
        ),
        (OPCION_MEMORIA_MAXIMA_MIB, procesos.memoria_maxima_mib()),
        (OPCION_FICHERO_MAXIMO_MIB, procesos.fichero_maximo_mib()),
        (
            OPCION_TAREAS_DEL_GRUPO,
            procesos.grupo().map(|grupo| grupo.tareas),
        ),
        (
            OPCION_MEMORIA_DEL_GRUPO_MIB,
            procesos.grupo().map(|grupo| grupo.memoria_mib),
        ),
        (
            OPCION_TAREAS_DEL_CODIGO,
            procesos.cuota().map(|cuota| cuota.tareas_del_codigo),
        ),
        (
            OPCION_TAREAS_EN_USO,
            procesos.cuota().map(|cuota| cuota.tareas_en_uso),
        ),
        (
            OPCION_ESPACIO_DE_USUARIOS_DE_FUERA,
            procesos
                .cuota()
                .and_then(|cuota| cuota.espacio_de_usuarios_de_fuera),
        ),
        (
            OPCION_MONTAJES_DEL_ENVOLTORIO,
            reglas.montajes_por_el_envoltorio().then_some(SI),
        ),
        (
            OPCION_SOCKETS_UNIX_CON_TAPAS,
            reglas.sockets_unix_con_tapas().then_some(SI),
        ),
        (
            OPCION_EXIGIR_AISLAMIENTO_COMPLETO,
            exigencia.es_completa().then_some(SI),
        ),
    ];
    prefijo.extend(valores.iter().flat_map(|(opcion, valor)| {
        valor
            .map(|valor| [opcion.to_string(), valor.to_string()])
            .into_iter()
            .flatten()
    }));
    // La última antes del separador, como la pone `PrefijoDeAislamiento::para` en cada orden.
    prefijo.extend(rutas(
        OPCION_CARPETA_DE_LA_ORDEN,
        &reglas
            .carpeta_de_la_orden()
            .map(std::path::Path::to_path_buf)
            .into_iter()
            .collect::<Vec<_>>(),
    ));
    prefijo.push(SEPARADOR_DE_LA_ORDEN.to_string());
    prefijo
}

/// Lo que sigue a `--lanzar-aislado`: pares `--leer <ruta>`, `--leer-de-un-antepasado <fichero>`,
/// `--escribir <ruta>` y
/// `--tapar <carpeta>`, el separador y la orden, que no puede faltar.
fn orden_del_ayudante_leida(resto: &[String]) -> Orden {
    let (mut lectura, mut escritura, mut tapadas) = (Vec::new(), Vec::new(), Vec::new());
    let mut de_los_antepasados = Vec::new();
    let mut del_envoltorio = Vec::new();
    let mut carpeta_de_la_orden = None;
    let mut contenedor = None;
    let mut numeros: BTreeMap<&str, u64> = BTreeMap::new();
    let mut indice = 0;
    loop {
        match (resto.get(indice).map(String::as_str), resto.get(indice + 1)) {
            (Some(OPCION_LEER), Some(ruta)) => lectura.push(ruta.into()),
            (Some(OPCION_LEER_DE_UN_ANTEPASADO), Some(ruta)) => {
                de_los_antepasados.push(ruta.into())
            }
            (Some(OPCION_ESCRIBIR), Some(ruta)) => escritura.push(ruta.into()),
            (Some(OPCION_TAPAR), Some(ruta)) => tapadas.push(ruta.into()),
            (Some(OPCION_CARPETA_DE_LA_ORDEN), Some(ruta)) => {
                carpeta_de_la_orden = Some(ruta.into())
            }
            (Some(OPCION_CONTENEDOR), Some(nombre)) => contenedor = Some(nombre.clone()),
            (Some(OPCION_TAPADA_POR_EL_ENVOLTORIO), Some(texto)) => {
                match TapadaPorElEnvoltorio::leida(texto) {
                    Some(tapada) => del_envoltorio.push(tapada),
                    None => return Orden::FaltaValor(OPCION_TAPADA_POR_EL_ENVOLTORIO.to_string()),
                }
            }
            (Some(opcion), Some(texto)) if OPCIONES_CON_NUMERO.contains(&opcion) => {
                match texto.parse::<u64>() {
                    Ok(numero) => {
                        numeros.insert(opcion, numero);
                    }
                    Err(_) => return Orden::FaltaValor(opcion.to_string()),
                }
            }
            (Some(SEPARADOR_DE_LA_ORDEN), Some(_)) => {
                let numero = |opcion: &str| numeros.get(opcion).copied();
                let si = |opcion: &str| numero(opcion) == Some(SI);
                let encierro = match (
                    contenedor,
                    si(OPCION_SOLO_INTEGRIDAD_BAJA),
                    si(OPCION_SOLO_JOB),
                ) {
                    (Some(nombre), false, false) => Some(EncierroDeWindows::Contenedor(nombre)),
                    (None, true, false) => Some(EncierroDeWindows::SoloIntegridadBaja),
                    (None, false, true) => Some(EncierroDeWindows::SoloTrabajo),
                    (None, false, false) => None,
                    _ => return Orden::FaltaValor(OPCION_LANZAR_AISLADO.to_string()),
                };
                return Orden::LanzarAislado {
                    reglas: Box::new(
                        ReglasDeFicheros::nuevas(lectura, escritura)
                            .con_tapadas(tapadas)
                            .con_tapadas_por_el_envoltorio(del_envoltorio)
                            .con_tamano_de_las_tapadas(numero(OPCION_TAMANO_DE_LAS_TAPADAS))
                            .con_montajes_por_el_envoltorio(
                                numero(OPCION_MONTAJES_DEL_ENVOLTORIO) == Some(SI),
                            )
                            .con_sockets_unix_con_tapas(si(OPCION_SOCKETS_UNIX_CON_TAPAS))
                            .con_carpeta_de_la_orden(carpeta_de_la_orden)
                            .con_ficheros_de_los_antepasados(de_los_antepasados),
                    ),
                    procesos: ReglasDeProcesos::nuevas(
                        EspaciosDeFuera {
                            procesos: numero(OPCION_ESPACIO_DE_PROCESOS_DE_FUERA),
                            ipc: numero(OPCION_ESPACIO_IPC_DE_FUERA),
                        },
                        numero(OPCION_MEMORIA_MAXIMA_MIB),
                        numero(OPCION_TAREAS_DEL_GRUPO)
                            .zip(numero(OPCION_MEMORIA_DEL_GRUPO_MIB))
                            .map(|(tareas, memoria_mib)| TopesDelGrupo {
                                tareas,
                                memoria_mib,
                            }),
                    )
                    .con_cuota(
                        numero(OPCION_TAREAS_DEL_CODIGO)
                            .zip(numero(OPCION_TAREAS_EN_USO))
                            .map(|(tareas_del_codigo, tareas_en_uso)| CuotaDelCodigo {
                                tareas_del_codigo,
                                tareas_en_uso,
                                espacio_de_usuarios_de_fuera: numero(
                                    OPCION_ESPACIO_DE_USUARIOS_DE_FUERA,
                                ),
                            }),
                    )
                    .con_fichero_maximo_mib(numero(OPCION_FICHERO_MAXIMO_MIB)),
                    encierro,
                    exigencia: Exigencia::de(si(OPCION_EXIGIR_AISLAMIENTO_COMPLETO)),
                    orden: resto[indice + 1..].to_vec(),
                };
            }
            _ => return Orden::FaltaValor(OPCION_LANZAR_AISLADO.to_string()),
        }
        indice += 2;
    }
}

/// Las opciones del ayudante que llevan detrás un número.
const OPCIONES_CON_NUMERO: [&str; 15] = [
    OPCION_MONTAJES_DEL_ENVOLTORIO,
    OPCION_SOCKETS_UNIX_CON_TAPAS,
    OPCION_SOLO_INTEGRIDAD_BAJA,
    OPCION_SOLO_JOB,
    OPCION_EXIGIR_AISLAMIENTO_COMPLETO,
    OPCION_TAMANO_DE_LAS_TAPADAS,
    OPCION_ESPACIO_DE_PROCESOS_DE_FUERA,
    OPCION_ESPACIO_IPC_DE_FUERA,
    OPCION_MEMORIA_MAXIMA_MIB,
    OPCION_FICHERO_MAXIMO_MIB,
    OPCION_TAREAS_DEL_GRUPO,
    OPCION_MEMORIA_DEL_GRUPO_MIB,
    OPCION_TAREAS_DEL_CODIGO,
    OPCION_TAREAS_EN_USO,
    OPCION_ESPACIO_DE_USUARIOS_DE_FUERA,
];

/// Los argumentos con que Programator se lanza a sí mismo para lanzar `programa` ligado al proceso
/// con pid `padre`: lo contrario de lo que [`interpretar_crudos`] reconoce como
/// [`Orden::LanzarLigado`]. El programa va tal cual, sin pasar a texto. Los argumentos del
/// programa van detrás.
pub fn orden_ligada(padre: u32, aviso: Option<&Path>, programa: &OsStr) -> Vec<OsString> {
    let mut argumentos = vec![
        OsString::from(OPCION_LANZAR_LIGADO),
        OsString::from(padre.to_string()),
    ];
    argumentos.extend(con_el_aviso(aviso));
    argumentos.extend([
        OsString::from(SEPARADOR_DE_LA_ORDEN),
        programa.to_os_string(),
    ]);
    argumentos
}

/// `--aviso` con su fichero, si lo hay.
fn con_el_aviso(aviso: Option<&Path>) -> Vec<OsString> {
    aviso
        .map(|ruta| {
            vec![
                OsString::from(OPCION_AVISO),
                ruta.as_os_str().to_os_string(),
            ]
        })
        .unwrap_or_default()
}

/// Lo que sigue a `--lanzar-ligado`, como lo da el sistema: el pid del padre, el aviso si lo hay,
/// el separador y la orden, que no puede faltar ([`padre_aviso_y_orden`]), sin pasar la orden a
/// texto.
fn orden_ligada_leida(argumentos: &[OsString]) -> Orden {
    match padre_aviso_y_orden(argumentos) {
        Some((padre, aviso, orden)) => Orden::LanzarLigado {
            padre,
            aviso,
            orden: orden.to_vec(),
        },
        None => Orden::FaltaValor(OPCION_LANZAR_LIGADO.to_string()),
    }
}

/// Qué se pidió, con los argumentos tal como los da el sistema (`std::env::args_os`). El lanzador
/// ligado los recibe sin pasar a texto, porque la ruta del programa puede no ser UTF-8; los demás
/// se leen como texto con [`interpretar`], y uno que no lo sea no se entiende.
pub fn interpretar_crudos(argumentos: Vec<OsString>) -> Orden {
    if argumentos.first().map(OsString::as_os_str) == Some(OsStr::new(OPCION_LANZAR_LIGADO)) {
        return orden_ligada_leida(&argumentos);
    }
    let mut textos = Vec::with_capacity(argumentos.len());
    for argumento in argumentos {
        match argumento.into_string() {
            Ok(texto) => textos.push(texto),
            Err(crudo) => return Orden::NoEntendido(crudo.to_string_lossy().into_owned()),
        }
    }
    interpretar(&textos)
}

/// Los argumentos con que Programator (pid `padre`) se lanza a sí mismo como vigía de `programa`:
/// lo contrario de lo que [`interpretar`] reconoce como [`Orden::VigilarOrden`]. Los argumentos
/// del programa van detrás.
pub fn orden_del_vigia(padre: u32, aviso: &Path, programa: &str) -> Vec<OsString> {
    let mut argumentos = vec![
        OsString::from(OPCION_VIGILAR_ORDEN),
        OsString::from(padre.to_string()),
    ];
    argumentos.extend(con_el_aviso(Some(aviso)));
    argumentos.extend([
        OsString::from(SEPARADOR_DE_LA_ORDEN),
        OsString::from(programa),
    ]);
    argumentos
}

/// La opción que cambia el modelo solo en esta ejecución, detrás de `--banco` y de `--diagnostico`.
/// La comprobación aparte no la admite: no carga ningún modelo.
pub const OPCION_MODELO: &str = "--modelo";

/// Lo que distingue una opción de un valor: una carpeta o un fichero no empiezan así.
const PREFIJO_DE_OPCION: &str = "--";

// Las opciones de la línea de órdenes, escritas una vez. Las usan el análisis, la ayuda y los
// mensajes que enseñan a usarlas, para que renombrar una no deje textos con el nombre viejo.
/// Muestra la ayuda.
pub const OPCION_AYUDA: &str = "--ayuda";
/// La forma corta de la ayuda, la de casi todas las herramientas.
pub const OPCION_AYUDA_CORTA: &str = "-h";
/// Escribe la versión.
pub const OPCION_VERSION: &str = "--version";
/// El estado de la máquina, el motor y el modelo, sin arrancar el ciclo.
pub const OPCION_DIAGNOSTICO: &str = "--diagnostico";
/// La carpeta de trabajo, que manda sobre la del TOML.
pub const OPCION_RUTA: &str = "--ruta";
/// Pasa una tanda del banco de modelos.
pub const OPCION_BANCO: &str = "--banco";
/// Solo las pruebas ocultas de una tanda ya pasada.
pub const OPCION_BANCO_COMPROBAR: &str = "--banco-comprobar";
/// Rehace el informe de una tanda.
pub const OPCION_BANCO_INFORME: &str = "--banco-informe";
/// Compara dos tandas guardadas.
pub const OPCION_BANCO_COMPARAR: &str = "--banco-comparar";
/// Anota una tanda en el registro de modelos.
pub const OPCION_REGISTRO_ANOTAR: &str = "--registro-anotar";
/// Busca candidatos en Hugging Face.
pub const OPCION_REVISION_BUSCAR: &str = "--revision-buscar";
/// Escribe o reutiliza la tabla de modelos para este equipo.
pub const OPCION_MODELOS: &str = "--modelos";
/// Propone qué modelos se quedan y cuáles se retiran.
pub const OPCION_REVISION_PROPONER: &str = "--revision-proponer";
/// Retira un modelo.
pub const OPCION_RETIRAR_MODELO: &str = "--retirar-modelo";
/// Descarga un candidato de la última búsqueda o un fichero de la tabla de modelos.
pub const OPCION_DESCARGAR_MODELO: &str = "--descargar-modelo";
/// Comprueba un `llama-server` con un modelo.
pub const OPCION_COMPROBAR_MOTOR: &str = "--comprobar-motor";
/// Vuelve a la compilación anterior del motor.
pub const OPCION_MOTOR_ANTERIOR: &str = "--motor-anterior";

/// `orden`, si no queda nada desde `desde`; si queda algo, no se entiende. Una orden no ignora en
/// silencio lo que sobra: si no, `--ruta X --banco-comprobar T` arrancaría el ciclo sobre X y se
/// olvidaría de la comprobación.
fn sin_sobrantes(argumentos: &[String], desde: usize, orden: Orden) -> Orden {
    match argumentos.get(desde) {
        Some(sobrante) => Orden::NoEntendido(sobrante.clone()),
        None => orden,
    }
}

/// El valor que va detrás de la opción en `posicion`, si lo hay y no es otra opción.
fn valor_tras(argumentos: &[String], posicion: usize) -> Option<&String> {
    argumentos
        .get(posicion + 1)
        .filter(|valor| !valor.starts_with(PREFIJO_DE_OPCION))
}

/// Las opciones de `admitidas` que trae `resto`, cada una con su valor detrás, en cualquier orden.
///
/// Nada sobra sin decirlo: lo primero que no sea una opción admitida, o una que se repita, es la
/// orden [`Orden::NoEntendido`] con ello; una opción sin valor detrás, [`Orden::FaltaValor`]. La
/// orden va en una caja: la de `--lanzar-aislado` es grande, y así el resultado no lo es.
fn opciones_con_valor(
    resto: &[String],
    admitidas: &[&'static str],
) -> Result<BTreeMap<&'static str, String>, Box<Orden>> {
    let mut leidas = BTreeMap::new();
    let mut posicion = 0;
    while let Some(argumento) = resto.get(posicion) {
        let opcion = admitidas
            .iter()
            .find(|admitida| **admitida == argumento.as_str())
            .filter(|admitida| !leidas.contains_key(**admitida))
            .ok_or_else(|| Box::new(Orden::NoEntendido(argumento.clone())))?;
        let valor = valor_tras(resto, posicion)
            .ok_or_else(|| Box::new(Orden::FaltaValor(opcion.to_string())))?;
        leidas.insert(*opcion, valor.clone());
        posicion += 2;
    }
    Ok(leidas)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn argumentos(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Lo que sobra detrás de estas órdenes no se ignora en silencio.
    #[test]
    fn lo_que_sobra_tras_una_orden_completa_no_se_entiende() {
        for (orden, sobrante) in [
            (vec![OPCION_VERSION, "extra"], "extra"),
            (
                vec![OPCION_RUTA, "carpeta", OPCION_BANCO_COMPROBAR],
                OPCION_BANCO_COMPROBAR,
            ),
            (vec![OPCION_BANCO_INFORME, "res.json", "otro"], "otro"),
        ] {
            assert_eq!(
                interpretar(&argumentos(&orden)),
                Orden::NoEntendido(sobrante.to_string()),
                "{orden:?}"
            );
        }
        assert_eq!(interpretar(&argumentos(&[OPCION_VERSION])), Orden::Version);
    }

    /// La columna se mide en caracteres: en bytes, una invocación con acentos quedaría corta.
    #[test]
    fn la_columna_de_la_ayuda_se_mide_en_caracteres() {
        let linea = linea_de_uso("año", "x");
        assert_eq!(
            linea.find('x').map(|i| linea[..i].chars().count()),
            Some(COLUMNA_DE_LA_DESCRIPCION)
        );
    }

    /// Cada opción se escribe una vez. Las que se dan solas se reconocen, y
    /// todas salen en la ayuda tal como se reconocen.
    #[test]
    fn cada_opcion_se_reconoce_y_sale_en_la_ayuda() {
        let ayuda = texto_de_ayuda("0.0.0");
        for opcion in [
            OPCION_AYUDA,
            OPCION_VERSION,
            OPCION_DIAGNOSTICO,
            OPCION_RUTA,
            OPCION_BANCO,
            OPCION_BANCO_COMPROBAR,
            OPCION_BANCO_INFORME,
            OPCION_BANCO_COMPARAR,
            OPCION_REGISTRO_ANOTAR,
            OPCION_REVISION_BUSCAR,
            OPCION_MODELOS,
            OPCION_REVISION_PROPONER,
            OPCION_RETIRAR_MODELO,
            OPCION_DESCARGAR_MODELO,
            OPCION_COMPROBAR_MOTOR,
            OPCION_MOTOR_ANTERIOR,
            OPCION_MODELO,
        ] {
            assert!(ayuda.contains(opcion), "{opcion} no sale en la ayuda");
            if opcion != OPCION_MODELO {
                assert!(
                    !matches!(interpretar(&argumentos(&[opcion])), Orden::NoEntendido(_)),
                    "{opcion} no se reconoce"
                );
            }
        }
        assert_eq!(
            interpretar(&argumentos(&[OPCION_AYUDA_CORTA])),
            Orden::Ayuda
        );
    }

    #[test]
    fn la_orden_del_ayudante_se_reconoce_tal_cual_se_compone() {
        let orden = argumentos(&["bash", "-c", "cargo test -- --nocapture"]);

        for encierro in [
            EncierroDeWindows::Contenedor("Programator.Codigo.7.a".into()),
            EncierroDeWindows::SoloIntegridadBaja,
            EncierroDeWindows::SoloTrabajo,
        ] {
            for exigencia in [Exigencia::LoQueSePueda, Exigencia::Completa] {
                let compuesta =
                    orden_del_ayudante("C:/p/programator.exe", &encierro, exigencia, &orden);

                assert_eq!(compuesta[0], "C:/p/programator.exe");
                assert_eq!(
                    interpretar(&compuesta[1..]),
                    Orden::LanzarAislado {
                        reglas: Box::default(),
                        procesos: ReglasDeProcesos::default(),
                        encierro: Some(encierro.clone()),
                        exigencia,
                        orden: orden.clone()
                    }
                );
            }
        }
        // Dos encierros a la vez no valen: no se sabría en cuál va la orden.
        for (una, otra) in [
            (
                ["--contenedor", "Programator.Codigo.7.a"],
                ["--solo-integridad-baja", "1"],
            ),
            (
                ["--contenedor", "Programator.Codigo.7.a"],
                ["--solo-job", "1"],
            ),
            (["--solo-integridad-baja", "1"], ["--solo-job", "1"]),
        ] {
            let mut dos = argumentos(&["--lanzar-aislado"]);
            dos.extend(argumentos(&una));
            dos.extend(argumentos(&otra));
            dos.extend(argumentos(&["--", "bash"]));
            assert_eq!(
                interpretar(&dos),
                Orden::FaltaValor("--lanzar-aislado".into()),
                "{dos:?}"
            );
        }
        // Sin contenedor detrás, falta su valor.
        assert_eq!(
            interpretar(&argumentos(&["--lanzar-aislado", "--contenedor"])),
            Orden::FaltaValor("--lanzar-aislado".into())
        );
    }

    /// Las carpetas que tapa el envoltorio vuelven con su dispositivo, también con «:» en la
    /// carpeta; una sin dispositivo que se entienda no vale.
    #[test]
    fn las_tapadas_por_el_envoltorio_vuelven_tal_cual_se_componen() {
        let reglas = ReglasDeFicheros::default().con_tapadas_por_el_envoltorio(vec![
            TapadaPorElEnvoltorio {
                carpeta: "/tmp".into(),
                dispositivo_de_fuera: 2049,
            },
            TapadaPorElEnvoltorio {
                carpeta: "/a:b".into(),
                dispositivo_de_fuera: 7,
            },
        ]);
        let orden = argumentos(&["true"]);
        let procesos = ReglasDeProcesos::default();
        let mut compuesta = prefijo_del_ayudante(
            "/p/programator",
            &reglas,
            &procesos,
            Exigencia::LoQueSePueda,
        );
        compuesta.extend(orden.clone());

        assert!(
            compuesta.contains(&"2049:/tmp".to_string()),
            "{compuesta:?}"
        );
        assert_eq!(
            interpretar(&compuesta[1..]),
            Orden::LanzarAislado {
                reglas: Box::new(reglas),
                procesos,
                encierro: None,
                exigencia: Exigencia::LoQueSePueda,
                orden
            }
        );
        assert_eq!(
            interpretar(&argumentos(&[
                "--lanzar-aislado",
                "--tapada-por-el-envoltorio",
                "/tmp",
                "--",
                "true"
            ])),
            Orden::FaltaValor("--tapada-por-el-envoltorio".into())
        );
    }

    /// Con reglas de ficheros, cada ruta vuelve a su lista y en su orden, también una que empieza
    /// por «--»; lo que va tras el separador es la orden, aunque traiga «--leer».
    #[test]
    fn el_ayudante_con_reglas_se_reconoce_tal_cual_se_compone() {
        let reglas = ReglasDeFicheros::nuevas(
            vec!["/usr".into(), "--rara".into()],
            vec!["/tmp/cache con espacios".into()],
        )
        .con_tapadas(vec!["/run".into(), "/tmp".into()]);
        let orden = argumentos(&["bash", "-c", "x", "--leer", "/"]);

        let procesos = ReglasDeProcesos::default();
        let mut compuesta = prefijo_del_ayudante(
            "/p/programator",
            &reglas,
            &procesos,
            Exigencia::LoQueSePueda,
        );
        compuesta.extend(orden.clone());

        assert!(
            !compuesta.contains(&"--exigir-aislamiento-completo".to_string()),
            "{compuesta:?}"
        );
        assert_eq!(
            compuesta[..12],
            argumentos(&[
                "/p/programator",
                "--lanzar-aislado",
                "--leer",
                "/usr",
                "--leer",
                "--rara",
                "--escribir",
                "/tmp/cache con espacios",
                "--tapar",
                "/run",
                "--tapar",
                "/tmp",
            ])
        );
        assert_eq!(
            interpretar(&compuesta[1..]),
            Orden::LanzarAislado {
                reglas: Box::new(reglas),
                procesos,
                encierro: None,
                exigencia: Exigencia::LoQueSePueda,
                orden
            }
        );
    }

    /// Los ficheros de los antepasados viajan con su opción, aparte de los de lectura, y vuelven
    /// tal cual se componen.
    #[test]
    fn los_ficheros_de_los_antepasados_vuelven_tal_cual_se_componen() {
        let reglas = ReglasDeFicheros::nuevas(vec!["/usr".into()], Vec::new())
            .con_ficheros_de_los_antepasados(vec![
                "/p/Cargo.toml".into(),
                "/p/.cargo/config.toml".into(),
            ]);
        let procesos = ReglasDeProcesos::default();
        let orden = argumentos(&["cargo", "build"]);
        let mut compuesta = prefijo_del_ayudante(
            "/p/programator",
            &reglas,
            &procesos,
            Exigencia::LoQueSePueda,
        );
        compuesta.extend(orden.clone());

        assert_eq!(
            compuesta[2..8],
            argumentos(&[
                "--leer",
                "/usr",
                "--leer-de-un-antepasado",
                "/p/Cargo.toml",
                "--leer-de-un-antepasado",
                "/p/.cargo/config.toml",
            ])
        );
        assert_eq!(
            interpretar(&compuesta[1..]),
            Orden::LanzarAislado {
                reglas: Box::new(reglas),
                procesos,
                encierro: None,
                exigencia: Exigencia::LoQueSePueda,
                orden
            }
        );
    }

    /// El tamaño de las tapadas, los espacios de fuera y los topes vuelven tal cual se componen;
    /// un valor que no es un número no lanza nada.
    #[test]
    fn el_ayudante_con_procesos_y_tamano_se_reconoce_tal_cual_se_compone() {
        let reglas = ReglasDeFicheros::default()
            .con_tamano_de_las_tapadas(Some(512))
            .con_montajes_por_el_envoltorio(true)
            .con_sockets_unix_con_tapas(true)
            .con_carpeta_de_la_orden(Some("/t/con espacio".into()));
        let procesos = ReglasDeProcesos::nuevas(
            EspaciosDeFuera {
                procesos: Some(4026531836),
                ipc: Some(4026531839),
            },
            Some(8192),
            Some(TopesDelGrupo {
                tareas: 4096,
                memoria_mib: 8192,
            }),
        )
        .con_cuota(Some(CuotaDelCodigo {
            tareas_del_codigo: 398,
            tareas_en_uso: 31,
            espacio_de_usuarios_de_fuera: Some(4026531837),
        }))
        .con_fichero_maximo_mib(Some(20480));
        let orden = argumentos(&["sh", "-c", "x"]);

        let mut compuesta =
            prefijo_del_ayudante("/p/programator", &reglas, &procesos, Exigencia::Completa);
        compuesta.extend(orden.clone());

        assert!(
            compuesta.contains(&"--exigir-aislamiento-completo".to_string()),
            "{compuesta:?}"
        );
        assert!(
            compuesta.contains(&"--sockets-unix-con-tapas".to_string()),
            "{compuesta:?}"
        );
        for numero in [
            "4026531836",
            "4026531839",
            "4096",
            "398",
            "31",
            "4026531837",
            "20480",
        ] {
            assert!(compuesta.contains(&numero.to_string()), "{compuesta:?}");
        }
        assert!(
            compuesta.contains(&"/t/con espacio".to_string()),
            "{compuesta:?}"
        );
        assert_eq!(
            interpretar(&compuesta[1..]),
            Orden::LanzarAislado {
                reglas: Box::new(reglas),
                procesos,
                encierro: None,
                exigencia: Exigencia::Completa,
                orden
            }
        );
        for opcion in [
            "--tamano-de-las-tapadas",
            "--espacio-de-procesos-de-fuera",
            "--espacio-ipc-de-fuera",
            "--memoria-maxima-mib",
            "--fichero-maximo-mib",
            "--tareas-del-grupo",
            "--memoria-del-grupo-mib",
            "--tareas-del-codigo",
            "--tareas-en-uso",
            "--espacio-de-usuarios-de-fuera",
            "--montajes-del-envoltorio",
            "--solo-job",
            "--exigir-aislamiento-completo",
        ] {
            assert_eq!(
                interpretar(&argumentos(&["--lanzar-aislado", opcion, "x", "--", "sh"])),
                Orden::FaltaValor(opcion.into())
            );
        }
    }

    /// Una regla sin ruta, una opción que no es de reglas o la falta de orden no lanzan nada.
    #[test]
    fn el_ayudante_con_reglas_incompletas_no_se_lanza() {
        let falta = Orden::FaltaValor("--lanzar-aislado".to_string());
        for incompleta in [
            &["--lanzar-aislado", "--leer"][..],
            &["--lanzar-aislado", "--leer", "/usr"],
            &["--lanzar-aislado", "--leer", "/usr", "--"],
            &["--lanzar-aislado", "--otra", "/usr", "--", "sh"],
            &["--lanzar-aislado", "--escribir", "/x", "sh"],
            &["--lanzar-aislado", "--tapar"],
            &["--lanzar-aislado", "--tapar", "/run", "sh"],
        ] {
            assert_eq!(
                interpretar(&argumentos(incompleta)),
                falta,
                "{incompleta:?}"
            );
        }
    }

    #[test]
    fn la_orden_del_vigia_se_reconoce_tal_cual_se_compone() {
        let mut compuesta = orden_del_vigia(4321, Path::new("/tmp/avisos/7"), "rustc");
        compuesta.extend(
            argumentos(&["--edition", "2021", "-"])
                .into_iter()
                .map(OsString::from),
        );

        assert_eq!(
            interpretar_crudos(compuesta),
            Orden::VigilarOrden {
                padre: 4321,
                aviso: Some(PathBuf::from("/tmp/avisos/7")),
                orden: argumentos(&["rustc", "--edition", "2021", "-"]),
            }
        );
    }

    #[test]
    fn el_vigia_sin_padre_separador_u_orden_no_se_lanza() {
        let falta = Orden::FaltaValor("--vigilar-orden".to_string());
        for incompleta in [
            &["--vigilar-orden"][..],
            &["--vigilar-orden", "12"],
            &["--vigilar-orden", "12", "--"],
            &["--vigilar-orden", "x", "--", "sh"],
            &["--vigilar-orden", "12", "sh"],
            &["--vigilar-orden", "12", "--aviso"],
            &["--vigilar-orden", "12", "--aviso", "/a", "--"],
            &["--vigilar-orden", "12", "--aviso", "/a", "sh"],
        ] {
            assert_eq!(
                interpretar(&argumentos(incompleta)),
                falta,
                "{incompleta:?}"
            );
        }
        assert!(!texto_de_ayuda("0.0.0").contains("--vigilar-orden"));
    }

    #[test]
    fn la_orden_ligada_se_reconoce_tal_cual_se_compone() {
        let mut compuesta = orden_ligada(4321, None, OsStr::new("llama-server"));
        compuesta.extend(
            argumentos(&["--port", "8080", "--"])
                .into_iter()
                .map(OsString::from),
        );
        let esperada = Orden::LanzarLigado {
            padre: 4321,
            aviso: None,
            orden: argumentos(&["llama-server", "--port", "8080", "--"])
                .into_iter()
                .map(OsString::from)
                .collect(),
        };

        assert_eq!(interpretar_crudos(compuesta.clone()), esperada);
        let textos: Vec<String> = compuesta
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(interpretar(&textos), esperada);
    }

    /// En Linux una ruta puede no ser UTF-8: la orden ligada la lleva tal cual, sin cambiarla.
    #[cfg(unix)]
    #[test]
    fn la_orden_ligada_lleva_una_ruta_que_no_es_utf8_tal_cual() {
        use std::os::unix::ffi::OsStrExt;
        let programa = OsStr::from_bytes(b"/motor-\xff/llama-server");

        let aviso = Path::new("/tmp/avisos/3");
        let compuesta = orden_ligada(4321, Some(aviso), programa);

        assert_eq!(
            interpretar_crudos(compuesta),
            Orden::LanzarLigado {
                padre: 4321,
                aviso: Some(aviso.to_path_buf()),
                orden: vec![programa.to_os_string()],
            }
        );
    }

    /// Un argumento que no es texto, fuera del lanzador ligado, no se entiende: antes hacía
    /// terminar a Programator con un pánico.
    #[cfg(unix)]
    #[test]
    fn un_argumento_que_no_es_texto_no_se_entiende() {
        use std::os::unix::ffi::OsStrExt;
        let raro = OsStr::from_bytes(b"--ruta-\xff").to_os_string();

        assert!(matches!(
            interpretar_crudos(vec![raro]),
            Orden::NoEntendido(_)
        ));
    }

    #[test]
    fn el_lanzador_ligado_sin_padre_separador_u_orden_no_se_lanza() {
        let falta = Orden::FaltaValor("--lanzar-ligado".to_string());
        for incompleta in [
            &["--lanzar-ligado"][..],
            &["--lanzar-ligado", "12"],
            &["--lanzar-ligado", "12", "--"],
            &["--lanzar-ligado", "x", "--", "sh"],
            &["--lanzar-ligado", "12", "sh"],
        ] {
            assert_eq!(
                interpretar(&argumentos(incompleta)),
                falta,
                "{incompleta:?}"
            );
        }
        assert!(!texto_de_ayuda("0.0.0").contains("--lanzar-ligado"));
    }

    #[test]
    fn el_ayudante_sin_separador_o_sin_orden_no_se_lanza() {
        let falta = Orden::FaltaValor("--lanzar-aislado".to_string());
        assert_eq!(interpretar(&argumentos(&["--lanzar-aislado"])), falta);
        assert_eq!(interpretar(&argumentos(&["--lanzar-aislado", "--"])), falta);
        assert_eq!(
            interpretar(&argumentos(&["--lanzar-aislado", "bash"])),
            falta
        );
    }

    #[test]
    fn las_listas_del_motor_se_piden_con_la_carpeta_de_las_fuentes() {
        assert_eq!(
            interpretar(&argumentos(&["--listas-del-motor", "llama.cpp-b12977"])),
            Orden::ListasDelMotor {
                fuentes: "llama.cpp-b12977".to_string()
            }
        );
    }

    #[test]
    fn las_listas_del_motor_sin_carpeta_o_con_sobrantes_no_se_entienden() {
        assert_eq!(
            interpretar(&argumentos(&["--listas-del-motor"])),
            Orden::FaltaValor("--listas-del-motor".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--listas-del-motor", "--version"])),
            Orden::FaltaValor("--listas-del-motor".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--listas-del-motor", "fuentes", "otra"])),
            Orden::NoEntendido("otra".to_string())
        );
    }

    /// Es una herramienta de la comprobación diaria, no una orden para quien usa Programator.
    #[test]
    fn las_listas_del_motor_no_salen_en_la_ayuda() {
        assert!(!texto_de_ayuda("0.0.0").contains(OPCION_LISTAS_DEL_MOTOR));
    }

    #[test]
    fn el_ayudante_no_sale_en_la_ayuda() {
        assert!(!texto_de_ayuda("0.0.0").contains("--lanzar-aislado"));
    }

    #[test]
    fn sin_argumentos_se_ejecuta_el_ciclo() {
        assert_eq!(
            interpretar(&argumentos(&[])),
            Orden::Ejecutar { ruta: None }
        );
    }

    #[test]
    fn la_ruta_se_recoge_con_su_valor() {
        assert_eq!(
            interpretar(&argumentos(&["--ruta", "C:/proyectos/mi-proyecto"])),
            Orden::Ejecutar {
                ruta: Some("C:/proyectos/mi-proyecto".to_string())
            }
        );
    }

    #[test]
    fn una_ruta_sin_valor_no_arranca() {
        // Arrancar un proceso desatendido sobre una carpeta que no se sabe cuál es sería peor que
        // no arrancar.
        assert_eq!(
            interpretar(&argumentos(&["--ruta"])),
            Orden::FaltaValor("--ruta".to_string())
        );
    }

    #[test]
    fn una_ruta_seguida_de_otra_orden_tampoco_arranca() {
        // «--ruta --version» es casi seguro un dedo que se saltó la carpeta.
        assert_eq!(
            interpretar(&argumentos(&["--ruta", "--version"])),
            Orden::FaltaValor("--ruta".to_string())
        );
    }

    /// Solo «--» anuncia otra opción: una carpeta que empiece por un guion es un valor válido.
    #[test]
    fn un_valor_que_empieza_por_un_solo_guion_es_un_valor() {
        assert_eq!(
            interpretar(&argumentos(&["--ruta", "-borrador"])),
            Orden::Ejecutar {
                ruta: Some("-borrador".to_string())
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco", "-banco"])),
            Orden::Banco {
                carpeta: "-banco".to_string(),
                modelo: None,
            }
        );
    }

    #[test]
    fn el_texto_de_ayuda_documenta_la_ruta() {
        let texto = texto_de_ayuda("0.9.0");
        assert!(texto.contains("--ruta"), "{texto}");
    }

    #[test]
    fn las_dos_formas_de_pedir_ayuda_valen() {
        assert_eq!(interpretar(&argumentos(&["--ayuda"])), Orden::Ayuda);
        assert_eq!(interpretar(&argumentos(&["-h"])), Orden::Ayuda);
    }

    #[test]
    fn se_reconocen_version_y_diagnostico() {
        assert_eq!(interpretar(&argumentos(&["--version"])), Orden::Version);
        assert_eq!(
            interpretar(&argumentos(&["--diagnostico"])),
            Orden::Diagnostico { modelo: None }
        );
    }

    #[test]
    fn un_argumento_desconocido_no_arranca_el_ciclo() {
        // Arrancar un proceso desatendido porque no se entendió lo que se pedía es la peor
        // respuesta posible: se dice qué no se entendió y se termina.
        assert_eq!(
            interpretar(&argumentos(&["--actualizar-motor"])),
            Orden::NoEntendido("--actualizar-motor".to_string())
        );
    }

    #[test]
    fn el_primer_argumento_que_no_se_entiende_es_el_que_se_nombra() {
        assert_eq!(
            interpretar(&argumentos(&["--nada", "--ayuda"])),
            Orden::NoEntendido("--nada".to_string())
        );
    }

    #[test]
    fn la_ayuda_gana_a_lo_que_venga_detras() {
        // Pedir ayuda y otra cosa a la vez no es ambiguo: quien pregunta, pregunta.
        assert_eq!(
            interpretar(&argumentos(&["--ayuda", "--version"])),
            Orden::Ayuda
        );
    }

    #[test]
    fn el_banco_se_recoge_con_su_carpeta() {
        assert_eq!(
            interpretar(&argumentos(&["--banco", "evaluacion/banco"])),
            Orden::Banco {
                carpeta: "evaluacion/banco".to_string(),
                modelo: None,
            }
        );
    }

    #[test]
    fn la_autorizacion_de_maquina_ya_no_existe() {
        // Programator solo usa el equipo donde corre, y ejecutar
        // ahí no se autoriza. Una orden de antes con la opción no se toma por otra cosa.
        let opcion = "--maquina-autorizada".to_string();
        assert_eq!(
            interpretar(&argumentos(&[
                "--banco",
                "b",
                "--maquina-autorizada",
                "local"
            ])),
            Orden::NoEntendido(opcion.clone())
        );
        assert_eq!(
            interpretar(&argumentos(&[
                "--banco-comprobar",
                "t",
                "--maquina-autorizada",
                "local"
            ])),
            Orden::NoEntendido(opcion)
        );
        assert!(!texto_de_ayuda("0.0.0").contains("--maquina-autorizada"));
    }

    #[test]
    fn al_banco_le_falta_la_carpeta() {
        assert_eq!(
            interpretar(&argumentos(&["--banco"])),
            Orden::FaltaValor("--banco".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco", "--modelo", "x.gguf"])),
            Orden::FaltaValor("--banco".to_string())
        );
    }

    #[test]
    fn las_opciones_con_valor_valen_en_cualquier_orden_y_una_sola_vez() {
        let admitidas = ["--a", "--b"];
        let leidas =
            opciones_con_valor(&argumentos(&["--b", "2", "--a", "1"]), &admitidas).unwrap();
        assert_eq!(leidas["--a"], "1");
        assert_eq!(leidas["--b"], "2");
        assert!(opciones_con_valor(&[], &admitidas).unwrap().is_empty());
        assert_eq!(
            opciones_con_valor(&argumentos(&["--a", "1", "--a", "3"]), &admitidas),
            Err(Box::new(Orden::NoEntendido("--a".to_string())))
        );
        assert_eq!(
            opciones_con_valor(&argumentos(&["--a", "--b", "2"]), &admitidas),
            Err(Box::new(Orden::FaltaValor("--a".to_string())))
        );
        assert_eq!(
            opciones_con_valor(&argumentos(&["--c", "1"]), &admitidas),
            Err(Box::new(Orden::NoEntendido("--c".to_string())))
        );
    }

    #[test]
    fn el_banco_y_el_diagnostico_recogen_el_modelo() {
        assert_eq!(
            interpretar(&argumentos(&["--banco", "b", "--modelo", "otro.gguf"])),
            Orden::Banco {
                carpeta: "b".to_string(),
                modelo: Some("otro.gguf".to_string()),
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--diagnostico", "--modelo", "otro.gguf"])),
            Orden::Diagnostico {
                modelo: Some("otro.gguf".to_string())
            }
        );
    }

    #[test]
    fn el_modelo_sin_valor_o_algo_sobrante_no_pasa() {
        assert_eq!(
            interpretar(&argumentos(&["--banco", "b", "--modelo"])),
            Orden::FaltaValor("--modelo".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--diagnostico", "--modelo"])),
            Orden::FaltaValor("--modelo".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--diagnostico", "otra"])),
            Orden::NoEntendido("otra".to_string())
        );
        // La comprobación aparte no carga el modelo, así que no lo admite.
        assert_eq!(
            interpretar(&argumentos(&[
                "--banco-comprobar",
                "t",
                "--modelo",
                "x.gguf"
            ])),
            Orden::NoEntendido("--modelo".to_string())
        );
    }

    #[test]
    fn la_ayuda_cuenta_el_modelo() {
        let ayuda = texto_de_ayuda("0.0.0");
        assert!(
            ayuda.contains("--diagnostico [--modelo <fichero>]"),
            "{ayuda}"
        );
        assert!(ayuda.contains("--modelo <fichero>]"), "{ayuda}");
    }

    #[test]
    fn una_opcion_mal_escrita_o_algo_sobrante_no_pasa_el_banco() {
        assert_eq!(
            interpretar(&argumentos(&["--banco", "b", "--maquina", "VM"])),
            Orden::NoEntendido("--maquina".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco", "b", "--modelo", "x.gguf", "otra"])),
            Orden::NoEntendido("otra".to_string())
        );
    }

    #[test]
    fn la_comprobacion_aparte_se_recoge_con_su_tanda() {
        assert_eq!(
            interpretar(&argumentos(&["--banco-comprobar", "b/resultados/t1"])),
            Orden::BancoComprobar {
                tanda: "b/resultados/t1".to_string(),
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-comprobar"])),
            Orden::FaltaValor("--banco-comprobar".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-comprobar", "t", "--maquina", "VM"])),
            Orden::NoEntendido("--maquina".to_string())
        );
    }

    #[test]
    fn el_informe_del_banco_se_recoge_y_pide_su_fichero() {
        assert_eq!(
            interpretar(&argumentos(&["--banco-informe", "r/resultados.toml"])),
            Orden::BancoInforme {
                resultados: "r/resultados.toml".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-informe"])),
            Orden::FaltaValor("--banco-informe".to_string())
        );
    }

    #[test]
    fn anotar_en_el_registro_pide_la_tanda_y_no_admite_nada_detras() {
        assert_eq!(
            interpretar(&argumentos(&["--registro-anotar", "r/a"])),
            Orden::RegistroAnotar {
                tanda: "r/a".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--registro-anotar"])),
            Orden::FaltaValor("--registro-anotar".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--registro-anotar", "r/a", "r/b"])),
            Orden::NoEntendido("r/b".to_string())
        );
    }

    #[test]
    fn buscar_en_la_revision_no_lleva_valores() {
        assert_eq!(
            interpretar(&argumentos(&["--revision-buscar"])),
            Orden::RevisionBuscar
        );
        assert_eq!(
            interpretar(&argumentos(&["--revision-buscar", "x"])),
            Orden::NoEntendido("x".to_string())
        );
        assert!(texto_de_ayuda("0.0.0").contains("--revision-buscar"));
    }

    #[test]
    fn t10_la_tabla_de_modelos_no_lleva_valores() {
        assert_eq!(interpretar(&argumentos(&["--modelos"])), Orden::Modelos);
        assert_eq!(
            interpretar(&argumentos(&["--modelos", "x"])),
            Orden::NoEntendido("x".to_string())
        );
        assert!(texto_de_ayuda("0.0.0").contains("--modelos "));
    }

    #[test]
    fn proponer_en_la_revision_no_lleva_valores() {
        assert_eq!(
            interpretar(&argumentos(&["--revision-proponer"])),
            Orden::RevisionProponer
        );
        assert_eq!(
            interpretar(&argumentos(&["--revision-proponer", "x"])),
            Orden::NoEntendido("x".to_string())
        );
        assert!(texto_de_ayuda("0.0.0").contains("--revision-proponer"));
    }

    #[test]
    fn retirar_un_modelo_pide_el_fichero_y_no_admite_nada_detras() {
        assert_eq!(
            interpretar(&argumentos(&["--retirar-modelo", "m.gguf"])),
            Orden::RetirarModelo {
                fichero: "m.gguf".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--retirar-modelo"])),
            Orden::FaltaValor("--retirar-modelo".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--retirar-modelo", "m.gguf", "x"])),
            Orden::NoEntendido("x".to_string())
        );
        assert!(texto_de_ayuda("0.0.0").contains("--retirar-modelo"));
    }

    #[test]
    fn descargar_un_modelo_pide_el_repositorio_y_el_fichero() {
        assert_eq!(
            interpretar(&argumentos(&["--descargar-modelo", "a/b", "m.gguf"])),
            Orden::DescargarModelo {
                repositorio: "a/b".to_string(),
                fichero: "m.gguf".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--descargar-modelo", "a/b"])),
            Orden::FaltaValor("--descargar-modelo".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--descargar-modelo", "a/b", "m.gguf", "x"])),
            Orden::NoEntendido("x".to_string())
        );
        assert!(texto_de_ayuda("0.0.0").contains("--descargar-modelo"));
    }

    #[test]
    fn comprobar_el_motor_pide_el_binario_y_el_modelo() {
        assert_eq!(
            interpretar(&argumentos(&[
                "--comprobar-motor",
                "llama-server",
                "m.gguf"
            ])),
            Orden::ComprobarMotor {
                binario: "llama-server".to_string(),
                modelo: "m.gguf".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--comprobar-motor", "llama-server"])),
            Orden::FaltaValor("--comprobar-motor".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--comprobar-motor", "b", "m.gguf", "x"])),
            Orden::NoEntendido("x".to_string())
        );
    }

    #[test]
    fn volver_al_motor_anterior_no_admite_nada_detras() {
        assert_eq!(
            interpretar(&argumentos(&["--motor-anterior"])),
            Orden::MotorAnterior
        );
        assert_eq!(
            interpretar(&argumentos(&["--motor-anterior", "b1"])),
            Orden::NoEntendido("b1".to_string())
        );
    }

    #[test]
    fn comparar_tandas_pide_las_dos_y_no_admite_nada_detras() {
        assert_eq!(
            interpretar(&argumentos(&["--banco-comparar", "r/a", "r/b"])),
            Orden::BancoComparar {
                tanda_a: "r/a".to_string(),
                tanda_b: "r/b".to_string()
            }
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-comparar", "r/a"])),
            Orden::FaltaValor("--banco-comparar".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-comparar", "r/a", "--ayuda"])),
            Orden::FaltaValor("--banco-comparar".to_string())
        );
        assert_eq!(
            interpretar(&argumentos(&["--banco-comparar", "r/a", "r/b", "r/c"])),
            Orden::NoEntendido("r/c".to_string())
        );
    }

    #[test]
    fn la_ayuda_recoge_las_dos_ordenes_del_banco() {
        let texto = texto_de_ayuda("0.11.0");
        for esperado in [
            "--banco <carpeta>",
            "--banco-informe",
            "--banco-comprobar <tanda>",
            "--banco-comparar <tanda-a> <tanda-b>",
        ] {
            assert!(texto.contains(esperado), "falta «{esperado}»:\n{texto}");
        }
    }

    #[test]
    fn el_texto_de_ayuda_nombra_las_cuatro_formas_de_uso_y_la_version() {
        let texto = texto_de_ayuda("0.5.0");
        assert!(texto.contains("0.5.0"), "{texto}");
        for esperado in ["--ayuda", "--version", "--diagnostico", "programator.toml"] {
            assert!(
                texto.contains(esperado),
                "falta «{esperado}» en la ayuda:\n{texto}"
            );
        }
    }
}
