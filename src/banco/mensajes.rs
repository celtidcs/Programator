//! Lo que el banco cuenta por la terminal, compuesto en un solo sitio.

use std::path::Path;
use std::time::Duration;

use super::comparacion::{Campo, ComparacionDePasada, EstadoDePasada, Veredicto};
use super::config::CLAVE_ACTIVA;
use super::ficha::NOMBRE_RUBRICA;
use super::pasadas::NOMBRE_PASADAS;
use super::resultados::TandaIncompleta;
use super::tanda::{CARPETA_DE_RESULTADOS, CARPETA_DE_RUBRICAS};
use crate::argumentos::{OPCION_BANCO_COMPROBAR, OPCION_BANCO_INFORME};
use crate::arnes::sesion::DesenlacePasada;
use crate::concordancia::{cantidad, juntar_con_y, segun};
use crate::error::Error;
use crate::motor::encaje::RepartoMedido;
use crate::motor::mensajes::inciso_del_reparto;
use crate::motor::partes::{leer_parte, PRIMERA_PARTE};
use crate::motor::proceso::EstadoServidor;
use crate::orden_acotada::DesenlaceDeOrden;
use crate::plataforma::NOMBRE_DEL_EJECUTABLE;
use crate::unidades::MINUTOS_POR_HORA;

/// Lo que tardó un encargo con Devstral, medido el 22/09/2026: entre dos y tres minutos. Solo sirve
/// para avisar de cuánto durará la tanda; no corta nada.
const MINUTOS_POR_ENCARGO: (u64, u64) = (2, 3);

/// Lo que se cuenta antes de empezar.
pub struct Inicio<'a> {
    pub encargos: usize,
    pub semillas: &'a [i64],
    /// La carpeta de este equipo donde se ejecutan las pruebas ocultas; sin ella, no se ejecuta
    /// código del modelo.
    pub carpeta_de_comprobacion: Option<&'a Path>,
    pub hay_codigo_que_comprobar: bool,
    pub resultados: &'a Path,
}

/// Cómo se apagan las pruebas ocultas, con la línea exacta, para los mensajes que lo ofrecen.
fn como_apagarlas() -> String {
    format!("«{CLAVE_ACTIVA} = false» en la sección [comprobacion_local] de banco.toml")
}

/// El principio de todo motivo de «no evaluado» de una entrega: lo que el modelo escribió está, y
/// lo único que falta es saber si funciona (para que el
/// modelo escriba en un lenguaje no hace falta tenerlo instalado; solo para ejecutarlo).
fn escrito_pero_sin_ejecutar(porque: &str) -> String {
    format!(
        "el código está escrito y guardado, pero no se ha ejecutado para comprobar si funciona: \
         {porque}"
    )
}

fn texto_de_minutos(minutos: u64) -> String {
    match (minutos / MINUTOS_POR_HORA, minutos % MINUTOS_POR_HORA) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn mensaje_de_inicio(inicio: &Inicio) -> String {
    let pasadas =
        u64::try_from(inicio.encargos.saturating_mul(inicio.semillas.len())).unwrap_or(u64::MAX);
    let (corto, largo) = MINUTOS_POR_ENCARGO;
    let codigo = match (
        inicio.carpeta_de_comprobacion,
        inicio.hay_codigo_que_comprobar,
    ) {
        (_, false) => "Ningún encargo necesita ejecutar código del modelo.".to_string(),
        (Some(carpeta), true) => format!(
            "⚠️ Al terminar, el código del modelo se ejecutará en este equipo, dentro de {}, con \
             las reglas de [comprobacion_local], y nadie lo ha revisado. Son las pruebas ocultas: \
             si no las quieres, apágalas con {}.",
            carpeta.display(),
            como_apagarlas()
        ),
        (None, true) => format!(
            "Las pruebas ocultas están apagadas ({}): el código del modelo se escribe y se \
             guarda, pero no se ejecuta, y lo que se puntúa ejecutándolo saldrá «no evaluado».",
            como_apagarlas()
        ),
    };
    format!(
        "Banco de modelos: {} encargos × {} semillas ({}) = {pasadas} pasadas.\n\
         Calculado entre {} y {}, a {corto}-{largo} minutos por encargo.\n\
         {codigo}\n\
         Resultados en {}",
        inicio.encargos,
        inicio.semillas.len(),
        semillas_legibles(inicio.semillas),
        texto_de_minutos(pasadas * corto),
        texto_de_minutos(pasadas * largo),
        inicio.resultados.display(),
    )
}

pub fn mensaje_sin_banco_toml(ruta: &Path) -> String {
    format!(
        "No hay {}: se usan los valores por defecto, con las pruebas ocultas encendidas. Ver \
         banco.ejemplo.toml.",
        ruta.display()
    )
}

/// Un `banco.toml` que todavía trae la sección de la máquina aparte, que ya no existe: Programator
/// solo usa el equipo donde corre.
pub fn mensaje_comprobacion_en_otra_maquina() -> String {
    format!(
        "banco.toml: la sección [comprobacion] llevaba las pruebas ocultas a otra máquina, y \
         Programator ya no usa ninguna: solo el equipo donde corre. Quítala: las pruebas ocultas \
         van en este equipo por defecto, con los ajustes de [comprobacion_local] (ver \
         banco.ejemplo.toml); para no ejecutar código del modelo, pon {}",
        como_apagarlas()
    )
}

/// `[comprobacion_local] interprete` está puesto y vacío.
pub fn interprete_vacio() -> String {
    "«interprete» no puede estar vacío".to_string()
}

/// Una clave de `[comprobacion_local]` que vale 0 y tiene que ser al menos 1.
pub fn tiene_que_ser_mayor_que_cero(clave: &str) -> String {
    format!("«{clave}» tiene que ser mayor que 0")
}

/// Un aislamiento que solo existe en `donde` pedido en `sistema`.
pub fn aislamiento_de_otro_sistema(aislamiento: &str, donde: &str, sistema: &str) -> String {
    format!("«aislamiento = \"{aislamiento}\"» solo existe en {donde}, y esto es {sistema}")
}

/// Un espacio de nombres sin envoltorio, que no aislaría nada.
pub fn envoltorio_vacio() -> String {
    "«envoltorio» no puede estar vacío con «espacio_de_nombres»".to_string()
}

/// `banco.toml` sin semillas.
pub fn sin_semillas() -> String {
    "banco.toml: «semillas» no puede estar vacía".to_string()
}

/// `banco.toml` con el tiempo por encargo a 0.
pub fn sin_tiempo_por_encargo() -> String {
    "banco.toml: «tiempo_maximo_encargo_segundos» tiene que ser mayor que 0".to_string()
}

/// Un fichero de rúbrica sin la línea de la nota.
pub fn rubrica_sin_nota(prefijo: &str) -> String {
    format!("no tiene la línea «{prefijo}»")
}

/// La nota de una rúbrica no es un número.
pub fn nota_que_no_es_un_numero(valor: &str) -> String {
    format!("la nota «{valor}» no es un número")
}

/// La nota de una rúbrica se sale de la escala.
pub fn nota_fuera_de_la_escala(valor: &str, maxima: f64) -> String {
    format!("la nota {valor} está fuera de 0 a {maxima}")
}

/// El modelo no dejó el fichero que pedía el encargo.
pub fn no_entrego(nombre: &str) -> String {
    format!("no entregó {nombre}")
}

/// Una entrada de rastro en el temporal del sistema, tal como se cuenta.
pub fn rastro_en_el_temporal(ruta: &dyn std::fmt::Display) -> String {
    format!("{ruta} (temporal del sistema: puede ser de otro programa)")
}

/// Una carpeta vigilada que pasó del tope de entradas, tal como se cuenta.
pub fn rastro_sin_vigilar_entera(ruta: &dyn std::fmt::Display) -> String {
    format!("{ruta} (no se pudo vigilar entera: pasa del tope de entradas)")
}

/// Una comprobación que se cortó por tiempo.
pub fn orden_cortada(tope: Duration) -> String {
    format!("se cortó al pasar de {} segundos", tope.as_secs())
}

/// La tanda no sabe qué modelo mide: falta `[motor] modelo`.
pub fn banco_sin_modelo() -> String {
    "el banco necesita «motor.modelo» para saber qué modelo mide".to_string()
}

/// Una orden de comprobación sin programa que lanzar.
pub fn orden_vacia() -> String {
    "la orden está vacía".to_string()
}

/// No se sabe la ruta del propio ejecutable, que hace de ayudante aislado.
pub fn ejecutable_desconocido(causa: &dyn std::fmt::Display) -> String {
    format!("no se sabe dónde está el propio Programator: {causa}")
}

/// La orden se cortó en cuanto se la vio intentar conectarse fuera del equipo.
pub fn orden_cortada_por_intento_de_red(intentos: &[String]) -> String {
    format!(
        "se cortó al verla intentar conectarse fuera del equipo, a {}",
        intentos.join(", ")
    )
}

/// No se pudo leer la tabla de conexiones del espacio de red de la orden, en Linux.
pub fn tabla_de_red_ilegible(ruta: &std::path::Path, causa: &std::io::Error) -> String {
    format!(
        "no se pudo leer la tabla de conexiones «{}»: {causa}",
        ruta.display()
    )
}

/// Con `exigir_aislamiento_completo`, en Windows, la orden del bash de Git no se lanza: no arranca
/// dentro de un AppContainer.
pub fn bash_sin_appcontainer_exigiendo() -> String {
    "el bash de Git no arranca dentro de un AppContainer, y fuera de él no tiene el aislamiento \
     completo que pide «exigir_aislamiento_completo»: la orden no se lanza. Con la clave en \
     false, de fábrica, el bash va con integridad baja y en el Job, y se avisa"
        .to_string()
}

/// Por qué no empieza la tanda en Windows con `exigir_aislamiento_completo = true`.
pub fn mensaje_banco_de_windows_exigiendo() -> String {
    format!(
        "no se pueden ejecutar las pruebas ocultas: las fichas van con el bash de Git, que no \
         arranca dentro de un AppContainer, y fuera de él no tiene el aislamiento completo que pide \
         exigir_aislamiento_completo = true en [comprobacion_local] de banco.toml. Con la clave en \
         false, de fábrica, van con integridad baja y en el Job, y se avisa de lo que falta; si no \
         quieres ejecutar el código del modelo, apaga las pruebas ocultas con {}",
        como_apagarlas()
    )
}

/// Windows no dejó conceder `saltada` al código del modelo, que va en un AppContainer, y por eso
/// la orden no se lanza así.
pub fn ruta_saltada_exigiendo(saltada: &crate::aislamiento::RutaSaltada) -> String {
    format!(
        "Windows no deja dar permiso de lectura sobre «{}» al código del modelo ({}): la orden \
         no se lanza en su AppContainer",
        saltada.ruta(),
        saltada.causa()
    )
}

/// La orden con que se lanza al ayudante aislado salió sin programa.
pub fn orden_del_ayudante_vacia() -> String {
    "la orden del ayudante salió vacía".to_string()
}

/// El ayudante aislado se lanzó sin entrada estándar, por donde se le da la señal de arranque.
pub fn ayudante_sin_entrada() -> String {
    "el ayudante no tiene entrada por donde darle la señal".to_string()
}

/// No se pudo escribir la señal de arranque al ayudante aislado.
pub fn senal_sin_dar(causa: &dyn std::fmt::Display) -> String {
    format!("no se pudo dar la señal al ayudante: {causa}")
}

/// El aislamiento con integridad baja se pidió fuera de Windows.
pub fn aislamiento_solo_en_windows() -> String {
    "la integridad baja solo existe en Windows".to_string()
}

/// Por qué no salió bien una orden, para una persona: el 12/11/2026 salía tal cual
/// `NoSeLanzo("program not found")`.
pub fn motivo_del_desenlace(desenlace: &DesenlaceDeOrden) -> String {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            codigo,
            salida,
            errores,
            ..
        } => {
            let codigo = codigo.map_or("una señal".to_string(), |c| format!("el código {c}"));
            format!("terminó con {codigo}: {}{}", salida.trim(), errores.trim())
        }
        DesenlaceDeOrden::Agotada => "no terminó a tiempo".into(),
        DesenlaceDeOrden::NoSeLanzo(causa) => {
            format!("no se pudo lanzar; ¿está instalado y en esa ruta? ({causa})")
        }
        DesenlaceDeOrden::NoSePudoEsperar(causa)
        | DesenlaceDeOrden::SalidaIlegible(causa)
        | DesenlaceDeOrden::Cortada(causa) => causa.clone(),
    }
}

