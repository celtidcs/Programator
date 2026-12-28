//! Los textos que la puesta al día del motor le dice a una persona, cada uno en su función.

use std::path::Path;

use super::carpetas::{CARPETA_DEL_INTERCAMBIO, CARPETA_DEL_MOTOR_ANTERIOR};
use super::lista_remota::RUTA_DE_LA_LISTA;
use super::{PorQueNada, PorQueSoloAvisa, QueHacer};
use crate::argumentos::OPCION_MOTOR_ANTERIOR;
use crate::motor::compilacion::{NumeroDeCompilacion, Variante};
use crate::motor::comprobacion::CausaDelFallo;
use crate::motor::mensajes::opciones_para_rehacer_solo_el_motor;
use crate::orden_acotada::DesenlaceDeOrden;

/// Dónde ve una persona cada compilación de llama.cpp.
const PAGINA_DE_LAS_COMPILACIONES: &str = "https://github.com/ggml-org/llama.cpp/releases/tag";

fn usa(compilacion: Option<NumeroDeCompilacion>) -> String {
    compilacion.map_or_else(
        || "un motor de compilación desconocida".to_string(),
        |numero| format!("el motor {numero}"),
    )
}

/// La línea que cuenta, al arrancar, qué compilación se usa, si hay otra comprobada y qué se hace
/// con ella; `None` si la puesta al día está desactivada.
pub fn linea_de_la_lista(
    compilacion: Option<NumeroDeCompilacion>,
    que: &QueHacer,
) -> Option<String> {
    let usa = usa(compilacion);
    let texto = match que {
        QueHacer::Nada(PorQueNada::Desactivada) => return None,
        QueHacer::Nada(PorQueNada::AlDia) => format!(
            "🔧 Usas {usa}: no hay ninguna compilación comprobada con Programator más nueva."
        ),
        QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion) => format!(
            "🔧 Usas {usa}: no hay ninguna compilación comprobada con esta versión de \
             Programator para tu motor."
        ),
        QueHacer::Nada(PorQueNada::CompilacionDesconocida) => format!(
            "🔧 Usas {usa}, así que no se puede comparar con las compilaciones comprobadas."
        ),
        QueHacer::Nada(PorQueNada::YaRechazada) => format!(
            "🔧 Usas {usa}. La compilación comprobada más nueva no pasó la comprobación en este \
             equipo y no se vuelve a probar."
        ),
        QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::ModoAvisar,
        } => format!(
            "📦 Usas {usa} y hay una compilación comprobada más nueva, la {nueva} \
             ({PAGINA_DE_LAS_COMPILACIONES}/{nueva}). Con «[actualizaciones] motor = \
             \"automatico\"», Programator la descarga y la pone sola."
        ),
        QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::MotorAMano,
        } => format!(
            "📦 Usas {usa}, puesto a mano, y hay una compilación comprobada más nueva, la {nueva} \
             ({PAGINA_DE_LAS_COMPILACIONES}/{nueva}). Programator no cambia un motor puesto a \
             mano."
        ),
        QueHacer::Descargar { nueva } => format!(
            "📦 Usas {usa} y hay una compilación comprobada más nueva, la {nueva}: se descarga \
             ahora y se usará al próximo arranque, si pasa la comprobación en este equipo."
        ),
        // No dice que esté comprobada: puede ser una que la lista ya no da y no se pudo borrar.
        QueHacer::AdoptarAlArrancar { nueva } => format!(
            "📦 Usas {usa}; la {nueva}, más nueva, ya está descargada: se usará al próximo \
             arranque, si pasa la comprobación en este equipo."
        ),
        // Elegir la ya descargada no baja nada: solo cambia su ficha.
        QueHacer::ElegirLaDescargada { nueva } => format!(
            "📦 Usas {usa}; la {nueva}, comprobada y más nueva, ya está descargada: se usará al \
             próximo arranque, si pasa la comprobación en este equipo."
        ),
    };
    Some(texto)
}

/// No se pudo leer la lista de compilaciones comprobadas.
pub fn lista_no_comprobada(causa: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo saber si hay una compilación del motor más nueva. No afecta al arranque y \
         no hace falta hacer nada. Causa: {causa}"
    )
}

/// El repositorio no tiene la lista de compilaciones comprobadas (GitHub contestó 404), como antes
/// de publicar la primera versión que la trae. No es un fallo, y no se alarma.
pub fn lista_no_publicada() -> String {
    format!(
        "🔧 El repositorio de Programator no tiene la lista de compilaciones comprobadas del motor \
         ({RUTA_DE_LA_LISTA}), así que no hay ninguna compilación nueva que proponer. No hace \
         falta hacer nada."
    )
}

