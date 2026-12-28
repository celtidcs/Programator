//! Lo que el motor le cuenta a una persona: el encaje de capas en la tarjeta, por qué no se pudo
//! calcular, el arranque y el cierre del motor y el modelo que se suelta. Un solo sitio para estos
//! textos: los módulos del motor deciden y aquí solo se redacta.
//!
//! Las líneas del registro acumulativo del encaje se quedan en `encaje_historico`: son un formato
//! de fichero, no avisos.

use std::path::Path;

use super::compatibilidad::{Desconocido, ModeloMasNuevo};
use super::compilacion::NumeroDeCompilacion;
use super::comprobacion::{Estado, Punto};
use super::encaje::{CapasPorLosPesos, Encaje, MedidaDelBanco, RepartoMedido, CAPAS_SI_NO_SE_SABE};
use super::hardware::{es_de_nvidia, Gpu};
use super::topes::{ExpertosQueNoCaben, PorQueNoCaben};
use crate::argumentos::OPCION_MOTOR_ANTERIOR;
use crate::concordancia::juntar_con_y;
use crate::config::RepartoDeMemoria;
use crate::plataforma::NOMBRE_DEL_EJECUTABLE;
use crate::unidades::BYTES_POR_MIB;

/// El motor mandó una llamada a herramienta sin nombre.
pub(crate) fn llamada_sin_nombre() -> String {
    "llamada sin nombre".to_string()
}

/// El motor contestó sin texto y sin cortar la respuesta.
pub(crate) fn respuesta_sin_contenido() -> String {
    "la respuesta no trae contenido".to_string()
}

/// El motor rechazó la petición porque la conversación no cabe en su ventana de contexto.
pub(crate) fn rechazo_por_contexto(estado: u16, cuerpo: &str) -> String {
    format!(
        "el motor rechazó la petición porque NO CABE EN SU VENTANA DE CONTEXTO (HTTP {estado}). \
         No es una caída: es que la conversación es más larga que la ventana configurada. \
         Acorta el encargo, o pídele que lea los ficheros con «leer_fichero» en vez de \
         pegárselos. Respuesta del motor: {cuerpo}"
    )
}

/// El motor rechazó la petición por otra causa: el código y lo que dijo.
pub(crate) fn rechazo_del_motor(estado: u16, cuerpo: &str) -> String {
    format!("el motor respondió HTTP {estado}: {cuerpo}")
}

/// Cómo está el servidor, dicho a una persona.
pub(crate) fn estado_del_servidor(estado: &super::proceso::EstadoServidor) -> &'static str {
    use super::proceso::EstadoServidor;
    match estado {
        EstadoServidor::Listo => "el servidor está listo y responde",
        EstadoServidor::Cargando => "el servidor sigue cargando el modelo",
        EstadoServidor::NoDisponible => "el servidor no está disponible",
        EstadoServidor::RechazaLaClave => "el servidor no acepta la clave de Programator",
        EstadoServidor::DeOtroUsuario => {
            "el servidor que contesta en el puerto no es de tu usuario, o no se pudo saber de quién es"
        }
    }
}

/// Falta el fichero del modelo que se quiere usar.
pub(crate) fn falta_el_fichero_del_modelo(modelo: &Path) -> String {
    format!("falta el fichero del modelo «{}»", modelo.display())
}

/// Un fichero del modelo acaba antes de lo que dice su cabecera: el motor no lo cargaría.
pub(crate) fn modelo_cortado(fichero: &Path, causa: &str) -> String {
    format!(
        "el fichero del modelo «{}» no está entero, así que el motor no puede cargarlo: {causa}. \
         Vuelve a copiarlo o a descargarlo",
        fichero.display()
    )
}

/// Cuántas capas de un modelo quedarían en la tarjeta entera y cuántas hacen falta como mínimo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CapasQueQuedarian {
    pub en_tarjeta: u32,
    pub total: u32,
    pub minimo: u32,
    /// Las primeras capas cuyos expertos ya se cuentan en la RAM; cero si ninguna.
    pub expertos_en_la_ram: u32,
}

/// El modelo no cabe lo bastante en la tarjeta: con `capas`, cuántas quedarían de cuántas; sin
/// ellas, que no cabe ni una. Dice que cuenta con la tarjeta entera, porque el arranque cuenta la
/// memoria libre y da otra cifra, y las dos salidas que hay en `[motor]`: el tope de RAM, con el
/// que la regla del mínimo deja de aplicarse (`encaje::cabida_en_el_equipo`), y los expertos en la
/// CPU, con los que «auto» busca cuántas capas dejan sus expertos fuera para que quepa el resto
/// (`encaje::en_cpu::resolver`). Si ya hay expertos en la RAM, lo dice y no propone lo segundo. Va
/// sin punto final: se escribe dentro de otra frase.
pub(crate) fn modelo_que_no_cabe(nombre: &str, capas: Option<CapasQueQuedarian>) -> String {
    let expertos_en_la_ram = capas.map_or(0, |capas| capas.expertos_en_la_ram);
    let cuanto = match capas {
        Some(capas) => format!(
            "contando con la tarjeta entera, no con la memoria libre de ahora, {}quedarían en \
             ella {} de sus {} capas, y hacen falta al menos {} para trabajar a buena velocidad",
            aun_con_los_expertos_en_la_ram(expertos_en_la_ram),
            capas.en_tarjeta,
            capas.total,
            capas.minimo
        ),
        None => "contando con la tarjeta entera, no con la memoria libre de ahora, no le cabe ni \
                 una capa"
            .to_string(),
    };
    format!(
        "el modelo «{nombre}» no cabe en esta tarjeta: {cuanto}. Si quieres usarlo aunque vaya \
         más lento, pon un tope de RAM con ram_maxima_mib en [motor]: con él se usa si lo que deja en \
         la memoria del equipo cabe en el tope{}",
        salida_de_los_expertos(expertos_en_la_ram)
    )
}

/// El inciso que dice que ya se cuentan expertos en la RAM, si los hay.
fn aun_con_los_expertos_en_la_ram(capas: u32) -> String {
    match capas {
        0 => String::new(),
        _ => format!("y con {} en la RAM, ", expertos_de_las_primeras(capas)),
    }
}

/// Lo que se puede probar con los expertos si ninguno va ya a la RAM: que los reparta `"auto"`.
fn salida_de_los_expertos(ya_en_la_ram: u32) -> &'static str {
    match ya_en_la_ram {
        0 => {
            ". Si es un modelo de mezcla de expertos (MoE) y en [motor] hay un número en \
             expertos_en_cpu, cámbialo por expertos_en_cpu = \"auto\", que deja en la memoria del \
             equipo los expertos de las primeras capas para que el resto quepa en la tarjeta, si \
             con eso cabe"
        }
        _ => "",
    }
}