/// Cuando no se puede ocultar al código del modelo `carpeta`, la de las fichas o la de las
/// entregas de una tanda: sin eso, una entrega podría copiar lo que resuelve el encargo y sacar la
/// nota sin hacer nada.
pub fn mensaje_fichas_sin_ocultar(carpeta: &Path, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "no se pudo dejar «{}» fuera del alcance del código del modelo ({fallo}), y sin eso una \
         entrega podría leer lo que esperan las pruebas, la entrega de referencia o lo que \
         entregaron otros modelos. No se ha ejecutado nada. Pon la carpeta del banco en un disco \
         NTFS local del que tu usuario sea dueño",
        carpeta.display()
    )
}

/// Lo que dice una orden de las fichas que llama a `nombre` cuando en esta máquina ese nombre solo
/// es el alias de la Tienda de Microsoft, que el banco no lanza. Va entre comillas simples en un
/// fichero de bash: sin comillas simples.
pub fn mensaje_el_alias_de_la_tienda(nombre: &str) -> String {
    format!(
        "{nombre}: en el PATH solo está el alias de la Tienda de Microsoft (en WindowsApps), y el \
         banco no lo usa. Instala Python o, si es el Python de la Tienda instalado, pon la ruta \
         completa de su ejecutable en [comprobacion_local.nombres] de banco.toml, por ejemplo \
         {nombre} = \"C:/ruta/a/python.exe\""
    )
}

/// Cuando otra tanda tiene el cerrojo del banco `banco`, tomado sobre `bloqueado`: la propia
/// carpeta del banco en Linux, o el fichero del cerrojo en Windows. Está en marcha, y esta no
/// empieza para no borrarle la comprobación.
pub fn mensaje_otra_tanda_en_marcha(banco: &Path, bloqueado: &Path) -> String {
    let de_que = if bloqueado == banco {
        "de esa carpeta".to_string()
    } else {
        format!("del fichero «{}»", bloqueado.display())
    };
    format!(
        "hay otra tanda en marcha sobre el banco «{}» (tiene el cerrojo {de_que}), y esta no \
         empieza para no borrarle lo que está comprobando. No se ha tocado nada. Espera a que \
         termine, o pasa esta tanda con otra carpeta del banco",
        banco.display()
    )
}

/// Cuando el intérprete (`interprete`), recién copiado, no contesta en `tope` a la primera pregunta
/// por su sistema y se le pregunta otra vez.
pub fn aviso_el_interprete_tardo_la_primera_vez(
    interprete: &str,
    tope: std::time::Duration,
) -> String {
    format!(
        "«{interprete}» no contestó en {} s a la primera pregunta, que suele ser lenta la primera \
         vez (un antivirus que lo inspecciona, un disco ocupado); se le pregunta otra vez",
        tope.as_secs()
    )
}

/// Cuando no se puede borrar lo que quedó de la comprobación de otra tanda (`restos`): con eso a
/// la vista, una entrega podría ejecutar como suya la entrega de referencia o la de otro modelo.
pub fn mensaje_restos_sin_borrar(restos: &Path, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "no se pudo borrar «{}», lo que quedó de la comprobación de otra tanda ({fallo}), y con \
         eso a la vista una entrega podría ejecutar como suya la entrega de referencia o la de \
         otro modelo. No se ha ejecutado nada. Bórrala tú y vuelve a lanzar la comprobación",
        restos.display()
    )
}

/// Cuando el bash no arranca porque la carpeta de la comprobación (`raiz`) está en una unidad de
/// red: Windows no deja lanzar desde ella el código aislado, y no es que falte Git.
pub fn mensaje_tanda_en_una_unidad_de_red(raiz: &Path, detalle: &str) -> String {
    format!(
        "la carpeta de la comprobación («{}») está en una unidad de red, y Windows no deja lanzar \
         desde ella el código aislado del banco ({detalle}). No se ha ejecutado nada. Pon la \
         carpeta de Programator en una carpeta local de un disco NTFS del que tu usuario sea \
         dueño",
        raiz.display()
    )
}

/// Cuando el bash no responde. `sistema` es `std::env::consts::OS`: en Windows hay que decir de
/// dónde sale el bash, porque una instalación limpia no lo trae.
pub fn mensaje_interprete_no_responde(interprete: &str, detalle: &str, sistema: &str) -> String {
    let como_conseguirlo = if sistema == "windows" {
        "Las fichas necesitan el bash de Git for Windows. Si no lo tienes, instálalo con \
         «winget install Git.Git» o desde https://git-scm.com/download/win; si ya lo tienes en \
         otra carpeta, pon la ruta de su bin\\bash.exe en «interprete»"
    } else {
        "Las fichas necesitan bash: instálalo con el gestor de paquetes del sistema, o pon su \
         ruta en «interprete»"
    };
    format!(
        "el intérprete de [comprobacion_local] («{interprete}») no respondió: {detalle}. \
         {como_conseguirlo}"
    )
}

/// Cuando el envoltorio de `espacio_de_nombres` no funciona en este equipo.
pub fn mensaje_aislamiento_no_disponible(envoltorio: &str, detalle: &str) -> String {
    format!(
        "no se pudo aislar la comprobación local con «{envoltorio}»: {detalle}. Algunas \
         distribuciones, como Ubuntu 24.04, no dejan crear espacios de nombres a los usuarios \
         normales: puedes permitirlo en el sistema o usar otro envoltorio que funcione aquí, \
         como bwrap, que sí funciona en ellas. Programator ya prueba el de bwrap de \
         «envoltorio_de_respaldo», con la marca {}, que tapa las carpetas de los sockets del \
         equipo, cuando el tuyo no funciona: si llegas aquí, instala bwrap o revisa esa clave. Si \
         lo que falta es \
         Landlock, que aísla el código del modelo de tus ficheros, hace falta un núcleo que lo \
         traiga activo. Queda poner aislamiento = \"ninguno\" sabiendo que \
         el código del modelo correrá con red y con todos los permisos de tu usuario",
        crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP
    )
}

/// El detalle de [`mensaje_sin_grupo_de_control`] cuando el grupo lanzó la orden pero sin sus
/// topes.
pub fn mensaje_grupo_sin_topes() -> String {
    "lanzó la orden, pero sin sus topes: el sistema no delega a tu usuario los controladores de \
     tareas y de memoria"
        .to_string()
}

/// Cuando el grupo de control de los topes del conjunto no funciona en este equipo y el código del
/// modelo va sin él (Linux): con el tope de memoria solo para cada proceso, y el de tareas puesto
/// por el ayudante. Que el código no ve tus procesos solo se dice si va con su espacio de procesos
/// propio (`con_espacio_de_procesos`); si no, de eso avisa su propia carencia.
pub fn mensaje_sin_grupo_de_control(detalle: &str, con_espacio_de_procesos: bool) -> String {
    let a_salvo = if con_espacio_de_procesos {
        "así que tus procesos de fuera siguen a salvo: el código no los ve, no les puede mandar \
         señales ni dejarlos sin procesos"
    } else {
        "así que no deja a tus procesos de fuera sin sitio"
    };
    format!(
        "el código del modelo va aislado, pero sin topes para todos sus procesos juntos: el grupo \
         de control de «grupo_de_control» no funciona en este equipo ({detalle}). Hace falta \
         systemd 254 o posterior con el gestor de tu usuario, que delega los grupos de control a \
         tu sesión. Sin él, la memoria tiene tope solo para cada proceso: un programa desbocado \
         puede comerse la memoria del equipo hasta el tiempo máximo de la comprobación. El tope de \
         tareas, el mismo que tendría el grupo, se lo pone el código al arrancar, {a_salvo}"
    )
}

/// Por qué no empieza la tanda cuando la carpeta de comprobación no se puede preparar.
pub fn mensaje_sin_preparar(fallo: &Error) -> String {
    let fallo = fallo.to_string();
    format!(
        "no se puede preparar la carpeta donde se ejecutan las pruebas ocultas: {}. Se \
         dice ahora, antes de cargar el modelo, para no pasar la tanda entera y no poder \
         comprobarla. Si no quieres ejecutar el código del modelo, apaga las pruebas ocultas con {}",
        fallo.trim_end_matches('.'),
        como_apagarlas()
    )
}

/// Cuando hay que copiar Git para comprobar con integridad baja.
pub fn mensaje_copiando_el_interprete(origen: &Path, copia: &Path) -> String {
    format!(
        "Copiando el bash de Git de {} a {} para ejecutar las pruebas ocultas aisladas. Solo se \
         hace la primera vez y cuando se actualice Git; tarda un poco.",
        origen.display(),
        copia.display()
    )
}

/// Cuando el intérprete no es el bash de una instalación de Git y no se sabe qué copiar.
pub fn mensaje_interprete_sin_copia(interprete: &str) -> String {
    format!(
        "⚠️ El intérprete «{interprete}» no es el bin\\bash.exe de una instalación de Git, así que \
         no se copia (copia_del_interprete en [comprobacion_local]). Se usa tal cual: si hay otro \
         bash de esa misma instalación abierto, el de integridad baja puede no arrancar."
    )
}

/// Al empezar una comprobación local sin aislar.
pub fn mensaje_sin_aislar() -> String {
    "⚠️ La comprobación local va sin aislar (aislamiento = \"ninguno\"): el código del modelo \
     correrá con todos los permisos de tu usuario, y el informe lo dirá."
        .into()
}

