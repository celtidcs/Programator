//! Todo lo que la revisión de modelos dice por pantalla o deja escrito para el usuario.

use crate::concordancia::lista_entre_comillas;
use std::path::Path;

use super::ausentes::Util;
use super::buscar::{BusquedaHecha, CARPETA_DE_RESPUESTAS, NOMBRE_DEL_INFORME};
use super::candidatos::MotivoDeDescarte;
use super::config::MODELOS_POR_PROCEDENCIA_MAXIMO;
use super::descarga::{Aviso, Descargado, SUFIJO_PARCIAL};
use super::donde::Donde;
use super::dudas::PorQue;
use super::eleccion::{Eleccion, Motivo};
use super::encargo::{CandidatoPedido, DeDondeSalen};
use super::lista::NOMBRE_DE_LA_LISTA;
use super::probados::NOMBRE_DE_LO_PROBADO;
use super::proponer::PropuestaHecha;
use super::propuesta::{Categoria, Excluida, ParaRetirar};
use super::que_medir::{ComoSeMide, PorMedir};
use super::redaccion::NOMBRE_DE_LAS_RETIRADAS;
use super::reponer::{AvisoDeReposicion, MotivoSinReponer, Reposicion};
use super::retirada::Retirada;
use super::suplente::Respaldo;
use super::tabla::redaccion::dia_y_hora;
use super::tabla::{DeDonde, TablaHecha, NOMBRE_DE_LA_TABLA};
use super::traer::PorQueSeQueda;
use super::DECIMALES_DE_LA_NOTA;
use crate::argumentos::{
    OPCION_BANCO, OPCION_BANCO_COMPROBAR, OPCION_DIAGNOSTICO, OPCION_MODELO, OPCION_MODELOS,
    OPCION_REGISTRO_ANOTAR, OPCION_RETIRAR_MODELO, OPCION_REVISION_BUSCAR,
};
use crate::arranque::disponibles::{AvisoEnElCanal, PEDIDO_DE_BUSQUEDA};
use crate::banco::resultados::{decimal, nombre_de_familia};
use crate::concordancia::{cantidad, juntar_con_y, segun};
use crate::config::{Config, NOMBRE_DEL_FICHERO_DE_CONFIGURACION};
use crate::error::Error;
use crate::ficheros::nombre_de;
use crate::informe::en_gib;
use crate::motor::fichero_de_modelo::con_extension;
use crate::plataforma::NOMBRE_DEL_EJECUTABLE;
use crate::registro::mensajes::como_se_vuelve_a_medir;
use crate::registro::modelo::CodigoPuntuadoCon;

/// Para decir en minutos lo que Hugging Face da en segundos.
const SEGUNDOS_POR_MINUTO: u64 = 60;
/// Cuántos ficheros de un modelo se nombran uno a uno al retirarlo; los demás se cuentan. Un modelo
/// puede tener cientos de partes, y más de una decena no la va a leer nadie.
const FICHEROS_QUE_SE_NOMBRAN: usize = 10;

/// Lo que la tabla guardada dice de este equipo, para el recordatorio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaGuardada {
    pub hecha_el: String,
    pub caben_enteros: usize,
}

/// El asunto de la línea `Para` del recordatorio.
pub fn asunto_del_recordatorio() -> &'static str {
    "recordatorio de la tabla de modelos"
}

/// Lo que dice el recordatorio, en la terminal y en el canal. `agente` es el nombre con que se
/// escribe a Programator en el canal.
///
/// No escribe «Para Programator:» delante de las formas: el canal pone en minúscula todo «Para» de
/// lo que publica Programator, y quien copiara `para Programator: modelos:` no lo despertaría
/// (visto en la prueba de uso real de la 1.4.0). Como en `linea_de_confirmacion`.
pub fn cuerpo_del_recordatorio(agente: &str, guardada: Option<&LaGuardada>) -> String {
    let lo_que_cabe = guardada.map_or(String::new(), |guardada| {
        format!(
            " Según la tabla guardada del {}, {} en la tarjeta de este equipo.",
            dia_y_hora(&guardada.hecha_el),
            cantidad(
                guardada.caben_enteros,
                "fichero cabe entero",
                "ficheros caben enteros"
            )
        )
    });
    format!(
        "🔔 Recordatorio: se puede pedir la tabla de modelos para este equipo, con \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_MODELOS}» o con un encargo para {agente} en el canal cuya \
         primera línea sea `modelos:`. Dice qué modelos de Hugging Face admiten herramientas, si caben, su licencia y lo \
         que el banco midió de cada uno.{lo_que_cabe} Probar uno lo pide quien esté en \
         `[revision] identidades_que_ordenan`, con un encargo cuya primera línea sea \
         `modelos: probar <repositorio> <fichero>`. El aviso se repite cada `[revision] recordar_la_tabla` \
         («semana», «mes» o «nunca»)."
    )
}

/// El recordatorio en la terminal: lo mismo que en el canal y, después, si se dejó allí.
pub fn recordatorio_en_la_terminal(cuerpo: &str, canal: &AvisoEnElCanal) -> String {
    format!("{cuerpo}\n\n{}", recordatorio_en_el_canal(canal))
}

fn recordatorio_en_el_canal(canal: &AvisoEnElCanal) -> String {
    match canal {
        AvisoEnElCanal::Publicado => {
            "Se ha dejado el mismo aviso en el canal a quien puede ordenar revisiones.".to_string()
        }
        AvisoEnElCanal::NoPublicado(fallo) => {
            format!("No se pudo dejar el aviso en el canal: {fallo}.")
        }
        AvisoEnElCanal::SinIdentidades => "No se ha avisado en el canal a nadie: para que lo \
             reciba un agente, añade su identidad («Claude 1», como en la cabecera de su buzón) a \
             `[revision] identidades_que_ordenan`."
            .to_string(),
    }
}

/// No se pudo guardar cuándo se recordó la tabla: se volverá a recordar al arrancar otra vez.
pub fn recordatorio_sin_guardar(fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo guardar cuándo se recordó la tabla de modelos, así que se volverá a \
         recordar al arrancar otra vez: {fallo}"
    )
}

/// Por qué la tabla no marca ninguno: no se ha medido ninguno de ella, o el que se elegiría con
/// lo medido no está en ella (en las pruebas manuales: con uno medido, decía que no había ninguno).
pub fn sin_elegido_en_la_tabla(medidos: usize) -> String {
    const NINGUNO_MEDIDO: &str =
        "Ninguno marcado: el banco no ha medido en esta tarjeta ninguno de la tabla.";
    let cuantos = match medidos {
        0 => return NINGUNO_MEDIDO.to_string(),
        1 => "uno".to_string(),
        n => n.to_string(),
    };
    format!(
        "Ninguno marcado: el banco ha medido en esta tarjeta {cuantos} de la tabla, pero el que se \
         elegiría con lo medido no está en ella."
    )
}

/// Lo que dejó pedir la tabla de modelos, para la terminal y para el canal.
pub fn tabla_hecha(hecha: &TablaHecha) -> String {
    let resumen = &hecha.resumen;
    let dia = dia_y_hora(&hecha.hecha_el);
    let de_donde = match &hecha.de_donde {
        DeDonde::Nueva => "pedida ahora a Hugging Face".to_string(),
        DeDonde::Guardada => format!("la guardada del {dia}"),
        DeDonde::AnteriorPorFallo(causa) => {
            format!("la guardada del {dia}, porque no se ha podido pedir de nuevo: {causa}")
        }
    };
    let elegido = match &resumen.elegido {
        Some((repositorio, fichero)) => format!("El que elegiría: «{fichero}», de {repositorio}."),
        None => sin_elegido_en_la_tabla(resumen.medidos),
    };
    let incompleta = if hecha.sin_pedir.is_empty() {
        String::new()
    } else {
        format!(
            " Está incompleta: faltan {}, porque se gastó la cuota de Hugging Face; pídela otra \
             vez dentro de unos minutos.",
            juntar_con_y(hecha.sin_pedir.clone())
        )
    };
    format!(
        "📋 Tabla de modelos ({de_donde}): {} en {}; {} en la tarjeta y {} con parte en la \
         RAM. {elegido}{incompleta}\nEstá en «{}».",
        cantidad(resumen.filas, "fichero", "ficheros"),
        cantidad(resumen.repositorios, "repositorio", "repositorios"),
        cantidad(resumen.enteros, "cabe entero", "caben enteros"),
        resumen.con_ram,
        hecha.ruta.display()
    )
}

/// Una lista de `[revision]` que está vacía, y qué pasaría con ella así.
pub fn lista_vacia(clave: &str, consecuencia: &str) -> String {
    format!("«[revision] {clave}» está vacía: {consecuencia}")
}

/// Una clave de `[revision]` que vale 0, y qué pasaría con ella así.
pub fn clave_a_cero(clave: &str, consecuencia: &str) -> String {
    format!("«[revision] {clave}» es 0: {consecuencia}")
}

/// `modelos_por_procedencia` por encima de lo que la API da en una página.
pub fn demasiados_por_procedencia(pedidos: u32) -> String {
    format!(
        "«[revision] modelos_por_procedencia» es {pedidos}: como mucho, \
         {MODELOS_POR_PROCEDENCIA_MAXIMO}"
    )
}

/// Una licencia escrita en dos listas de `[revision]`.
pub fn licencia_en_dos_listas(licencia: &str, una: &str, otra: &str) -> String {
    format!(
        "la licencia «{licencia}» está a la vez en «[revision] {una}» y en «[revision] {otra}»: \
         déjala en una sola"
    )
}

/// La consulta de búsqueda al catálogo, tal como se nombra en su fallo.
pub fn la_tabla_de_modelos() -> String {
    "la consulta de la tabla de modelos".to_string()
}

/// Sin la VRAM no se puede descartar nada con criterio.
pub fn sin_tarjeta() -> String {
    format!(
        "no se encontró la tarjeta gráfica, y sin saber su memoria no se puede decir qué modelos \
         caben. Comprueba que el controlador está instalado con «{NOMBRE_DEL_EJECUTABLE} \
         {OPCION_DIAGNOSTICO}»"
    )
}

/// Las cifras del registro son de una tarjeta: sin saber cuál es esta, no se sabe cuáles valen.
pub fn sin_tarjeta_para_proponer() -> String {
    format!(
        "no se encontró la tarjeta gráfica, y las cifras del registro valen solo para la tarjeta \
         en que se midieron. Comprueba que el controlador está instalado con \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_DIAGNOSTICO}»"
    )
}

/// Lo que dejó `--revision-proponer`, y lo que toca después.
pub fn propuesta_hecha(hecha: &PropuestaHecha) -> String {
    let anterior = hecha.anterior.as_deref().map_or(String::new(), |nombre| {
        format!("\nLa propuesta anterior de este mes se ha guardado como «{nombre}».")
    });
    format!(
        "✅ Propuesta hecha: se quedan {}, se propone retirar {} y hay {} sin medir.\n\
         Está en «{}». La propuesta no retira nada: lo retira «{OPCION_RETIRAR_MODELO}» o, en la \
         revisión \
         por el canal, «revisión: cerrar».{anterior}",
        hecha.se_quedan,
        hecha.para_retirar,
        hecha.sin_medir,
        hecha.ruta.display(),
    )
}

/// Lo que dejó `--revision-buscar`, y lo que toca después.
pub fn busqueda_hecha(hecha: &BusquedaHecha) -> String {
    let anterior = hecha.anterior.as_deref().map_or(String::new(), |nombre| {
        format!("\nLa búsqueda anterior de este mes se ha guardado como «{nombre}».")
    });
    format!(
        "{}✅ Búsqueda hecha: {} candidatos, {} ya descargados sin medir y {} descartados.\n\
         {}\n\
         Está todo en «{}»: «{NOMBRE_DEL_INFORME}» para leerlo, «{NOMBRE_DE_LA_LISTA}» para \
         descargar y «{CARPETA_DE_RESPUESTAS}/» con lo que contestó Hugging Face.{anterior}",
        lo_que_faltaba(&hecha.reposicion),
        hecha.candidatos,
        hecha.ya_descargados,
        hecha.descartados,
        de_que_tabla(&hecha.tabla, &hecha.tabla_hecha_el, &hecha.sin_pedir),
        hecha.carpeta.display(),
    )
}

/// De qué tabla de modelos salen los candidatos: su fecha, si se quedó la guardada por un fallo,
/// y si está incompleta. Lo dicen la terminal, el canal y `candidatos.md`.
pub fn de_que_tabla(de_donde: &DeDonde, hecha_el: &str, sin_pedir: &[String]) -> String {
    let dia = dia_y_hora(hecha_el);
    let mut texto = match de_donde {
        DeDonde::Nueva => format!("Los candidatos salen de la tabla de modelos pedida ahora ({dia})."),
        DeDonde::Guardada => format!("Los candidatos salen de la tabla de modelos guardada del {dia}."),
        DeDonde::AnteriorPorFallo(causa) => format!(
            "Los candidatos salen de la tabla de modelos guardada del {dia}, porque no se ha podido \
             pedir de nuevo: {causa}."
        ),
    };
    if !sin_pedir.is_empty() {
        texto += &format!(
            " Está incompleta: faltan {}, porque se gastó la cuota de Hugging Face.",
            juntar_con_y(sin_pedir.to_vec())
        );
    }
    texto
}