/// La lista del repositorio ya no ofrece a esta versión una compilación que estaba descargada sin
/// adoptar: se ha borrado y no se usará.
pub fn descarga_retirada(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "🔧 La compilación {compilacion} del motor estaba descargada, pero la lista de \
         compilaciones comprobadas ya no la da para esta versión de Programator: se ha borrado y \
         no se usará. El motor de ahora sigue igual."
    )
}

/// Si `compilacion`, que la lista ya no ofrece pero sigue descargada, es la que usará el próximo
/// arranque, `se_usara`: la frase que lo dice. Con otra, o con ninguna, nada: puede ser de otra
/// variante, estar rechazada o no ponerse nada al día.
fn aun_se_usaria(
    compilacion: NumeroDeCompilacion,
    se_usara: Option<NumeroDeCompilacion>,
) -> &'static str {
    if se_usara == Some(compilacion) {
        " Mientras siga ahí, se usará al próximo arranque, si pasa la comprobación en este equipo."
    } else {
        ""
    }
}

/// No se pudo borrar la compilación descargada que la lista ya no ofrece. `se_usara` es la
/// descargada que adoptará el próximo arranque, si se sabe ya.
pub fn descarga_sin_retirar(
    compilacion: NumeroDeCompilacion,
    se_usara: Option<NumeroDeCompilacion>,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ La lista de compilaciones comprobadas ya no da la compilación {compilacion} del motor \
         para esta versión de Programator, pero no se pudo borrar su descarga; puedes borrar su \
         carpeta a mano.{} Causa: {fallo}",
        aun_se_usaria(compilacion, se_usara)
    )
}

/// La lista del repositorio ya no ofrece a esta versión una compilación descargada sin adoptar,
/// pero sí a otra que está en su ficha: se queda para esa, y esta no la usará.
pub fn descarga_para_otra_serie(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "🔧 La compilación {compilacion} del motor estaba descargada, pero la lista de \
         compilaciones comprobadas ya no la da para esta versión de Programator: esta versión no \
         la usará, y se queda descargada para otra versión de Programator con la que la lista la \
         da por comprobada. El motor de ahora sigue igual."
    )
}

/// No se pudo anotar en la ficha de la compilación descargada que esta versión ya no la usará.
/// `se_usara` es la descargada que adoptará el próximo arranque, si se sabe ya.
pub fn descarga_sin_apartar(
    compilacion: NumeroDeCompilacion,
    se_usara: Option<NumeroDeCompilacion>,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ La lista de compilaciones comprobadas ya no da la compilación {compilacion} del motor \
         para esta versión de Programator, pero no se pudo anotar en la ficha de su descarga.{} \
         Causa: {fallo}",
        aun_se_usaria(compilacion, se_usara)
    )
}

/// No se pudo anotar en la ficha de una compilación ya descargada que esta versión también la
/// elige: el próximo arranque no la usará. `se_usara` es la descarga que adoptará entonces, si ya
/// había otra.
pub fn eleccion_fallida(
    nueva: NumeroDeCompilacion,
    se_usara: Option<NumeroDeCompilacion>,
    fallo: &dyn std::fmt::Display,
) -> String {
    let entonces = match se_usara {
        None => "el motor de ahora sigue igual".to_string(),
        Some(pendiente) => format!(
            "se usará la {pendiente}, que también está descargada, si pasa la comprobación en este \
             equipo"
        ),
    };
    format!(
        "⚠️ La compilación {nueva} del motor ya está descargada, pero no se pudo anotar en su ficha \
         que la usará esta versión de Programator, así que al próximo arranque no se usará: \
         {entonces}. Se volverá a intentar después. Causa: {fallo}"
    )
}

/// No se pudo anotar en la ficha de una descarga, que sí se usará, que la lista la da ahora por
/// comprobada también con una versión anterior de Programator.
pub fn ficha_sin_renovar(
    compilacion: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ No se pudo anotar en la ficha de la compilación {compilacion} del motor, que ya está \
         descargada, que la lista la da también por comprobada con una versión anterior de \
         Programator. A esta versión no le afecta. Causa: {fallo}"
    )
}

/// No se pudo borrar una compilación descargada que ya no se usará, porque se adoptó otra más
/// nueva. No cambia nada más: el motor nuevo ya está puesto.
pub fn descarga_vieja_sin_borrar(
    compilacion: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ No se pudo borrar la descarga de la compilación {compilacion} del motor, que ya no hace \
         falta porque el motor de ahora es más nuevo; puedes borrar su carpeta a mano. Causa: \
         {fallo}"
    )
}