/// Cuando el bash de por defecto no estaba en su sitio y se encontró junto a `git`.
pub fn mensaje_bash_junto_a_git(bash: &Path) -> String {
    format!(
        "El bash de Git for Windows no estaba en su carpeta de siempre; se usa el que va con el \
         git del PATH: {}",
        bash.display()
    )
}

pub fn mensaje_interprete_no_valido(interprete: &str, ostype: &str) -> String {
    format!(
        "el intérprete de [comprobacion_local] («{interprete}») dice ser «{ostype}»: no es un \
         bash que ejecute en este sistema. Si es el de WSL, ejecutaría fuera de la carpeta de la \
         tanda y con otras herramientas. En Windows hace falta el bash de Git for Windows: \
         pon su ruta en «interprete»"
    )
}

/// Por qué no funciona ningún envoltorio: lo que dijo el de la configuración, `detalle`, y lo que
/// dijo el de respaldo, `del_respaldo`.
pub fn detalle_ni_con_el_de_respaldo(detalle: &str, del_respaldo: &str) -> String {
    format!("{detalle}; con el envoltorio de respaldo: {del_respaldo}")
}

/// Por qué no funciona ningún prefijo: lo que dijo el envoltorio, `detalle`, y lo que dijo la
/// orden sin él, `sin_envoltorio`, que suele ser la causa de fondo, como que falten a la vez el
/// filtro de sockets y las tapas.
pub fn detalle_tampoco_sin_envoltorio(detalle: &str, sin_envoltorio: &str) -> String {
    format!("{detalle}; sin envoltorio: {sin_envoltorio}")
}

/// Por qué no se lanzó una orden: no se pudo volver a escribir el fichero de nombres que carga
/// antes.
pub fn mensaje_nombres_sin_reponer(fallo: &Error) -> String {
    format!("no se pudo volver a escribir el fichero de nombres de las órdenes: {fallo}")
}

pub fn mensaje_carpetas_sin_rehacer(fallo: &Error) -> String {
    format!("no se pudieron volver a crear las carpetas de la orden: {fallo}")
}

/// El aviso, una vez por tanda, de que no se pudo poner a `carpeta` la etiqueta de integridad que
/// le toca.
pub fn mensaje_carpeta_sin_proteger(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "⚠️ Aislamiento incompleto. No se pudo poner a {} la etiqueta de integridad que le toca \
         ({fallo}). Si es una de las comunes, el código del modelo podrá borrarla o renombrarla, y \
         Programator la vuelve a crear antes de la orden siguiente, con lo que contenía perdido; si \
         es la de una entrega, el código quizá no pueda escribir en ella. Se corrige poniendo la \
         carpeta del banco en un disco local NTFS del que tu usuario sea dueño.",
        carpeta.display()
    )
}

/// No se pudo poner a `carpeta`, una en la que escribe el código del modelo, la etiqueta de
/// integridad baja: con integridad baja, el código no podría escribir en ella.
pub fn mensaje_entrega_sin_su_etiqueta(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "no se pudo poner a {} la etiqueta de integridad baja que deja escribir en ella al código \
         del modelo ({fallo}); sin ella, sus órdenes fallarían al escribir, y eso no diría nada \
         de la entrega",
        carpeta.display()
    )
}

/// Exigiendo el aislamiento completo, no se pudo poner a `carpeta` la etiqueta de integridad que
/// le toca: la tanda no ejecuta el código del modelo.
pub fn mensaje_carpeta_sin_proteger_exigiendo(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "Programator no ejecuta el código del modelo: no se pudo poner a {} la etiqueta de \
         integridad que le toca ({fallo}), y sin ella el código podría borrar o renombrar las \
         carpetas que comparten todas las entregas",
        carpeta.display()
    )
}

/// No se pudo borrar `carpeta`, de una entrega ya comprobada: lo que dejó sigue ocupando el disco
/// hasta que termine la tanda.
pub fn mensaje_entrega_sin_borrar(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "⚠️ No se pudo borrar {}, de una entrega ya comprobada ({fallo}). Lo que dejó su código \
         sigue ocupando el disco hasta que termine la tanda.",
        carpeta.display()
    )
}

/// No se pudieron borrar las pruebas montadas `carpeta` de un intento anterior: esa entrega no se
/// evalúa.
pub fn motivo_pruebas_sin_borrar(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "no se pudo borrar {}, lo que quedó de un intento anterior ({fallo}), y sin borrarlo no se \
         pueden montar las pruebas de nuevo",
        carpeta.display()
    )
}

/// No se pudo borrar la copia de la entrega de referencia montada para comprobar una entrega.
pub fn mensaje_referencia_sin_borrar(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "⚠️ No se pudo borrar {}, la copia de la entrega de referencia con que se comprobó \
         ({fallo}). Las notas no cambian; bórrala a mano antes de la próxima tanda, porque el \
         código de otra entrega la podría copiar.",
        carpeta.display()
    )
}

/// No se pudo borrar `carpeta`, la de comprobación, al terminar la tanda.
pub fn mensaje_comprobacion_sin_borrar(carpeta: &Path, fallo: &Error) -> String {
    format!(
        "⚠️ No se pudo borrar {} al terminar la tanda ({fallo}). Las notas no cambian; bórrala \
         a mano cuando puedas.",
        carpeta.display()
    )
}

pub fn mensaje_no_se_pudo_copiar(fallo: &Error) -> String {
    format!("no se pudo copiar la entrega a la carpeta de comprobación: {fallo}")
}

/// No se pudieron volver a dejar las pruebas como se llevaron antes de una comprobación.
pub fn mensaje_no_se_pudo_reponer(fallo: &Error) -> String {
    format!("no se pudieron reponer las pruebas en la carpeta de comprobación: {fallo}")
}

/// Por qué falla una comprobación con testigo que terminó bien sin escribirlo.
pub fn motivo_sin_testigo() -> String {
    format!(
        "terminó con código 0 pero sin la línea «{} …» que escriben las pruebas al pasar: el \
         proceso acabó antes de terminarlas, o algo las cambió",
        super::comprobacion::LINEA_DEL_TESTIGO
    )
}

/// Por qué falla una comprobación con `esperada` que terminó bien pero no observó lo esperado.
/// Solo dice cuántas líneas casaron por orden, no lo esperado: eso no se enseña.
pub fn motivo_distinto_de_lo_esperado(observadas: usize, esperadas: usize) -> String {
    format!(
        "terminó con código 0, pero lo que observaron las pruebas no es lo esperado: \
         {observadas} de {esperadas} {}",
        crate::concordancia::segun(esperadas, "línea", "líneas")
    )
}

/// La comprobación pasó, pero tardó más de lo que permite la ficha.
pub fn motivo_demasiado_lenta(duracion: std::time::Duration, maximo: u64) -> String {
    format!(
        "lo observado es lo esperado, pero tardó {:.1} s, más de {maximo} s que permite la \
         ficha, medidos por Programator",
        duracion.as_secs_f64()
    )
}

/// La entrega de referencia tardó más que lo que permite la comprobación `nombre`: este equipo es
/// más lento de lo que pide la ficha, y la entrega no se puede juzgar por el tiempo.
pub fn motivo_la_referencia_demasiado_lenta(
    nombre: &str,
    duracion: std::time::Duration,
    maximo: u64,
) -> String {
    format!(
        "la entrega de referencia tardó {:.1} s en la comprobación «{nombre}», más de los {maximo} s \
         que permite la ficha: este equipo es más lento de lo que pide, y la entrega no se puede \
         juzgar por el tiempo. Sube segundos_maximos en la ficha o comprueba en un equipo más \
         rápido",
        duracion.as_secs_f64()
    )
}

/// La ficha compara con la entrega de referencia, pero no se montó su carpeta.
pub fn motivo_sin_carpeta_de_la_referencia() -> String {
    "la ficha compara con la entrega de referencia y no se montó su carpeta de pruebas: es un \
     fallo de Programator, no del modelo"
        .to_string()
}

/// La entrega de referencia no dio lo esperado en `paso` (llevar, preparar, compilar o una
/// comprobación).
pub fn motivo_la_referencia_fallo(paso: &str, detalle: &str) -> String {
    format!(
        "la entrega de referencia de la ficha falló en «{paso}», así que no hay con qué comparar: \
         es un fallo de la ficha o del equipo, no del modelo. {}",
        recortar_el_detalle(detalle)
    )
}

/// Lo que se guarda, como mucho, de lo que dijo la referencia al fallar.
const MAXIMO_DEL_DETALLE_DE_LA_REFERENCIA: usize = 1500;

fn recortar_el_detalle(detalle: &str) -> String {
    let caracteres = detalle.chars().count();
    detalle
        .chars()
        .skip(caracteres.saturating_sub(MAXIMO_DEL_DETALLE_DE_LA_REFERENCIA))
        .collect()
}

/// No se pudo borrar del lugar la copia de la entrega de referencia: el código de la entrega la
/// podría leer, así que no se lanza.
pub fn motivo_la_referencia_sin_borrar(queda: &str) -> String {
    format!(
        "no se pudo borrar {queda}, la copia de la entrega de referencia con que se sacó lo \
         esperado, y el código de la entrega la podría copiar: no se ha lanzado"
    )
}

/// La referencia terminó bien, pero sus pruebas no observaron nada.
pub fn detalle_la_referencia_no_observo_nada(salida: &str) -> String {
    format!("terminó con código 0 sin ninguna línea «OBSERVADO»: {salida}")
}

/// La orden de la referencia pasó de su tiempo.
pub fn detalle_la_referencia_se_agoto() -> String {
    "pasó del tiempo máximo de una comprobación".to_string()
}

/// No hay azar para la semilla de una comprobación.
pub fn motivo_sin_azar_para_la_semilla(causa: &getrandom::Error) -> String {
    format!("el sistema no dio números al azar para la semilla de la comprobación: {causa}")
}

/// Lo que observaron las pruebas no tiene la huella de la `esperada`.
pub fn motivo_distinto_de_la_huella(observadas: usize) -> String {
    format!(
        "terminó con código 0, pero lo que observaron las pruebas ({observadas} {}) no tiene la \
         huella de lo esperado",
        crate::concordancia::segun(observadas, "línea", "líneas")
    )
}

/// No hay azar para el testigo de una comprobación.
pub fn motivo_sin_azar_para_el_testigo(causa: &getrandom::Error) -> String {
    format!("el sistema no dio números al azar para el testigo de la comprobación: {causa}")
}

pub fn mensaje_comprobando_en_local(carpeta: &Path) -> String {
    format!(
        "Comprobando las entregas en este equipo, dentro de {}...",
        carpeta.display()
    )
}

pub fn mensaje_herramientas_ausentes(ausentes: &[String]) -> String {
    format!(
        "⚠️ En este equipo no responden: {}. Los encargos que las necesitan se escriben y se \
         guardan igual; lo que no se podrá es ejecutar su código para comprobar si funciona, y eso \
         saldrá «no evaluado». Para comprobarlo, instálalas; si están instaladas con otro nombre, \
         dilo en [comprobacion_local.nombres] o en [comprobacion_local.herramientas] de \
         banco.toml. Si no quieres comprobar ejecutando, apaga las pruebas ocultas con {}.",
        ausentes.join(", "),
        como_apagarlas()
    )
}

