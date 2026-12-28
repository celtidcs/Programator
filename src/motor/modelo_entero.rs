//! Si los ficheros del modelo que se va a cargar están todos y enteros. Lo miran, antes de lanzar el
//! motor, el ciclo, el banco, `--comprobar-motor` y la adopción de una compilación nueva: con un
//! modelo a medias el motor solo diría que no pudo cargarlo, y parecería un fallo suyo.

use std::path::Path;

use super::carpeta_de_modelos::{que_le_falta, texto_de_incompleto};
use super::gguf::fichero_cortado;
use super::mensajes;

/// Por qué no se puede cargar el modelo de `ruta` tal como están sus ficheros: es partido y le falta
/// alguna parte, o alguno está cortado. `None` si están bien, si no está el fichero o si no se
/// entiende por otra cosa: puede ser más nuevo que este lector. Lee solo las cabeceras.
pub fn por_que_no_esta_entero(ruta: &Path) -> Option<String> {
    if let Some(incompleto) = que_le_falta(ruta) {
        return Some(texto_de_incompleto(&incompleto));
    }
    fichero_cortado(ruta).map(|(fichero, causa)| mensajes::modelo_cortado(&fichero, &causa))
}