/// El binario de `llama-server` configurado no existe.
pub(crate) fn sin_binario(binario: &Path) -> String {
    format!(
        "no se encontró el binario de llama-server en «{}»",
        binario.display()
    )
}

/// En este sistema el motor no lleva `.exe`: se usa el de sin `.exe` y conviene quitarlo del TOML.
pub(crate) fn motor_sin_exe(configurado: &Path, usado: &Path) -> String {
    format!(
        "«{}» no existe, pero «{}» sí: se usa ese. En este sistema el motor no lleva «.exe»; \
         quítalo de «[motor] binario» en «programator.toml».",
        configurado.display(),
        usado.display()
    )
}

/// El sistema no dejó lanzar `llama-server`; `motivo`, en palabras.
pub(crate) fn no_se_lanzo(binario: &Path, motivo: &str) -> String {
    format!(
        "no se pudo lanzar «{}»: {motivo}. Si el motor está dañado o incompleto, {}",
        binario.display(),
        como_reponer_el_motor()
    )
}

/// Por qué termina sin empezar un `llama-server` al que el sistema no le puede cargar una biblioteca.
pub(crate) const SIN_ALGUNA_BIBLIOTECA: &str =
    "falta alguna de las bibliotecas que van con él, o está dañada";

/// Por qué no empieza un `llama-server` que pide un sistema más nuevo, con lo que dijo el cargador.
pub(crate) fn le_falta_algo_al_sistema(dicho: &str) -> String {
    format!("a este sistema le falta algo que el motor necesita: «{dicho}»")
}

/// `llama-server` no llegó a empezar porque pide un sistema más nuevo: volver a instalarlo no lo
/// arregla.
pub(crate) fn motor_para_otro_sistema(binario: &Path, dicho: &str) -> String {
    format!(
        "el motor «{}» no llegó a empezar: {}. Necesita un sistema más nuevo, o tú una compilación de \
         llama.cpp hecha para el tuyo. Si falla desde la última puesta al día del motor, \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_MOTOR_ANTERIOR}» vuelve al que había",
        binario.display(),
        le_falta_algo_al_sistema(dicho)
    )
}

/// `llama-server` se lanzó y terminó sin empezar: le falta una biblioteca o está dañada.
pub(crate) fn motor_sin_bibliotecas(binario: &Path) -> String {
    format!(
        "el motor «{}» no llegó a empezar: {SIN_ALGUNA_BIBLIOTECA}: {}",
        binario.display(),
        como_reponer_el_motor()
    )
}

/// El motor trae CUDA y dice que no ve ninguna tarjeta, en el equipo de la tarjeta `gpu`. Con una de
/// NVIDIA, lo que puede pasar, sin afirmar qué; sin ella, solo que no se ha encontrado. Va detrás de
/// otra frase, sin punto final.
pub(crate) fn el_motor_no_ve_ninguna_tarjeta(gpu: Option<&Gpu>) -> String {
    let por_que = match gpu.filter(|gpu| es_de_nvidia(gpu)) {
        Some(gpu) => format!(
            "no usará la {}. Puede que su biblioteca de CUDA esté dañada, que falte otra de la que \
             depende o que falle el controlador de la tarjeta",
            gpu.nombre
        ),
        None => "en este equipo no se ha encontrado ninguna de NVIDIA, que es lo que necesita CUDA"
            .to_string(),
    };
    format!("el motor no ve ninguna tarjeta y trabajará solo con el procesador: {por_que}")
}

/// `--comprobar-motor` con un motor que trae CUDA y no ve la tarjeta `gpu` del equipo.
pub fn motor_comprobado_sin_tarjeta(binario: &Path, gpu: Option<&Gpu>) -> String {
    format!(
        "«{}» trae CUDA, pero {}. Lo de arriba solo dice que contesta bien, no a qué velocidad",
        binario.display(),
        el_motor_no_ve_ninguna_tarjeta(gpu)
    )
}

/// `llama-server` murió de golpe antes de contestar qué opciones acepta.
pub(crate) fn motor_que_muere_al_empezar(binario: &Path) -> String {
    format!(
        "el motor «{}» se cayó nada más empezar, sin decir por qué. Si está dañado o incompleto, {}",
        binario.display(),
        como_reponer_el_motor()
    )
}

/// Las opciones del script de preparación que ponen otra vez el motor sin volver a bajar el modelo,
/// que pesa mucho más.
pub(crate) fn opciones_para_rehacer_solo_el_motor() -> &'static str {
    if cfg!(windows) {
        "-Rehacer -SinModelo"
    } else {
        "--rehacer --sin-modelo"
    }
}

/// Las salidas de quien tiene el motor dañado, para seguir una frase. Va sin punto final.
fn como_reponer_el_motor() -> String {
    format!(
        "vuelve a instalarlo con el script de preparación y sus opciones «{}», o descárgalo otra \
         vez si lo pusiste tú. Si falla desde la última puesta al día del motor, \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_MOTOR_ANTERIOR}» vuelve al que había",
        opciones_para_rehacer_solo_el_motor()
    )
}

/// El sistema no dio bytes al azar para inventar la clave del motor.
pub(crate) fn sin_azar_para_la_clave(causa: &getrandom::Error) -> String {
    format!(
        "el sistema no dio bytes al azar para la clave del motor ({causa}); escribe una en \
         [motor] clave"
    )
}

/// El GGUF no dice cuántas capas tiene.
pub(crate) const SIN_CAPAS: &str = "el GGUF no declara ninguna capa";

/// No hay tarjeta que medir.
pub(crate) const SIN_GPU: &str = "no se ha podido medir ninguna GPU dedicada";

/// La cabecera dice que no hay cabezas de atención: no se puede repartir el caché.
pub(crate) const CERO_CABEZAS: &str = "la cabecera del GGUF declara cero cabezas de atención";

/// El caché de una secuencia no cabe ni en un `u64`.
pub(crate) const CACHE_DESBORDADA: &str = "el caché de ese contexto no cabe ni en un u64";

/// Un número de capas que no cabe en un `u32`.
pub(crate) fn capas_increibles(total: usize) -> String {
    format!("un modelo de {total} capas no es creíble")
}