/// Por qué no se comprobó una entrega cuyas herramientas no están instaladas.
pub fn motivo_herramientas_no_instaladas(faltan: &[String]) -> String {
    let verbo = if faltan.len() > 1 {
        "no están instalados"
    } else {
        "no está instalado"
    };
    let cuales = juntar_con_y(faltan.to_vec());
    escrito_pero_sin_ejecutar(&format!(
        "{cuales} {verbo} en este equipo. Para comprobarlo, instálalo; si no quieres comprobar \
         ejecutando, apaga las pruebas ocultas con {}",
        como_apagarlas()
    ))
}

/// Por qué no se comprobó una entrega con las pruebas ocultas apagadas.
pub fn motivo_pruebas_ocultas_apagadas() -> String {
    escrito_pero_sin_ejecutar(&format!(
        "las pruebas ocultas están apagadas ({}). Para encenderlas, quita esa línea o pon \
         «{CLAVE_ACTIVA} = true»",
        como_apagarlas()
    ))
}

/// Por qué no se comprobó una entrega cuya orden Programator no pudo lanzar antes de que corriera
/// nada de ella: no dice nada del código del modelo. Si algo suyo ya corrió, o la orden llegó a
/// lanzarse, cuenta como fallo y no se escribe esto (`comprobacion::Comprobador::comprobar`).
pub fn motivo_orden_sin_ejecutar(motivo: &str) -> String {
    escrito_pero_sin_ejecutar(&format!(
        "una orden de la ficha no se pudo ejecutar ({motivo})"
    ))
}

/// Por qué no se comprobó una entrega que no se pudo llevar a la carpeta de comprobación.
pub fn motivo_entrega_sin_llevar(motivo: &str) -> String {
    escrito_pero_sin_ejecutar(&format!(
        "no se pudo llevar a la carpeta donde se comprueba ({motivo})"
    ))
}

/// Por qué no vale el nombre de una herramienta de una ficha o de `banco.toml`.
pub fn motivo_nombre_de_herramienta_no_valido(nombre: &str) -> String {
    format!(
        "«{nombre}» no vale como nombre de herramienta: tiene que ir en minúsculas y llevar solo \
         letras sin tilde, dígitos, guiones y guiones bajos (por ejemplo «php» o «c-sharp»)"
    )
}

/// Las fichas cuyo `[preparar]` puede leer el fichero que entrega el modelo, con su `colocar_en`. Cada
/// par es (encargo, colocar_en).
pub fn mensaje_preparar_puede_leer_la_entrega(fichas: &[(String, String)]) -> String {
    let lineas: String = fichas
        .iter()
        .map(|(encargo, colocar_en)| format!("\n  - {encargo}, que entrega «{colocar_en}»"))
        .collect();
    format!(
        "⚠️ El [preparar] de estas fichas puede leer el fichero que entrega el modelo, porque lo \
         nombra o porque es uno que su herramienta lee por su cuenta:{lineas}\n\
         [preparar] va con red y fuera del aislamiento del código (en Linux, sin ninguno; en \
         Windows, solo con integridad baja y un Job), así que el código del \
         modelo podría ejecutarse así. Cambia la orden o el fichero entregado para que \
         [preparar] no lo lea ni lo ejecute (lo explica «Como adaptar el banco de modelos», en el \
         repositorio de Programator)."
    )
}

/// Las fichas que piden una herramienta que el banco no sabe comprobar: ni la trae de serie ni
/// está en `[comprobacion_local.herramientas]`. Cada par es (encargo, herramienta).
pub fn mensaje_herramientas_sin_orden(sin_orden: &[(String, String)]) -> String {
    let lineas: String = sin_orden
        .iter()
        .map(|(encargo, herramienta)| format!("\n  - {encargo} pide «{herramienta}»"))
        .collect();
    let ejemplo = sin_orden
        .first()
        .map(|(_, herramienta)| herramienta.as_str())
        .unwrap_or("php");
    format!(
        "el banco no sabe comprobar si están instaladas estas herramientas:{lineas}\n\
         Di en banco.toml qué orden lo comprueba, una línea por herramienta, por ejemplo:\n\
         \n  [comprobacion_local.herramientas]\n  {ejemplo} = \"{ejemplo} --version\"\n\n\
         La orden tiene que terminar con 0 si la herramienta está instalada. O, si no quieres \
         comprobar ejecutando, apaga las pruebas ocultas con {}. Lo explica la guía «Como \
         adaptar el banco de modelos».",
        como_apagarlas()
    )
}

/// Lo que apareció fuera de la carpeta de la tanda. No se borra: se dice.
pub fn mensaje_rastro_fuera(rastro: &[String]) -> String {
    let lineas: String = rastro.iter().map(|r| format!("\n  {r}")).collect();
    format!(
        "⚠️ La comprobación dejó esto fuera de la carpeta de la tanda; no se ha borrado nada, \
         revísalo:{lineas}"
    )
}

/// Por qué falla un paso cuyo código intentó usar la red.
pub fn motivo_intento_de_red(destinos: &[String]) -> String {
    format!(
        "el código del modelo intentó conectarse a {}; en la comprobación local no tiene red, y \
         cuenta como fallo",
        destinos.join(", ")
    )
}

/// Lo que se dice en el acto, al terminar de comprobar una semilla cuyo código intentó usar la
/// red, para quien no haya leído que ese código no tiene red.
pub fn mensaje_intento_de_red(encargo: &str, semilla: i64, destinos: &[String]) -> String {
    format!(
        "⚠️ {encargo}, semilla {semilla}: el código del modelo intentó conectarse a {}. En la \
         comprobación local no tiene red: el paso que lo intentó cuenta como fallido. Queda en el \
         informe.",
        destinos.join(", ")
    )
}

/// El `[preparar]` de una ficha falló: no se llegó al código del modelo.
pub fn motivo_preparacion_fallida(salida: &str) -> String {
    escrito_pero_sin_ejecutar(&format!(
        "falló la preparación de la ficha (lo que instala sus dependencias, antes de tocar el \
         código del modelo): {salida}"
    ))
}

/// La carpeta de la comprobación local no se pudo cerrar del todo al soltarla. No hay a quién
/// devolver el error: solo se avisa.
pub fn aviso_de_cierre_fallido(fallo: &Error) -> String {
    format!("⚠️ {fallo}")
}

/// La vigilancia de la red falló: lo que se haya conectado no se ve. Se dice una vez por tanda.
pub fn mensaje_red_sin_vigilar(motivo: &str) -> String {
    format!(
        "⚠️ No se pudo mirar si el código del modelo usa la red ({motivo}). La comprobación sigue, \
         pero un intento de conexión podría no quedar anotado."
    )
}

/// Lo que se añade al motivo de «no evaluado» de un encargo de código cuyas pruebas ocultas no
/// dieron nota y que no trae rúbrica con la que valorarlo leyendo.
pub fn motivo_sin_rubrica_de_codigo(motivo: &str) -> String {
    format!(
        "{motivo}; y el encargo no trae {NOMBRE_RUBRICA} para valorarlo leyendo el código sin \
         ejecutarlo"
    )
}

/// Lo que se anota en el detalle del informe para un encargo de código con semillas puntuadas
/// con la rúbrica: esa nota no es comparable con la de las pruebas ocultas, y se dice.
pub fn detalle_puntuada_con_rubrica(semillas: usize) -> String {
    let cuantas = match semillas {
        1 => "1 semilla puntuada".to_string(),
        n => format!("{n} semillas puntuadas"),
    };
    format!(
        "{cuantas} con la rúbrica, leyendo el código sin ejecutarlo, porque las pruebas ocultas no \
         dieron nota: no es comparable con una nota de pruebas"
    )
}

/// Lo que se anota en el detalle del informe para un encargo cuyo código intentó usar la red.
pub fn detalle_intentos_de_red(por_semilla: &[(i64, Vec<String>)]) -> String {
    let partes: Vec<String> = por_semilla
        .iter()
        .map(|(semilla, destinos)| format!("{} (semilla {semilla})", destinos.join(", ")))
        .collect();
    format!(
        "⚠️ intentó conectarse a: {}; cuenta como fallida",
        partes.join("; ")
    )
}

pub fn mensaje_calculando_huella(modelo: &Path) -> String {
    let fichero = modelo.file_name().unwrap_or_default().to_string_lossy();
    let las_demas = match leer_parte(&fichero).map(|parte| parte.total) {
        Some(total) if total > PRIMERA_PARTE => {
            format!(" y de las demás partes del modelo ({total} ficheros)")
        }
        _ => String::new(),
    };
    format!(
        "Calculando la huella SHA-256 de {}{las_demas}. Con un modelo grande tarda...",
        modelo.display()
    )
}

pub fn mensaje_motor_ajeno() -> String {
    "Ya hay un motor escuchando en el puerto configurado: se usa ese y no se mide su carga.".into()
}

/// El error de la tanda cuando el motor no termina de cargar dentro del tope.
pub fn mensaje_carga_agotada(tope: Duration) -> String {
    format!("el motor no terminó de cargar en {} s", tope.as_secs())
}

/// El motor cargó: en cuánto, con cuántas capas en la tarjeta (`None` si las ajustó
/// `llama-server` y no se saben), qué se quedó en la RAM y cuánta VRAM ocupó.
pub fn mensaje_motor_cargado(
    capas: Option<u32>,
    reparto: &RepartoMedido,
    vram_mib: Option<u64>,
    carga: Duration,
) -> String {
    let vram = vram_mib
        .map(|v| format!("{v} MiB de VRAM"))
        .unwrap_or_else(|| "VRAM sin medir".into());
    let capas = capas
        .map(|capas| format!("{capas} capas en la GPU"))
        .unwrap_or_else(|| "las capas que ajustó llama-server en la GPU".into());
    let en_la_ram = inciso_del_reparto(reparto);
    format!(
        "Motor cargado en {} s: {capas}{en_la_ram}, {vram}.",
        carga.as_secs()
    )
}

/// Si un encargo del banco terminó antes de su tiempo máximo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plazo {
    ATiempo,
    Agotado,
}

impl Plazo {
    /// El plazo de una recogida que dice `a_tiempo`.
    pub fn segun(a_tiempo: bool) -> Self {
        if a_tiempo {
            Self::ATiempo
        } else {
            Self::Agotado
        }
    }
}

/// Una línea por encargo pasado.
pub fn mensaje_de_avance(
    numero: usize,
    total: usize,
    id: &str,
    semilla: i64,
    plazo: Plazo,
    duracion: Duration,
    entregas: usize,
) -> String {
    let como = if plazo == Plazo::ATiempo {
        format!(
            "{} s, {}",
            duracion.as_secs(),
            cantidad(entregas, "fichero entregado", "ficheros entregados")
        )
    } else {
        format!("sin respuesta a tiempo ({} s)", duracion.as_secs())
    };
    format!("[{numero}/{total}] {id}, semilla {semilla}: {como}")
}