/// Una frase con las cuentas de la reposición, para la terminal. Sin ausentes, nada.
fn lo_que_faltaba(reposicion: &Reposicion) -> String {
    if !reposicion.hubo_ausentes() {
        return String::new();
    }
    format!(
        "📦 De los modelos del registro que faltaban en «modelos»: {} repuestos, {} sin poder \
         reponer, {} fuera del registro y {} sin decidir. «{NOMBRE_DEL_INFORME}» dice cuáles y \
         por qué.\n",
        reposicion.repuestos.len(),
        reposicion.sin_reponer.len(),
        reposicion.fuera_del_registro.len(),
        reposicion.sin_decidir.len()
    )
}

/// Por qué no se pudo hacer una orden de la revisión. No dice que no se tocó nada: la búsqueda
/// repone y retira antes de buscar, el cierre retira y anota, y una descarga deja su `.parcial`,
/// así que un fallo puede llegar con parte del trabajo hecho. Lo que es cierto siempre es que no
/// se deshace.
pub fn fallo(fallo: &Error) -> String {
    format!(
        "🔴 {fallo}.\nLo hecho antes del fallo no se deshace: los modelos que ya se habían bajado \
         o repuesto siguen en la carpeta de modelos, lo anotado en el registro sigue anotado y \
         una descarga a medias queda como «{SUFIJO_PARCIAL}» para reanudarla. Si es la red, vuelve \
         a intentarlo; si es la configuración, revisa la sección [revision] de \
         «{NOMBRE_DEL_FICHERO_DE_CONFIGURACION}»."
    )
}

/// Una cifra de bytes para leerla, con los bytes exactos al lado.
fn bytes(cuantos: u64) -> String {
    format!("{} ({cuantos} bytes)", en_gib(cuantos))
}

/// Lo que va pasando en una descarga.
pub fn aviso_de_descarga(aviso: &Aviso) -> String {
    match aviso {
        Aviso::Reanuda { desde } => {
            format!(
                "↪️ Ya había {} bajados: se sigue desde ahí.",
                en_gib(*desde)
            )
        }
        Aviso::EmpiezaDeCero { tenia } => format!(
            "⚠️ Ya había {} bajados, pero el servidor no deja seguir desde ahí: se empieza de \
             cero.",
            en_gib(*tenia)
        ),
        Aviso::Avance { llevados, total } => {
            format!("⬇️ {} de {}", en_gib(*llevados), en_gib(*total))
        }
        Aviso::CompruebaLaHuella => "🔎 Fichero entero. Comprobando la huella SHA-256…".into(),
        Aviso::Parte { nombre, puesto, de } => format!("📦 Parte {puesto} de {de}: «{nombre}»."),
        Aviso::MiraLoQueHay { fichero } => format!(
            "🔎 Ya hay un «{}» del mismo tamaño. Comprobando su huella SHA-256…",
            fichero.display()
        ),
        Aviso::Movido { desde } => format!(
            "↪️ Ya estaba bajado en «{}»: se ha movido a la carpeta de modelos.",
            desde.display()
        ),
        Aviso::Compartido { con } => format!(
            "🔗 Es el mismo fichero que «{}»: los dos nombres comparten el sitio en el disco y no se \
             baja.",
            con.display()
        ),
        Aviso::Copia { desde } => format!(
            "📄 Es el mismo fichero que «{}»: se copia de ahí y no se baja.",
            desde.display()
        ),
        Aviso::SinCerrojo { causa } => format!(
            "⚠️ No se ha podido bloquear la carpeta de modelos ({causa}); se descarga igual, pero no \
             lances otra descarga en ella hasta que termine esta."
        ),
        Aviso::ParcialAntiguo { parcial } => format!(
            "🧹 «{}» es una descarga a medias de una versión anterior: ya no se usa y puedes borrarla.",
            parcial.display()
        ),
        Aviso::NoSeMueve { ruta } => format!(
            "📌 «{}» lo tiene abierto otro programa y no deja moverlo, así que el modelo se queda en esa \
             carpeta. Si quieres que se ofrezca con los demás, cierra ese programa y vuelve a pedir la \
             descarga: se moverá sin bajarse otra vez.",
            ruta.display()
        ),
        Aviso::SeQuedaDondeEsta { por_que } => format!(
            "📌 El modelo se queda en esa carpeta: {}.",
            por_que_se_queda(por_que)
        ),
        Aviso::CopiaSobrante { copia } => format!(
            "🧹 «{}» es una copia de lo que ya está en la carpeta de modelos: sobra y ocupa sitio en el \
             disco. Puedes borrarla cuando ningún programa la tenga abierta.",
            copia.display()
        ),
        Aviso::NoSeAprovecha { fichero, causa } => format!(
            "⚠️ «{}» pesa lo mismo, pero no se ha podido comprobar si es el mismo fichero y no se \
             aprovecha: {causa}.",
            fichero.display()
        ),
        Aviso::ParcialSobrante { parcial } => format!(
            "🧹 «{}» ya no hace falta y no se ha podido borrar, quizá porque lo tiene abierto otro \
             programa. Puedes borrarlo tú.",
            parcial.display()
        ),
    }
}

/// Lo que dejó `--descargar-modelo`, y lo que toca después.
pub fn descarga_hecha(descargado: &Descargado) -> String {
    let ruta = descargado.ruta.display();
    format!(
        "✅ Descargado y comprobado: «{ruta}».\n\
         Lo siguiente es pasarle el banco: «{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO} banco \
         {OPCION_MODELO} \"{ruta}\"»."
    )
}

/// Lo que dejó `--descargar-modelo` cuando el fichero ya estaba.
pub fn ya_estaba(ruta: &Path) -> String {
    format!(
        "✅ «{}» ya estaba, con la huella de la lista: no se ha bajado otra vez.",
        ruta.display()
    )
}

/// No hay ninguna búsqueda guardada de la que descargar.
pub fn sin_revision(carpeta: &Path) -> String {
    format!(
        "no hay ninguna búsqueda guardada en «{}»: primero hay que buscar con \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_REVISION_BUSCAR}»",
        carpeta.display()
    )
}

/// Solo se descarga lo que está en la lista de la búsqueda más reciente.
pub fn no_esta_en_la_lista(repositorio: &str, fichero: &str, lista: &Path) -> String {
    format!(
        "«{fichero}» de «{repositorio}» no está entre los candidatos de «{}». Solo se descarga \
         lo que encontró la búsqueda más reciente: mira los nombres exactos en «{NOMBRE_DEL_INFORME}», \
         en la misma carpeta",
        lista.display()
    )
}

/// Lo que no está en la lista del mes ni en la tabla de modelos no se descarga.
pub fn tampoco_en_la_tabla(causa: &str, tabla: &Path) -> String {
    format!(
        "{causa}. Tampoco está completo, con huella y con tamaño, en la tabla de modelos «{}»: \
         pídela con «{NOMBRE_DEL_EJECUTABLE} {OPCION_MODELOS}» y copia de «{NOMBRE_DE_LA_TABLA}» \
         el repositorio y el fichero exactos",
        tabla.display()
    )
}

/// Un candidato sin huella o sin tamaño no se puede comprobar.
pub fn sin_huella_o_tamano(repositorio: &str, fichero: &str) -> String {
    format!(
        "Hugging Face no dio la huella o el tamaño de «{fichero}» de «{repositorio}», y sin ellos \
         no se puede comprobar lo que se baje. No se descarga"
    )
}

/// Ya hay un fichero con ese nombre y no es el de la lista.
pub fn ya_hay_otro(destino: &Path) -> String {
    format!(
        "ya hay un «{}» y no es el de la lista: su huella es otra. No se toca; si sobra, quítalo \
         a mano y vuelve a pedir la descarga",
        destino.display()
    )
}

/// Mientras se bajaba, alguien ha puesto otro fichero en el destino.
pub fn aparecio_otro(destino: &Path, parcial: &Path) -> String {
    format!(
        "mientras se bajaba ha aparecido un «{}», y no se pisa. Lo bajado, ya comprobado, se queda en \
         «{}»: quita el que sobre y vuelve a pedir la descarga",
        destino.display(),
        parcial.display()
    )
}

/// Un fichero ya comprobado ha cambiado antes de terminar de traer el modelo.
pub(crate) fn cambio_mientras_tanto(ruta: &Path) -> String {
    format!(
        "«{}» ha cambiado mientras se preparaba el modelo y ya no es el de la lista. No se toca: si no \
         lo has cambiado tú, quítalo; después, vuelve a pedir la descarga",
        ruta.display()
    )
}

/// No deja de cambiar mientras se calcula su huella.
pub(crate) fn no_deja_de_cambiar(ruta: &Path) -> String {
    format!(
        "«{}» cambia mientras se comprueba su huella, así que no se puede saber si es el de la lista. \
         No se toca: cierra el programa que lo esté escribiendo y vuelve a pedir la descarga",
        ruta.display()
    )
}

/// En Windows, otro programa lo tiene abierto y no deja leerlo, o puede escribir en él.
pub(crate) fn lo_tiene_abierto_otro(ruta: &Path) -> String {
    format!(
        "otro programa tiene abierto «{}» para escribir en él, o sin dejar que nadie más lo lea, y así \
         no se puede comprobar. Ciérralo y vuelve a pedir la descarga",
        ruta.display()
    )
}

/// Lo mismo, de un fichero que no hace falta y que ya se ha nombrado.
pub(crate) fn lo_tienen_abierto() -> String {
    "otro programa lo tiene abierto para escribir en él, o sin dejar que nadie más lo lea".into()
}

/// En Windows, otro programa tiene abierto lo que se acaba de comprobar y no deja darle su nombre.
pub(crate) fn no_deja_darle_su_nombre(parcial: &Path) -> String {
    format!(
        "«{}» está entero y comprobado, pero otro programa lo tiene abierto y no deja cambiarle el \
         nombre: ciérralo y vuelve a pedir la descarga, que no bajará otra vez este fichero",
        parcial.display()
    )
}

/// El `.parcial` de una descarga es un enlace o una carpeta.
pub fn no_es_un_fichero(ruta: &Path) -> String {
    format!(
        "«{}» no es un fichero normal, sino un enlace o una carpeta, y ahí se guarda lo que se va \
         bajando. No se toca: quítalo a mano y vuelve a pedir la descarga",
        ruta.display()
    )
}

/// Otro Programator está descargando en la misma carpeta de modelos.
pub fn otra_descarga_en_marcha(carpeta: &Path) -> String {
    format!(
        "otro Programator está descargando un modelo en «{}». Espera a que termine y vuelve a pedirlo",
        carpeta.display()
    )
}

/// Con lo que ya hay en la carpeta, el modelo no se usaría o dejaría sin usar otro.
pub fn no_se_usaria(modelo: &str, por_que: &str) -> String {
    format!(
        "«{modelo}» no se descarga, porque choca con otro de la carpeta de modelos y uno de los dos \
         quedaría sin usar: {por_que}. Quita el que sobre y vuelve a pedir la descarga"
    )
}

/// A un modelo partido le faltan partes en su repositorio, o le sobran.
pub fn partido_incompleto(fichero: &str, que_le_pasa: &str) -> String {
    format!("«{fichero}» está partido y no se puede descargar: en su repositorio {que_le_pasa}")
}

/// Un modelo dice que está partido en más ficheros de los que se aceptan.
pub fn demasiadas_partes(fichero: &str, tope: usize) -> String {
    format!(
        "«{fichero}» no se descarga: dice que está partido en más de {tope} ficheros, y ningún modelo \
         lo está en tantos"
    )
}

/// La huella, el peso o el nombre del conjunto no salen de sus partes.
pub fn lista_que_no_cuadra(repositorio: &str, fichero: &str) -> String {
    format!(
        "«{fichero}» de «{repositorio}» no se descarga: en la lista, su huella, su tamaño o su nombre \
         no cuadra con el de sus partes. Vuelve a pedir la lista"
    )
}

/// El nombre no es el de un GGUF, o no tiene nada delante de la extensión.
pub fn no_es_el_nombre_de_un_modelo(fichero: &str) -> String {
    format!(
        "«{}» no se descarga: no es el nombre de un modelo GGUF",
        fichero.escape_debug()
    )
}

/// La descarga se cortó; lo bajado se queda para seguir.
pub fn descarga_cortada(llevados: u64, total: u64, parcial: &Path) -> String {
    format!(
        "la descarga se cortó con {} de {} bajados. Lo bajado se queda en «{}»: vuelve a pedir la \
         descarga y seguirá desde ahí",
        en_gib(llevados),
        en_gib(total),
        parcial.display()
    )
}

/// Hay bajado tanto como tiene el servidor, y no llega a lo que dice la lista. Repetir la descarga
/// daría siempre lo mismo.
pub(crate) fn no_hay_mas_que_bajar(llevados: u64, total: u64, parcial: &Path) -> String {
    format!(
        "hay {llevados} bytes bajados de los {total} que dice la lista, y el servidor no tiene más: el \
         fichero puede haber cambiado desde que se hizo la lista. Vuelve a pedir la lista y después \
         la descarga; si se repite, borra «{}» y empieza de cero",
        parcial.display()
    )
}