/// El motor ya es la compilación descargada, pero no se pudo borrar la carpeta de su descarga.
pub fn carpeta_de_la_adoptada_sin_borrar(
    adoptada: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ La compilación {adoptada} ya es el motor, pero no se pudo borrar la carpeta de su \
         descarga, que ya no hace falta; puedes borrarla a mano. Causa: {fallo}"
    )
}

/// Una descarga a medias que ya no hace falta, pero que ha cambiado hace poco: no se borra, por si
/// otro Programator la está bajando.
pub fn descarga_a_medias_reciente(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "🔧 La descarga de la compilación {compilacion} del motor está a medias y ya no hace falta, \
         pero ha cambiado hace poco y no se borra, por si otro Programator la está bajando. Si no \
         es así, puedes borrar su carpeta a mano."
    )
}

/// Lo que quedaba de una descarga a medias que no se va a seguir se ha borrado.
pub fn descarga_a_medias_borrada(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "🔧 Se ha borrado lo que quedaba de la descarga de la compilación {compilacion} del motor, \
         que se cortó y ya no hace falta."
    )
}

/// Lo que quedaba de una descarga a medias que no se va a seguir no se pudo borrar.
pub fn descarga_a_medias_sin_borrar(
    compilacion: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ No se pudo borrar lo que queda de la descarga de la compilación {compilacion} del \
         motor, que se cortó y ya no hace falta; puedes borrar su carpeta a mano. Causa: {fallo}"
    )
}

/// A la compilación descargada le falta el llama-server: por eso se baja otra vez.
pub fn descarga_sin_el_ejecutable(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "⚠️ A la compilación {compilacion} del motor, que ya estaba descargada, le falta el \
         llama-server: algo lo ha quitado de su carpeta, por ejemplo un antivirus. Se descarga \
         otra vez."
    )
}

/// A la compilación descargada le ha faltado el llama-server demasiadas veces: no se baja más.
pub fn descarga_que_no_se_repite(compilacion: NumeroDeCompilacion, carpeta: &Path) -> String {
    format!(
        "⚠️ La compilación {compilacion} del motor se ha vuelto a descargar {} veces y siempre ha \
         perdido el llama-server, así que no se descarga más. Mira si un antivirus lo quita de \
         «{}»; para que Programator lo intente otra vez, borra «{}», en la carpeta del motor.",
        super::sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR,
        carpeta.display(),
        super::sin_ejecutable::NOMBRE_DE_LAS_PERDIDAS
    )
}

/// La carpeta de la descarga es un enlace a otra: no se escribe al otro lado.
pub fn carpeta_que_es_un_enlace(carpeta: &Path) -> String {
    format!(
        "«{}» es un enlace a otra carpeta y Programator no descarga nada en ella; quítalo para que \
         pueda hacerlo",
        carpeta.display()
    )
}

/// Otro Programator tiene el turno de tocar el motor de `herramientas`.
pub fn turno_ocupado(herramientas: &Path) -> String {
    format!(
        "otro Programator está descargando, comprobando o cambiando el motor de «{}»; espera a que \
         termine o ciérralo",
        herramientas.display()
    )
}

/// No se pudo tomar el turno por otra causa: sin permiso, o un disco sin cerrojos.
pub fn turno_imposible(causa: &dyn std::fmt::Display) -> String {
    format!("no se puede saber si otro Programator está usando la carpeta del motor: {causa}")
}

/// Al arrancar, no se pudo tocar el motor: otro lo tiene, o hay un cambio sin terminar.
pub fn arranque_sin_tocar_el_motor(fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ En este arranque no se pone al día el motor ni se toca nada suyo; se intentará en el \
         próximo. Causa: {fallo}"
    )
}

/// La línea de la lista cuando el hilo no puede tocar las descargas.
pub fn lista_sin_tocar_nada(
    compilacion: Option<NumeroDeCompilacion>,
    causa: &dyn std::fmt::Display,
) -> String {
    format!(
        "🔧 Usas {}. En este arranque no se descarga ni se borra ninguna compilación del motor; se \
         intentará en el próximo. Causa: {causa}",
        usa(compilacion)
    )
}

/// Hay un cambio del motor sin terminar.
pub fn hay_un_cambio_sin_terminar() -> String {
    "hay un cambio del motor sin terminar".to_string()
}

/// La marca de un cambio sin terminar no se entiende.
pub fn marca_ilegible(ruta: &Path) -> String {
    format!(
        "«{}» dice que hay un cambio del motor sin terminar, pero esta versión de Programator no lo \
         entiende, así que no toca el motor. Si el motor arranca bien, borra ese fichero; si no, \
         vuelve a instalarlo con el script de preparación y sus opciones «{}»",
        ruta.display(),
        opciones_para_rehacer_solo_el_motor()
    )
}