/// La línea de un encargo con el que el motor se cayó una vez y que se va a repetir.
pub fn mensaje_de_encargo_que_se_repite(
    numero: usize,
    total: usize,
    id: &str,
    semilla: i64,
    motivo: &str,
) -> String {
    format!(
        "[{numero}/{total}] {id}, semilla {semilla}: {motivo}. Se repite una vez, desde cero y con \
         todo su tiempo"
    )
}

/// La línea de un encargo con el que el motor se cayó también al repetirlo.
pub fn mensaje_de_encargo_que_tumba_el_motor(
    numero: usize,
    total: usize,
    id: &str,
    semilla: i64,
    motivo: &str,
) -> String {
    format!(
        "[{numero}/{total}] {id}, semilla {semilla}: 0, {}",
        motivo_de_la_doble_caida(motivo)
    )
}

/// Por qué lleva un 0 un encargo con el que el motor se cayó dos veces. `motivo` es el de la
/// segunda.
pub fn motivo_de_la_doble_caida(motivo: &str) -> String {
    format!("el motor se cayó dos veces con este encargo, la segunda al repetirlo: {motivo}")
}

/// En el detalle del informe: semillas que se repitieron por una caída del motor.
pub fn detalle_repetido_por_una_caida(semillas: usize) -> String {
    format!(
        "el motor se cayó una vez en {}, que se {} desde cero; {} de la repetición",
        cantidad(semillas, "semilla", "semillas"),
        segun(semillas, "repitió", "repitieron"),
        segun(semillas, "la nota es", "sus notas son"),
    )
}

/// En el detalle del informe: semillas cuyas pruebas no se ejecutaron porque su código no compiló.
pub fn detalle_sin_compilar(semillas: usize) -> String {
    format!(
        "{}, porque su código no compiló",
        con_un_cero_sin_ejecutar(semillas)
    )
}

/// En el detalle del informe: semillas de código que no entregaron, o no a tiempo.
pub fn detalle_sin_entrega(semillas: usize) -> String {
    format!(
        "{}, porque no {} el código a tiempo",
        con_un_cero_sin_ejecutar(semillas),
        segun(semillas, "entregó", "entregaron"),
    )
}

fn con_un_cero_sin_ejecutar(semillas: usize) -> String {
    format!(
        "{} con un 0 sin ejecutar las pruebas",
        cantidad(semillas, "semilla", "semillas")
    )
}

/// En el detalle del informe: semillas con un 0 porque el motor se cayó también al repetirlas.
pub fn detalle_tumba_el_motor(semillas: usize) -> String {
    format!(
        "el motor se cayó dos veces en {}, también al {}, y {} un 0",
        cantidad(semillas, "semilla", "semillas"),
        segun(semillas, "repetirla", "repetirlas"),
        segun(semillas, "lleva", "llevan"),
    )
}

/// Lo que se dice de una tanda con menos pasadas hechas de las pedidas.
pub fn aviso_de_tanda_incompleta(incompleta: TandaIncompleta) -> String {
    let hechas = cantidad(incompleta.hechas, "pasada hecha", "pasadas hechas");
    let que_falta = if incompleta.segun_el_banco {
        dos_causas_de_que_falten_pasadas(incompleta)
    } else {
        format!(
            "Hay {hechas} de las {} que se pidieron, así que las medias salen de menos encargos",
            incompleta.pedidas
        )
    };
    format!(
        "{que_falta}. No se anota en el registro de modelos ni cuenta en la revisión: para eso, \
         pasa una tanda nueva."
    )
}

/// Por qué puede tener menos pasadas que su banco una tanda que no guardó cuántas se pidieron.
pub fn dos_causas_de_que_falten_pasadas(incompleta: TandaIncompleta) -> String {
    format!(
        "Es de antes de la 1.8.0, que no guardaba cuántas pasadas se pedían: hay {} y el banco de \
         ahora pide {}. O la tanda se cortó, o el banco tiene más encargos que entonces",
        incompleta.hechas, incompleta.pedidas
    )
}

/// Por qué no se hizo un encargo que el motor dejó a medias al caerse.
pub fn motivo_motor_caido(fallo: &str) -> String {
    format!(
        "el motor se cayó mientras se hacía el encargo ({fallo}; ya nadie escucha en su puerto)"
    )
}

/// Por qué para la tanda si a mitad de un encargo el motor rechaza la clave o contesta otro en su
/// puerto.
pub fn motivo_motor_que_no_es_el_suyo(fallo: &str, salud: EstadoServidor) -> String {
    format!("el motor dejó de poder usarse mientras se hacía el encargo ({fallo}; {salud})")
}

/// Por qué no se hizo un encargo para el que no hubo motor.
pub fn motivo_motor_sin_preparar(fallo: &Error) -> String {
    format!("no había motor con el que hacer el encargo: {fallo}")
}

/// El motor se cayó, o no arrancó, y se lanza otra vez.
pub fn motor_que_se_relanza(fallo: &Error) -> String {
    format!("{fallo}\nSe vuelve a lanzar el motor y la tanda sigue.")
}

/// Cómo se aprovecha lo que ya se había pasado cuando la tanda para. Sin punto final: lo pone
/// [`mensaje_fallo`].
fn lo_ya_pasado_se_puede_puntuar() -> String {
    format!(
        "Lo ya pasado está guardado y se puede puntuar con «{OPCION_BANCO_COMPROBAR}» y la carpeta \
         de la tanda; si falta algún encargo, no se anota en el registro de modelos"
    )
}

/// El motor no arranca una y otra vez: la tanda para.
pub fn motor_que_no_arranca(veces: usize, fallo: &Error) -> String {
    format!(
        "el motor no ha arrancado {veces} veces seguidas. La última: {fallo}\n{}",
        lo_ya_pasado_se_puede_puntuar()
    )
}

/// El motor se cae dos veces con cada encargo: la tanda para.
pub fn motor_que_se_cae_siempre(encargos: usize, motivo: &str) -> String {
    format!(
        "en {encargos} encargos seguidos el motor se ha caído dos veces, también al repetirlos. La \
         última: {motivo}\n{}",
        lo_ya_pasado_se_puede_puntuar()
    )
}

/// El motor no terminó de cargar o de soltar lo anterior en la espera máxima: la tanda para.
pub fn motor_que_no_queda_libre(espera: Duration) -> String {
    format!(
        "el motor lleva {0} s sin quedar libre para el encargo siguiente; sigue \
         cargando el modelo o con la respuesta anterior, que ya se cortó. Si en este equipo es \
         normal que tarde tanto, pon «[motor] tiempo_lectura_segundos» por encima de {0} s en \
         programator.toml. {1}",
        espera.as_secs(),
        lo_ya_pasado_se_puede_puntuar()
    )
}

/// Las semillas separadas por comas, para una persona: no `[1, 2, 3]`, el `Debug` de la lista.
pub fn semillas_legibles(semillas: &[i64]) -> String {
    semillas
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// La pasada del banco que no llegó a atender el encargo, contada en palabras y no con el `Debug`
/// de `DesenlacePasada`.
pub fn encargo_no_detectado(id: &str, desenlace: &DesenlacePasada) -> String {
    let que_paso = match desenlace {
        DesenlacePasada::PrimeraPasada => {
            "el ciclo la tomó por la primera y solo fotografió el canal"
        }
        DesenlacePasada::SinEncargos => {
            "el ciclo no encontró en el canal ningún encargo para el agente"
        }
        DesenlacePasada::MotorCargando => "el motor seguía cargando el modelo",
        DesenlacePasada::BuzonAMedias => "un buzón parecía a medio escribir",
        DesenlacePasada::Atendidos(_) => "el ciclo dice que lo atendió",
    };
    format!("{id}: la pasada no fue la esperada, porque {que_paso}; el encargo no llegó al ciclo")
}

fn texto_de_pendientes(pendientes: usize, resultados: &Path) -> String {
    if pendientes == 0 {
        return "No queda ninguna rúbrica por puntuar.".into();
    }
    format!(
        "{} {} por puntuar en {}. Cuando {}, rehaz el informe con «{OPCION_BANCO_INFORME} {}».",
        segun(pendientes, "Queda", "Quedan"),
        cantidad(pendientes, "rúbrica", "rúbricas"),
        resultados
            .parent()
            .unwrap_or(resultados)
            .join(CARPETA_DE_RUBRICAS)
            .display(),
        segun(pendientes, "esté", "estén"),
        resultados.display(),
    )
}

/// Al terminar la tanda. `resultados` es la ruta del TOML de resultados.
pub fn mensaje_de_fin(
    resultados: &Path,
    informe: &Path,
    pendientes: usize,
    incompleta: Option<TandaIncompleta>,
) -> String {
    let como_acaba = incompleta.map_or_else(
        || "Tanda terminada.".to_string(),
        |falta| format!("Tanda incompleta. {}", aviso_de_tanda_incompleta(falta)),
    );
    format!(
        "{como_acaba}\nResultados: {}\nInforme: {}\n{}",
        resultados.display(),
        informe.display(),
        texto_de_pendientes(pendientes, resultados),
    )
}

pub fn mensaje_informe_rehecho(resultados: &Path, pendientes: usize) -> String {
    format!(
        "Informe rehecho a partir de {}.\n{}",
        resultados.display(),
        texto_de_pendientes(pendientes, resultados),
    )
}

/// Cuando la fase 2 de una tanda no termina. Lo pasado con el modelo está ya en disco, y se dice
/// con qué orden se termina sin volver a pasarlo: repetir la fase 1 costaría horas de GPU.
pub fn mensaje_tanda_sin_cerrar(fallo: &Error, tanda: &Path) -> String {
    format!(
        "no se pudo terminar la tanda: {fallo}. Lo pasado con el modelo está a salvo en «{}». \
         Cuando lo hayas arreglado, termínala sin volver a pasar los encargos con \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO_COMPROBAR} {}»",
        tanda.join(NOMBRE_PASADAS).display(),
        tanda.display(),
    )
}

pub fn mensaje_comprobando_guardada(pasadas: usize, tanda: &Path) -> String {
    format!(
        "Se comprueban las {pasadas} pasadas guardadas en {}, sin volver a cargar el modelo.",
        tanda.display()
    )
}

/// El veredicto de `--banco-comparar`: primero si las tandas son comparables, después cada pasada
/// que no coincide, y al final la cuenta.
pub fn mensaje_comparacion(veredicto: &Veredicto, a: &Path, b: &Path) -> String {
    let mut lineas = vec![format!(
        "Comparando las tandas\n  A: {}\n  B: {}",
        a.display(),
        b.display()
    )];
    if !veredicto.diferencias.is_empty() {
        lineas
            .push("⚠️ No son comparables: que salgan distintas no diría nada. Difieren en:".into());
        for diferencia in &veredicto.diferencias {
            lineas.push(format!(
                "  - {}: A {} · B {}",
                nombre_del_campo(diferencia.campo),
                diferencia.en_a,
                diferencia.en_b
            ));
        }
    }
    if veredicto.faltan_ajustes_del_motor {
        lineas.push(
            "⚠️ Alguna de las dos no guardó los ajustes del motor (se pasó antes de que el banco \
             los guardara): no se puede saber si son comparables."
                .into(),
        );
    }
    lineas.extend(veredicto.pasadas.iter().filter_map(linea_de_la_pasada));
    lineas.push(conclusion_de_la_comparacion(veredicto));
    lineas.join("\n")
}

/// La línea de una pasada que no es idéntica, o `None` si lo es.
fn linea_de_la_pasada(pasada: &ComparacionDePasada) -> Option<String> {
    let estado = texto_del_estado(&pasada.estado)?;
    let ya_dice_el_corte = pasada.estado == EstadoDePasada::CortadaSinComparar;
    let corte = if pasada.cortada_por_tiempo && !ya_dice_el_corte {
        " (la cortó el tiempo máximo, que depende del reloj)"
    } else {
        ""
    };
    Some(format!(
        "  - {} con la semilla {}: {estado}{corte}",
        pasada.encargo, pasada.semilla
    ))
}

/// Lo último de la comparación: si son repetición, si no lo son o si no se puede saber.
fn conclusion_de_la_comparacion(veredicto: &Veredicto) -> String {
    let cuenta = format!(
        "{} de {} pasadas idénticas",
        veredicto.identicas(),
        veredicto.pasadas.len()
    );
    let cortadas = match veredicto.cortadas_sin_comparar() {
        0 => String::new(),
        cuantas => format!(" y {cuantas} sin comparar por el tiempo máximo"),
    };
    let conclusion = if veredicto.es_repeticion() {
        "✅ Las dos tandas son repetición una de otra"
    } else if veredicto.queda_en_duda_por_las_cortadas() {
        "⚠️ No se puede saber si las dos tandas son repetición una de otra"
    } else {
        "🔴 Las dos tandas no son repetición una de otra"
    };
    format!("{conclusion}: {cuenta}{cortadas}.")
}

/// Cómo se nombra cada dato de la tanda que también compara el registro de modelos. Un solo
/// sitio, para que el informe de la tanda y el del registro digan lo mismo.
pub const NOMBRE_COMPILACION_DEL_MOTOR: &str = "la compilación de llama-server";
/// Ver [`NOMBRE_COMPILACION_DEL_MOTOR`].
pub const NOMBRE_VERSION_DE_PROGRAMATOR: &str = "la versión de Programator";
/// Ver [`NOMBRE_COMPILACION_DEL_MOTOR`].
pub const NOMBRE_CAPAS_EN_GPU: &str = "las capas en la GPU";
/// Ver [`NOMBRE_COMPILACION_DEL_MOTOR`].
pub const NOMBRE_REPARTO: &str = "el reparto entre la tarjeta y la RAM";

fn nombre_del_campo(campo: Campo) -> &'static str {
    match campo {
        Campo::Modelo => "el modelo",
        Campo::HuellaDelModelo => "la huella del fichero del modelo",
        Campo::CompilacionDelMotor => NOMBRE_COMPILACION_DEL_MOTOR,
        Campo::VersionDeProgramator => NOMBRE_VERSION_DE_PROGRAMATOR,
        Campo::Semillas => "las semillas",
        Campo::Temperatura => "la temperatura",
        Campo::TiempoMaximo => "el tiempo máximo por encargo",
        Campo::CapasEnGpu => NOMBRE_CAPAS_EN_GPU,
        Campo::Reparto => NOMBRE_REPARTO,
        Campo::AjustesDelMotor => "los ajustes del motor",
        Campo::Tarjeta => "la tarjeta gráfica",
    }
}