/// El fichero bajado no es el que dijo la búsqueda; ya se ha borrado.
pub fn huella_distinta(esperada: &str, obtenida: &str) -> String {
    format!(
        "el fichero bajado no es el que encontró la búsqueda: su huella es {obtenida} y tenía que \
         ser {esperada}. Se ha borrado. Si vuelve a pasar, el repositorio ha cambiado: busca otra \
         vez con «{OPCION_REVISION_BUSCAR}»"
    )
}

/// No hay sitio en el disco para lo que falta por bajar más el margen.
pub fn sin_espacio(necesita: u64, libre: u64, carpeta: &Path) -> String {
    format!(
        "no cabe en el disco de «{}»: hacen falta {}, contando «[revision] margen_disco_mib», y \
         hay {} libres. No se ha bajado nada",
        carpeta.display(),
        bytes(necesita),
        bytes(libre)
    )
}

/// El motivo de una retirada que la propuesta más reciente no proponía: la pidió quien usa
/// Programator con `--retirar-modelo`. Se guarda en el registro; las retiradas de antes de la
/// 1.1.0 conservan el texto que tenían.
pub const RETIRADO_POR_ORDEN: &str = "retirado a mano: la propuesta no lo pedía";

pub fn retirar_solo_un_nombre(fichero: &str) -> String {
    format!(
        "«{fichero}» no es un nombre de fichero: se retira por el nombre que tiene en la carpeta \
         de modelos, sin carpetas delante"
    )
}

/// El cierre no borra un fichero que no es el que se midió: sus notas son las de otro.
pub fn retirar_uno_que_no_se_midio(fichero: &str) -> String {
    format!(
        "«{fichero}» ha cambiado desde que se midió, así que sus notas son de otro fichero. No se \
         ha borrado ni anotado nada. Pásale el banco al de ahora o, si no lo quieres, retíralo con \
         «{NOMBRE_DEL_EJECUTABLE} {OPCION_RETIRAR_MODELO} {fichero}»"
    )
}

pub fn retirar_solo_gguf(fichero: &str) -> String {
    format!("«{fichero}» no es un modelo: solo se retiran ficheros «.gguf»")
}

pub fn retirar_el_modelo_en_uso(fichero: &str) -> String {
    format!(
        "«{fichero}» es el modelo de «programator.toml» y no se retira. Antes de retirarlo, \
         hay que cambiar «[motor] modelo»"
    )
}

/// El fichero es uno de los del modelo en uso, aunque se llame de otra manera.
pub fn retirar_un_fichero_en_uso(ruta: &Path, del_modelo: &Path) -> String {
    format!(
        "«{}» es el mismo fichero que «{}», del modelo de «programator.toml», y no se retira. Antes \
         de retirarlo, hay que cambiar «[motor] modelo»",
        nombre_de(ruta),
        nombre_de(del_modelo)
    )
}

/// Otros ficheros de la carpeta son enlaces a lo que se iba a borrar: el enlace y a qué lleva.
pub fn retirar_lo_enlazado(enlaces: &[(String, String)]) -> String {
    let nombrados = enlaces
        .iter()
        .map(|(enlace, lleva_a)| format!("«{enlace}» (lleva a «{lleva_a}»)"));
    format!(
        "en la carpeta de modelos hay {} a lo que se iba a borrar, y {} de funcionar: {}. Retira \
         antes el modelo del enlace, o cambia el enlace por una copia del fichero. No se ha borrado \
         nada",
        cantidad(enlaces.len(), "enlace", "enlaces"),
        segun(enlaces.len(), "dejaría", "dejarían"),
        los_primeros(nombrados)
    )
}

/// Entre lo que se iba a borrar hay un fichero que no se llama como el modelo pedido.
pub fn retirar_lo_que_no_se_pidio(pedido: &str, ajeno: &str) -> String {
    format!(
        "entre los ficheros que se iban a borrar para retirar «{pedido}» está «{ajeno}», que por su \
         nombre es de otro modelo. No se ha borrado nada"
    )
}

/// No se sabe si el fichero lo usa otro modelo.
pub fn retirar_sin_poder_comprobar(ruta: &Path, causa: &std::io::Error) -> String {
    format!(
        "no se ha podido mirar «{}», así que no se sabe si lo que se iba a borrar lo usa otro modelo: \
         {causa}. No se ha borrado nada",
        ruta.display()
    )
}

/// Lo que se iba a borrar pesa lo mismo que un fichero que se usa, y el disco no dice si son el mismo.
pub fn retirar_lo_que_puede_ser_otro(ruta: &Path, usado: &Path) -> String {
    format!(
        "no se puede comprobar que «{}» no sea el mismo fichero que «{}», que lo usa el modelo de \
         «{NOMBRE_DEL_FICHERO_DE_CONFIGURACION}» o es un enlace de la carpeta de modelos: pesan lo mismo \
         y el disco no los distingue, como pasa al llegar a uno por la red o por otro montaje, y a veces \
         con dos copias en discos distintos. Escribe la carpeta de modelos y «[motor] modelo» por el mismo \
         camino o, si sabes que son dos copias, bórralo a mano. No se ha borrado nada",
        nombre_de(ruta),
        usado.display()
    )
}

/// Antes de leer entero lo que se retira, que con un modelo grande tarda.
pub fn va_a_leer_lo_que_se_retira(fichero: &str, bytes: u64) -> String {
    format!(
        "🔎 Comprobando la huella SHA-256 de «{fichero}» antes de retirarlo: hay que leer hasta {} y \
         puede tardar.",
        en_gib(bytes)
    )
}

/// Antes de leer enteros aquellos por cuyas notas se va a cambiar o retirar un modelo.
pub fn va_a_leer_lo_que_se_midio(fichero: &str, bytes: u64) -> String {
    format!(
        "🔎 Comprobando que «{fichero}» es el que se midió, antes de cambiar o retirar ningún modelo \
         por sus notas: hay que leer {} y puede tardar.",
        en_gib(bytes)
    )
}

/// Al reponer: no se ha sacado del registro a ninguno por las notas de `nombre`.
pub fn sin_retirar_por_sus_notas(nombre: &str, motivo: &str) -> String {
    format!("no se ha sacado del registro ningún modelo por las notas de «{nombre}»: {motivo}")
}

/// Por qué no valen las notas de un modelo, detrás de su nombre.
pub fn fichero_cambiado_desde_que_se_midio() -> String {
    format!(
        "su fichero no es el que se midió, porque ha cambiado o porque se usa otro con el mismo \
         nombre, así que son de otro. Si quieres decidir con el de ahora, {}",
        como_se_vuelve_a_medir()
    )
}

pub fn fichero_sin_comprobar(fallo: &Error) -> String {
    format!("no se ha podido comprobar que su fichero sea el que se midió: {fallo}")
}

/// En la carpeta está con otras mayúsculas, y el disco no dice si lo pedido lleva a ese fichero.
pub fn retirar_sin_confirmar_el_nombre(pedido: &str, fichero: &str) -> String {
    format!(
        "en la carpeta de modelos está «{fichero}», que se parece a «{pedido}» salvo en las mayúsculas, \
         y no se ha podido confirmar que el disco abra ese fichero con el nombre pedido. Escríbelo como \
         está en la carpeta, o bórralo a mano. No se ha borrado nada"
    )
}

/// Ningún fichero de la carpeta se llama así, y aun así el disco abre uno.
pub fn retirar_lo_que_se_llama_de_otra_manera(pedido: &str) -> String {
    format!(
        "el disco abre un fichero con el nombre «{pedido}», pero en la carpeta de modelos está escrito \
         de otra manera. Escríbelo como está en la carpeta, o bórralo a mano. No se ha borrado nada"
    )
}

pub fn retirar_lo_que_no_esta(fichero: &str) -> String {
    format!("«{fichero}» no está en la carpeta de modelos: no hay nada que retirar")
}

/// Hay varios modelos con el nombre pedido, y borrar el que no era no tiene arreglo.
pub fn retirar_uno_de_varios(fichero: &str, los_que_hay: &[String]) -> String {
    format!(
        "hay {} modelos que se llaman como «{fichero}»: {}. Di cuál con el nombre exacto de uno de \
         sus ficheros, también en las mayúsculas. No se ha tocado nada",
        los_que_hay.len(),
        lista_entre_comillas(los_que_hay)
    )
}

/// El registro ya anota la retirada, pero un fichero no se dejó borrar. De un partido pueden quedar
/// más: se repite la orden con el que falló, que dice de qué partido es.
pub fn retirada_sin_borrar(
    ruta: &Path,
    partido: bool,
    borrados: &[String],
    anotadas: usize,
    causa: &std::io::Error,
) -> String {
    let que_hacer = if partido {
        let fichero = nombre_de(ruta);
        format!(
            "Cuando no lo use nada, termina de borrar el modelo con «{NOMBRE_DEL_EJECUTABLE} \
             {OPCION_RETIRAR_MODELO} {fichero}»"
        )
    } else {
        "Bórralo a mano cuando no lo use nada".to_string()
    };
    let ya_borrados = if borrados.is_empty() {
        String::new()
    } else {
        format!(
            "Antes {} {}. ",
            segun(borrados.len(), "se ha borrado", "se han borrado"),
            ficheros_nombrados(borrados)
        )
    };
    format!(
        "la retirada ya consta en el registro ({}), pero «{}» no se pudo borrar: {causa}. {ya_borrados}{que_hacer}",
        cantidad(anotadas, "entrada", "entradas"),
        ruta.display()
    )
}

/// Por qué no se pudo retirar. Sin la coletilla de [`fallo`]: si el borrado falla, el registro sí
/// se ha tocado, y el texto del error ya lo dice.
pub fn fallo_de_la_retirada(fallo: &Error) -> String {
    format!("🔴 {fallo}.")
}

fn ficheros_nombrados(ficheros: &[String]) -> String {
    los_primeros(ficheros.iter().map(|fichero| format!("«{fichero}»")))
}

/// Los primeros [`FICHEROS_QUE_SE_NOMBRAN`], y cuántos más hay.
fn los_primeros(mut ficheros: impl ExactSizeIterator<Item = String>) -> String {
    let mut nombrados: Vec<String> = ficheros.by_ref().take(FICHEROS_QUE_SE_NOMBRAN).collect();
    if ficheros.len() > 0 {
        nombrados.push(format!("{} más", ficheros.len()));
    }
    juntar_con_y(nombrados)
}

/// El espacio que deja un modelo borrado. No se da por libre ya: si otro programa tiene abierto el
/// fichero, el sistema lo guarda hasta que lo cierre, y no se sabe si alguno lo tiene.
pub fn espacio_que_deja(bytes: u64) -> String {
    format!(
        "se liberan {} en cuanto ningún programa lo tenga abierto",
        en_gib(bytes)
    )
}

/// Lo que dejó `--retirar-modelo`. Nombra solo lo que se ha borrado: de un partido incompleto, cada
/// fichero.
pub fn retirada_hecha(retirada: &Retirada) -> String {
    let registro = if retirada.anotadas == 0 {
        "No tenía cifras en el registro, así que no había nada que anotar.".to_string()
    } else {
        format!(
            "Anotado en el registro, en {}, con sus cifras intactas: «{}».",
            cantidad(retirada.anotadas, "entrada", "entradas"),
            retirada.motivo
        )
    };
    if retirada.borrados.is_empty() {
        return format!(
            "🗑️ Retirado «{}» del registro: su fichero ya no estaba en la carpeta de modelos, así \
             que no se ha borrado nada.\n{registro}",
            retirada.ruta.display()
        );
    }
    let modelo = retirada.ruta.display();
    let que = match (retirada.partido, retirada.completo) {
        (false, _) => format!("Retirado «{modelo}»"),
        (true, true) => format!(
            "Retirado «{modelo}» y las demás partes del modelo ({} en total)",
            cantidad(retirada.borrados.len(), "fichero", "ficheros")
        ),
        (true, false) => format!(
            "Retirado lo que había del modelo de «{modelo}», que no estaba completo. {} {}",
            segun(retirada.borrados.len(), "Se ha borrado", "Se han borrado"),
            ficheros_nombrados(&retirada.borrados)
        ),
    };
    let sin_liberar = if retirada.sin_liberar > 0 {
        format!(
            " Otros {} no se cuentan como libres: el mismo contenido tiene otro nombre en el disco, o no \
             se ha podido comprobar.",
            en_gib(retirada.sin_liberar)
        )
    } else {
        String::new()
    };
    format!(
        "🗑️ {que}: {}.{sin_liberar}\n{registro}",
        espacio_que_deja(retirada.liberados)
    )
}

/// Cómo se llama una clase o una familia en la propuesta.
pub fn nombre_de_categoria(categoria: Categoria) -> String {
    match categoria {
        Categoria::Clase(fila) => fila.titulo().to_string(),
        Categoria::Familia(familia) => format!("Familia de {}", nombre_de_familia(familia)),
    }
}