/// El modelo no se dejó leer para pesarlo.
pub(crate) fn modelo_sin_pesar(fallo: &dyn std::fmt::Display) -> String {
    format!("el modelo no se ha podido pesar: {fallo}")
}

/// A la cabecera del GGUF le falta `clave`. Se nombra cuál, porque es la única pista que tiene el
/// usuario para saber qué mirar en el fichero.
pub(crate) fn falta_en_la_cabecera(clave: &str) -> String {
    format!("a la cabecera del GGUF le falta «{clave}»")
}

/// La arquitectura reserva una memoria que el cálculo no sabe reproducir: se dice en vez de dar una
/// cifra que podría quedarse corta.
pub(crate) fn memoria_sin_calcular(arquitectura: &str) -> String {
    format!(
        "llama.cpp reserva la memoria de la arquitectura «{arquitectura}» de una forma que \
         Programator no sabe calcular todavía"
    )
}

/// `cache_kv` no es un tipo que `llama-server` admita.
pub(crate) fn cache_desconocida(tipo: &str) -> String {
    format!("«{tipo}» no es un tipo de caché que llama-server admita")
}

/// La lista de cabezas de KV por capa de la cabecera no llega a la capa `capa`.
pub(crate) fn cabezas_kv_sin_la_capa(capa: usize) -> String {
    format!("la lista «attention.head_count_kv» de la cabecera del GGUF no llega a la capa {capa}")
}

/// El encaje cuando se usan las capas que midió el banco con este modelo en esta tarjeta.
pub(crate) fn aviso_de_medida(medida: &MedidaDelBanco, gpu: &Gpu, tope_mib: Option<u64>) -> String {
    let tope = tope_mib
        .map(|mib| format!(", con el tope de {mib} MiB"))
        .unwrap_or_default();
    let aviso = format!(
        "se usan {} capas, las que midió el banco con este modelo en {} ({} libres{tope}): \
         ocuparon {} MiB",
        medida.capas,
        gpu.nombre,
        en_gib(gpu.vram_libre),
        medida.vram_ocupada_mib
    );
    match lo_del_reparto(&medida.reparto, tensores_por_sus_patrones) {
        Some(reparto) => format!("{aviso}, con {reparto}, igual que ahora"),
        None => aviso,
    }
}

/// El aviso, con el tope de `vram_maxima_mib` que se aplicó.
pub(crate) fn aviso_con_tope(aviso: &str, tope_mib: u64) -> String {
    format!("{aviso} (con el tope de {tope_mib} MiB de vram_maxima_mib)")
}

/// `vram_maxima_mib` pasa de lo que tiene la tarjeta.
pub(crate) fn tope_de_vram_recortado(tope_mib: u64, tarjeta_mib: u64) -> String {
    format!(
        "vram_maxima_mib = {tope_mib} pasa de los {tarjeta_mib} MiB que tiene la tarjeta: se usa \
         la tarjeta entera."
    )
}

/// `ram_maxima_mib` pasa de la RAM total menos la reserva.
pub(crate) fn tope_de_ram_recortado(tope_mib: u64, total_mib: u64, reserva_mib: u64) -> String {
    format!(
        "ram_maxima_mib = {tope_mib} pasa de lo que se puede dar al modelo: {total_mib} MiB de RAM \
         menos los {reserva_mib} de reserva_ram_mib. Se usa como tope {} MiB.",
        total_mib.saturating_sub(reserva_mib)
    )
}

/// La RAM no se pudo medir, así que `ram_maxima_mib` se aplica sin comprobarlo.
pub(crate) fn tope_de_ram_sin_medir(tope_mib: u64) -> String {
    format!(
        "No se ha podido medir la RAM de este equipo: el tope de {tope_mib} MiB de ram_maxima_mib \
         se aplica tal cual, sin comprobar que la haya."
    )
}

/// Lo que va a la RAM pasa del tope: el modelo no se carga.
pub(crate) fn no_cabe_en_el_tope_de_ram(necesita_mib: u64, tope_mib: u64) -> String {
    format!(
        "este modelo necesita {necesita_mib} MiB de RAM con este reparto y el tope de \
         ram_maxima_mib es {tope_mib}: no se carga. Sube el tope, o elige un modelo que quepa en \
         la tarjeta."
    )
}

/// Sin tope de RAM, lo que va a la RAM pasa de la disponible ahora: se carga, pero se avisa.
pub(crate) fn no_cabe_en_la_ram_disponible(necesita_mib: u64, disponible_mib: u64) -> String {
    format!(
        "Este modelo deja {necesita_mib} MiB en la RAM y ahora hay {disponible_mib} MiB \
         disponibles: el equipo puede tirar del disco y volverse muy lento. Cierra programas o pon \
         un tope con ram_maxima_mib."
    )
}

/// Sin tope de RAM, lo que va a ella con los expertos que escribió el usuario pasa de lo que el
/// equipo puede dar: se carga, porque es su decisión, y se avisa.
pub(crate) fn no_cabe_en_la_ram_del_equipo(necesita_mib: u64, maximo_mib: u64) -> String {
    format!(
        "Con los expertos que dice expertos_en_cpu, este modelo deja {necesita_mib} MiB en la RAM y \
         este equipo puede darle {maximo_mib}, la total menos la de reserva_ram_mib: el equipo puede \
         tirar del disco y volverse muy lento. Con expertos_en_cpu = \"auto\" solo se \
         mueven si caben en ella."
    )
}

/// Por qué `"auto"` no ha movido ningún experto a la RAM, como parte de otra frase.
pub(crate) fn por_que_no_se_mueven_expertos(por_que: PorQueNoCaben) -> String {
    let causa = match por_que {
        PorQueNoCaben::PasanDelTope {
            necesita_mib,
            tope_mib,
        } => format!(
            "haría falta dejar {necesita_mib} MiB en ella y el tope de ram_maxima_mib es {tope_mib}"
        ),
        PorQueNoCaben::PasanDeLaRam {
            necesita_mib,
            maximo_mib,
        } => format!(
            "haría falta dejar {necesita_mib} MiB en ella y este equipo puede dar {maximo_mib}, la \
             total menos la de reserva_ram_mib"
        ),
        PorQueNoCaben::RamSinMedir { .. } => {
            "no se ha podido medir la de este equipo; con ram_maxima_mib en [motor] se dice cuánta \
             se puede usar"
                .to_string()
        }
        PorQueNoCaben::SinCalcular => "no se ha podido calcular cuánta haría falta".to_string(),
    };
    format!("no se mueven expertos a la RAM porque {causa}")
}