/// Un cambio sin terminar que no se puede ni terminar ni deshacer: faltan ficheros en todas partes.
pub fn cambio_sin_arreglo(ruta: &Path) -> String {
    format!(
        "faltan ficheros del motor y no se puede terminar ni deshacer el cambio que anota «{}»; \
         vuelve a instalar el motor con el script de preparación y sus opciones «{}»",
        ruta.display(),
        opciones_para_rehacer_solo_el_motor()
    )
}

/// El guion de preparación se cortó mientras ponía el motor, con un cambio también sin terminar. Con
/// las mismas opciones: sin ninguna, bajaría el modelo de fábrica a quien usa el suyo.
pub fn preparacion_a_medias(carpeta: &Path) -> String {
    format!(
        "el script de preparación se cortó mientras ponía el motor y ha quedado «{}»; vuelve a \
         lanzarlo con las mismas opciones y lo pondrá entero",
        carpeta.display()
    )
}

/// La carpeta del motor que se iba a poner no tiene el motor con su ficha.
pub fn nada_que_poner(carpeta: &Path) -> String {
    format!(
        "en «{}» no está el llama-server con su ficha",
        carpeta.display()
    )
}

/// La marca de un cambio ya terminado no se pudo borrar. No cambia nada.
pub fn marca_sin_borrar(fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ El motor ya está cambiado, pero no se pudo borrar la marca que lo anotaba; se borrará al \
         próximo arranque. Causa: {fallo}"
    )
}

/// Se terminó, al arrancar, una adopción que no se había cerrado: se cortó, o solo faltaba quitar su
/// marca.
pub fn adopcion_terminada(nueva: NumeroDeCompilacion) -> String {
    format!(
        "🔧 El cambio del motor a la {nueva} no había quedado cerrado y se ha terminado ahora: el \
         motor es la {nueva}, que ya había pasado la comprobación en este equipo."
    )
}

/// Un cambio que se había cortado no se sigue, porque después se puso otro motor: la compilación
/// `sigue` o, sin ficha, uno puesto a mano.
pub fn cambio_dejado(sigue: Option<NumeroDeCompilacion>) -> String {
    let cual = sigue.map_or_else(
        || "el que hay, puesto a mano".to_string(),
        |numero| format!("la {numero}"),
    );
    format!(
        "🔧 Un cambio del motor se había cortado a medias y después se ha puesto otro motor: sigue \
         {cual}, y lo que quedaba a trozos del cambio se ha borrado."
    )
}

/// Se deshizo un cambio que se había cortado.
pub fn cambio_deshecho(sigue: NumeroDeCompilacion) -> String {
    format!("🔧 Un cambio del motor se había cortado a medias y se ha deshecho: sigue la {sigue}.")
}

/// La que se deja al volver atrás no se pudo anotar entre las rechazadas.
pub fn vuelta_sin_anotar(se_deja: NumeroDeCompilacion, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo anotar que no se vuelva a poner la compilación {se_deja} del motor; se \
         intentará al próximo arranque, antes de poner al día el motor. Causa: {fallo}"
    )
}

/// La que se deja al volver atrás no se pudo guardar como anterior.
pub fn sin_guardar_la_que_se_deja(
    se_deja: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ El motor ya está cambiado, pero no se pudo terminar de guardar la compilación {se_deja} \
         en «{CARPETA_DEL_MOTOR_ANTERIOR}»: sigue en «{CARPETA_DEL_INTERCAMBIO}» y se intentará al \
         próximo arranque. Causa: {fallo}"
    )
}

/// Un motor que quedó olvidado en la carpeta del intercambio no se pudo borrar.
pub fn intercambio_sin_borrar(carpeta: &Path, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo borrar «{}», donde una vuelta atrás dejó un motor que ya no hace falta; \
         puedes borrarla a mano. Causa: {fallo}",
        carpeta.display()
    )
}

/// A la compilación descargada le faltaba subir parte del paquete, y ya está completa.
pub fn descarga_completada(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "🔧 A la compilación {compilacion} del motor, que ya estaba descargada, le faltaban \
         ficheros por subir desde la subcarpeta de su paquete, como los que dejaba la 1.6.0 en \
         Linux. Ya está completa."
    )
}

/// A la compilación descargada le falta parte del paquete y con lo que hay no se puede completar.
pub fn descarga_que_no_se_completa(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "⚠️ A la compilación {compilacion} del motor, que ya estaba descargada, le faltan ficheros \
         y no se usa: se descarga otra vez si sigue en la lista de las comprobadas."
    )
}