/// Cómo se puntuó el código de una entrada del registro, para la propuesta.
pub fn forma_del_codigo(forma: Option<CodigoPuntuadoCon>) -> &'static str {
    match forma {
        Some(CodigoPuntuadoCon::PruebasOcultas) => "ejecutando las pruebas ocultas",
        Some(CodigoPuntuadoCon::Rubrica) => "leyendo el código con la rúbrica, sin ejecutarlo",
        Some(CodigoPuntuadoCon::Mixto) => "unas semillas de una forma y otras de la otra",
        Some(CodigoPuntuadoCon::SinEntregas) => {
            "sin entregar código, que vale 0 se puntúe como se puntúe"
        }
        None => "sin saberse cómo (la tanda es de antes del 13/11/2026)",
    }
}

/// Por qué no se compara una categoría que depende del código, dicho en una frase.
pub fn motivo_de_exclusion(excluida: &Excluida) -> String {
    let formas: Vec<String> = excluida
        .formas
        .iter()
        .map(|(nombre, forma)| format!("`{nombre}`, {}", forma_del_codigo(*forma)))
        .collect();
    format!(
        "«{}» se deja fuera: depende de encargos de código, y sus notas no se puntuaron igual \
         ({}). No coinciden en {}, o no se sabe. Una nota puntuada ejecutando pruebas y otra leyendo \
         con rúbrica no son comparables, ni lo es una de la que no se sabe cómo se puntuó, así que \
         no entra en la comparación ni en la decisión",
        nombre_de_categoria(excluida.categoria),
        formas.join("; "),
        juntar_con_y(excluida.encargos.clone())
    )
}

/// Por qué una propuesta no propone nada, cuando lo que deja fuera la deja sin datos.
pub fn sin_datos_para_decidir() -> &'static str {
    "**No se propone ninguna sustitución ni retirada.** Con esas cifras fuera, no queda ninguna \
     clase ni familia en la que comparar los modelos. Qué modelos hay que medir, y cómo, está en \
     «Modelos sin decidir»."
}

/// Por qué un modelo no se ha comparado en unas categorías, que se nombran detrás de «en».
pub fn motivo_de_duda(porque: PorQue) -> &'static str {
    match porque {
        PorQue::PuntuadoDeOtraForma => "el código no se puntuó igual a todos",
        PorQue::DeOtrosEncargos => "su nota sale de otros encargos",
        PorQue::SinNota => "no tiene nota, y otros sí,",
    }
}

/// Qué hacer para poder decidir sobre los modelos que se quedan sin decidir.
pub fn como_se_decide(por_medir: &[PorMedir]) -> String {
    if por_medir.is_empty() {
        return String::new();
    }
    let lineas: Vec<String> = por_medir
        .iter()
        .map(|m| format!("- `{}`: {}.", m.modelo, como_se_mide(&m.como)))
        .collect();
    format!(
        "Basta con medir estos modelos para poder decidir:\n\n{}",
        lineas.join("\n")
    )
}

/// Cómo se mide un modelo para poder compararlo, sin repetir lo que ya vale.
fn como_se_mide(como: &ComoSeMide) -> String {
    match como {
        ComoSeMide::ComprobandoSuTanda(tanda) => {
            let tanda = tanda.display();
            format!(
                "no hace falta volver a pasarle el banco. Instala los lenguajes del banco que \
                 falten, con las pruebas ocultas encendidas, comprueba otra vez su tanda \
                 («{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO_COMPROBAR} \"{tanda}\"») y anótala \
                 («{NOMBRE_DEL_EJECUTABLE} {OPCION_REGISTRO_ANOTAR} \"{tanda}\"»)"
            )
        }
        ComoSeMide::PasandoElBanco => como_se_vuelve_a_medir(),
    }
}

/// Lo que se dice de un modelo que solo tiene notas en categorías que no se comparan.
pub fn sin_comparar(nombre: &str) -> String {
    format!(
        "- `{nombre}`: se queda sin decidir; todas sus notas son de categorías que no se \
         comparan.\n"
    )
}

/// Lo que se dice cuando falta el modelo por defecto y atiende otro. `None` si no lo suple nadie.
pub fn mensaje_del_suplente(eleccion: &Eleccion) -> Option<String> {
    let (Some(nombre), Motivo::Suplente { falta, respaldo }) = (&eleccion.modelo, &eleccion.motivo)
    else {
        return None;
    };
    let porque = match respaldo {
        Respaldo::Gana => "es el que más clases y familias gana de los que hay",
        Respaldo::SinComparar => suplente_provisional(),
        Respaldo::SinNotas => {
            "es provisional y no hay otro, porque no tiene ninguna nota que cuente; para saber si \
             sirve, pásale el banco entero"
        }
    };
    Some(format!(
        "⚠️ Falta el fichero del modelo por defecto, «{falta}», y en su lugar atiende «{nombre}»: \
         {porque}."
    ))
}

/// Cómo se ha elegido a un suplente cuando no gana nadie.
pub fn suplente_provisional() -> &'static str {
    "es un sustituto provisional, porque sus notas no se han podido comparar con las de los demás; \
     de los que hay, es el que tiene más encargos evaluados o, a igualdad, mejor media"
}

/// Por qué se propone retirar un modelo, dicho en una frase. Es también el motivo que anota la
/// retirada en el registro.
pub fn motivo_de_retirada(retirar: &ParaRetirar) -> String {
    format!(
        "no gana ninguna clase ni familia: su mejor nota es {} en «{}», donde gana {} con {}",
        decimal(retirar.mejor_nota, DECIMALES_DE_LA_NOTA),
        nombre_de_categoria(retirar.en),
        retirar.le_gana.nombre,
        decimal(retirar.le_gana.nota, DECIMALES_DE_LA_NOTA)
    )
}

/// Por qué se dejó fuera un fichero, dicho en una frase.
pub fn motivo_de_descarte(motivo: &MotivoDeDescarte) -> String {
    match motivo {
        MotivoDeDescarte::NoCabe { tamano, cabe } => format!(
            "no cabe en la tarjeta: pesa {} y, con la reserva y el margen, caben {}",
            en_gib(*tamano),
            en_gib(*cabe)
        ),
        MotivoDeDescarte::SinTamano => {
            "Hugging Face no dio su tamaño, así que no se puede saber si cabe".into()
        }
        MotivoDeDescarte::FueraDePlazo {
            ultima_modificacion: Some(fecha),
        } => format!("fuera de plazo: el repositorio no se toca desde {fecha}"),
        MotivoDeDescarte::FueraDePlazo {
            ultima_modificacion: None,
        } => "fuera de plazo: Hugging Face no dio la fecha de la última modificación".into(),
        MotivoDeDescarte::YaRegistrado => {
            "ya está en el registro: su huella es la de un modelo medido".into()
        }
        MotivoDeDescarte::RegistradoSinFichero => "está en el registro pero falta su fichero en \
                                                   «modelos»: mira el apartado de los modelos del \
                                                   registro que faltaban"
            .into(),
        MotivoDeDescarte::PartidoIncompleto { que_le_pasa } => {
            format!("está partido y no se puede usar: en su repositorio {que_le_pasa}")
        }
        MotivoDeDescarte::PartidoSinDetalle { partes } => partido_sin_detalle(*partes),
        MotivoDeDescarte::SinCuantizacion => {
            "no tiene ningún fichero de las cuantizaciones de «[revision] cuantizaciones»".into()
        }
        MotivoDeDescarte::ElMotorNoLoCarga { aviso } => {
            no_evaluado_porque_el_motor_no_lo_carga(aviso)
        }
    }
}

/// De un partido que guardó una versión anterior no se sabe si están todas sus partes.
pub fn partido_sin_detalle(partes: usize) -> String {
    format!(
        "partido en {partes} ficheros, y la tabla guardada, de una versión anterior, no dice cuáles: \
         pídela otra vez con «{NOMBRE_DEL_EJECUTABLE} {OPCION_MODELOS}»"
    )
}

/// Una tabla cambiada a mano junta partes de modelos distintos.
pub fn partes_que_no_son_de_un_modelo() -> String {
    "sus partes no son de un mismo modelo".to_string()
}

/// Lo que se anota de un modelo que el motor instalado no carga: no se evalúa ni se descarga.
/// `aviso`: lo que falta y qué compilación lo reconoce.
pub fn no_evaluado_porque_el_motor_no_lo_carga(aviso: &str) -> String {
    format!("no evaluado: el motor instalado no lo carga, y no se descarga; {aviso}")
}

/// La pregunta antes de bajar `fichero`, que el motor instalado no carga.
pub fn pregunta_antes_de_bajar(fichero: &str, aviso: &str) -> String {
    format!(
        "«{fichero}» no lo carga el motor instalado: {aviso}. Si lo bajas ahora, no podrás usarlo \
         hasta poner el motor al día. ¿Lo descargas igualmente? Escribe «sí» para descargarlo; \
         cualquier otra respuesta lo deja sin bajar:"
    )
}

/// Por qué no se baja `fichero` cuando nadie puede contestar a la pregunta.
pub fn no_se_baja_sin_terminal(fichero: &str, aviso: &str) -> String {
    format!(
        "no se descarga «{fichero}»: el motor instalado no lo carga ({aviso}), y bajarlo pide un \
         «sí» que aquí nadie puede escribir, porque la entrada no es una terminal. Pon el motor al \
         día con una compilación que lo reconozca, o lanza «--descargar-modelo» desde una \
         terminal y contesta «sí» si quieres bajarlo de todos modos"
    )
}

/// Por qué la revisión autónoma no baja `fichero`.
pub fn la_revision_no_lo_baja(fichero: &str, aviso: &str) -> String {
    format!(
        "«{fichero}»: {}",
        no_evaluado_porque_el_motor_no_lo_carga(aviso)
    )
}

/// Lo que se dice cuando la persona no contestó que sí.
pub fn no_se_baja_sin_un_si(fichero: &str) -> String {
    format!("no se descarga «{fichero}»: no contestaste «sí»")
}

/// Cuando no se pudo leer la respuesta de la terminal.
pub fn la_terminal_no_contesto(causa: &std::io::Error) -> String {
    format!("no se pudo leer la respuesta de la terminal: {causa}")
}

/// Las tres formas de un pedido de revisión, para recordarlas cuando se escribe mal.
const FORMAS_DEL_PEDIDO: &str =
    "«revisión: buscar», «revisión: probar» con un candidato por línea \
                                 («<repositorio> <fichero>») o «revisión: cerrar»";

/// Un `revisión: probar` sin líneas debajo.
pub fn probar_sin_candidatos(de_donde: DeDondeSalen) -> String {
    let donde_va = if de_donde.en_la_misma_linea {
        format!(
            "va detrás, en la misma línea («{} <repositorio> <fichero>»), o uno por línea debajo",
            de_donde.orden
        )
    } else {
        "va uno por línea debajo, «<repositorio> <fichero>»".to_string()
    };
    format!(
        "«{}» no trae ningún candidato: {donde_va}, con los nombres exactos de «{}»",
        de_donde.orden, de_donde.fichero
    )
}

/// Nadie puede pedir una revisión en este equipo.
pub fn revision_deshabilitada() -> String {
    format!(
        "la revisión por encargo no está habilitada en este equipo: «[revision] \
         identidades_que_ordenan» está vacía en «{NOMBRE_DEL_FICHERO_DE_CONFIGURACION}»"
    )
}

/// Lo que sigue a «revisión:» no es ninguno de los tres pedidos.
pub fn pedido_desconocido(palabra: &str) -> String {
    format!(
        "no sé qué es «{palabra}» en un pedido de revisión. Los pedidos son {FORMAS_DEL_PEDIDO}"
    )
}

/// Un `modelos:` con algo que no es `probar`.
pub fn pedido_de_la_tabla_desconocido(resto: &str) -> String {
    format!(
        "no sé qué es «{resto}» tras «modelos:». Se pide «modelos:» sola, para la tabla, o \
         «modelos: probar <repositorio> <fichero>», con los nombres exactos de \
         «{NOMBRE_DE_LA_TABLA}»"
    )
}

/// Una línea de `revisión: probar` que no es `<repositorio> <fichero>`.
pub fn linea_de_candidato_mal_escrita(linea: &str, de_donde: DeDondeSalen) -> String {
    format!(
        "la línea «{linea}» no es un candidato: cada uno va como «<repositorio> <fichero>», \
         separados por un espacio y con los nombres exactos de «{}»",
        de_donde.fichero
    )
}

/// El candidato que empieza a probarse.
pub fn probando(candidato: &CandidatoPedido, numero: usize, de: usize) -> String {
    format!(
        "🔬 Revisión: probando «{}» de «{}», {numero} de {de}.",
        candidato.fichero, candidato.repositorio
    )
}

/// La revisión cambió el modelo por defecto y el ciclo ya ha vuelto a leer la configuración.
pub fn configuracion_releida(config: &Config) -> String {
    format!(
        "🔁 La revisión cambió el modelo por defecto: ahora es «{}». El siguiente encargo arranca \
         el motor con él.",
        config.motor.modelo.as_deref().unwrap_or("(ninguno)")
    )
}

/// La revisión cambió el modelo, pero la configuración no se deja leer otra vez.
pub fn configuracion_sin_releer(fallo: &Error) -> String {
    format!(
        "🔴 La revisión cambió el modelo por defecto en «programator.toml», pero no se ha podido \
         volver a leer: {fallo}. Se sigue con la configuración de antes hasta que se reinicie \
         Programator."
    )
}