/// Que `"auto"`, escrito en la configuración, mueve los expertos aunque no quepan, como parte de
/// otra frase y sin el artículo.
fn se_mueven_aunque_no_quepan(por_que: PorQueNoCaben) -> String {
    let causa = match por_que {
        PorQueNoCaben::PasanDelTope {
            necesita_mib,
            tope_mib,
        } => {
            format!("dejan {necesita_mib} MiB en la RAM y el tope de ram_maxima_mib es {tope_mib}")
        }
        PorQueNoCaben::PasanDeLaRam {
            necesita_mib,
            maximo_mib,
        } => format!(
            "dejan {necesita_mib} MiB en la RAM y este equipo puede dar {maximo_mib}, la total \
             menos la de reserva_ram_mib"
        ),
        PorQueNoCaben::RamSinMedir { necesita_mib } => {
            format!("dejan {necesita_mib} MiB en la RAM y no se ha podido medir la de este equipo")
        }
        PorQueNoCaben::SinCalcular => "no se ha podido calcular cuánta RAM hace falta".to_string(),
    };
    format!(
        "expertos se mueven a la RAM de todas formas, porque expertos_en_cpu = \"auto\" \
         está escrito en la configuración y sin moverlos el modelo no se cargaría: {causa}. El \
         equipo puede tirar del disco y volverse muy lento"
    )
}

/// Al cargar, el aviso de que los expertos van a la RAM aunque no quepan.
pub(crate) fn aviso_de_mover_sin_caber(por_que: PorQueNoCaben) -> String {
    format!("Los {}.", se_mueven_aunque_no_quepan(por_que))
}

/// `texto` con lo que se hace con los expertos que no caben en la RAM, si los hay.
pub(crate) fn con_los_expertos_que_no_caben(
    texto: &str,
    decision: Option<ExpertosQueNoCaben>,
) -> String {
    let que_se_hace = match decision {
        None => return texto.to_string(),
        Some(ExpertosQueNoCaben::NoSeMueven(por_que)) => por_que_no_se_mueven_expertos(por_que),
        Some(ExpertosQueNoCaben::SeMueven(por_que)) => {
            format!("los {}", se_mueven_aunque_no_quepan(por_que))
        }
    };
    format!("{}; {que_se_hace}", texto.trim_end_matches('.'))
}

/// Los expertos que se quedan en la RAM, contados por sus capas, que son siempre las primeras.
pub(crate) fn expertos_de_las_primeras(capas: u32) -> String {
    match capas {
        1 => "los expertos de la primera capa".to_string(),
        _ => format!("los expertos de las {capas} primeras capas"),
    }
}

/// Las FFN que se quedan en la RAM, contadas como los expertos.
fn ffn_de_las_primeras(capas: u32) -> String {
    match capas {
        1 => "la FFN de la primera capa".to_string(),
        _ => format!("la FFN de las {capas} primeras capas"),
    }
}

/// Los tensores que mandan a la RAM los `patrones` de `tensores_en_cpu`, uno por uno.
fn tensores_por_sus_patrones(patrones: &[String]) -> String {
    format!("los tensores {}", patrones.join(", "))
}

/// Lo que se apartó de la carga normal: lo que quedó en la RAM, con los tensores como los nombre
/// `los_tensores`, y los tipos de caché propios. `None` si no se apartó nada.
fn lo_del_reparto(
    reparto: &RepartoMedido,
    los_tensores: impl Fn(&[String]) -> String,
) -> Option<String> {
    let mut en_la_ram = Vec::new();
    if reparto.expertos_en_cpu > 0 {
        en_la_ram.push(expertos_de_las_primeras(reparto.expertos_en_cpu));
    }
    if reparto.ffn_en_cpu > 0 {
        en_la_ram.push(ffn_de_las_primeras(reparto.ffn_en_cpu));
    }
    if reparto.cache_en_cpu {
        en_la_ram.push("la caché".to_string());
    }
    if !reparto.tensores_en_cpu.is_empty() {
        en_la_ram.push(los_tensores(&reparto.tensores_en_cpu));
    }
    let mut partes = Vec::new();
    if !en_la_ram.is_empty() {
        partes.push(format!("{} en la RAM", juntar_con_y(en_la_ram)));
    }
    if let Some(tipo) = &reparto.cache_k {
        partes.push(format!("la caché de claves en {tipo}"));
    }
    if let Some(tipo) = &reparto.cache_v {
        partes.push(format!("la caché de valores en {tipo}"));
    }
    (!partes.is_empty()).then(|| partes.join(", "))
}

/// El inciso con el reparto de una carga ya medida; nada si no se apartó de la normal.
pub(crate) fn inciso_del_reparto(reparto: &RepartoMedido) -> String {
    en_un_inciso(lo_del_reparto(reparto, tensores_por_sus_patrones))
}

/// El inciso de [`inciso_del_reparto`] para una línea que no puede llevar «|». Los patrones de
/// `tensores_en_cpu` son expresiones regulares y pueden traerla, así que no se copian.
pub(crate) fn inciso_del_reparto_sin_barras(reparto: &RepartoMedido) -> String {
    en_un_inciso(lo_del_reparto(reparto, |_| {
        "los tensores de tensores_en_cpu".to_string()
    }))
}

fn en_un_inciso(reparto: Option<String>) -> String {
    reparto
        .map(|reparto| format!(", con {reparto}"))
        .unwrap_or_default()
}

/// El reparto de una carga ya medida, para compararlo con el de otra.
pub(crate) fn reparto_para_comparar(reparto: &RepartoMedido) -> String {
    lo_del_reparto(reparto, tensores_por_sus_patrones)
        .unwrap_or_else(|| "nada en la RAM".to_string())
}

/// Un modelo de mezcla de expertos que cabe con parte de ellos en la RAM: qué va a la tarjeta y
/// qué a la RAM.
pub(crate) fn cabe_con_expertos_en_la_ram(
    en_tarjeta: u32,
    total: u32,
    expertos: u32,
    en_ram_mib: u64,
) -> String {
    format!(
        "cabe con la RAM: {en_tarjeta} de sus {total} capas en la tarjeta y, en la RAM, {} \
         ({en_ram_mib} MiB en total)",
        expertos_de_las_primeras(expertos)
    )
}

/// Por qué no se sabe si un modelo cabe en el tope de RAM.
pub(crate) const RAM_SIN_CALCULAR: &str =
    "no se ha podido calcular cuánto del modelo iría a la RAM";