/// Lo que se dice de una pasada, o `None` si es idéntica y no hace falta nombrarla.
fn texto_del_estado(estado: &EstadoDePasada) -> Option<String> {
    match estado {
        EstadoDePasada::Identica => None,
        EstadoDePasada::Diverge {
            vuelta: Some(vuelta),
            ..
        } => Some(format!("se separan en la vuelta {vuelta}")),
        EstadoDePasada::Diverge {
            linea,
            vuelta: None,
        } => Some(format!("se separan en la línea {linea} del registro")),
        EstadoDePasada::SoloEnA => Some("solo está en A".into()),
        EstadoDePasada::SoloEnB => Some("solo está en B".into()),
        EstadoDePasada::SinConversacion => Some("alguna de las dos no dejó conversación".into()),
        EstadoDePasada::CortadaSinComparar => Some(
            "cortada por el tiempo máximo, no comparada (lo que el modelo estaba escribiendo no se \
             guarda)"
                .into(),
        ),
    }
}

/// Cuando una orden del banco no termina. No es un fallo del ciclo: el agente del canal no se
/// ve afectado, y decirlo así llevaría a buscar el problema donde no está.
pub fn mensaje_fallo(fallo: &Error) -> String {
    // El texto de `Error::Banco` ya empieza por «banco de modelos:»; aquí sobraría.
    let texto = match fallo {
        Error::Banco(texto) => texto.clone(),
        otro => otro.to_string(),
    };
    format!("🔴 El banco de modelos se detuvo: {texto}.")
}

/// Los ajustes del motor de una tanda, en palabras y no con el `Debug` del tipo, para la
/// comparación de dos tandas.
pub fn ajustes_del_motor(ajustes: &super::resultados::AjustesDelMotor) -> String {
    let frio = if ajustes.empezar_en_frio {
        "en frío"
    } else {
        "sin empezar en frío"
    };
    format!(
        "contexto {}, caché {}, {} en paralelo, {frio}, top_k {}, top_p {}, min_p {}, \
         penalización de repetición {}",
        ajustes.contexto,
        ajustes.cache_kv,
        ajustes.paralelo,
        ajustes.top_k,
        ajustes.top_p,
        ajustes.min_p,
        ajustes.penalizacion_repeticion
    )
}

/// El proxy trampa no pudo abrir su puerto en la dirección local.
pub(crate) fn proxy_trampa_sin_abrir(
    direccion: std::net::Ipv4Addr,
    causa: &dyn std::fmt::Display,
) -> String {
    format!("no se pudo abrir el proxy trampa en {direccion}: {causa}")
}

/// La ficha de un encargo no dice dónde colocar la entrega para comprobarla.
pub(crate) fn ficha_sin_colocar_en(id: &str) -> String {
    format!("{id}: la ficha no dice dónde colocar la entrega")
}

/// `banco.toml` no se deja interpretar.
pub(crate) fn banco_toml_ilegible(causa: &dyn std::fmt::Display) -> String {
    format!("banco.toml no se puede leer: {causa}")
}

/// La sección `[comprobacion_local]` de `banco.toml` tiene un problema.
pub(crate) fn comprobacion_local_con_problema(problema: &str) -> String {
    format!("banco.toml: [comprobacion_local]: {problema}")
}

/// La carpeta de trabajo de un encargo ya existía antes de empezar.
pub(crate) fn carpeta_de_trabajo_ya_existe(carpeta: &Path) -> String {
    format!(
        "la carpeta de trabajo «{}» ya existe; cada encargo empieza en una nueva",
        carpeta.display()
    )
}

/// Las pasadas de una tanda no se pudieron pasar a TOML.
pub(crate) fn pasadas_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("no se pudieron componer las pasadas: {causa}")
}

/// El texto de las pasadas de una tanda no se deja interpretar.
pub(crate) fn pasadas_ilegibles(causa: &dyn std::fmt::Display) -> String {
    format!("las pasadas no se pueden leer: {causa}")
}

/// La carpeta no tiene pasadas guardadas: no es de una tanda o es de antes de guardarlas.
pub(crate) fn sin_pasadas_guardadas(carpeta_de_la_tanda: &Path) -> String {
    format!(
        "no hay {} en «{}»: no es la carpeta de una tanda, o es de antes de que el banco \
         guardara cada pasada (12/11/2026) y hay que repetirla entera",
        NOMBRE_PASADAS,
        carpeta_de_la_tanda.display()
    )
}

/// Una pasada guardada nombra un encargo que el banco ya no tiene.
pub(crate) fn pasada_sin_encargo(encargo: &str) -> String {
    format!(
        "la pasada de {encargo} no tiene encargo en el banco: ¿se ha borrado o renombrado \
         su carpeta?"
    )
}

/// Falta la carpeta de trabajo de una pasada guardada.
pub(crate) fn falta_carpeta_de_pasada(carpeta: &Path) -> String {
    format!(
        "falta la carpeta de trabajo «{}» de una pasada guardada",
        carpeta.display()
    )
}

/// Una pasada guardada trae una duración que no se puede representar.
pub(crate) fn duracion_imposible(encargo: &str, semilla: i64, segundos: f64) -> String {
    format!(
        "la pasada de {encargo} con la semilla {semilla} tiene una duración imposible: {segundos}"
    )
}

/// Los resultados de una tanda no se pudieron pasar a TOML.
pub(crate) fn resultados_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("no se pudieron componer los resultados: {causa}")
}

/// El texto de los resultados de una tanda no se deja interpretar.
pub(crate) fn resultados_ilegibles(causa: &dyn std::fmt::Display) -> String {
    format!("los resultados no se pueden leer: {causa}")
}

/// Un fichero de rúbrica no vale; el texto empieza por qué fichero es.
pub(crate) fn rubrica_que_no_vale(ruta: &Path, motivo: &str) -> String {
    format!("{}: {motivo}", ruta.display())
}

/// La carpeta de una tanda no está dentro de la carpeta de resultados de un banco.
pub(crate) fn tanda_fuera_de_un_banco(carpeta_de_la_tanda: &Path) -> String {
    format!(
        "«{}» no está en la carpeta «{CARPETA_DE_RESULTADOS}» de un banco",
        carpeta_de_la_tanda.display()
    )
}