/// En el puerto del motor escucha un servidor que no arrancó Programator.
pub fn motor_ajeno(puerto: u16) -> String {
    format!(
        "en el puerto {puerto} hay un llama-server que no arrancó Programator. El banco necesita \
         la tarjeta libre, y no se para un proceso ajeno: ciérralo y vuelve a pedir la \
         prueba"
    )
}

/// Un pedido de revisión desde una carpeta que no es la de instalación.
pub fn revision_fuera_de_la_instalacion(instalacion: &Path) -> String {
    format!(
        "la revisión de modelos se hace en la carpeta donde está instalado Programator, «{}», y \
         esta no es: cierra Programator, ábrelo junto con el agente que la vaya a llevar en esa \
         carpeta y pídela allí. Allí están los modelos, el banco y las revisiones que tendrás que \
         leer",
        instalacion.display()
    )
}

/// Si alguien del equipo puede pedir la revisión de modelos: si `[revision]
/// identidades_que_ordenan` nombra a alguien.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermisoDeRevision {
    Alguien,
    Nadie,
}

impl PermisoDeRevision {
    /// [`PermisoDeRevision::Alguien`] si la lista de quienes pueden pedirla no está vacía.
    pub fn de<T>(identidades: &[T]) -> Self {
        if identidades.is_empty() {
            Self::Nadie
        } else {
            Self::Alguien
        }
    }
}

/// Qué hacer cuando no hay modelos o ninguno cabe, según dónde se esté y si alguien tiene permiso
/// para pedir la revisión.
pub fn que_hacer_sin_modelos(
    donde: &Donde,
    configuracion: &Path,
    carpeta_de_modelos: &str,
    permiso: PermisoDeRevision,
) -> String {
    let como = como_pedir_la_revision(donde, configuracion, permiso);
    let o_a_mano =
        format!("También puedes dejar tú un modelo que quepa en «{carpeta_de_modelos}».");
    match donde {
        Donde::Fuera { .. } => format!(
            "Programator no descarga modelos por su cuenta. La revisión de modelos, que busca, \
             descarga y prueba los que caben, se hace en la carpeta donde está instalado \
             Programator: {como}.

{o_a_mano}"
        ),
        Donde::EnLaInstalacion if permiso == PermisoDeRevision::Nadie => format!(
            "Programator no descarga modelos por su cuenta. Si quieres buscar, descargar y probar modelos \
             que quepan, {como}.

{o_a_mano}"
        ),
        Donde::EnLaInstalacion => format!(
            "Programator no descarga modelos por su cuenta: {como}, que busca, descarga y prueba los \
             modelos que caben.

{o_a_mano}"
        ),
    }
}

/// Dónde y a quién se pide la revisión, en minúscula y sin punto final: fuera de la instalación,
/// que se abra allí; sin nadie con permiso, cómo darlo; con permiso, solo el pedido.
pub fn como_pedir_la_revision(
    donde: &Donde,
    configuracion: &Path,
    permiso: PermisoDeRevision,
) -> String {
    let dar_permiso = format!(
        "dale permiso al agente que la lleve con «identidades_que_ordenan = [\"<su identidad>\"]» \
         en la sección [revision] de «{}»",
        configuracion.display()
    );
    match donde {
        // Con alguien ya en la lista no se pide darle permiso: en el banco de pruebas se leía como
        // si faltara, con la lista ya puesta.
        Donde::Fuera { instalacion } if permiso == PermisoDeRevision::Alguien => format!(
            "cierra este Programator, ábrelo en «{}» junto con uno de los agentes que nombra \
             «identidades_que_ordenan» en la sección [revision] de «{}» y pídele allí \
             «{PEDIDO_DE_BUSQUEDA}»",
            instalacion.display(),
            configuracion.display()
        ),
        Donde::Fuera { instalacion } => format!(
            "cierra este Programator, ábrelo junto con el agente que quieras que la lleve en \
             «{}», {dar_permiso} y pídele allí «{PEDIDO_DE_BUSQUEDA}»",
            instalacion.display()
        ),
        Donde::EnLaInstalacion if permiso == PermisoDeRevision::Nadie => {
            format!("{dar_permiso} y pídele «{PEDIDO_DE_BUSQUEDA}»")
        }
        Donde::EnLaInstalacion => format!("pide «{PEDIDO_DE_BUSQUEDA}»"),
    }
}

/// El aviso del arranque cuando faltan en la carpeta de modelos modelos del registro que siguen
/// haciendo falta. `None` si no falta ninguno.
/// `como_pedir` es [`como_pedir_la_revision`]. Párrafos separados por una línea en blanco.
pub fn aviso_de_los_que_faltan(
    utiles: &[Util],
    como_pedir: &str,
    carpeta_de_modelos: &str,
) -> Option<String> {
    if utiles.is_empty() {
        return None;
    }
    let n = utiles.len();
    let todos_ganan = utiles.iter().all(|u| !u.gana.is_empty());
    let por_que = match (n, todos_ganan) {
        (1, true) => "es el mejor en algo",
        (_, true) => "son los mejores en algo",
        (1, false) => "sigue haciendo falta",
        (_, false) => "siguen haciendo falta",
    };
    let cuales = juntar_con_y(utiles.iter().map(describir_el_que_falta).collect());
    let mut primero = if n == 1 {
        format!(
            "⚠️ Falta en «{carpeta_de_modelos}» un modelo que, según lo medido en esta tarjeta, \
             {por_que}: {cuales}."
        )
    } else {
        format!(
            "⚠️ Faltan en «{carpeta_de_modelos}» {n} modelos que, según lo medido en esta \
             tarjeta, {por_que}: {cuales}."
        )
    };
    if utiles.iter().any(|u| !u.gana.is_empty()) {
        primero += &format!(
            " Mientras {}, esos encargos los atiende el mejor de los modelos que sí están.",
            segun(n, "falte", "falten")
        );
    }
    let segundo = format!(
        "Programator no {lo} descarga por su cuenta. {Lo} repone la revisión de modelos, que {lo} \
         baja de nuevo de Hugging Face y comprueba que es el mismo fichero que se midió: \
         {como_pedir}.",
        lo = segun(n, "lo", "los"),
        Lo = segun(n, "Lo", "Los"),
    );
    let mut parrafos = vec![primero, segundo];
    parrafos.extend(
        utiles
            .iter()
            .filter(|u| u.origen.is_none())
            .map(|u| sin_origen_al_arrancar(&u.nombre, carpeta_de_modelos)),
    );
    Some(parrafos.join("\n\n"))
}

/// ««A», el mejor en «Diagnosticar la causa de un fallo», que es el modelo por defecto de
/// programator.toml».
fn describir_el_que_falta(util: &Util) -> String {
    let mut texto = format!("«{}»", util.nombre);
    if !util.gana.is_empty() {
        let categorias = util
            .gana
            .iter()
            .map(|c| format!("«{}»", nombre_de_categoria(*c)))
            .collect();
        texto += &format!(", el mejor en {}", juntar_con_y(categorias));
    }
    if util.en_uso {
        texto +=
            &format!(", que es el modelo por defecto de {NOMBRE_DEL_FICHERO_DE_CONFIGURACION}");
    }
    texto
}

/// Un útil que falta y del que no se sabe de dónde salió: qué puede hacer la persona.
fn sin_origen_al_arrancar(nombre: &str, carpeta_de_modelos: &str) -> String {
    let fichero = con_extension(nombre);
    format!(
        "De «{nombre}» no se sabe de qué repositorio salió, así que la revisión no puede bajarlo: \
         si lo tienes, déjalo en «{carpeta_de_modelos}» con el nombre «{fichero}» (o, si está partido \
         en varios ficheros, con «{nombre}» delante del número de cada parte), o retíralo del \
         registro con «{NOMBRE_DEL_EJECUTABLE} {OPCION_RETIRAR_MODELO} {fichero}»."
    )
}

/// Quien pide la revisión no está en la lista.
pub fn identidad_sin_permiso(quien: &str, permitidas: &[String]) -> String {
    format!(
        "«{quien}» no puede pedir una revisión: solo pueden {}, según «[revision] \
         identidades_que_ordenan»",
        lista_entre_comillas(permitidas)
    )
}

/// El buzón de quien pide la revisión no dice quién es.
pub fn revision_sin_identidad(permitidas: &[String]) -> String {
    format!(
        "no sé quién pide esta revisión: la primera línea de tu buzón tiene que ser «# Bandeja de \
         <tu identidad>». Solo pueden pedirla {}",
        lista_entre_comillas(permitidas)
    )
}

/// Por qué no vale la tanda de un candidato que no llegó a término. `anotada` es la tanda con que ya
/// estaba en el registro.
pub fn tanda_sin_terminar(fallo: &Error, anotada: Option<&str>) -> String {
    match anotada {
        Some(anotada) => format!(
            "{fallo}\n{}",
            crate::registro::mensajes::conserva_lo_anotado(anotada)
        ),
        None => fallo.to_string(),
    }
}

/// El motivo que se anota en el registro a un modelo que faltaba y no gana nada.
pub fn motivo_de_retirada_por_ausencia(retirar: &ParaRetirar) -> String {
    format!(
        "Faltaba su fichero en «modelos». {}.",
        con_mayuscula(&motivo_de_retirada(retirar))
    )
}

/// Por qué no se pudo reponer un modelo útil que falta, dicho en una frase.
pub fn motivo_sin_reponer(motivo: &MotivoSinReponer) -> String {
    match motivo {
        MotivoSinReponer::SinOrigen => "no se sabe de dónde salió: no está en ninguna búsqueda \
                                        guardada ni en la de ahora"
            .into(),
        MotivoSinReponer::FalloAlConsultar(causa) => {
            format!("Hugging Face no contestó por su repositorio: {causa}")
        }
        MotivoSinReponer::YaNoEstaEnElSitio => "su fichero ya no está en su repositorio".into(),
        MotivoSinReponer::HuellaCambiada => {
            "el fichero de su repositorio ya no es el que se midió: su huella es otra".into()
        }
        MotivoSinReponer::SinTamano => {
            "Hugging Face no da el tamaño de su fichero, y sin él no se puede descargar".into()
        }
        MotivoSinReponer::HayOtroFichero => "en «modelos» ya hay un fichero con su nombre y otra \
                                             huella, y no se pisa"
            .into(),
        MotivoSinReponer::FalloAlDescargar(causa) => format!("falló la descarga: {causa}"),
        MotivoSinReponer::NombreNoValido(motivo) => format!(
            "su nombre del registro no vale como fichero de «modelos» ({motivo}): saldría de la \
             carpeta o no valdría igual en todos los sistemas"
        ),
        MotivoSinReponer::SeQuedaDondeEsta(queda) => format!(
            "ya está entero en «{}», donde lo dejó una versión anterior, y no se mueve porque {}",
            queda.ruta.display(),
            por_que_se_queda(&queda.por_que)
        ),
    }
}

/// Dos rutas que pueden llevar al mismo fichero, y una es la que se usa.
fn puede_ser_el_que_se_usa(fichero: &Path, usado: &Path) -> String {
    format!(
        "«{}» pesa lo mismo que «{}», que se usa, y el disco no deja comprobar si son el mismo fichero, así \
         que moverlo podría dejar sin él a quien lo usa",
        fichero.display(),
        usado.display()
    )
}

/// Qué fichero de un modelo no se puede mover de donde está, y qué lo impide.
fn por_que_se_queda(por_que: &PorQueSeQueda) -> String {
    match por_que {
        PorQueSeQueda::LoBuscaLaConfiguracion { fichero } => format!(
            "«{NOMBRE_DEL_FICHERO_DE_CONFIGURACION}» usa «{}» ahí",
            fichero.display()
        ),
        PorQueSeQueda::LeLlevaUnEnlace { fichero, enlace } => format!(
            "«{enlace}», de la carpeta de modelos, es un enlace que lleva a «{}» y dejaría de \
             funcionar",
            fichero.display()
        ),
        PorQueSeQueda::PuedeSerElQueSeUsa { fichero, usado } => {
            puede_ser_el_que_se_usa(fichero, usado)
        }
        PorQueSeQueda::NoSeSabe { fichero, causa } => format!(
            "no se ha podido mirar «{}», y sin eso no se sabe si algo lo usa ahí: {causa}",
            fichero.display()
        ),
        PorQueSeQueda::LoTieneAbiertoOtro { fichero } => format!(
            "otro programa tiene abierto «{}» y no deja moverlo",
            fichero.display()
        ),
        PorQueSeQueda::AbiertoYSinEnlaces { fichero, causa } => format!(
            "otro programa lo tiene abierto y no deja moverlo, y «{}» tampoco se puede compartir con un \
             enlace: {causa}. Cuando se cierre ese programa, la próxima búsqueda lo moverá sin bajarlo \
             otra vez",
            fichero.display()
        ),
    }
}

/// Lo que va pasando al reponer.
pub fn aviso_de_reposicion(aviso: &AvisoDeReposicion) -> String {
    match aviso {
        AvisoDeReposicion::Empieza {
            nombre, bytes: 0, ..
        } => format!("📥 Reponiendo «{nombre}» con lo que ya hay en el disco, sin bajar nada."),
        AvisoDeReposicion::Empieza {
            nombre,
            repositorio,
            bytes,
        } => format!(
            "📥 Reponiendo «{nombre}» desde «{repositorio}» ({}).",
            en_gib(*bytes)
        ),
        AvisoDeReposicion::Descarga(aviso) => aviso_de_descarga(aviso),
        AvisoDeReposicion::Comprueba { fichero, bytes } => {
            va_a_leer_lo_que_se_midio(fichero, *bytes)
        }
    }
}