/// Lo que se añade a una cifra de RAM si `tensores_en_cpu` tiene patrones. Son expresiones
/// regulares que evalúa llama-server, y Programator no sabe cuánto mandan a la RAM.
pub(crate) const SIN_CONTAR_LOS_PATRONES: &str =
    "sin contar lo que manden a ella los patrones de tensores_en_cpu";

/// El aviso del encaje con lo que va a la RAM (`en_ram`, en bytes), si va algo y se sabe cuánto.
pub(crate) fn con_lo_que_va_a_la_ram(
    aviso: &str,
    en_ram: Option<u64>,
    reparto: &RepartoDeMemoria,
) -> String {
    let Some(bytes) = en_ram.filter(|bytes| *bytes > 0) else {
        return aviso.to_string();
    };
    let cifra = format!("{aviso}; en la RAM, {} MiB", bytes / BYTES_POR_MIB);
    if reparto.tensores_en_cpu.is_empty() {
        cifra
    } else {
        format!("{cifra}, {SIN_CONTAR_LOS_PATRONES}")
    }
}

/// El aviso, con un tope de `vram_maxima_mib` que no se pudo aplicar por no medir la tarjeta.
pub(crate) fn aviso_tope_sin_tarjeta(aviso: &str, tope_mib: u64) -> String {
    format!(
        "{aviso}; el tope de {tope_mib} MiB de vram_maxima_mib no se ha podido aplicar porque no \
         se ha podido medir la tarjeta"
    )
}

/// El aviso, con lo que `"auto"` decidió dejar en la CPU. Sin nada que contar, el aviso tal cual.
pub(crate) fn aviso_con_en_cpu(aviso: &str, expertos: Option<u32>, ffn: Option<u32>) -> String {
    let mut partes = Vec::new();
    if let Some(n @ 1..) = expertos {
        partes.push(format!(
            "{} (expertos_en_cpu = \"auto\")",
            expertos_de_las_primeras(n)
        ));
    }
    if let Some(n @ 1..) = ffn {
        partes.push(format!(
            "la FFN de las {n} primeras capas (ffn_en_cpu = \"auto\")"
        ));
    }
    if partes.is_empty() {
        return aviso.to_string();
    }
    format!(
        "{aviso}; se dejan en la memoria del equipo {}",
        partes.join(" y ")
    )
}

/// Lo que se dice de las capas fijadas en `capas_gpu`, que son las que se piden.
fn las_fijadas(fijadas: u32) -> String {
    format!("se piden {fijadas} capas, las que fija capas_gpu en la configuración")
}

/// El aviso del cálculo, con las capas fijadas en `capas_gpu` que de verdad se piden.
pub(crate) fn aviso_con_las_fijadas(aviso: &str, fijadas: u32) -> String {
    format!("{aviso}; {}", las_fijadas(fijadas))
}

/// No se pudo calcular el encaje, y se piden las capas fijadas en `capas_gpu`.
pub(crate) fn fijadas_sin_calculo(motivo: &str, fijadas: u32) -> String {
    format!(
        "no se ha podido calcular el encaje ({motivo}); {}",
        las_fijadas(fijadas)
    )
}

/// El aviso, con las capas fijadas en `capas_gpu` bajadas para caber en el tope.
pub(crate) fn aviso_capas_bajadas(aviso: &str, tope_mib: u64, fijadas: u32, caben: u32) -> String {
    format!(
        "{aviso}; las {fijadas} capas de capas_gpu no caben en el tope de {tope_mib} MiB de \
         vram_maxima_mib, así que se piden {caben} capas"
    )
}

/// Las capas fijadas no caben en el tope ni contando solo los pesos de una arquitectura cuya
/// memoria no se calcula: se piden las que caben por los pesos, que son las más que pueden caber.
pub(crate) fn aviso_capas_bajadas_por_los_pesos(
    aviso: &str,
    tope_mib: u64,
    fijadas: u32,
    caben: u32,
) -> String {
    format!(
        "{aviso}; las {fijadas} capas de capas_gpu no caben en el tope de {tope_mib} MiB de \
         vram_maxima_mib ni contando solo sus pesos, así que se piden {caben} capas, las más que \
         pueden caber (la caché va aparte)"
    )
}

/// Qué contarle al usuario. Un texto por cada desenlace del encaje, con las cifras en GiB para que
/// se puedan comparar de un vistazo con lo que dice el administrador de tareas. `coste` trae lo que
/// pedía la decisión tomada —`None` en `NoCalculable`, que no llegó a calcular nada—: es el número
/// con el que el usuario decidiría si tocar `margen_vram_mib`, y sin él el aviso solo diría cuánto
/// había libre, nunca cuánto se pidió.
pub(crate) fn redactar_aviso(encaje: &Encaje, coste: Option<u64>, gpu: Option<&Gpu>) -> String {
    redactar_aviso_en(encaje, coste, &en_la_memoria_libre(gpu))
}

/// La tarjeta con la memoria libre de ahora, que es con la que se ha calculado.
fn en_la_memoria_libre(gpu: Option<&Gpu>) -> String {
    match gpu {
        Some(g) => format!("{} ({} libres)", g.nombre, en_gib(g.vram_libre)),
        None => "sin GPU medible".to_string(),
    }
}

/// La tarjeta con el tope de `vram_maxima_mib`, si se ha calculado con él y no con la memoria
/// libre. Un tope mayor que la tarjeta no la agranda: cuenta la tarjeta entera.
pub(crate) fn en_el_tope_de_vram(gpu: &Gpu, tope_mib: u64) -> String {
    if tope_mib.saturating_mul(BYTES_POR_MIB) > gpu.vram_total {
        format!("{} ({} en total)", gpu.nombre, en_gib(gpu.vram_total))
    } else {
        format!(
            "{} (con el tope de {tope_mib} MiB de vram_maxima_mib)",
            gpu.nombre
        )
    }
}