/// No se pudo subir lo que le falta a la compilación descargada.
pub fn descarga_sin_completar(
    compilacion: NumeroDeCompilacion,
    fallo: &dyn std::fmt::Display,
) -> String {
    format!(
        "⚠️ A la compilación {compilacion} del motor, que ya estaba descargada, le faltan ficheros \
         y no se pudo completar, así que no se usa: se descarga otra vez si sigue en la lista de \
         las comprobadas. Causa: {fallo}"
    )
}

/// No se pudo guardar la cuenta de las veces que la compilación descargada no arrancó.
pub fn cuenta_sin_guardar(fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo poner al día la cuenta de las veces seguidas que una compilación descargada \
         del motor no arranca. No afecta al motor de ahora. Causa: {fallo}"
    )
}

/// La compilación descargada no pasó la comprobación, pero no se pudo anotar entre las rechazadas.
pub fn rechazo_sin_anotar(nueva: NumeroDeCompilacion, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo anotar que la compilación {nueva} del motor no pasó la comprobación, así que \
         sigue descargada y puede volver a probarse al próximo arranque. Causa: {fallo}"
    )
}

/// La compilación rechazada no se pudo borrar. No se vuelve a probar: está entre las rechazadas.
pub fn rechazada_sin_borrar(nueva: NumeroDeCompilacion, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo borrar la descarga de la compilación {nueva} del motor, que no pasó la \
         comprobación y no se usará; puedes borrar su carpeta a mano. Causa: {fallo}"
    )
}

/// Terminó la descarga en segundo plano.
pub fn descarga_terminada(nueva: NumeroDeCompilacion) -> String {
    format!(
        "✅ La compilación {nueva} del motor está descargada: se usará al próximo arranque, si \
         pasa la comprobación en este equipo."
    )
}

/// Falló la descarga en segundo plano: se reintenta la vez siguiente. `se_usara` es la descarga
/// que adoptará entonces el arranque, si ya había una.
pub fn descarga_fallida(
    nueva: NumeroDeCompilacion,
    se_usara: Option<NumeroDeCompilacion>,
    fallo: &dyn std::fmt::Display,
) -> String {
    match se_usara {
        None => format!(
            "⚠️ No se pudo descargar la compilación {nueva} del motor; se reintentará al próximo \
             arranque y el motor de ahora sigue igual. Causa: {fallo}"
        ),
        Some(pendiente) => format!(
            "⚠️ No se pudo descargar la compilación {nueva} del motor; al próximo arranque se \
             usará la {pendiente}, que ya está descargada, si pasa la comprobación en este \
             equipo, y la {nueva} se reintentará después. Causa: {fallo}"
        ),
    }
}

/// Antes de la comprobación de la compilación descargada, que tarda lo que tarde en cargar el
/// modelo.
pub fn comprobando(nueva: NumeroDeCompilacion) -> String {
    format!(
        "🔧 Comprobando la compilación {nueva} del motor con tu tarjeta y tu modelo antes de \
         usarla; tarda lo que tarde en cargar el modelo."
    )
}

/// La compilación nueva pasó la comprobación y es el motor desde ahora.
pub fn adoptada(anterior: NumeroDeCompilacion, nueva: NumeroDeCompilacion) -> String {
    format!(
        "✅ El motor pasa de la {anterior} a la {nueva}, que ha pasado la comprobación en este \
         equipo. Para volver a la {anterior}: «programator {OPCION_MOTOR_ANTERIOR}»."
    )
}

/// Por qué no pasó la comprobación, entre paréntesis: el nombre de la causa y, si es que no
/// arrancó, cuántas veces seguidas, que es lo que la hace del motor y no del equipo.
fn por_que_no_paso(causa: CausaDelFallo) -> String {
    match causa {
        CausaDelFallo::NoArranca => format!(
            "{}, {} comprobaciones seguidas",
            causa.nombre(),
            super::VECES_SIN_ARRANCAR_PARA_RECHAZAR
        ),
        _ => causa.nombre().to_string(),
    }
}

/// La compilación nueva no pasó la comprobación: sigue la anterior.
pub fn rechazada(
    anterior: NumeroDeCompilacion,
    nueva: NumeroDeCompilacion,
    causa: CausaDelFallo,
    enlace: Option<&str>,
) -> String {
    con_el_enlace(
        format!(
            "{} y la {nueva} no se vuelve a probar.",
            no_paso(anterior, nueva, causa)
        ),
        enlace,
    )
}

/// La compilación nueva no pasó la comprobación y sigue la anterior, sin decir que no se volverá a
/// probar: no se pudo anotar ([`rechazo_sin_anotar`]).
pub fn rechazada_sin_anotar(
    anterior: NumeroDeCompilacion,
    nueva: NumeroDeCompilacion,
    causa: CausaDelFallo,
    enlace: Option<&str>,
) -> String {
    con_el_enlace(format!("{}.", no_paso(anterior, nueva, causa)), enlace)
}