/// La primera letra en mayúscula, para empezar una frase con un texto que va en minúscula.
fn con_mayuscula(texto: &str) -> String {
    let mut letras = texto.chars();
    match letras.next() {
        Some(primera) => primera.to_uppercase().chain(letras).collect(),
        None => String::new(),
    }
}

/// Una consulta a Hugging Face falló y la revisión no dejó nada escrito.
pub(crate) fn consulta_fallida_sin_escribir(cual: &str, causa: &str) -> String {
    format!("{cual} falló, y no se ha escrito nada: {causa}")
}

/// Hugging Face no contestó a una petición.
pub(crate) fn hugging_face_no_contesto(url: &str, causa: &dyn std::fmt::Display) -> String {
    format!("Hugging Face no contestó a {url}: {causa}")
}

/// Hugging Face contestó 429: se gastó la cuota de consultas sin cuenta. Con los segundos que
/// faltan para que se renueve, si los dijo.
pub(crate) fn sin_cuota_en_hugging_face(segundos: Option<u64>) -> String {
    let cuando = match segundos {
        Some(segundos) => {
            let minutos = segundos.div_ceil(SEGUNDOS_POR_MINUTO).max(1);
            let minutos = usize::try_from(minutos).unwrap_or(usize::MAX);
            format!(
                "se renueva dentro de {}",
                cantidad(minutos, "minuto", "minutos")
            )
        }
        None => "se renueva cada pocos minutos".to_string(),
    };
    format!("Hugging Face no admite más consultas sin cuenta por ahora: la cuota {cuando}")
}

/// La respuesta de Hugging Face llegó pero no se pudo leer entera.
pub(crate) fn respuesta_sin_leer(url: &str, causa: &dyn std::fmt::Display) -> String {
    format!("la respuesta de {url} no se pudo leer: {causa}")
}

/// Una página de la lista de modelos de Hugging Face no se deja interpretar.
pub(crate) fn lista_de_modelos_que_no_se_entiende(causa: &dyn std::fmt::Display) -> String {
    format!("la lista de modelos no se entiende: {causa}")
}

/// El detalle de un repositorio de Hugging Face no se deja interpretar.
pub(crate) fn detalle_que_no_se_entiende(causa: &dyn std::fmt::Display) -> String {
    format!("el detalle no se entiende: {causa}")
}

/// Una descarga se cortó por un fallo al escribir o leer; añade la causa.
pub(crate) fn descarga_cortada_por(
    llevados: u64,
    total: u64,
    parcial: &Path,
    causa: &dyn std::fmt::Display,
) -> String {
    format!("{}: {causa}", descarga_cortada(llevados, total, parcial))
}

/// El servidor mandó más bytes de los que anunció: la descarga se cortó en el tamaño anunciado y
/// el `.parcial` se borró.
pub(crate) fn descarga_mas_larga(total: u64, parcial: &Path) -> String {
    format!(
        "el servidor mandó más de los {total} bytes anunciados; se cortó ahí y se borró «{}»: lo \
         que llegaba no es el fichero de la lista",
        parcial.display()
    )
}

/// El nombre de un fichero que no se puede usar como ruta dentro de la carpeta de los modelos.
pub(crate) fn nombre_de_fichero_no_valido(
    fichero: &str,
    motivo: &crate::plataforma::nombres::RutaRelativaNoValida,
) -> String {
    format!(
        "el fichero «{}» no se descarga: {motivo}. Su nombre saldría de la carpeta de los modelos \
         o no valdría igual en todos los sistemas",
        fichero.escape_debug()
    )
}

/// La petición de descarga de un fichero falló.
pub(crate) fn descarga_sin_empezar(url: &str, causa: &dyn std::fmt::Display) -> String {
    format!("no se pudo descargar «{url}»: {causa}")
}

/// La lista de candidatos no se pudo pasar a TOML.
pub(crate) fn lista_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("la lista de candidatos no se compone: {causa}")
}

/// La lista de la tabla de modelos no se pudo pasar a TOML.
pub(crate) fn tabla_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("la lista de la tabla de modelos no se compone: {causa}")
}

/// `modelos.toml` no se deja interpretar.
pub(crate) fn tabla_que_no_se_entiende(causa: &dyn std::fmt::Display) -> String {
    format!(
        "«{}» no se entiende: {causa}",
        super::tabla::lista::NOMBRE_DE_LA_LISTA_DE_MODELOS
    )
}

/// El fichero de la lista de candidatos no se deja interpretar.
pub(crate) fn lista_que_no_se_entiende(causa: &dyn std::fmt::Display) -> String {
    format!("«{NOMBRE_DE_LA_LISTA}» no se entiende: {causa}")
}

/// Lo probado en un mes no se pudo pasar a TOML.
pub(crate) fn probados_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("lo probado no se compone: {causa}")
}

/// El fichero de lo probado en un mes no se deja interpretar.
pub(crate) fn probados_que_no_se_entienden(causa: &dyn std::fmt::Display) -> String {
    format!("«{NOMBRE_DE_LO_PROBADO}» no se entiende: {causa}")
}

/// Las retiradas propuestas no se pudieron pasar a TOML.
pub(crate) fn retiradas_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("las retiradas propuestas no se componen: {causa}")
}