/// [`redactar_aviso`] nombrando la tarjeta y la memoria con que se ha calculado (`donde`).
pub(crate) fn redactar_aviso_en(encaje: &Encaje, coste: Option<u64>, donde: &str) -> String {
    // Solo los tres desenlaces que sí calcularon algo tienen un coste que contar; `NoCalculable`
    // no pasa por aquí porque su rama de `match` no lo consulta.
    let pide = coste.map(en_gib).unwrap_or_default();
    match encaje {
        // No dice «el modelo entero cabe»: con `ffn_en_cpu` o `expertos_en_cpu`, todas las capas
        // van a la GPU, pero parte de cada una se queda en la memoria del equipo, y lo añade
        // `aviso_con_en_cpu`.
        Encaje::Completo { total } => {
            format!("sus {total} capas caben en {donde}: piden {pide} y van a la GPU")
        }
        // Un parcial deja siempre alguna capa fuera (`0 < en_gpu < total`): solo lo construye el
        // reparto del encaje, que con todas las capas dentro da `Completo`.
        Encaje::Parcial { en_gpu, total } => {
            let fuera = total.saturating_sub(*en_gpu);
            // Concordancia: con una sola capa fuera saldría «las 1 restantes irán», que es lo que
            // pasa al bajar el contexto a 16k. Un informe que se lee en cada arranque no puede
            // estar mal escrito.
            let cola = if fuera == 1 {
                "la restante irá por CPU".to_string()
            } else {
                format!("las {fuera} restantes irán por CPU")
            };
            format!(
                "en {donde} caben {en_gpu} de {total} capas (piden {pide}); {cola} y el ciclo \
                 será más lento"
            )
        }
        Encaje::NadaEnGpu => format!(
            "ni la primera capa cabe en {donde}: pide {pide} y el modelo irá entero por CPU"
        ),
        Encaje::SinCalcularLaMemoria {
            arquitectura,
            por_los_pesos,
        } => memoria_sin_calcular_con_los_pesos(arquitectura, *por_los_pesos, donde),
        Encaje::NoCalculable { motivo } => format!(
            "no se ha podido calcular el encaje ({motivo}), así que se piden \
             {CAPAS_SI_NO_SE_SABE} capas como hasta ahora"
        ),
    }
}

/// El aviso de un modelo cuya memoria no se calcula: lo único que se sabe, cuántas capas caben
/// contando solo los pesos, que son las más que pueden caber.
fn memoria_sin_calcular_con_los_pesos(
    arquitectura: &str,
    por_los_pesos: CapasPorLosPesos,
    donde: &str,
) -> String {
    let CapasPorLosPesos { en_gpu, total } = por_los_pesos;
    let cuantas = if en_gpu >= total {
        format!("caben sus {total} capas en {donde}")
    } else {
        format!("caben como mucho {en_gpu} de sus {total} capas en {donde}")
    };
    format!(
        "{}; contando solo los pesos, {cuantas}",
        memoria_sin_calcular(arquitectura)
    )
}

/// El aviso, con las capas que ajusta `llama-server` (`CapasPedidas::AjustaElMotor`) y lo que deja
/// libre en la tarjeta.
pub(crate) fn aviso_con_el_ajuste_del_motor(aviso: &str, margen_mib: u64) -> String {
    format!(
        "{aviso}; con capas_gpu = \"auto\", las capas las ajusta llama-server al cargar el \
         modelo, midiendo la memoria con el propio llama.cpp y dejando libres {margen_mib} MiB de \
         la tarjeta"
    )
}

/// Por qué no se trabaja con un modelo cuya memoria no se calcula y del que algo va a la CPU, con
/// `capas_gpu = "auto"`. Va sin punto final: se escribe dentro de otra frase.
pub(crate) fn necesita_capas_fijas(arquitectura: &str) -> String {
    format!(
        "{}, y con lo que [motor] deja en la CPU (expertos_en_cpu, ffn_en_cpu o \
         tensores_en_cpu) llama-server no puede ajustar las capas por su cuenta: escribe en \
         capas_gpu cuántas capas subir a la tarjeta",
        memoria_sin_calcular(arquitectura)
    )
}

/// `encaje_historico` la toma de aquí: el historial habla de VRAM con la misma cifra que el aviso
/// de arranque.
pub(crate) use crate::unidades::en_gib;

/// Por qué falla un encargo cuyo motor se cerró solo.
pub fn mensaje_motor_terminado(modelo: Option<&Path>) -> String {
    let modelo = modelo.map(|m| m.display().to_string()).unwrap_or_default();
    format!(
        "el motor local se cerró solo con el modelo «{modelo}» (su registro, en la ventana de \
         Programator, dice por qué)"
    )
}

/// Por qué falla un encargo cuyo motor se cayó de golpe: puede no haber escrito nada, así que no
/// basta con remitir a su registro.
pub(crate) fn mensaje_motor_caido(modelo: Option<&Path>) -> String {
    let modelo = modelo.map(|m| m.display().to_string()).unwrap_or_default();
    format!(
        "el motor local se cayó de golpe con el modelo «{modelo}». Mira su registro en la ventana \
         de Programator; si no dice por qué, puede que le falte memoria, que el fichero del \
         modelo esté cortado o que el motor esté dañado o incompleto. Si es el modelo, vuelve a \
         copiarlo o a descargarlo. Si es el motor, {}",
        como_reponer_el_motor()
    )
}

/// Por qué el motor no carga un modelo más nuevo que él: qué no reconoce, de qué compilación es
/// el motor si se sabe, y qué compilación comprobada con Programator lo reconoce, si alguna.
pub fn modelo_mas_nuevo_que_el_motor(
    motor: Option<NumeroDeCompilacion>,
    falta: &ModeloMasNuevo,
    reconoce: Option<NumeroDeCompilacion>,
) -> String {
    let de_que = motor.map(|b| format!(" ({b})")).unwrap_or_default();
    let (que, pronombre) = match falta.que {
        Desconocido::Arquitectura => ("su arquitectura", "la"),
        Desconocido::PreTokenizador => ("su pre-tokenizador", "lo"),
    };
    let nombre = &falta.nombre;
    let quien = match reconoce {
        Some(b) => format!(
            "la {b}, comprobada con Programator, {pronombre} reconoce: pon el motor al día con \
             ella"
        ),
        None => {
            format!("ninguna compilación comprobada con Programator {pronombre} reconoce todavía")
        }
    };
    format!(
        "este modelo es más nuevo que tu motor{de_que}: necesita una compilación que reconozca \
         {que} «{nombre}»; {quien}"
    )
}

/// Un aviso de los módulos del motor, que va en minúscula para poder ir dentro de otra frase,
/// puesto como los demás avisos del arranque: con su icono y empezando en mayúscula.
pub fn como_aviso_del_arranque(texto: &str) -> String {
    let mut letras = texto.chars();
    let primera: String = letras
        .next()
        .map(|letra| letra.to_uppercase().collect())
        .unwrap_or_default();
    format!("⚠️ {primera}{}", letras.as_str())
}

