//! `--listas-del-motor <fuentes>`: lee de la carpeta de las fuentes de una compilación de
//! llama.cpp sus dos ficheros, escribe las arquitecturas y los pre-tokenizadores que reconoce como
//! van en `motor/compatibles.toml`, y termina. La usa la comprobación diaria en GitHub
//! (`herramientas/motor-diario/`) para componer la entrada de la compilación comprobada.

use crate::CODIGO_DE_FALLO;
use programator::error::Error;
use programator::ficheros;
use programator::motor::compilacion::fuentes::{self, FuentesIrreconocibles};
use programator::motor::mensajes;
use std::path::Path;

/// Por qué no salen las listas: un fichero que no se lee (el error nombra la ruta) o unas fuentes
/// en las que la extracción no encuentra lo que busca.
#[derive(Debug, thiserror::Error)]
enum FalloDeLasListas {
    #[error(transparent)]
    Lectura(#[from] Error),
    #[error(transparent)]
    Fuentes(#[from] FuentesIrreconocibles),
}

/// Escribe las dos listas en la salida y sale con 0; si falta un fichero o una lista sale vacía,
/// lo dice en la salida de error y sale con [`CODIGO_DE_FALLO`].
pub(super) fn escribir(carpeta: &Path) -> ! {
    match listas(carpeta) {
        Ok(texto) => {
            print!("{texto}");
            std::process::exit(0);
        }
        Err(fallo) => {
            eprintln!("{}", mensajes::listas_sin_sacar(&fallo));
            std::process::exit(CODIGO_DE_FALLO);
        }
    }
}

/// Lee las dos fuentes de `carpeta` y compone las listas.
fn listas(carpeta: &Path) -> Result<String, FalloDeLasListas> {
    let llama_arch = ficheros::leer(&carpeta.join(fuentes::FUENTE_DE_LAS_ARQUITECTURAS))?;
    let llama_vocab = ficheros::leer(&carpeta.join(fuentes::FUENTE_DE_LOS_PRE_TOKENIZADORES))?;
    Ok(fuentes::listas_en_toml(&llama_arch, &llama_vocab)?)
}