fn no_paso(
    anterior: NumeroDeCompilacion,
    nueva: NumeroDeCompilacion,
    causa: CausaDelFallo,
) -> String {
    format!(
        "⚠️ La compilación {nueva} del motor no pasó la comprobación en este equipo ({}): sigues \
         con la {anterior}",
        por_que_no_paso(causa)
    )
}

/// `linea` y, debajo, el enlace para avisar al autor, si lo hay.
fn con_el_enlace(linea: String, enlace: Option<&str>) -> String {
    match enlace {
        Some(enlace) => format!(
            "{linea}\n{}",
            crate::motor::mensajes::enlace_del_aviso_al_autor(enlace)
        ),
        None => linea,
    }
}

/// No se pudo comprobar la compilación descargada (otro motor en el puerto, por ejemplo): se deja
/// para el próximo arranque. `motivo`, si es por el modelo de la persona.
pub fn sin_comprobar(nueva: NumeroDeCompilacion, motivo: Option<&str>) -> String {
    let no_se_pudo =
        format!("⚠️ No se pudo comprobar la compilación {nueva} del motor en este arranque");
    match motivo {
        None => format!(
            "{no_se_pudo}: se intentará en el próximo y, mientras, sigue el motor de ahora."
        ),
        Some(motivo) => format!(
            "{no_se_pudo}: {motivo}. Se volverá a intentar en el próximo y, mientras, sigue el \
             motor de ahora."
        ),
    }
}

/// La compilación nueva no ve la tarjeta y la de ahora no dice que no la vea. Va dentro de otra frase.
pub fn no_ve_la_tarjeta() -> String {
    "trae CUDA pero no ve la tarjeta de este equipo, y con ella el motor trabajaría solo con el \
     procesador. Puede que haga falta un controlador de la tarjeta más nuevo o que la descarga esté \
     dañada"
        .to_string()
}

/// No hay modelo con que comprobar una compilación.
pub fn sin_modelo_configurado() -> String {
    "no hay ningún modelo en la clave modelo de [motor], y la comprobación lo carga".to_string()
}

/// La adopción no pudo mover los ficheros del motor: sigue el de antes.
pub fn adopcion_fallida(fallo: &dyn std::fmt::Display) -> String {
    format!("⚠️ No se pudo poner al día el motor y sigue el de antes. Causa: {fallo}")
}

/// `--motor-anterior` volvió a la compilación anterior.
pub fn vuelta_atras(de: NumeroDeCompilacion, a: NumeroDeCompilacion) -> String {
    format!(
        "✅ El motor vuelve de la {de} a la {a}. La {de} no se volverá a descargar ni a usar sola; \
         para permitirlo, bórrala de «motor-rechazadas.toml», en la carpeta del motor."
    )
}

/// Como [`vuelta_atras`], sin haber podido anotar que la que se deja no se vuelva a poner.
pub fn vuelta_atras_sin_anotar(de: NumeroDeCompilacion, a: NumeroDeCompilacion) -> String {
    format!("✅ El motor vuelve de la {de} a la {a}.")
}

/// La compilación a la que se vuelve es la misma que se deja, y no se rechaza.
pub fn vuelta_a_la_misma(compilacion: NumeroDeCompilacion) -> String {
    format!(
        "✅ El motor que estaba guardado es de la misma compilación que el que había: sigue la \
         {compilacion}."
    )
}

/// Un cambio del motor no se pudo terminar ni deshacer.
pub fn cambio_a_medias(fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ El cambio del motor no se ha podido terminar ni deshacer, y ahora puede no arrancar. \
         Programator lo intentará otra vez al próximo arranque. Causa: {fallo}"
    )
}

/// `--motor-anterior` no pudo volver: el motor sigue como estaba.
pub fn vuelta_fallida(fallo: &dyn std::fmt::Display) -> String {
    format!("no se ha podido volver al motor anterior y el de ahora sigue igual: {fallo}")
}

/// `--motor-anterior` sin compilación anterior guardada.
pub fn sin_motor_anterior(carpeta: &Path) -> String {
    format!(
        "no hay ninguna compilación anterior del motor guardada en «{}»",
        carpeta.display()
    )
}

/// `--motor-anterior` con un motor que no instaló Programator.
pub fn motor_puesto_a_mano() -> String {
    "el motor configurado no lo instaló Programator (no está en la carpeta «herramientas» con su \
     ficha «motor.toml»): Programator no lo cambia; cámbialo a mano"
        .to_string()
}

/// La lista no trae paquetes de la variante de este motor.
pub fn sin_paquetes(numero: NumeroDeCompilacion, variante: Variante) -> String {
    format!(
        "la compilación {numero} no trae paquetes para la variante {}",
        variante.nombre()
    )
}