/// El aviso del arranque cuando el ciclo no atenderá ningún encargo con el modelo de la
/// configuración, con el motivo que daría el ciclo.
pub(crate) fn el_ciclo_no_atendera(motivo: &str) -> String {
    let punto = if motivo.ends_with('.') { "" } else { "." };
    format!(
        "⛔ Con el modelo de la configuración, el ciclo no atenderá ningún encargo: {motivo}{punto}"
    )
}

/// La línea «Encaje:» de un modelo que el ciclo no cargará: el cálculo, sin prometer capas.
pub(crate) fn encaje_que_el_ciclo_no_carga(aviso: &str) -> String {
    format!("{aviso}; el ciclo no cargará este modelo (el aviso ⛔ dice por qué)")
}

/// El error cuando en el puerto hay un `llama-server` que no acepta la clave de Programator.
pub fn mensaje_puerto_con_otra_clave(puerto: u16) -> String {
    format!(
        "en el puerto {puerto} hay un llama-server que no acepta la clave de Programator: es de \
         otro programa o se perdió su clave; ciérralo o cambia [motor] puerto"
    )
}

/// En el puerto del motor contesta algo que no es de tu usuario: no se le manda la clave.
pub fn mensaje_puerto_de_otro_usuario(puerto: u16) -> String {
    format!(
        "en el puerto {puerto} contesta un servidor que no es de tu usuario, o del que no se pudo \
         saber de quién es: Programator no le manda su clave ni le pasa los encargos, porque \
         podría ser de otra persona del equipo que se hace pasar por llama-server. Ciérralo, \
         lánzalo con tu usuario o cambia [motor] puerto"
    )
}

/// El error cuando no hay motor y no se sabe arrancar uno.
pub fn mensaje_sin_motor_que_arrancar() -> String {
    "no hay ningún motor escuchando en el puerto configurado, y la configuración no trae \
     «motor.binario»/«motor.modelo» con los que arrancar uno propio"
        .to_string()
}

/// Redacta el aviso emitido por terminal al arrancar el motor con el encaje de capas resuelto.
pub fn mensaje_arranque_motor(aviso_encaje: &str) -> String {
    format!("Arrancando el motor — encaje: {aviso_encaje}")
}

/// Lo que se dice al soltar el modelo.
pub fn mensaje_modelo_soltado(modelo: &str, minutos_sin_encargos: u64) -> String {
    format!(
        "Se suelta el modelo «{modelo}» tras {minutos_sin_encargos} minutos sin encargos: la \
         tarjeta queda libre. El próximo encargo lo volverá a cargar."
    )
}

/// La respuesta del motor no trae la elección que se esperaba.
pub(crate) fn respuesta_sin_choices(json: &serde_json::Value) -> String {
    format!("la respuesta no trae «choices»: {json}")
}

/// Los argumentos de una llamada a herramienta no son JSON; se muestran recortados.
pub(crate) fn argumentos_ininterpretables(nombre: &str, truncado: &str) -> String {
    format!("no se pudieron interpretar los argumentos de la llamada a «{nombre}»: {truncado}")
}

/// El cuerpo de la respuesta del motor no se deja leer como JSON.
pub(crate) fn respuesta_ilegible(causa: &dyn std::fmt::Display) -> String {
    format!("respuesta ilegible: {causa}")
}

/// Una respuesta del motor que no trae el campo que se esperaba de esa ruta.
pub(crate) fn respuesta_sin_campo(ruta: &str, campo: &str) -> String {
    format!("la respuesta de «{ruta}» no trae «{campo}»")
}

/// El motor cerró la respuesta en streaming sin decir por qué terminaba.
pub(crate) fn flujo_sin_terminar() -> String {
    "el motor cerró la respuesta antes de terminarla".to_string()
}

/// El hilo que leía la respuesta se perdió sin avisar.
pub(crate) fn lector_perdido() -> String {
    "se perdió la lectura de la respuesta del motor".to_string()
}

/// Pasó `[motor] tiempo_lectura_segundos` sin que el motor mandara nada.
pub(crate) fn silencio_del_motor(segundos: u64) -> String {
    format!(
        "el motor estuvo {segundos} s sin mandar nada («[motor] tiempo_lectura_segundos»); se \
         cortó la petición"
    )
}

/// La respuesta no terminó en `[motor] tiempo_total_respuesta_segundos`.
pub(crate) fn respuesta_sin_terminar_a_tiempo(segundos: u64) -> String {
    format!(
        "la respuesta del motor no terminó en {segundos} s («[motor] \
         tiempo_total_respuesta_segundos»); se cortó la petición"
    )
}

/// No se pudo instalar el manejador de Ctrl+C que apaga el motor al salir.
pub(crate) fn manejador_de_ctrl_c_sin_instalar(causa: &dyn std::fmt::Display) -> String {
    format!("no se pudo instalar el manejador de Ctrl+C y de las señales de terminar: {causa}")
}

/// Lo que se escribe en la tabla de la comprobación de un punto que pasó.
pub(crate) const ESTADO_BIEN: &str = "bien";

/// Lo que se escribe de un punto al que no se llegó porque falló uno anterior.
pub(crate) const ESTADO_SIN_MIRAR: &str = "sin mirar";

/// Qué mira cada punto de la comprobación del motor, como se lee en su tabla.
pub(crate) fn nombre_del_punto(punto: Punto) -> &'static str {
    match punto {
        Punto::Opciones => "acepta las opciones",
        Punto::Salud => "queda listo",
        Punto::Tokenizacion => "cuenta tokens",
        Punto::Ventana => "reparte la ventana",
        Punto::Chat => "responde con herramientas",
        Punto::Desbordamiento => "rechaza lo que no cabe",
        Punto::Registro => "líneas del registro",
    }
}

/// La tabla de la comprobación del motor: una línea por punto, con «bien», la causa del fallo o
/// del aviso, o «sin mirar». Solo nombres fijos: nada de lo que escribe el motor.
pub(crate) fn tabla_de_la_comprobacion(puntos: &[(Punto, Estado)]) -> String {
    let ancho = Punto::TODOS
        .iter()
        .map(|punto| nombre_del_punto(*punto).chars().count())
        .max()
        .unwrap_or(0);
    puntos
        .iter()
        .map(|(punto, estado)| {
            let estado = match estado {
                Estado::Bien => ESTADO_BIEN.to_string(),
                Estado::Falla(causa) => format!("falla: {}", causa.nombre()),
                Estado::Aviso(causa) => format!("aviso: {}", causa.nombre()),
                Estado::SinMirar => ESTADO_SIN_MIRAR.to_string(),
            };
            format!("{:<ancho$}  {estado}\n", nombre_del_punto(*punto))
        })
        .collect()
}