/// El fichero de las retiradas propuestas no se deja interpretar.
pub(crate) fn retiradas_que_no_se_entienden(causa: &dyn std::fmt::Display) -> String {
    format!("«{NOMBRE_DE_LAS_RETIRADAS}» no se entiende: {causa}")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::tabla::Resumen;
    use crate::revision::traer::SeQueda;

    #[test]
    fn t13_el_recordatorio_dice_como_pedir_la_tabla_y_cuantos_caben() {
        let sin_tabla = cuerpo_del_recordatorio("Programator", None);
        assert!(sin_tabla.contains("--modelos"), "{sin_tabla}");
        assert!(
            sin_tabla.contains(
                "un encargo para Programator en el canal cuya primera línea sea `modelos:`"
            ),
            "{sin_tabla}"
        );
        assert!(
            sin_tabla.contains("`modelos: probar <repositorio> <fichero>`"),
            "{sin_tabla}"
        );
        // Sin «Para» delante de una forma: en el canal saldría en minúscula y no se atendería.
        assert!(!sin_tabla.contains("Para Programator:"), "{sin_tabla}");
        assert!(!sin_tabla.contains("Según la tabla"), "{sin_tabla}");
        let con_tabla = cuerpo_del_recordatorio(
            "Programator",
            Some(&LaGuardada {
                hecha_el: "2026-11-22T21:00:00".into(),
                caben_enteros: 4,
            }),
        );
        assert!(
            con_tabla.contains(
                "Según la tabla guardada del 2026-11-22 21:00, 4 ficheros caben enteros en la tarjeta"
            ),
            "{con_tabla}"
        );
        assert!(
            recordatorio_en_la_terminal("x", &AvisoEnElCanal::SinIdentidades)
                .contains("identidades_que_ordenan")
        );
    }

    #[test]
    fn t10_el_resumen_de_la_tabla_dice_sus_cuentas_el_elegido_y_la_ruta() {
        let mut hecha = TablaHecha {
            ruta: Path::new("revisiones/modelos/modelos.md").to_path_buf(),
            resumen: Resumen {
                repositorios: 2,
                filas: 5,
                enteros: 1,
                con_ram: 3,
                medidos: 1,
                elegido: Some(("a/b".into(), "b-Q4_K_M.gguf".into())),
            },
            de_donde: DeDonde::Nueva,
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: Vec::new(),
            lista: Default::default(),
        };
        let texto = tabla_hecha(&hecha);
        assert!(
            texto.contains("5 ficheros en 2 repositorios; 1 cabe entero en la tarjeta y 3 con"),
            "{texto}"
        );
        assert!(texto.contains("«b-Q4_K_M.gguf», de a/b"), "{texto}");
        assert!(texto.contains("modelos.md»"), "{texto}");
        assert!(!texto.contains("incompleta"), "{texto}");
        // En plural, «enteros» concuerda con los ficheros.
        hecha.resumen.enteros = 2;
        assert!(
            tabla_hecha(&hecha).contains("; 2 caben enteros en la tarjeta y 3 con"),
            "{}",
            tabla_hecha(&hecha)
        );
        hecha.de_donde = DeDonde::AnteriorPorFallo("sin red".into());
        hecha.sin_pedir = vec!["nvidia".into()];
        hecha.resumen.elegido = None;
        hecha.resumen.medidos = 2;
        assert!(
            tabla_hecha(&hecha).contains("ha medido en esta tarjeta 2 de la tabla, pero el que"),
            "medidos sin elegido"
        );
        hecha.resumen.medidos = 0;
        let texto = tabla_hecha(&hecha);
        assert!(texto.contains("guardada del 2026-11-28 20:00"), "{texto}");
        assert!(texto.contains(": sin red"), "{texto}");
        assert!(texto.contains("faltan nvidia"), "{texto}");
        assert!(
            texto.contains("Ninguno marcado: el banco no ha medido en esta tarjeta ninguno"),
            "{texto}"
        );
        hecha.de_donde = DeDonde::Guardada;
        assert!(tabla_hecha(&hecha).contains("(la guardada del 2026-11-28 20:00)"));
    }

    #[test]
    fn hay_permiso_si_la_lista_nombra_a_alguien() {
        assert_eq!(
            PermisoDeRevision::de(&["Claude 1".to_string()]),
            PermisoDeRevision::Alguien
        );
        assert_eq!(
            PermisoDeRevision::de::<String>(&[]),
            PermisoDeRevision::Nadie
        );
    }

    /// El canal pone en minúscula todo «Para» suelto de lo que publica Programator
    /// (`protocolo::respuesta::neutralizar_para`), y una frase que empieza por «para» queda rara.
    /// Lo que la revisión publica no lleva ninguno.
    #[test]
    fn lo_que_publica_la_revision_no_lleva_un_para_que_el_canal_cambie() {
        let textos = [
            cuerpo_del_recordatorio("Programator", None),
            retirar_el_modelo_en_uso("x.gguf"),
            motor_ajeno(8080),
            que_hacer_sin_modelos(
                &Donde::EnLaInstalacion,
                Path::new("programator.toml"),
                "modelos",
                PermisoDeRevision::Nadie,
            ),
        ];
        for texto in &textos {
            assert_eq!(&crate::protocolo::respuesta::neutralizar_para(texto), texto);
        }
    }

    /// La alternativa de dejar un modelo a mano va en su propio párrafo, detrás de una línea en
    /// blanco.
    #[test]
    fn dejar_un_modelo_a_mano_va_en_su_propio_parrafo() {
        let texto = que_hacer_sin_modelos(
            &Donde::EnLaInstalacion,
            Path::new("programator.toml"),
            "modelos",
            PermisoDeRevision::Nadie,
        );

        assert!(
            texto.contains(
                ".

También puedes dejar tú un modelo"
            ),
            "{texto}"
        );
    }

    fn util(nombre: &str, gana: Vec<Categoria>, en_uso: bool, con_origen: bool) -> Util {
        Util {
            nombre: nombre.into(),
            gana,
            en_uso,
            huella: "h".into(),
            origen: con_origen.then(|| crate::registro::modelo::Origen {
                repositorio: "r/m".into(),
                fichero: "m.gguf".into(),
                tamano: None,
                partes: None,
            }),
        }
    }

    fn diagnostico() -> Categoria {
        Categoria::Clase(crate::banco::resultados::FilaDeDesempeno::Diagnostico)
    }

    fn fichero_limpio() -> Categoria {
        Categoria::Clase(crate::banco::resultados::FilaDeDesempeno::FicheroLimpio)
    }

    const PIDE: &str = "pide «revisión: buscar»";

    #[test]
    fn el_aviso_con_un_modelo_dice_cual_y_en_que_es_el_mejor() {
        let texto = aviso_de_los_que_faltan(
            &[util("JackOD", vec![diagnostico()], false, true)],
            PIDE,
            "modelos",
        )
        .unwrap();
        assert_eq!(
            texto,
            "⚠️ Falta en «modelos» un modelo que, según lo medido en esta tarjeta, es el mejor en \
             algo: «JackOD», el mejor en «Diagnosticar la causa de un fallo». Mientras falte, esos \
             encargos los atiende el mejor de los modelos que sí están.\n\nProgramator no lo \
             descarga por su cuenta. Lo repone la revisión de modelos, que lo baja de nuevo de \
             Hugging Face y comprueba que es el mismo fichero que se midió: pide «revisión: \
             buscar»."
        );
    }

    #[test]
    fn el_aviso_con_varios_los_enumera() {
        let texto = aviso_de_los_que_faltan(
            &[
                util("A", vec![diagnostico()], false, true),
                util("B", vec![fichero_limpio(), diagnostico()], false, true),
                util("C", vec![fichero_limpio()], false, true),
            ],
            PIDE,
            "modelos",
        )
        .unwrap();
        assert!(
            texto.starts_with(
                "⚠️ Faltan en «modelos» 3 modelos que, según lo medido en esta tarjeta, son los \
                 mejores en algo: «A», el mejor en «Diagnosticar la causa de un fallo», «B», el \
                 mejor en «Auditar un fichero que crees limpio, para confirmarlo» y \
                 «Diagnosticar la causa de un fallo» y «C», el mejor en"
            ),
            "{texto}"
        );
        assert!(texto.contains("Mientras falten,"), "{texto}");
        assert!(texto.contains("Programator no los descarga"), "{texto}");
        assert!(texto.contains("Los repone"), "{texto}");
    }

    #[test]
    fn el_aviso_dice_si_es_el_modelo_por_defecto() {
        let solo =
            aviso_de_los_que_faltan(&[util("devstral", vec![], true, true)], PIDE, "modelos")
                .unwrap();
        assert!(
            solo.starts_with(
                "⚠️ Falta en «modelos» un modelo que, según lo medido en esta tarjeta, sigue \
                 haciendo falta: «devstral», que es el modelo por defecto de programator.toml.\n\n"
            ),
            "{solo}"
        );
        assert!(!solo.contains("Mientras"), "{solo}");
        let ganando =
            aviso_de_los_que_faltan(&[util("d", vec![diagnostico()], true, true)], PIDE, "m")
                .unwrap();
        assert!(
            ganando.contains(
                "«d», el mejor en «Diagnosticar la causa de un fallo», que es el modelo por \
                 defecto de programator.toml. Mientras falte"
            ),
            "{ganando}"
        );
    }

    #[test]
    fn el_aviso_explica_que_hacer_con_uno_sin_origen() {
        let texto = aviso_de_los_que_faltan(
            &[
                util("con", vec![diagnostico()], false, true),
                util("sin", vec![diagnostico()], false, false),
            ],
            PIDE,
            "modelos",
        )
        .unwrap();
        let parrafos: Vec<&str> = texto.split("\n\n").collect();
        assert_eq!(parrafos.len(), 3, "{texto}");
        assert_eq!(
            parrafos[2],
            format!(
                "De «sin» no se sabe de qué repositorio salió, así que la revisión no puede \
                 bajarlo: si lo tienes, déjalo en «modelos» con el nombre «sin.gguf» (o, si está \
                 partido en varios ficheros, con «sin» delante del número de cada parte), o retíralo \
                 del registro con «{NOMBRE_DEL_EJECUTABLE} --retirar-modelo sin.gguf»."
            )
        );
    }

    #[test]
    fn fuera_de_la_instalacion_dice_donde_pedir_la_revision() {
        let fuera = Donde::Fuera {
            instalacion: PathBuf::from("C:/programator"),
        };
        let como = como_pedir_la_revision(
            &fuera,
            Path::new("C:/programator/programator.toml"),
            PermisoDeRevision::Alguien,
        );
        let texto =
            aviso_de_los_que_faltan(&[util("a", vec![diagnostico()], false, true)], &como, "m")
                .unwrap();
        assert!(
            texto.contains(
                "que se midió: cierra este Programator, ábrelo en «C:/programator» junto con uno \
                 de los agentes que nombra «identidades_que_ordenan»"
            ),
            "{texto}"
        );
        assert!(
            texto.ends_with("y pídele allí «revisión: buscar»."),
            "{texto}"
        );
    }

    #[test]
    fn sin_utiles_que_falten_no_hay_aviso() {
        assert_eq!(aviso_de_los_que_faltan(&[], PIDE, "modelos"), None);
    }

    /// Qué se le dice a quien no tiene modelos, según dónde esté.
    #[test]
    fn sin_modelos_se_dice_adonde_ir_y_como_dar_permiso() {
        let configuracion = Path::new("inst/programator.toml");
        let fuera = Donde::Fuera {
            instalacion: "inst".into(),
        };

        let desde_fuera = que_hacer_sin_modelos(
            &fuera,
            configuracion,
            "inst/modelos",
            PermisoDeRevision::Alguien,
        );
        assert!(
            desde_fuera.contains("ábrelo en «inst» junto con uno de los agentes"),
            "{desde_fuera}"
        );
        assert!(desde_fuera.contains("«inst»"), "{desde_fuera}");
        assert!(
            desde_fuera.contains("identidades_que_ordenan"),
            "{desde_fuera}"
        );
        assert!(!desde_fuera.contains("dale permiso"), "{desde_fuera}");

        let fuera_sin_nadie = que_hacer_sin_modelos(
            &fuera,
            configuracion,
            "inst/modelos",
            PermisoDeRevision::Nadie,
        );
        assert!(
            fuera_sin_nadie.contains("ábrelo junto con el agente"),
            "{fuera_sin_nadie}"
        );
        assert!(
            fuera_sin_nadie.contains("dale permiso"),
            "{fuera_sin_nadie}"
        );

        let sin_permiso = que_hacer_sin_modelos(
            &Donde::EnLaInstalacion,
            configuracion,
            "inst/modelos",
            PermisoDeRevision::Nadie,
        );
        assert!(!sin_permiso.contains("ábrelo"), "{sin_permiso}");
        assert!(
            sin_permiso.contains("identidades_que_ordenan"),
            "{sin_permiso}"
        );

        let con_permiso = que_hacer_sin_modelos(
            &Donde::EnLaInstalacion,
            configuracion,
            "inst/modelos",
            PermisoDeRevision::Alguien,
        );
        assert!(
            !con_permiso.contains("identidades_que_ordenan"),
            "{con_permiso}"
        );
        assert!(con_permiso.contains("«revisión: buscar»"), "{con_permiso}");
    }
    use std::path::PathBuf;

    fn hecha(anterior: Option<&str>) -> BusquedaHecha {
        BusquedaHecha {
            carpeta: PathBuf::from("revisiones/2026-11"),
            candidatos: 3,
            ya_descargados: 1,
            descartados: 40,
            anterior: anterior.map(str::to_string),
            reposicion: Reposicion::default(),
            tabla: DeDonde::Guardada,
            tabla_hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: Vec::new(),
        }
    }

    #[test]
    fn t11_la_busqueda_dice_de_que_tabla_salen_sus_candidatos() {
        assert!(busqueda_hecha(&hecha(None))
            .contains("salen de la tabla de modelos guardada del 2026-11-28 20:00."));
        let mut por_fallo = hecha(None);
        por_fallo.tabla = DeDonde::AnteriorPorFallo("sin red".into());
        por_fallo.sin_pedir = vec!["nvidia".into()];
        let texto = busqueda_hecha(&por_fallo);
        assert!(
            texto.contains("no se ha podido pedir de nuevo: sin red."),
            "{texto}"
        );
        assert!(texto.contains("faltan nvidia"), "{texto}");
        por_fallo.tabla = DeDonde::Nueva;
        assert!(busqueda_hecha(&por_fallo).contains("pedida ahora (2026-11-28 20:00)"));
    }

    #[test]
    fn la_busqueda_hecha_cuenta_lo_que_faltaba_solo_si_faltaba_algo() {
        assert!(!busqueda_hecha(&hecha(None)).contains("faltaban"));
        let mut con_ausentes = hecha(None);
        con_ausentes.reposicion.fuera_del_registro = vec!["viejo".into()];
        con_ausentes.reposicion.sin_decidir = vec!["dudoso".into()];
        let texto = busqueda_hecha(&con_ausentes);
        assert!(
            texto.starts_with(
                "📦 De los modelos del registro que faltaban en «modelos»: 0 repuestos, 0 sin \
                 poder reponer, 1 fuera del registro y 1 sin decidir."
            ),
            "{texto}"
        );
        assert!(texto.contains("✅ Búsqueda hecha"), "{texto}");
    }

    #[test]
    fn la_busqueda_hecha_dice_las_cuentas_y_donde_esta() {
        let texto = busqueda_hecha(&hecha(None));
        assert!(
            texto.contains("3 candidatos, 1 ya descargados sin medir y 40 descartados"),
            "{texto}"
        );
        assert!(texto.contains("2026-11"), "{texto}");
        assert!(!texto.contains("anterior"), "{texto}");
    }

    #[test]
    fn si_habia_una_busqueda_del_mes_dice_como_se_guardo() {
        let texto = busqueda_hecha(&hecha(Some("candidatos-153012.toml")));
        assert!(texto.contains("«candidatos-153012.toml»"), "{texto}");
    }

    #[test]
    fn cada_aviso_de_la_descarga_dice_lo_suyo() {
        let gib = 1024 * 1024 * 1024;
        let casos = [
            (Aviso::Reanuda { desde: gib }, "se sigue desde ahí"),
            (Aviso::EmpiezaDeCero { tenia: gib }, "se empieza de cero"),
            (
                Aviso::Avance {
                    llevados: gib,
                    total: 2 * gib,
                },
                "1,0 GiB de 2,0 GiB",
            ),
            (Aviso::CompruebaLaHuella, "huella"),
            (
                Aviso::Parte {
                    nombre: "m-00002-of-00003.gguf".into(),
                    puesto: 2,
                    de: 3,
                },
                "Parte 2 de 3: «m-00002-of-00003.gguf»",
            ),
            (
                Aviso::MiraLoQueHay {
                    fichero: "m.gguf".into(),
                },
                "Ya hay un «m.gguf»",
            ),
            (
                Aviso::Movido {
                    desde: "Q4/m.gguf".into(),
                },
                "«Q4/m.gguf»: se ha movido",
            ),
            (
                Aviso::Compartido {
                    con: "o.gguf".into(),
                },
                "comparten",
            ),
            (
                Aviso::Copia {
                    desde: "o.gguf".into(),
                },
                "se copia",
            ),
            (
                Aviso::SinCerrojo {
                    causa: "no admitido".into(),
                },
                "(no admitido); se descarga igual",
            ),
            (
                Aviso::ParcialAntiguo {
                    parcial: "Q4/m.gguf.parcial".into(),
                },
                "«Q4/m.gguf.parcial» es una descarga a medias",
            ),
            (
                Aviso::NoSeMueve {
                    ruta: "Q4/m.gguf".into(),
                },
                "«Q4/m.gguf» lo tiene abierto otro programa",
            ),
            (
                Aviso::NoSeAprovecha {
                    fichero: "o.gguf".into(),
                    causa: "está abierto".into(),
                },
                "«o.gguf» pesa lo mismo, pero no se ha podido comprobar si es el mismo fichero y no se \
                 aprovecha: está abierto.",
            ),
            (
                Aviso::SeQuedaDondeEsta {
                    por_que: PorQueSeQueda::PuedeSerElQueSeUsa {
                        fichero: "Q4/m.gguf".into(),
                        usado: "uso.gguf".into(),
                    },
                },
                "se queda en esa carpeta: «Q4/m.gguf» pesa lo mismo que «uso.gguf»",
            ),
            (
                Aviso::CopiaSobrante {
                    copia: "Q4/m.gguf".into(),
                },
                "«Q4/m.gguf» es una copia de lo que ya está en la carpeta de modelos: sobra",
            ),
            (
                Aviso::ParcialSobrante {
                    parcial: "m.gguf.parcial".into(),
                },
                "«m.gguf.parcial» ya no hace falta",
            ),
        ];
        for (aviso, clave) in casos {
            let texto = aviso_de_descarga(&aviso);
            assert!(texto.contains(clave), "{aviso:?}: {texto}");
        }
    }

    #[test]
    fn cada_motivo_sin_reponer_dice_el_suyo() {
        let se_queda = |por_que| {
            MotivoSinReponer::SeQuedaDondeEsta(SeQueda {
                ruta: "Q4/m1".into(),
                por_que,
            })
        };
        let casos = [
            (MotivoSinReponer::SinOrigen, "de dónde salió"),
            (
                MotivoSinReponer::FalloAlConsultar("sin red".into()),
                "no contestó por su repositorio: sin red",
            ),
            (MotivoSinReponer::YaNoEstaEnElSitio, "ya no está"),
            (MotivoSinReponer::HuellaCambiada, "su huella es otra"),
            (MotivoSinReponer::SinTamano, "tamaño"),
            (MotivoSinReponer::HayOtroFichero, "no se pisa"),
            (
                MotivoSinReponer::FalloAlDescargar("se cortó".into()),
                "falló la descarga: se cortó",
            ),
            (
                MotivoSinReponer::NombreNoValido("lleva un tramo «..»".into()),
                "no vale como fichero de «modelos» (lleva un tramo «..»)",
            ),
            (
                se_queda(PorQueSeQueda::LoBuscaLaConfiguracion {
                    fichero: "m2".into(),
                }),
                "ya está entero en «Q4/m1», donde lo dejó una versión anterior, y no se mueve porque \
                 «programator.toml» usa «m2» ahí",
            ),
            (
                se_queda(PorQueSeQueda::LeLlevaUnEnlace {
                    fichero: "m2".into(),
                    enlace: "e.gguf".into(),
                }),
                "porque «e.gguf», de la carpeta de modelos, es un enlace que lleva a «m2»",
            ),
            (
                se_queda(PorQueSeQueda::PuedeSerElQueSeUsa {
                    fichero: "m2".into(),
                    usado: "uso".into(),
                }),
                "no se mueve porque «m2» pesa lo mismo que «uso», que se usa",
            ),
            (
                se_queda(PorQueSeQueda::NoSeSabe {
                    fichero: "m2".into(),
                    causa: "sin permiso".into(),
                }),
                "no se ha podido mirar «m2», y sin eso no se sabe si algo lo usa ahí: sin permiso",
            ),
            (
                se_queda(PorQueSeQueda::LoTieneAbiertoOtro {
                    fichero: "m2".into(),
                }),
                "porque otro programa tiene abierto «m2»",
            ),
            (
                se_queda(PorQueSeQueda::AbiertoYSinEnlaces {
                    fichero: "m2".into(),
                    causa: "no admitido".into(),
                }),
                "«m2» tampoco se puede compartir con un enlace: no admitido",
            ),
        ];
        for (motivo, clave) in casos {
            let texto = motivo_sin_reponer(&motivo);
            assert!(texto.contains(clave), "{motivo:?}: {texto}");
        }
    }

    #[test]
    fn la_reposicion_dice_que_fichero_baja_de_donde_y_cuanto_pesa() {
        let texto = aviso_de_reposicion(&AvisoDeReposicion::Empieza {
            nombre: "m-Q4_K_M".into(),
            repositorio: "alguien/M-GGUF".into(),
            bytes: 2 * 1024 * 1024 * 1024,
        });
        assert!(
            texto.contains("«m-Q4_K_M» desde «alguien/M-GGUF» (2,0 GiB)"),
            "{texto}"
        );
        let sin_bajar = aviso_de_reposicion(&AvisoDeReposicion::Empieza {
            nombre: "m-Q4_K_M".into(),
            repositorio: "alguien/M-GGUF".into(),
            bytes: 0,
        });
        assert!(sin_bajar.contains("sin bajar nada"), "{sin_bajar}");
        let avance = AvisoDeReposicion::Descarga(Aviso::CompruebaLaHuella);
        assert_eq!(
            aviso_de_reposicion(&avance),
            aviso_de_descarga(&Aviso::CompruebaLaHuella)
        );
    }

    #[test]
    fn la_retirada_por_ausencia_empieza_por_lo_que_faltaba_y_sigue_en_mayuscula() {
        let retirar = ParaRetirar {
            nombre: "b".into(),
            huella_sha256: "huella".into(),
            mejor_nota: 2.0,
            en: Categoria::Familia(crate::banco::ficha::Familia::Uso),
            le_gana: crate::revision::propuesta::Vencedor {
                nombre: "a".into(),
                nota: 4.0,
            },
            le_ganan: vec!["a".into()],
        };
        assert_eq!(
            motivo_de_retirada_por_ausencia(&retirar),
            format!(
                "Faltaba su fichero en «modelos». N{}.",
                &motivo_de_retirada(&retirar)[1..]
            )
        );
        assert_eq!(con_mayuscula("ñandú"), "Ñandú");
        assert_eq!(con_mayuscula(""), "");
    }

    #[test]
    fn la_descarga_hecha_dice_como_pasarle_el_banco() {
        let texto = descarga_hecha(&Descargado {
            ruta: PathBuf::from("modelos/m-Q4_K_M.gguf"),
            bajados: 10,
        });
        assert!(
            texto.contains("--modelo \"modelos/m-Q4_K_M.gguf\""),
            "{texto}"
        );
        // La orden lleva el nombre del ejecutable de este sistema, no
        // «programator» escrito a mano (en Windows es «programator.exe»).
        assert!(
            texto.contains(&format!("«{NOMBRE_DEL_EJECUTABLE} --banco banco --modelo")),
            "{texto}"
        );
    }

    #[test]
    fn la_propuesta_hecha_dice_las_cuentas_y_que_nada_se_retira_sin_orden() {
        let texto = propuesta_hecha(&PropuestaHecha {
            ruta: PathBuf::from("revisiones/2026-11/propuesta.md"),
            se_quedan: 2,
            para_retirar: 1,
            sin_medir: 3,
            anterior: Some("propuesta-150000.md".into()),
            propuesta: crate::revision::propuesta::proponer(&crate::revision::propuesta::Entrada {
                registro: &crate::registro::modelo::Registro::default(),
                tarjeta: "NVIDIA de prueba",
                en_modelos: &[],
                modelo_en_uso: None,
                lo_carga: &crate::revision::propuesta::lo_carga_todo,
            }),
        });
        assert!(
            texto.contains("se quedan 2, se propone retirar 1 y hay 3 sin medir"),
            "{texto}"
        );
        assert!(texto.contains("La propuesta no retira nada"));
        assert!(texto.contains("«propuesta-150000.md»"));
    }

    #[test]
    fn el_motivo_de_retirada_dice_su_mejor_nota_y_quien_le_gana() {
        use crate::banco::resultados::FilaDeDesempeno;
        use crate::revision::propuesta::Vencedor;
        let texto = motivo_de_retirada(&ParaRetirar {
            nombre: "flojo".into(),
            huella_sha256: "huella".into(),
            mejor_nota: 2.5,
            en: Categoria::Familia(crate::banco::ficha::Familia::Uso),
            le_gana: Vencedor {
                nombre: "fuerte".into(),
                nota: 3.0,
            },
            le_ganan: vec!["fuerte".into()],
        });
        assert_eq!(
            texto,
            "no gana ninguna clase ni familia: su mejor nota es 2,5 en «Familia de uso», donde \
             gana fuerte con 3,0"
        );
        assert_eq!(
            nombre_de_categoria(Categoria::Clase(FilaDeDesempeno::Formas)),
            "Auditar buscando formas"
        );
    }

    #[test]
    fn la_retirada_hecha_dice_lo_liberado_y_lo_anotado() {
        let gib = 1024 * 1024 * 1024;
        let con = retirada_hecha(&Retirada {
            ruta: PathBuf::from("modelos/m.gguf"),
            anotadas: 2,
            motivo: "no gana nada".into(),
            liberados: 14 * gib,
            partido: false,
            completo: true,
            borrados: vec!["m.gguf".into()],
            sin_liberar: 0,
        });
        assert!(
            con.contains("14,0 GiB") && con.contains("en 2 entradas"),
            "{con}"
        );
        assert!(con.contains("«no gana nada»"), "{con}");
        let sin = retirada_hecha(&Retirada {
            ruta: PathBuf::from("modelos/m.gguf"),
            anotadas: 0,
            motivo: RETIRADO_POR_ORDEN.into(),
            liberados: gib,
            partido: false,
            completo: true,
            borrados: vec!["m.gguf".into()],
            sin_liberar: 0,
        });
        assert!(sin.contains("No tenía cifras en el registro"), "{sin}");
        assert!(!RETIRADO_POR_ORDEN.contains("Director"));
        assert!(!retirar_el_modelo_en_uso("m.gguf").contains("Director"));
        // Con una sola, en singular.
        let una = retirada_hecha(&Retirada {
            ruta: PathBuf::from("modelos/m.gguf"),
            anotadas: 1,
            motivo: "no gana nada".into(),
            liberados: gib,
            partido: false,
            completo: true,
            borrados: vec!["m.gguf".into()],
            sin_liberar: 0,
        });
        assert!(una.contains("en 1 entrada,"), "{una}");
        let sin_fichero = retirada_hecha(&Retirada {
            ruta: PathBuf::from("modelos/m.gguf"),
            anotadas: 1,
            motivo: "no gana nada".into(),
            liberados: 0,
            partido: false,
            completo: false,
            borrados: Vec::new(),
            sin_liberar: 0,
        });
        assert!(
            sin_fichero.starts_with(
                "🗑️ Retirado «modelos/m.gguf» del registro: su fichero ya no estaba en la carpeta \
                 de modelos, así que no se ha borrado nada.\nAnotado en el registro, en 1 entrada"
            ),
            "{sin_fichero}"
        );
        let sin_borrar = retirada_sin_borrar(
            Path::new("modelos/m.gguf"),
            false,
            &[],
            1,
            &std::io::Error::other("en uso"),
        );
        assert!(sin_borrar.contains("(1 entrada)"), "{sin_borrar}");
        assert!(sin_borrar.contains("Bórralo a mano"), "{sin_borrar}");
    }

    #[test]
    fn la_retirada_de_un_partido_dice_cuantos_ficheros_y_lo_que_sigue_ocupado() {
        let gib = 1024 * 1024 * 1024;
        let texto = retirada_hecha(&Retirada {
            ruta: PathBuf::from("modelos/m-00001-of-00003.gguf"),
            partido: true,
            completo: true,
            borrados: (1..=3)
                .map(|n| format!("m-0000{n}-of-00003.gguf"))
                .collect(),
            anotadas: 1,
            motivo: "no gana nada".into(),
            liberados: 4 * gib,
            sin_liberar: 2 * gib,
        });
        assert!(
            texto.starts_with(
                "🗑️ Retirado «modelos/m-00001-of-00003.gguf» y las demás partes del modelo (3 \
                 ficheros en total): se liberan 4,0 GiB en cuanto ningún programa lo tenga abierto. Otros 2,0 GiB no se cuentan como libres"
            ),
            "{texto}"
        );
        // Al repetir, con el fichero que falló: por el nombre del modelo podría haber otro.
        let sin_borrar = retirada_sin_borrar(
            Path::new("modelos/m-00002-of-00003.gguf"),
            true,
            &["m-00001-of-00003.gguf".to_string()],
            1,
            &std::io::Error::other("en uso"),
        );
        assert!(
            sin_borrar.contains("Antes se ha borrado «m-00001-of-00003.gguf». ")
                && sin_borrar.ends_with("--retirar-modelo m-00002-of-00003.gguf»"),
            "{sin_borrar}"
        );
    }

    /// De uno incompleto se nombra lo que se ha borrado, y no la primera parte si no estaba.
    #[test]
    fn la_retirada_de_un_incompleto_nombra_solo_lo_que_se_ha_borrado() {
        let con = |borrados: Vec<String>| {
            retirada_hecha(&Retirada {
                ruta: PathBuf::from("modelos/m-00001-of-00003.gguf"),
                partido: true,
                completo: false,
                borrados,
                anotadas: 0,
                motivo: "no gana nada".into(),
                liberados: 0,
                sin_liberar: 0,
            })
        };
        let uno = con(vec!["m-00003-of-00003.gguf".into()]);
        assert!(
            uno.starts_with(
                "🗑️ Retirado lo que había del modelo de «modelos/m-00001-of-00003.gguf», que no \
                 estaba completo. Se ha borrado «m-00003-of-00003.gguf»: se liberan"
            ),
            "{uno}"
        );
        let muchos = con((0..FICHEROS_QUE_SE_NOMBRAN + 2)
            .map(|n| format!("p{n}"))
            .collect());
        assert!(
            muchos.contains("«p9» y 2 más") && !muchos.contains("«p10»"),
            "{muchos}"
        );
    }

    #[test]
    fn el_fallo_dice_que_lo_hecho_no_se_deshace_y_no_que_no_se_toco_nada() {
        let texto = fallo(&Error::Revision("sin red".into()));
        assert!(
            texto.starts_with(&format!("🔴 {}.\n", Error::Revision("sin red".into()))),
            "{texto}"
        );
        assert!(
            texto.contains(
                "Lo hecho antes del fallo no se deshace: los modelos que ya se habían bajado o \
                 repuesto siguen en la carpeta de modelos, lo anotado en el registro sigue anotado \
                 y una descarga a medias queda como «.parcial» para reanudarla."
            ),
            "{texto}"
        );
        // Tras reponer o retirar, decir que no se tocó el registro sería falso.
        assert!(!texto.contains("No se ha tocado"), "{texto}");
        assert!(texto.ends_with("de «programator.toml»."), "{texto}");
    }

    use crate::revision::pruebas_comunes::GIB;

    #[test]
    fn el_que_no_cabe_dice_lo_que_pesa_y_lo_que_cabe() {
        let texto = motivo_de_descarte(&MotivoDeDescarte::NoCabe {
            tamano: 13 * GIB,
            cabe: 12 * GIB,
        });
        assert!(
            texto.contains("13,0 GiB") && texto.contains("12,0 GiB"),
            "{texto}"
        );
    }

    #[test]
    fn cada_motivo_tiene_su_frase() {
        let motivos = [
            MotivoDeDescarte::SinTamano,
            MotivoDeDescarte::FueraDePlazo {
                ultima_modificacion: Some("2026-01-01T00:00:00.000Z".into()),
            },
            MotivoDeDescarte::FueraDePlazo {
                ultima_modificacion: None,
            },
            MotivoDeDescarte::YaRegistrado,
            MotivoDeDescarte::RegistradoSinFichero,
            MotivoDeDescarte::PartidoIncompleto {
                que_le_pasa: "falta la parte 2 de 2".into(),
            },
            MotivoDeDescarte::PartidoSinDetalle { partes: 4 },
            MotivoDeDescarte::SinCuantizacion,
        ];
        let claves = [
            "tamaño",
            "2026-01-01",
            "fecha",
            "registro",
            "falta su fichero",
            "falta la parte 2 de 2",
            "--modelos",
            "cuantizaciones",
        ];
        for (motivo, clave) in motivos.iter().zip(claves) {
            let texto = motivo_de_descarte(motivo);
            assert!(texto.contains(clave), "{motivo:?}: {texto}");
        }
    }
}
