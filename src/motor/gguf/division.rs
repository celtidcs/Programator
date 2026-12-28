//! Las claves con que un GGUF dice qué parte es de un modelo partido, y lo que tienen que cumplir
//! para que el motor lo cargue. Puro: qué ficheros hay que abrir y si sus cifras cuadran; abrirlos
//! es cosa del lector.
//!
//! Las escribe `llama-gguf-split` en todas las partes
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/tools/gguf-split/gguf-split.cpp) y las
//! comprueba el motor al cargar
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model-loader.cpp#L602-L758).

use super::lector::{TipoValor, ValorLeido};
use super::mensajes;
use crate::motor::partes::{leer_parte, ParteDeModelo, PRIMERA_PARTE};

/// El número de la parte, desde 0, en 16 bits sin signo.
const CLAVE_DEL_NUMERO: &str = "split.no";
/// Cuántas partes hay, en 16 bits sin signo. En un modelo entero falta, o vale 0 o 1.
const CLAVE_DE_LAS_PARTES: &str = "split.count";
/// Los tensores de todas las partes juntas, en 32 bits con signo.
const CLAVE_DE_LOS_TENSORES: &str = "split.tensors.count";

/// El valor de una clave, o por qué no sirve. `None` si el fichero no la trae.
type Dato = Option<Result<u64, String>>;

/// Lo que un fichero dice de sí mismo como parte de un modelo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Division {
    numero: Dato,
    partes: Dato,
    tensores: Dato,
}

impl Division {
    /// Guarda el valor si la clave es una de las tres. Con otro tipo que el que exige el motor
    /// guarda el fallo: no es lo mismo que si faltara, porque el motor carga un modelo sin
    /// `split.count` y no uno que la trae con otro tipo (`GKV::get_kv` lanza un error).
    pub(super) fn apuntar(&mut self, clave: &str, tipo: TipoValor, valor: &ValorLeido) {
        let (dato, exigido) = match clave {
            CLAVE_DEL_NUMERO => (&mut self.numero, TipoValor::U16),
            CLAVE_DE_LAS_PARTES => (&mut self.partes, TipoValor::U16),
            CLAVE_DE_LOS_TENSORES => (&mut self.tensores, TipoValor::I32),
            _ => return,
        };
        *dato = Some(match valor {
            _ if tipo != exigido => Err(mensajes::clave_con_otro_tipo(clave)),
            ValorLeido::Numero(numero) => Ok(*numero),
            // Del tipo exigido, lo único que el lector no da como número es uno negativo.
            _ => Err(mensajes::clave_negativa(clave)),
        });
    }

    /// Comprueba que el fichero es, por dentro, la parte `numero` (desde 1) de `total`.
    pub(super) fn comprobar(&self, numero: u32, total: u32) -> Result<(), String> {
        let partes = exigir(&self.partes, CLAVE_DE_LAS_PARTES)?;
        if partes != u64::from(total) {
            return Err(mensajes::otro_total_de_partes(partes, total));
        }
        let desde_cero = exigir(&self.numero, CLAVE_DEL_NUMERO)?;
        let por_dentro = desde_cero.saturating_add(u64::from(PRIMERA_PARTE));
        if por_dentro != u64::from(numero) {
            return Err(mensajes::otro_numero_de_parte(por_dentro, numero));
        }
        Ok(())
    }

    /// Comprueba que entre todas las partes hay los tensores que declara la primera.
    pub(super) fn comprobar_los_tensores(&self, leidos: usize) -> Result<(), String> {
        let declarados = exigir(&self.tensores, CLAVE_DE_LOS_TENSORES)?;
        if declarados == leidos as u64 {
            Ok(())
        } else {
            Err(mensajes::otro_total_de_tensores(declarados, leidos))
        }
    }
}

/// El valor de una clave que una parte tiene que traer.
fn exigir(dato: &Dato, clave: &str) -> Result<u64, String> {
    dato.clone()
        .unwrap_or_else(|| Err(mensajes::sin_clave_de_division(clave)))
}

/// De qué juego es la primera parte el fichero `nombre`, o `None` si es un modelo entero.
///
/// Es partido si lo dice su nombre o lo dicen sus claves, y los dos tienen que estar de acuerdo: el
/// motor compone el nombre de las demás partes a partir del de la primera, y si no lo consigue no
/// arranca. Otra parte del juego se rechaza en lugar de leer el juego desde ella, porque el motor
/// tampoco la acepta («model must be loaded with the first split»).
pub(super) fn juego_que_empieza_en<'a>(
    nombre: &'a str,
    division: &Division,
) -> Result<Option<ParteDeModelo<'a>>, String> {
    let segun_las_claves = division.partes.clone().transpose()?.unwrap_or(0);
    let parte = match leer_parte(nombre).filter(|parte| es_de_varias(u64::from(parte.total))) {
        Some(parte) => parte,
        None if es_de_varias(segun_las_claves) => {
            return Err(mensajes::partido_sin_nombre_de_parte(segun_las_claves));
        }
        None => return Ok(None),
    };
    if parte.numero != PRIMERA_PARTE {
        return Err(mensajes::no_es_la_primera_parte(
            parte.numero,
            parte.total,
            &parte.nombre_de_la_parte(PRIMERA_PARTE),
        ));
    }
    if nombre != parte.nombre_de_la_parte(PRIMERA_PARTE) {
        return Err(mensajes::partido_sin_nombre_de_parte(u64::from(
            parte.total,
        )));
    }
    division.comprobar(parte.numero, parte.total)?;
    Ok(Some(parte))
}

/// Con una sola parte, o ninguna, el motor trata el fichero como un modelo entero (`n_split > 1`).
fn es_de_varias(partes: u64) -> bool {
    partes > u64::from(PRIMERA_PARTE)
}