/// La línea que ofrece el aviso al autor cuando el motor falla en este equipo.
pub fn enlace_del_aviso_al_autor(direccion: &str) -> String {
    format!(
        "📨 Si quieres contárselo al autor, este enlace abre en GitHub un aviso ya escrito, solo \
         con datos técnicos (versiones, sistema, tarjeta y la causa). Léelo antes de enviarlo: \
         Programator no envía nada. {direccion}"
    )
}

/// La comprobación no pudo ni empezar: falta el binario, el modelo o la configuración.
pub fn comprobacion_sin_empezar(fallo: &dyn std::fmt::Display) -> String {
    format!("no se ha podido comprobar el motor: {fallo}")
}

/// `--listas-del-motor` no pudo sacar las listas de las fuentes de llama.cpp.
pub fn listas_sin_sacar(fallo: &dyn std::fmt::Display) -> String {
    format!("no se han podido sacar las listas del motor de sus fuentes: {fallo}")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_motivos_sin_encaje_nombran_lo_que_falta() {
        assert_eq!(
            falta_en_la_cabecera("embedding_length"),
            "a la cabecera del GGUF le falta «embedding_length»"
        );
        assert_eq!(
            cache_desconocida("q9_0"),
            "«q9_0» no es un tipo de caché que llama-server admita"
        );
        assert!(cabezas_kv_sin_la_capa(7).contains("no llega a la capa 7"));
        assert_eq!(aviso_con_en_cpu("cabe", None, Some(0)), "cabe");
        assert_eq!(
            aviso_con_en_cpu("cabe", Some(2), Some(5)),
            "cabe; se dejan en la memoria del equipo los expertos de las 2 primeras capas \
             (expertos_en_cpu = \"auto\") y la FFN de las 5 primeras capas (ffn_en_cpu = \"auto\")"
        );
        assert!(capas_increibles(5_000_000_000).contains("5000000000 capas"));
    }

    /// Lo que va a la RAM se dice si va algo, y con patrones en `tensores_en_cpu`, que no se
    /// cuentan.
    #[test]
    fn el_aviso_dice_lo_que_va_a_la_ram_y_lo_que_no_se_cuenta() {
        let sin_patrones = RepartoDeMemoria::default();
        let aviso =
            |en_ram, reparto: &RepartoDeMemoria| con_lo_que_va_a_la_ram("cabe", en_ram, reparto);
        assert_eq!(aviso(None, &sin_patrones), "cabe");
        assert_eq!(aviso(Some(0), &sin_patrones), "cabe");
        let tres = Some(3 * BYTES_POR_MIB);
        assert_eq!(aviso(tres, &sin_patrones), "cabe; en la RAM, 3 MiB");
        let con_patrones = RepartoDeMemoria {
            tensores_en_cpu: vec!["attn_q".into()],
            ..Default::default()
        };
        assert_eq!(
            aviso(tres, &con_patrones),
            "cabe; en la RAM, 3 MiB, sin contar lo que manden a ella los patrones de \
             tensores_en_cpu"
        );
    }

    /// El aviso del modelo más nuevo dice qué no reconoce el motor, de qué compilación es y qué
    /// compilación comprobada lo reconoce, o que ninguna.
    #[test]
    fn el_modelo_mas_nuevo_dice_que_falta_y_que_compilacion_lo_reconoce() {
        let b = |t| NumeroDeCompilacion::desde_texto(t);
        let pre = ModeloMasNuevo {
            que: Desconocido::PreTokenizador,
            nombre: "qwen4".into(),
        };
        let arquitectura = ModeloMasNuevo {
            que: Desconocido::Arquitectura,
            nombre: "qwen5".into(),
        };
        assert_eq!(
            modelo_mas_nuevo_que_el_motor(b("b10993"), &pre, b("b12977")),
            "este modelo es más nuevo que tu motor (b10993): necesita una compilación que \
             reconozca su pre-tokenizador «qwen4»; la b12977, comprobada con Programator, lo \
             reconoce: pon el motor al día con ella"
        );
        assert_eq!(
            modelo_mas_nuevo_que_el_motor(None, &arquitectura, None),
            "este modelo es más nuevo que tu motor: necesita una compilación que reconozca su \
             arquitectura «qwen5»; ninguna compilación comprobada con Programator la reconoce \
             todavía"
        );
    }

    /// Con una sola capa fuera, el aviso concuerda en singular; con varias, dice cuántas.
    #[test]
    fn el_aviso_parcial_cuenta_las_capas_que_quedan_fuera() {
        let una = redactar_aviso(
            &Encaje::Parcial {
                en_gpu: 39,
                total: 40,
            },
            Some(1 << 30),
            None,
        );
        assert!(una.contains("la restante irá por CPU"), "{una}");
        let varias = redactar_aviso(
            &Encaje::Parcial {
                en_gpu: 30,
                total: 40,
            },
            Some(1 << 30),
            None,
        );
        assert!(varias.contains("las 10 restantes irán por CPU"), "{varias}");
    }

    /// Con la FFN de parte de las capas en la memoria del equipo, el aviso no dice que el modelo
    /// cabe entero en la tarjeta (prueba Q de la 1.2.0, con Devstral en una de 8 GB).
    #[test]
    fn con_la_ffn_en_el_equipo_el_aviso_no_dice_que_cabe_entero() {
        let completo = redactar_aviso(&Encaje::Completo { total: 40 }, Some(1 << 30), None);
        let aviso = aviso_con_en_cpu(&completo, None, Some(34));

        assert!(!aviso.contains("entero"), "{aviso}");
        assert!(aviso.starts_with("sus 40 capas caben en "), "{aviso}");
        assert!(aviso.contains("la FFN de las 34 primeras capas"), "{aviso}");
    }

    #[test]
    fn con_una_sola_capa_fuera_el_aviso_esta_bien_escrito() {
        // «las 1 restantes irán por CPU» es lo que se imprimió de verdad el 22/09/2026 al bajar el
        // contexto a 16k y pasar de 35 capas a 39. El informe de arranque lo lee una persona en
        // cada arranque.
        let aviso = redactar_aviso(
            &Encaje::Parcial {
                en_gpu: 39,
                total: 40,
            },
            Some(1_000),
            None,
        );

        assert!(
            !aviso.contains("las 1 restantes"),
            "concordancia rota: {aviso}"
        );
        assert!(aviso.contains("la restante irá por CPU"), "{aviso}");
    }
}