/// La familia y la clase de una ficha no dan ninguna manera de puntuarla.
pub(crate) fn familia_y_clase_no_casan(id: &str) -> String {
    format!("{id}: familia y clase no casan")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::comparacion::Diferencia;

    /// La ruta es la de un fichero que existe, también en un modelo partido.
    #[test]
    fn la_huella_se_anuncia_con_la_ruta_del_modelo() {
        let entero = mensaje_calculando_huella(Path::new("modelos/m.gguf"));
        assert_eq!(
            entero,
            "Calculando la huella SHA-256 de modelos/m.gguf. Con un modelo grande tarda..."
        );
        let partido = mensaje_calculando_huella(Path::new("modelos/q-00001-of-00002.gguf"));
        assert_eq!(
            partido,
            "Calculando la huella SHA-256 de modelos/q-00001-of-00002.gguf y de las demás partes \
             del modelo (2 ficheros). Con un modelo grande tarda..."
        );
    }

    /// Si el envoltorio no aísla aquí, se dice la alternativa que funciona en Ubuntu 24.04 y
    /// posteriores: bwrap, con la marca que tapa las carpetas.
    #[test]
    fn sin_aislamiento_se_propone_bwrap_con_su_marca() {
        let mensaje = mensaje_aislamiento_no_disponible("unshare --net --", "x");
        assert!(mensaje.contains("como bwrap"), "{mensaje}");
        assert!(mensaje.contains("envoltorio_de_respaldo"), "{mensaje}");
        assert!(
            mensaje.contains(crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP),
            "{mensaje}"
        );
    }

    /// Sin grupo de control se dice qué tope falta, por qué y que lo de fuera sigue a salvo.
    #[test]
    fn sin_grupo_de_control_se_dice_que_topes_faltan() {
        let mensaje = mensaje_sin_grupo_de_control("Failed to connect to bus", true);
        for esperado in [
            "(Failed to connect to bus)",
            "grupo_de_control",
            "systemd 254",
            "solo para cada proceso",
            "no los ve",
            "se lo pone el código al arrancar",
        ] {
            assert!(mensaje.contains(esperado), "{mensaje}");
        }
        // Sin espacio de procesos propio, el código sí ve tus procesos: no se dice lo contrario.
        let sin_espacio = mensaje_sin_grupo_de_control("x", false);
        assert!(!sin_espacio.contains("no los ve"), "{sin_espacio}");
        assert!(sin_espacio.contains("sin sitio"), "{sin_espacio}");
    }

    /// Con las capas que ajustó llama-server no se inventa ninguna cifra.
    #[test]
    fn el_motor_cargado_dice_sus_capas_o_que_las_ajusto_llama_server() {
        let carga = Duration::from_secs(12);
        assert_eq!(
            mensaje_motor_cargado(Some(34), &RepartoMedido::default(), Some(13_000), carga),
            "Motor cargado en 12 s: 34 capas en la GPU, 13000 MiB de VRAM."
        );
        let con_expertos = RepartoMedido {
            expertos_en_cpu: 5,
            ..RepartoMedido::default()
        };
        assert_eq!(
            mensaje_motor_cargado(Some(41), &con_expertos, Some(13_000), carga),
            "Motor cargado en 12 s: 41 capas en la GPU, con los expertos de las 5 primeras capas \
             en la RAM, 13000 MiB de VRAM."
        );
        assert_eq!(
            mensaje_motor_cargado(None, &RepartoMedido::default(), None, carga),
            "Motor cargado en 12 s: las capas que ajustó llama-server en la GPU, VRAM sin medir."
        );
    }

    /// Las semillas no salen como `[1, 2, 3]` ni la pasada como su `Debug`.
    #[test]
    fn las_semillas_y_la_pasada_se_cuentan_sin_formato_de_rust() {
        assert_eq!(semillas_legibles(&[42, 7, 1]), "42, 7, 1");
        assert_eq!(semillas_legibles(&[]), "");
        for desenlace in [DesenlacePasada::PrimeraPasada, DesenlacePasada::SinEncargos] {
            let texto = encargo_no_detectado("E01", &desenlace);
            assert!(texto.starts_with("E01: la pasada no fue la esperada, porque el ciclo "));
            assert!(
                !texto.contains("Pasada") && !texto.contains("Encargos"),
                "{texto}"
            );
        }
    }

    fn inicio(carpeta: Option<&Path>, codigo: bool) -> Inicio<'_> {
        Inicio {
            encargos: 15,
            semillas: &[42, 43, 44],
            carpeta_de_comprobacion: carpeta,
            hay_codigo_que_comprobar: codigo,
            resultados: Path::new("resultados/tanda"),
        }
    }

    #[test]
    fn el_inicio_dice_cuanto_tardara() {
        let texto = mensaje_de_inicio(&inicio(None, true));

        assert!(texto.contains("15 encargos × 3 semillas"));
        assert!(texto.contains("45 pasadas"));
        assert!(texto.contains("entre 1 h 30 min y 2 h 15 min"));
    }

    #[test]
    fn con_las_pruebas_ocultas_apagadas_el_inicio_avisa_de_que_no_se_ejecuta_codigo() {
        let texto = mensaje_de_inicio(&inicio(None, true));

        assert!(texto.contains("no se ejecuta"), "{texto}");
        assert!(texto.contains("[comprobacion_local]"), "{texto}");
        assert!(texto.contains("activa = false"), "{texto}");
        assert!(texto.contains("no evaluado"));
    }

    #[test]
    fn en_local_el_inicio_avisa_de_que_el_codigo_se_ejecuta_en_este_equipo() {
        let carpeta = Path::new("resultados/tanda/comprobacion");
        let texto = mensaje_de_inicio(&inicio(Some(carpeta), true));

        assert!(texto.contains("en este equipo"), "{texto}");
        assert!(texto.contains(&carpeta.display().to_string()));
        assert!(texto.contains("nadie lo ha revisado"));
        assert!(
            texto.contains("activa = false"),
            "dice cómo apagarlo: {texto}"
        );
        assert!(!texto.contains("--maquina-autorizada"), "{texto}");
    }

    #[test]
    fn el_motivo_de_una_orden_se_redacta_sin_formato_de_depuracion() {
        let no_se_lanzo =
            motivo_del_desenlace(&DesenlaceDeOrden::NoSeLanzo("program not found".into()));
        assert!(no_se_lanzo.contains("¿está instalado"), "{no_se_lanzo}");
        assert!(!no_se_lanzo.contains("NoSeLanzo"));

        let fallo = motivo_del_desenlace(&DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(127),
            estado: String::new(),
            salida: String::new(),
            errores: "orden no encontrada\n".into(),
        });
        assert_eq!(fallo, "terminó con el código 127: orden no encontrada");
    }

    #[test]
    fn el_rastro_se_lista_ruta_a_ruta_y_se_dice_que_no_se_borro() {
        let texto = mensaje_rastro_fuera(&["C:/a".to_string(), "C:/b".to_string()]);

        assert!(texto.contains("no se ha borrado nada"));
        assert!(texto.ends_with(":\n  C:/a\n  C:/b"), "{texto}");
    }

    /// Una instalación limpia de Windows no trae bash: el mensaje tiene que decir de dónde sale.
    #[test]
    fn sin_bash_se_dice_como_conseguirlo() {
        let en_windows = mensaje_interprete_no_responde("bash -c", "no está", "windows");
        let en_linux = mensaje_interprete_no_responde("bash -c", "no está", "linux");

        assert!(en_windows.contains("winget install Git.Git"));
        assert!(en_windows.contains("«interprete»"));
        assert!(!en_linux.contains("winget"));
        assert!(en_linux.contains("gestor de paquetes"));
    }

    /// En una unidad de red, el mensaje dice qué pasa y qué hacer, y no manda instalar Git.
    #[test]
    fn en_una_unidad_de_red_se_dice_que_se_use_una_carpeta_local() {
        let texto = mensaje_tanda_en_una_unidad_de_red(
            Path::new(r"\\servidor\recurso\banco"),
            "Acceso a la red denegado. (os error 65)",
        );
        assert!(texto.contains("unidad de red"), "{texto}");
        assert!(texto.contains("carpeta local"), "{texto}");
        assert!(texto.contains("NTFS"), "{texto}");
        assert!(texto.contains("os error 65"), "{texto}");
        assert!(!texto.contains("winget"), "{texto}");
    }

    /// El 12/11/2026 una edición perdió las continuaciones de línea de varios mensajes, que
    /// salían con rachas de espacios en mitad de la frase.
    #[test]
    fn ningun_mensaje_largo_lleva_espacios_de_mas() {
        let carpeta = Path::new("tanda");
        let fallo = Error::Banco("x".into());
        let ausentes = ["lua".to_string()];
        let mensajes = [
            mensaje_comprobacion_en_otra_maquina(),
            mensaje_interprete_no_responde("bash -c", "x", "windows"),
            mensaje_interprete_no_responde("bash -c", "x", "linux"),
            mensaje_tanda_en_una_unidad_de_red(carpeta, "x"),
            mensaje_bash_junto_a_git(carpeta),
            mensaje_sin_aislar(),
            mensaje_aislamiento_no_disponible("unshare --net --", "x"),
            mensaje_interprete_no_valido("bash -c", "linux-gnu"),
            mensaje_no_se_pudo_copiar(&fallo),
            mensaje_comprobando_en_local(carpeta),
            mensaje_herramientas_ausentes(&ausentes),
            mensaje_de_inicio(&inicio(Some(carpeta), true)),
            mensaje_de_inicio(&inicio(None, true)),
            mensaje_sin_banco_toml(carpeta),
        ];

        for mensaje in mensajes {
            assert!(!mensaje.contains("  "), "{mensaje}");
        }
    }

    #[test]
    fn el_fin_dice_donde_estan_los_resultados_y_cuantas_rubricas_quedan() {
        let resultados = Path::new("tanda").join("resultados.toml");
        let texto = mensaje_de_fin(&resultados, &Path::new("tanda").join("informe.md"), 4, None);

        assert!(texto.contains("resultados.toml"));
        assert!(texto.contains("Quedan 4 rúbricas"));
        assert!(texto.contains("--banco-informe"));
        assert!(mensaje_de_fin(&resultados, &resultados, 0, None).contains("ninguna rúbrica"));
        // Con una sola, en singular.
        let falta = Some(TandaIncompleta {
            hechas: 4,
            pedidas: 6,
            segun_el_banco: false,
        });
        let incompleta = mensaje_de_fin(&resultados, &resultados, 0, falta);
        assert!(incompleta.contains("Tanda incompleta"), "{incompleta}");
        assert!(
            incompleta.contains("4 pasadas hechas de las 6"),
            "{incompleta}"
        );
        assert!(incompleta.contains("No se anota"), "{incompleta}");

        let una = mensaje_de_fin(&resultados, &resultados, 1, None);
        assert!(
            una.contains("Queda 1 rúbrica por puntuar") && una.contains("Cuando esté,"),
            "{una}"
        );
    }

    #[test]
    fn el_fallo_del_banco_no_habla_del_canal() {
        let texto = mensaje_fallo(&Error::Banco("algo".into()));

        assert!(texto.contains("El banco de modelos se detuvo"));
        assert!(!texto.contains("canal"));
    }

    #[test]
    fn las_caidas_del_detalle_concuerdan_con_cuantas_semillas_son() {
        assert_eq!(
            [1, 2].map(detalle_repetido_por_una_caida),
            [
                "el motor se cayó una vez en 1 semilla, que se repitió desde cero; la nota es de \
                 la repetición",
                "el motor se cayó una vez en 2 semillas, que se repitieron desde cero; sus notas \
                 son de la repetición",
            ]
        );
        assert_eq!(
            [1, 2].map(detalle_tumba_el_motor),
            [
                "el motor se cayó dos veces en 1 semilla, también al repetirla, y lleva un 0",
                "el motor se cayó dos veces en 2 semillas, también al repetirlas, y llevan un 0",
            ]
        );
    }

    /// `Error::Banco` ya lleva «banco de modelos:» en su texto: salía «El banco de modelos se
    /// detuvo: banco de modelos: …» (máquina Windows de pruebas, 12/11/2026).
    #[test]
    fn el_fallo_del_banco_no_repite_el_prefijo() {
        let texto = mensaje_fallo(&Error::Banco("falta algo".into()));

        assert_eq!(texto, "🔴 El banco de modelos se detuvo: falta algo.");
    }

    #[test]
    fn otro_fallo_conserva_su_texto() {
        let fallo = Error::Registro("roto".into());

        assert!(mensaje_fallo(&fallo).contains(&fallo.to_string()));
    }

    #[test]
    fn una_tanda_sin_cerrar_dice_donde_esta_lo_pasado_y_como_terminarla() {
        let tanda = Path::new("resultados").join("t1");
        let texto = mensaje_tanda_sin_cerrar(&Error::Banco("falló la copia".into()), &tanda);

        assert!(texto.contains("falló la copia"), "{texto}");
        assert!(texto.contains("pasadas.toml"), "{texto}");
        assert!(texto.contains("--banco-comprobar"), "{texto}");
        assert!(!texto.contains("--maquina-autorizada"), "{texto}");
    }

    #[test]
    fn las_herramientas_ausentes_se_nombran_y_se_dice_donde_mirar() {
        let texto = mensaje_herramientas_ausentes(&["rust".into(), "lua".into()]);
        assert!(texto.contains("rust, lua"), "{texto}");
        assert!(texto.contains("no evaluado"), "{texto}");
        assert!(
            texto.contains("[comprobacion_local.herramientas]"),
            "{texto}"
        );
        assert!(texto.contains("se escriben y se guardan igual"), "{texto}");
        assert!(texto.contains("activa = false"), "{texto}");
    }

    #[test]
    fn el_motivo_de_una_herramienta_ausente_dice_que_el_codigo_esta_y_que_falta_ejecutarlo() {
        let una = motivo_herramientas_no_instaladas(&["php".into()]);
        assert!(
            una.starts_with("el código está escrito y guardado"),
            "{una}"
        );
        assert!(
            una.contains("php no está instalado en este equipo"),
            "{una}"
        );
        assert!(una.contains("activa = false"), "{una}");

        let varias =
            motivo_herramientas_no_instaladas(&["php".into(), "lua".into(), "node".into()]);
        assert!(
            varias.contains("php, lua y node no están instalados"),
            "{varias}"
        );
    }

    #[test]
    fn el_motivo_con_las_pruebas_apagadas_dice_como_encenderlas() {
        let texto = motivo_pruebas_ocultas_apagadas();
        assert!(
            texto.starts_with("el código está escrito y guardado"),
            "{texto}"
        );
        assert!(texto.contains("apagadas"), "{texto}");
        assert!(texto.contains("activa = true"), "{texto}");
    }

    #[test]
    fn todo_motivo_de_no_evaluado_empieza_por_lo_que_si_esta() {
        for motivo in [
            motivo_preparacion_fallida("npm install falló"),
            motivo_orden_sin_ejecutar("program not found"),
            motivo_entrega_sin_llevar("disco lleno"),
        ] {
            assert!(
                motivo.starts_with("el código está escrito y guardado"),
                "{motivo}"
            );
        }
    }

    #[test]
    fn el_error_de_una_herramienta_sin_orden_ofrece_las_dos_salidas() {
        let texto = mensaje_herramientas_sin_orden(&[("P01".into(), "php".into())]);
        assert!(texto.contains("php = \"php --version\""), "{texto}");
        assert!(texto.contains("activa = false"), "{texto}");
    }

    #[test]
    fn el_plazo_sale_de_si_la_recogida_llego_a_tiempo() {
        assert_eq!(Plazo::segun(true), Plazo::ATiempo);
        assert_eq!(Plazo::segun(false), Plazo::Agotado);
    }

    #[test]
    fn el_avance_distingue_lo_que_no_llego_a_tiempo() {
        let (a_tiempo, agotado) = (Plazo::ATiempo, Plazo::Agotado);
        let bien = mensaje_de_avance(1, 45, "E03", 42, a_tiempo, Duration::from_secs(130), 1);
        let mal = mensaje_de_avance(2, 45, "E04", 42, agotado, Duration::from_secs(901), 0);

        assert_eq!(bien, "[1/45] E03, semilla 42: 130 s, 1 fichero entregado");
        assert!(mal.contains("sin respuesta a tiempo"));
    }

    fn veredicto(diferencias: Vec<Diferencia>, pasadas: Vec<ComparacionDePasada>) -> Veredicto {
        Veredicto {
            diferencias,
            faltan_ajustes_del_motor: false,
            pasadas,
        }
    }

    fn pasada(encargo: &str, estado: EstadoDePasada, cortada: bool) -> ComparacionDePasada {
        ComparacionDePasada {
            encargo: encargo.into(),
            semilla: 42,
            estado,
            cortada_por_tiempo: cortada,
        }
    }

    #[test]
    fn la_comparacion_de_dos_tandas_iguales_lo_dice_y_no_nombra_pasadas() {
        let texto = mensaje_comparacion(
            &veredicto(
                Vec::new(),
                vec![pasada("E01", EstadoDePasada::Identica, false)],
            ),
            Path::new("a"),
            Path::new("b"),
        );

        assert!(texto.contains("✅"), "{texto}");
        assert!(texto.contains("1 de 1 pasadas idénticas"), "{texto}");
        assert!(!texto.contains("E01"), "{texto}");
    }

    #[test]
    fn la_comparacion_nombra_la_vuelta_donde_se_separan_y_el_corte_por_tiempo() {
        let texto = mensaje_comparacion(
            &veredicto(
                Vec::new(),
                vec![pasada(
                    "E07",
                    EstadoDePasada::Diverge {
                        linea: 5,
                        vuelta: Some(3),
                    },
                    true,
                )],
            ),
            Path::new("a"),
            Path::new("b"),
        );

        assert!(texto.contains("🔴"), "{texto}");
        assert!(
            texto.contains("E07 con la semilla 42: se separan en la vuelta 3"),
            "{texto}"
        );
        assert!(texto.contains("tiempo máximo"), "{texto}");
    }

    #[test]
    fn la_comparacion_nombra_las_cortadas_y_no_afirma_que_sean_repeticion() {
        let texto = mensaje_comparacion(
            &veredicto(
                Vec::new(),
                vec![
                    pasada("E01", EstadoDePasada::Identica, false),
                    pasada("U01", EstadoDePasada::CortadaSinComparar, true),
                ],
            ),
            Path::new("a"),
            Path::new("b"),
        );

        for esperado in [
            "U01 con la semilla 42: cortada por el tiempo máximo, no comparada",
            "⚠️ No se puede saber",
            "1 de 2 pasadas idénticas y 1 sin comparar",
        ] {
            assert!(texto.contains(esperado), "{texto}");
        }
        for sobra in ["✅", "🔴", "depende del reloj", "  (", "E01"] {
            assert!(!texto.contains(sobra), "{texto}");
        }
    }

    #[test]
    fn la_comparacion_dice_primero_por_que_no_son_comparables() {
        let texto = mensaje_comparacion(
            &veredicto(
                vec![Diferencia {
                    campo: Campo::CapasEnGpu,
                    en_a: "34".into(),
                    en_b: "35".into(),
                }],
                vec![pasada("E01", EstadoDePasada::Identica, false)],
            ),
            Path::new("a"),
            Path::new("b"),
        );

        let motivo = texto.find("las capas en la GPU: A 34 · B 35").unwrap();
        let cuenta = texto.find("pasadas idénticas").unwrap();
        assert!(texto.contains("No son comparables"), "{texto}");
        assert!(motivo < cuenta, "{texto}");
    }

    #[test]
    fn los_mensajes_del_aislamiento_no_llevan_rachas_de_espacios() {
        let fallo = Error::Banco("Acceso denegado".into());
        for texto in [
            mensaje_sin_preparar(&fallo),
            mensaje_copiando_el_interprete(Path::new("C:/Git"), Path::new("D:/copia")),
            mensaje_interprete_sin_copia("C:/msys64/usr/bin/bash.exe"),
        ] {
            assert!(!texto.contains("  "), "{texto}");
            assert!(!texto.contains('\n'), "{texto}");
        }
    }

    /// Un motivo que ya acaba en punto no deja un punto doble.
    #[test]
    fn sin_preparar_no_deja_un_punto_doble() {
        let texto = mensaje_sin_preparar(&Error::Banco("avisa de las que faltan.".into()));
        assert!(!texto.contains(".."), "{texto}");
        assert!(
            texto.contains("avisa de las que faltan. Se dice ahora"),
            "{texto}"
        );
    }

    #[test]
    fn los_motivos_nombran_lo_que_falta_y_la_ruta() {
        let bash = bash_sin_appcontainer_exigiendo();
        for esperado in ["bash de Git", "AppContainer", "exigir_aislamiento_completo"] {
            assert!(bash.contains(esperado), "{bash}");
        }
        let saltada = crate::aislamiento::RutaSaltada::nueva(
            std::path::Path::new(r"C:\ProgramData\VS"),
            "Acceso denegado.",
        );
        let texto = ruta_saltada_exigiendo(&saltada);
        for esperado in [r"«C:\ProgramData\VS»", "Acceso denegado.", "no se lanza"] {
            assert!(texto.contains(esperado), "{texto}");
        }
        assert!(mensaje_grupo_sin_topes().contains("sin sus topes"));
    }

    /// Con el cerrojo de la carpeta del banco (Linux), el texto la nombra con su ruta una vez y no
    /// habla de ningún fichero; con el del fichero (Windows), nombra el fichero.
    #[test]
    fn otra_tanda_en_marcha_nombra_lo_que_tiene_el_cerrojo() {
        let banco = Path::new("/datos/mi banco");
        let de_la_carpeta = mensaje_otra_tanda_en_marcha(banco, banco);
        assert!(de_la_carpeta
            .contains("sobre el banco «/datos/mi banco» (tiene el cerrojo de esa carpeta)"));
        assert!(!de_la_carpeta.contains("fichero"), "{de_la_carpeta}");
        assert_eq!(de_la_carpeta.matches("/datos/mi banco").count(), 1);
        let fichero = banco.join(".cerrojo-de-tanda");
        let del_fichero = mensaje_otra_tanda_en_marcha(banco, &fichero);
        assert!(
            del_fichero.contains(&format!(
                "(tiene el cerrojo del fichero «{}»)",
                fichero.display()
            )),
            "{del_fichero}"
        );
    }

    /// El texto del alias no dice que no sea un Python (el de la Tienda instalado sí lo es): dice
    /// que el banco no usa el de WindowsApps y dónde poner la ruta. Va en un fichero de bash entre
    /// comillas simples: no lleva ninguna.
    #[test]
    fn el_texto_del_alias_dice_donde_poner_la_ruta() {
        let texto = mensaje_el_alias_de_la_tienda("python3");
        assert!(texto.starts_with("python3: "), "{texto}");
        assert!(texto.contains("alias de la Tienda"), "{texto}");
        assert!(texto.contains("WindowsApps"), "{texto}");
        assert!(texto.contains("[comprobacion_local.nombres]"), "{texto}");
        assert!(texto.contains("python3 = "), "{texto}");
        assert!(!texto.contains("no es un Python"), "{texto}");
        assert!(!texto.contains('\''), "{texto}");
    }
}
