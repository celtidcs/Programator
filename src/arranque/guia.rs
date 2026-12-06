//! Preparación y publicación de instrucciones y guía para los demás agentes.

use crate::error::Resultado;
use std::path::Path;

/// Lo que la plantilla de la guía trae escrito donde va la ventana de contexto.
const MARCADOR_CONTEXTO: &str = "{contexto}";

/// Lo que la plantilla de la guía trae escrito donde va la ruta del latido.
const MARCADOR_LATIDO: &str = "{latido}";

/// Lo que la plantilla de la guía trae escrito donde va la carpeta de las copias de `preparar:`.
const MARCADOR_PREPARACION: &str = "{preparacion}";

/// Lo que la plantilla de la guía trae escrito donde va lo más que se copia al preparar, en MiB.
const MARCADOR_TOPE_PREPARACION: &str = "{tope_preparacion}";

/// Lo que la guía cuenta que decide la configuración o lo medido, y no la plantilla.
pub struct DatosDeLaGuia<'a> {
    /// La ventana de una conversación, en tokens: el contexto del motor entre las conversaciones
    /// en paralelo (`config::ventana::ventana_por_conversacion`), que es lo que tiene cada encargo.
    pub ventana: u32,
    /// La ruta del latido como la lee otro agente desde la raíz del proyecto.
    pub latido: &'a str,
    /// La carpeta de las copias de `preparar:`, relativa a la raíz del proyecto.
    pub preparacion: &'a str,
    /// Lo más que se copia al preparar, en MiB (`[preparacion] tope_mib`).
    pub tope_preparacion_mib: u64,
    /// Lo que midió el banco, ya redactado.
    pub desempeno: &'a str,
    pub comprobadores: &'a crate::arnes::verificacion::Comprobadores,
}

/// La guía compuesta a partir del texto de su plantilla: sustituye cada marcador por lo que dicen
/// `datos`. No toca el disco.
pub fn componer_la_guia(plantilla: &str, datos: &DatosDeLaGuia) -> String {
    // El repertorio y el desempeño se componen antes que el contexto: la guía es la única
    // plantilla que trae los tres marcadores, y componer en este orden es lo que la mantiene
    // fiable pieza a pieza en vez de a base de reescribirla a mano cada vez que algo cambia.
    let contenido = crate::arnes::redaccion::componer_guia(plantilla, datos.desempeno);
    let contenido = crate::arnes::normas::componer(&contenido, datos.comprobadores);

    // La ventana la decide el TOML, así que escribirla a mano en la plantilla condena a las dos
    // cifras a divergir: en uso real la guía decía 16.384 y el TOML 32.768, las dos eran ciertas
    // y ninguna decía cuál mandaba. Quien dimensione un encargo lee aquí la que está en vigor.
    // La carpeta y el tope de preparar, igual: los decide `[preparacion]`.
    contenido
        .replace(MARCADOR_CONTEXTO, &datos.ventana.to_string())
        // El nombre del agente y el fichero del latido los decide el TOML: escrita a mano, la
        // ruta decía `.gestor/<agente>/latido.json` y un agente tenía que adivinar la carpeta.
        .replace(MARCADOR_LATIDO, datos.latido)
        .replace(MARCADOR_PREPARACION, datos.preparacion)
        .replace(
            MARCADOR_TOPE_PREPARACION,
            &datos.tope_preparacion_mib.to_string(),
        )
}

/// Deja en el canal la guía que explica a los demás agentes cómo encargarle trabajo: lee la
/// plantilla, la compone con [`componer_la_guia`] y la escribe en `canal/destino`.
///
/// **Se sobrescribe siempre, a diferencia de las normas.** La guía dice qué sabe hacer este modelo,
/// qué no, y dónde miente —se inventa APIs cuando suenan plausibles—. Eso cambia con cada versión
/// del arnés y con cada modelo que se ponga detrás: una guía vieja sería peor que ninguna, porque
/// se leería como vigente.
///
/// La escribe el arnés y no el modelo, que es la única forma de que el aviso sea fiable: si
/// dependiera de que el modelo se acuerde de declarar sus límites, no serviría de nada.
///
/// Errores: [`crate::error::Error::Lectura`] si no se puede leer la plantilla y
/// [`crate::error::Error::Escritura`] si no se puede escribir la guía.
pub fn publicar_guia(
    canal: &Path,
    plantilla: &Path,
    destino: &str,
    datos: &DatosDeLaGuia,
) -> Resultado<()> {
    let contenido = crate::ficheros::leer(plantilla)?;
    crate::ficheros::escribir(&canal.join(destino), &componer_la_guia(&contenido, datos))
}

/// Deja el fichero de instrucciones en su sitio, si aún no está.
///
/// Devuelve `true` si lo escribió. **Nunca sobrescribe**: si el proyecto ya tiene el suyo, ese
/// manda, porque puede llevar las normas que alguien escribió a mano para este proyecto concreto.
/// Es justo al revés que `publicar_guia`, y por un motivo: las instrucciones las acuerda el equipo,
/// la guía la mantiene el arnés.
///
/// Recibe el contenido ya compuesto y la ruta ya calculada: componer es asunto de `arnes::normas` y
/// decidir dónde, de `arnes::espacio`. Aquí solo se escribe.
pub fn instalar_normas(destino: &Path, contenido: &str) -> Resultado<bool> {
    if destino.exists() {
        return Ok(false);
    }

    if let Some(padre) = destino.parent() {
        crate::ficheros::crear_carpeta(padre)?;
    }
    crate::ficheros::escribir(destino, contenido)?;
    Ok(true)
}