/// Un paquete no se pudo bajar o su huella no cuadra.
pub fn paquete_sin_bajar(nombre: &str, fallo: &dyn std::fmt::Display) -> String {
    format!("no se pudo bajar «{nombre}»: {fallo}")
}

/// Lo desempaquetado no trae el motor donde se espera.
pub fn sin_motor_en_el_paquete(carpeta: &Path) -> String {
    format!(
        "los paquetes se desempaquetaron en «{}», pero no traen llama-server",
        carpeta.display()
    )
}

/// `tar` no pudo desempaquetar un paquete.
pub fn sin_desempaquetar(paquete: &Path, desenlace: &DesenlaceDeOrden) -> String {
    let causa = match desenlace {
        DesenlaceDeOrden::Terminada { errores, .. } => errores.trim().to_string(),
        DesenlaceDeOrden::Agotada => "tardó demasiado".to_string(),
        DesenlaceDeOrden::Cortada(motivo)
        | DesenlaceDeOrden::NoSeLanzo(motivo)
        | DesenlaceDeOrden::NoSePudoEsperar(motivo)
        | DesenlaceDeOrden::SalidaIlegible(motivo) => motivo.clone(),
    };
    format!(
        "no se pudo desempaquetar «{}» con tar: {causa}",
        paquete.display()
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// Lo que manda rehacer el motor dice también cómo no volver a bajar el modelo; si basta con
    /// repetir el script, no se manda rehacer.
    #[test]
    fn rehacer_el_motor_no_vuelve_a_bajar_el_modelo() {
        let ruta = Path::new("herramientas");
        let opciones = if cfg!(windows) {
            "«-Rehacer -SinModelo»"
        } else {
            "«--rehacer --sin-modelo»"
        };
        for dicho in [marca_ilegible(ruta), cambio_sin_arreglo(ruta)] {
            assert!(dicho.contains(opciones), "{dicho}");
        }
        let repetir = preparacion_a_medias(ruta);
        assert!(!repetir.to_lowercase().contains("rehacer"), "{repetir}");
        // Sin opciones bajaría el de fábrica a quien usa el suyo.
        assert!(repetir.contains("con las mismas opciones"), "{repetir}");
        for sin_opciones in ["sin ninguna", "sin opciones"] {
            assert!(!repetir.contains(sin_opciones), "{repetir}");
        }
    }

    /// Cada decisión, salvo la desactivada, cuenta en una línea qué se usa y qué hay.
    #[test]
    fn cada_decision_se_cuenta_en_una_linea() {
        let usa = Some(b("b100"));
        assert_eq!(
            linea_de_la_lista(usa, &QueHacer::Nada(PorQueNada::Desactivada)),
            None
        );
        for que in [
            QueHacer::Nada(PorQueNada::AlDia),
            QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion),
            QueHacer::Nada(PorQueNada::YaRechazada),
            QueHacer::Avisar {
                nueva: b("b200"),
                por: PorQueSoloAvisa::ModoAvisar,
            },
            QueHacer::Avisar {
                nueva: b("b200"),
                por: PorQueSoloAvisa::MotorAMano,
            },
            QueHacer::Descargar { nueva: b("b200") },
            QueHacer::AdoptarAlArrancar { nueva: b("b200") },
            QueHacer::ElegirLaDescargada { nueva: b("b200") },
        ] {
            let linea = linea_de_la_lista(usa, &que).unwrap();
            assert!(linea.contains("b100"), "{linea}");
            assert!(!linea.contains('\n'), "{linea}");
            if !matches!(que, QueHacer::Nada(_)) {
                assert!(linea.contains("b200"), "{linea}");
            }
        }
        // Elegir la ya descargada no la baja: no dice que se descarga.
        let elegida =
            linea_de_la_lista(usa, &QueHacer::ElegirLaDescargada { nueva: b("b200") }).unwrap();
        assert!(elegida.contains("ya está descargada"), "{elegida}");
        assert!(!elegida.contains("se descarga"), "{elegida}");
        assert!(retirada_dice(&descarga_retirada(b("b300"))));
        let para_otra = descarga_para_otra_serie(b("b300"));
        assert!(
            para_otra.contains("b300") && para_otra.contains("se queda descargada"),
            "{para_otra}"
        );
        assert!(!para_otra.contains("borrado"), "{para_otra}");
        let sin_apartar = descarga_sin_apartar(b("b300"), None, &"disco lleno");
        assert!(sin_apartar.contains("disco lleno"), "{sin_apartar}");
        let vieja = descarga_vieja_sin_borrar(b("b150"), &"en uso");
        assert!(
            vieja.contains("b150") && vieja.contains("en uso"),
            "{vieja}"
        );
        let desconocida =
            linea_de_la_lista(None, &QueHacer::Nada(PorQueNada::CompilacionDesconocida)).unwrap();
        assert!(desconocida.contains("desconocida"), "{desconocida}");
    }

    /// Si falla la bajada de una nueva y ya hay otra descargada que se adoptará, se dice esa; si
    /// no, que se reintentará con el motor de ahora.
    #[test]
    fn la_descarga_fallida_dice_la_que_se_usara() {
        let sin_otra = descarga_fallida(b("b300"), None, &"sin red");
        assert!(
            sin_otra.contains("b300") && sin_otra.contains("sin red"),
            "{sin_otra}"
        );
        assert!(
            sin_otra.contains("el motor de ahora sigue igual"),
            "{sin_otra}"
        );
        let con_otra = descarga_fallida(b("b300"), Some(b("b200")), &"sin red");
        assert!(con_otra.contains("se usará la b200"), "{con_otra}");
        assert!(
            con_otra.contains("b300") && con_otra.contains("sin red"),
            "{con_otra}"
        );
        assert!(!con_otra.contains("sigue igual"), "{con_otra}");
        assert!(!con_otra.contains('\n'), "{con_otra}");
    }

    /// De la que no se pudo retirar ni apartar se dice que se usará solo si es esa la que adoptará
    /// el arranque. La otra versión para la que se queda es la de la lista, no una que la eligiera.
    #[test]
    fn lo_que_no_se_pudo_retirar_dice_que_se_usara_solo_si_es_esa() {
        let se_usara = "Mientras siga ahí, se usará al próximo arranque";
        for (la_que_se_usara, se_dice) in [
            (Some(b("b300")), true),
            (Some(b("b200")), false),
            (None, false),
        ] {
            for texto in [
                descarga_sin_retirar(b("b300"), la_que_se_usara, &"en uso"),
                descarga_sin_apartar(b("b300"), la_que_se_usara, &"en uso"),
            ] {
                assert_eq!(texto.contains(se_usara), se_dice, "{texto}");
                assert!(
                    texto.contains("b300") && texto.contains("en uso"),
                    "{texto}"
                );
                assert!(!texto.contains("b200") && !texto.contains('\n'), "{texto}");
            }
        }
        let para_otra = descarga_para_otra_serie(b("b300"));
        assert!(!para_otra.contains("eligió"), "{para_otra}");
        assert!(
            para_otra.contains("con la que la lista la da por comprobada"),
            "{para_otra}"
        );
    }

    /// Cuando no se pudo elegir la ya descargada, se dice la que se usará en su lugar.
    #[test]
    fn la_eleccion_fallida_dice_la_que_se_usara() {
        let sin_otra = eleccion_fallida(b("b300"), None, &"en uso");
        assert!(
            sin_otra.contains("el motor de ahora sigue igual"),
            "{sin_otra}"
        );
        let con_otra = eleccion_fallida(b("b300"), Some(b("b200")), &"en uso");
        assert!(con_otra.contains("se usará la b200"), "{con_otra}");
        assert!(!con_otra.contains("sigue igual"), "{con_otra}");
        for texto in [sin_otra, con_otra] {
            assert!(
                texto.contains("b300") && texto.contains("en uso"),
                "{texto}"
            );
            assert!(!texto.contains("se pudo descargar"), "{texto}");
        }
    }

    fn retirada_dice(texto: &str) -> bool {
        texto.contains("b300") && texto.contains("borrado") && !texto.contains('\n')
    }

    #[test]
    fn la_adopcion_dice_como_volver_atras() {
        let texto = adoptada(b("b100"), b("b200"));
        assert!(texto.contains("--motor-anterior"), "{texto}");
        let texto = rechazada(b("b100"), b("b200"), CausaDelFallo::OpcionRechazada, None);
        assert!(texto.contains("OpcionRechazada"), "{texto}");
        assert!(texto.contains("sigues con la b100"), "{texto}");
        let con_enlace = rechazada(
            b("b100"),
            b("b200"),
            CausaDelFallo::OpcionRechazada,
            Some("https://github.com/a/b/issues/new?title=x"),
        );
        assert!(con_enlace.starts_with(&texto), "{con_enlace}");
        assert!(
            con_enlace.contains("https://github.com/a/b/issues/new?title=x"),
            "{con_enlace}"
        );
        let sin_arrancar = rechazada(b("b100"), b("b200"), CausaDelFallo::NoArranca, None);
        assert!(
            sin_arrancar.contains("(NoArranca, 3 comprobaciones seguidas)"),
            "{sin_arrancar}"
        );
    }
}
