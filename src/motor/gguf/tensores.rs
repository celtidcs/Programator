//! Tabla de tensores de un GGUF: qué capa pesa cuánto. Vive separado de `gguf/mod.rs` porque la
//! cabecera y la tabla de tensores son dos secciones distintas del fichero, y separarlas deja a
//! cada módulo hablando de una sola cosa.

use super::super::tipos_tensor::{bytes_de_tensor, tipo_tensor};
use super::error_gguf;
use super::lector::LectorAcotado;
use super::mensajes;
use crate::error::Resultado;
use std::io::Read;
use std::path::Path;

/// Tope de dimensiones por tensor. ggml admite cuatro; ocho da margen a un formato futuro sin
/// aceptar que un fichero corrupto pida reservar un vector enorme.
const LIMITE_DIMENSIONES: u32 = 8;

/// Tope de entradas de la tabla de tensores. Un modelo de 70B ronda el millar; cien mil es
/// generoso sin dejar que un contador inventado obligue a iterar sin fin.
pub(super) const LIMITE_NUMERO_TENSORES: u64 = 100_000;

/// Alineación por defecto del bloque de datos cuando el GGUF no trae `general.alignment`. La fija
/// la especificación del formato.
const ALINEACION_POR_DEFECTO: u64 = 32;

/// Proyecciones de las FFN que llama.cpp reconoce en los expertos: `LLM_FFN_EXPS_REGEX`,
/// `\.ffn_(up|down|gate|gate_up)_(ch|)exps`, en `common/common.h:1304` de b13368 (igual que en
/// b10993 y b12977).
const PROYECCIONES_DE_EXPERTOS: [&str; 4] = ["up", "down", "gate", "gate_up"];

/// Finales que admite ese mismo patrón tras la proyección: `_(ch|)exps`.
const FINALES_DE_EXPERTOS: [&str; 2] = ["_exps", "_chexps"];

/// Proyecciones de las FFN densas: `LLM_FFN_DENSE_REGEX`, `\.ffn_(up|down|gate)\.`, en
/// `common/common.h:1306` de b13368 (igual que en b10993 y b12977).
const PROYECCIONES_DENSAS: [&str; 3] = ["up", "down", "gate"];

/// Qué opción de llama.cpp puede mandar un tensor a la CPU por capas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaseDeTensor {
    /// Pesos de los expertos de un modelo de mezcla: los mueve `--n-cpu-moe`.
    Experto,
    /// Pesos de la FFN de un modelo denso: los mueve `--n-cpu-ffn`.
    FfnDensa,
    /// Todo lo demás: atención, normalizaciones, enrutador, expertos compartidos y lo que no es de
    /// ninguna capa.
    Otro,
}

/// Un tensor del modelo, con lo que hace falta para decidir dónde se carga.
#[derive(Debug, Clone, PartialEq)]
pub struct TensorDelModelo {
    /// Nombre tal y como lo trae el GGUF, por ejemplo `blk.3.ffn_up.weight`.
    pub nombre: String,
    /// Bytes que ocupan sus pesos.
    pub bytes: u64,
    /// Capa a la que pertenece, si pertenece a alguna.
    pub capa: Option<usize>,
}

impl TensorDelModelo {
    /// La clase del tensor, tal y como la reconocen los patrones de llama.cpp.
    pub fn clase(&self) -> ClaseDeTensor {
        clase_de(&self.nombre)
    }
}

/// El peso del modelo, repartido por donde va a acabar cargándose.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PesoDelModelo {
    /// Cada tensor, en el orden de la tabla del GGUF.
    pub tensores: Vec<TensorDelModelo>,
    /// Bytes de cada capa repetida, indexados por su número. Sale de `tensores`.
    pub por_capa: Vec<u64>,
    /// Bytes de todo lo que no pertenece a ninguna capa: embeddings, salida y normalización final.
    /// Sale de `tensores`.
    pub fuera_de_capa: u64,
    /// Bytes que van delante del bloque de datos: en un fichero, la posición de su primer byte; en
    /// un modelo partido, la suma de los de todas sus partes.
    pub inicio_datos: u64,
    /// Byte siguiente al último tensor, medido desde `inicio_datos`; en un modelo partido, la suma
    /// de los de todas sus partes.
    pub fin_datos: u64,
}

/// La tabla de tensores de un fichero, que puede ser un modelo entero o una de sus partes.
pub(super) struct TablaDeTensores {
    /// Cada tensor, en el orden de la tabla.
    pub(super) tensores: Vec<TensorDelModelo>,
    /// Posición del primer byte del bloque de datos.
    pub(super) inicio_datos: u64,
    /// Byte siguiente al último tensor, medido desde `inicio_datos`.
    pub(super) fin_datos: u64,
}

/// Los tensores de la capa de entrada, que llama.cpp deja siempre en la memoria del equipo: los de
/// `LLM_TENSOR_LAYER_INPUT` en `src/llama-arch.cpp`
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-arch.cpp#L993, nombres en
/// #L553-933), que `load_tensors` asigna a la CPU «porque subirlos aporta muy poco»
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1968-1970).
const TENSORES_DE_LA_ENTRADA: [&str; 8] = [
    "token_embd",
    "position_embd",
    "token_types",
    "value_embd",
    "per_layer_token_embd",
    "masked_embd_centroids",
    "masked_embd_ordering",
    "mask_embd",
];

/// El tensor de la salida. Si el modelo no lo trae, llama.cpp usa una copia de `token_embd` en su
/// lugar, en el dispositivo de la salida (`TENSOR_DUPLICATED` en `load_tensors`).
const TENSOR_DE_LA_SALIDA: &str = "output.weight";

/// El tensor de los embeddings de entrada, que hace de salida cuando no hay `output.weight`.
const TENSOR_DE_LOS_EMBEDDINGS: &str = "token_embd.weight";

impl PesoDelModelo {
    /// El peso del modelo que forman las tablas de todos sus ficheros, en orden. Las capas se suman
    /// al final porque los tensores de una pueden estar en varias partes.
    pub(super) fn de_las_tablas(tablas: Vec<TablaDeTensores>) -> Self {
        let mut pesos = PesoDelModelo::default();
        for tabla in tablas {
            pesos.inicio_datos = pesos.inicio_datos.saturating_add(tabla.inicio_datos);
            pesos.fin_datos = pesos.fin_datos.saturating_add(tabla.fin_datos);
            pesos.tensores.extend(tabla.tensores);
        }
        (pesos.por_capa, pesos.fuera_de_capa) = agregar_por_capa(&pesos.tensores);
        pesos
    }

    /// Bytes de la capa de entrada, que se queda siempre en la memoria del equipo.
    pub fn bytes_de_la_entrada(&self) -> u64 {
        self.tensores
            .iter()
            .filter(|tensor| tensor.capa.is_none() && es_de_la_entrada(&tensor.nombre))
            .fold(0u64, |suma, tensor| suma.saturating_add(tensor.bytes))
    }

    /// Bytes que suben a la tarjeta con la capa de salida, en cuanto `--n-gpu-layers` pasa de cero:
    /// lo que no es de ninguna capa ni de la entrada, más la copia de `token_embd` si el modelo no
    /// trae `output.weight`.
    pub fn bytes_de_la_salida(&self) -> u64 {
        let propia = self
            .fuera_de_capa
            .saturating_sub(self.bytes_de_la_entrada());
        let tiene_salida = self
            .tensores
            .iter()
            .any(|tensor| tensor.nombre == TENSOR_DE_LA_SALIDA);
        if tiene_salida {
            return propia;
        }
        let copia = self
            .tensores
            .iter()
            .filter(|tensor| tensor.nombre == TENSOR_DE_LOS_EMBEDDINGS)
            .fold(0u64, |suma, tensor| suma.saturating_add(tensor.bytes));
        propia.saturating_add(copia)
    }
}

/// Si el tensor `nombre`, de fuera de las capas, es de la capa de entrada.
fn es_de_la_entrada(nombre: &str) -> bool {
    let base = nombre.split_once('.').map_or(nombre, |(base, _)| base);
    TENSORES_DE_LA_ENTRADA.contains(&base)
}

/// A qué capa pertenece un tensor, si es que pertenece a alguna. Los tensores de capa se llaman
/// `blk.<n>.<lo que sea>`; el resto —`token_embd.weight`, `output.weight`, `output_norm.weight`—
/// no son de ninguna.
fn capa_de(nombre: &str) -> Option<usize> {
    let (numero, _) = partir_en_capa(nombre)?;
    Some(numero)
}

/// Separa `blk.<n>.<resto>` en el número de capa y el resto, sin el punto que los une.
fn partir_en_capa(nombre: &str) -> Option<(usize, &str)> {
    let resto = nombre.strip_prefix("blk.")?;
    let (numero, cola) = resto.split_once('.')?;
    Some((numero.parse::<usize>().ok()?, cola))
}

/// La clase de un tensor por su nombre. Reproduce los dos patrones de llama.cpp, que se buscan
/// tras `blk\.<n>`: el de los expertos no exige nada detrás de `exps`; el de las FFN densas
/// exige el punto que sigue a la proyección, así que `ffn_gate_up` o `ffn_up_shexp` no cuentan.
pub fn clase_de(nombre: &str) -> ClaseDeTensor {
    let Some((_, cola)) = partir_en_capa(nombre) else {
        return ClaseDeTensor::Otro;
    };
    let Some(proyeccion) = cola.strip_prefix("ffn_") else {
        return ClaseDeTensor::Otro;
    };
    let es_experto = PROYECCIONES_DE_EXPERTOS.iter().any(|p| {
        proyeccion
            .strip_prefix(p)
            .is_some_and(|fin| FINALES_DE_EXPERTOS.iter().any(|f| fin.starts_with(f)))
    });
    if es_experto {
        return ClaseDeTensor::Experto;
    }
    let es_densa = PROYECCIONES_DENSAS.iter().any(|p| {
        proyeccion
            .strip_prefix(p)
            .is_some_and(|fin| fin.starts_with('.'))
    });
    if es_densa {
        ClaseDeTensor::FfnDensa
    } else {
        ClaseDeTensor::Otro
    }
}

/// Suma los tensores por capa y aparte lo que no es de ninguna.
fn agregar_por_capa(tensores: &[TensorDelModelo]) -> (Vec<u64>, u64) {
    let mut por_capa: Vec<u64> = Vec::new();
    let mut fuera_de_capa = 0u64;
    for tensor in tensores {
        match tensor.capa {
            Some(capa) => {
                if capa >= por_capa.len() {
                    por_capa.resize(capa + 1, 0);
                }
                por_capa[capa] = por_capa[capa].saturating_add(tensor.bytes);
            }
            None => fuera_de_capa = fuera_de_capa.saturating_add(tensor.bytes),
        }
    }
    (por_capa, fuera_de_capa)
}

/// Lee la tabla de `numero_tensores` tensores que sigue a la cabecera. Sigue sin tocar un solo byte
/// de los pesos: se detiene donde empieza el bloque de datos.
///
/// `alineacion` es la que declara este mismo fichero, que es la que usa el motor en cada parte;
/// `numero_capas`, las que declara el modelo, que en uno partido solo lo dice la primera.
pub(super) fn leer_tensores_de<R: Read>(
    lector: &mut LectorAcotado<R>,
    numero_tensores: u64,
    alineacion: Option<u64>,
    numero_capas: Option<u64>,
    ruta: &Path,
) -> Resultado<TablaDeTensores> {
    let mut tensores = Vec::new();
    let mut fin_datos = 0u64;

    // `LIMITE_NUMERO_TENSORES` acota cuántos tensores hay, no qué índice de capa declara cada
    // uno: un solo tensor llamado «blk.4000000000.w» pasaría ese límite igual y provocaría un
    // `resize` de miles de millones de posiciones (varios GiB puestos a cero, y el asignador
    // aborta el proceso antes de que haya ocasión de capturar nada). El tope real de capas es
    // `numero_capas` (`block_count`), que la cabecera ya declara; si el GGUF no la trae, no hay
    // ningún dato de la propia cabecera con el que acotar, así que se reutiliza
    // `LIMITE_NUMERO_TENSORES`: no puede haber más capas que tensores.
    //
    // Pero `numero_capas` sale del propio fichero y nadie la acota: un GGUF puede mentir a la vez
    // en `block_count` (poniendo, por ejemplo, 5 000 000 000) y en el índice de un tensor (uno
    // menor que esa mentira pero igualmente descomunal), y ese segundo tensor pasaría la guarda de
    // más abajo sin problema. Por eso el tope declarado se recorta también contra
    // `LIMITE_NUMERO_TENSORES`: un modelo no puede tener más capas que tensores, así que el
    // recorte no rechaza nada legítimo. El recorte tiene además un segundo efecto: con
    // `block_count = u64::MAX` y un tensor `blk.18446744073709551614.w`, `capa + 1` daría
    // exactamente `usize::MAX` sin desbordar, y `Vec::resize` entraría en pánico por
    // desbordamiento de capacidad en vez de que la guarda lo rechace antes; con el recorte, el
    // tope nunca pasa de `LIMITE_NUMERO_TENSORES` y la guarda atrapa el índice mucho antes de
    // llegar al `resize`.
    let tope_capas = numero_capas
        .unwrap_or(LIMITE_NUMERO_TENSORES)
        .min(LIMITE_NUMERO_TENSORES);

    for _ in 0..numero_tensores {
        let nombre = lector.leer_cadena(ruta)?;
        let numero_dimensiones = lector.leer_u32(ruta)?;
        if numero_dimensiones > LIMITE_DIMENSIONES {
            return Err(error_gguf(
                ruta,
                mensajes::demasiadas_dimensiones(&nombre, numero_dimensiones, LIMITE_DIMENSIONES),
            ));
        }
        let mut dimensiones = Vec::with_capacity(numero_dimensiones as usize);
        for _ in 0..numero_dimensiones {
            dimensiones.push(lector.leer_u64(ruta)?);
        }
        let codigo = lector.leer_u32(ruta)?;
        let tipo = tipo_tensor(codigo).ok_or_else(|| {
            error_gguf(ruta, mensajes::tipo_de_tensor_desconocido(&nombre, codigo))
        })?;
        let desplazamiento = lector.leer_u64(ruta)?;

        let bytes = bytes_de_tensor(&dimensiones, tipo)
            .ok_or_else(|| error_gguf(ruta, mensajes::dimensiones_desbordadas(&nombre)))?;

        let fin = desplazamiento
            .checked_add(bytes)
            .ok_or_else(|| error_gguf(ruta, mensajes::desplazamiento_desbordado(&nombre)))?;
        fin_datos = fin_datos.max(fin);

        let capa = capa_de(&nombre);
        if let Some(capa) = capa {
            // Acotar antes de reservar: sin esto, `capa + 1` de `agregar_por_capa` desbordaría
            // con `blk.18446744073709551615.w`, y con índices grandes pero no desbordantes su
            // `resize` reservaría gigabytes o abortaría el proceso directamente.
            if capa as u64 >= tope_capas {
                return Err(error_gguf(
                    ruta,
                    mensajes::capa_de_mas(&nombre, capa, numero_capas, LIMITE_NUMERO_TENSORES),
                ));
            }
        }
        tensores.push(TensorDelModelo {
            nombre,
            bytes,
            capa,
        });
    }

    let alineacion = alineacion
        .filter(|a| *a > 0)
        .unwrap_or(ALINEACION_POR_DEFECTO);
    // La alineación la dice el fichero: una que llevaría el comienzo de los datos más allá de
    // un u64 es un fichero roto, no una cifra que redondear.
    let inicio_datos = lector
        .posicion()
        .checked_next_multiple_of(alineacion)
        .ok_or_else(|| error_gguf(ruta, mensajes::alineacion_desbordada(alineacion)))?;

    Ok(TablaDeTensores {
        tensores,
        inicio_datos,
        fin_datos,
    })
}

/// Constructores de GGUF sintéticos. Existe solo en compilación de pruebas —no es API del
/// proyecto— y está aquí y no dentro de `mod pruebas` porque las pruebas de `motor::encaje`
/// también necesitan un fichero que leer.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use super::{bytes_de_tensor, tipo_tensor, ALINEACION_POR_DEFECTO};
    use std::io::Write;

    /// Tipos de valor GGUF que la utilidad de pruebas sabe escribir. Cubre los doce tipos de la
    /// especificación (0-12, sin el 9 salvo como wrapper de array) más el caso «cadena con
    /// longitud falsa», que se usa para simular ataques.
    #[derive(Clone)]
    pub(crate) enum ValorPrueba {
        U8(u8),
        I8(i8),
        U16(u16),
        I16(i16),
        U32(u32),
        I32(i32),
        F32(f32),
        Logico(bool),
        Cadena(String),
        U64(u64),
        I64(i64),
        F64(f64),
        ListaU32(Vec<u32>),
        ListaI32(Vec<i32>),
        ListaLogica(Vec<bool>),
        ListaDeCadenas(Vec<String>),
    }

    pub(crate) fn codigo_tipo(valor: &ValorPrueba) -> u32 {
        match valor {
            ValorPrueba::U8(_) => 0,
            ValorPrueba::I8(_) => 1,
            ValorPrueba::U16(_) => 2,
            ValorPrueba::I16(_) => 3,
            ValorPrueba::U32(_) => 4,
            ValorPrueba::I32(_) => 5,
            ValorPrueba::F32(_) => 6,
            ValorPrueba::Logico(_) => 7,
            ValorPrueba::Cadena(_) => 8,
            ValorPrueba::ListaU32(_)
            | ValorPrueba::ListaI32(_)
            | ValorPrueba::ListaLogica(_)
            | ValorPrueba::ListaDeCadenas(_) => 9,
            ValorPrueba::U64(_) => 10,
            ValorPrueba::I64(_) => 11,
            ValorPrueba::F64(_) => 12,
        }
    }

    pub(crate) fn escribir_cadena(contenido: &mut Vec<u8>, texto: &str) {
        contenido.extend_from_slice(&(texto.len() as u64).to_le_bytes());
        contenido.extend_from_slice(texto.as_bytes());
    }

    pub(crate) fn escribir_valor(contenido: &mut Vec<u8>, valor: &ValorPrueba) {
        match valor {
            ValorPrueba::U8(v) => contenido.push(*v),
            ValorPrueba::I8(v) => contenido.push(*v as u8),
            ValorPrueba::U16(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::I16(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::U32(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::I32(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::F32(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::Logico(v) => contenido.push(if *v { 1 } else { 0 }),
            ValorPrueba::Cadena(v) => escribir_cadena(contenido, v),
            ValorPrueba::U64(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::I64(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::F64(v) => contenido.extend_from_slice(&v.to_le_bytes()),
            ValorPrueba::ListaU32(elementos) => {
                contenido.extend_from_slice(&4u32.to_le_bytes()); // tipo de elemento: U32
                contenido.extend_from_slice(&(elementos.len() as u64).to_le_bytes());
                for elemento in elementos {
                    contenido.extend_from_slice(&elemento.to_le_bytes());
                }
            }
            ValorPrueba::ListaI32(elementos) => {
                contenido.extend_from_slice(&5u32.to_le_bytes()); // tipo de elemento: I32
                contenido.extend_from_slice(&(elementos.len() as u64).to_le_bytes());
                for elemento in elementos {
                    contenido.extend_from_slice(&elemento.to_le_bytes());
                }
            }
            ValorPrueba::ListaLogica(elementos) => {
                contenido.extend_from_slice(&7u32.to_le_bytes()); // tipo de elemento: BOOL
                contenido.extend_from_slice(&(elementos.len() as u64).to_le_bytes());
                for elemento in elementos {
                    contenido.push(u8::from(*elemento));
                }
            }
            ValorPrueba::ListaDeCadenas(elementos) => {
                contenido.extend_from_slice(&8u32.to_le_bytes()); // tipo de elemento: STRING
                contenido.extend_from_slice(&(elementos.len() as u64).to_le_bytes());
                for elemento in elementos {
                    escribir_cadena(contenido, elemento);
                }
            }
        }
    }

    pub(crate) fn escribir_par(contenido: &mut Vec<u8>, clave: &str, valor: &ValorPrueba) {
        escribir_cadena(contenido, clave);
        contenido.extend_from_slice(&codigo_tipo(valor).to_le_bytes());
        escribir_valor(contenido, valor);
    }

    /// Compone una cabecera GGUF válida a partir de la lista de pares clave-valor dada.
    pub(crate) fn cabecera_valida(pares: &[(&str, ValorPrueba)]) -> Vec<u8> {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"GGUF");
        contenido.extend_from_slice(&3u32.to_le_bytes()); // versión 3, la actual
        contenido.extend_from_slice(&0u64.to_le_bytes()); // cero tensores: no hace falta ninguno
        contenido.extend_from_slice(&(pares.len() as u64).to_le_bytes());
        for (clave, valor) in pares {
            escribir_par(&mut contenido, clave, valor);
        }
        contenido
    }

    /// Un tensor tal y como lo escribe la utilidad de pruebas.
    #[derive(Clone)]
    pub(crate) struct TensorPrueba {
        pub(crate) nombre: String,
        pub(crate) dimensiones: Vec<u64>,
        pub(crate) tipo: u32,
    }

    pub(crate) fn escribir_tensor(contenido: &mut Vec<u8>, tensor: &TensorPrueba, offset: u64) {
        escribir_cadena(contenido, &tensor.nombre);
        contenido.extend_from_slice(&(tensor.dimensiones.len() as u32).to_le_bytes());
        for dimension in &tensor.dimensiones {
            contenido.extend_from_slice(&dimension.to_le_bytes());
        }
        contenido.extend_from_slice(&tensor.tipo.to_le_bytes());
        contenido.extend_from_slice(&offset.to_le_bytes());
    }

    /// Compone un GGUF completo y coherente: cabecera, tabla de tensores, relleno hasta la
    /// alineación y tantos bytes de datos como digan los tensores. Los desplazamientos se calculan
    /// en orden, cada uno alineado, igual que los escribe un cuantizador real.
    pub(crate) fn fichero_con_tensores(
        pares: &[(&str, ValorPrueba)],
        tensores: &[TensorPrueba],
        alineacion: u64,
    ) -> Vec<u8> {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"GGUF");
        contenido.extend_from_slice(&3u32.to_le_bytes());
        contenido.extend_from_slice(&(tensores.len() as u64).to_le_bytes());
        contenido.extend_from_slice(&(pares.len() as u64).to_le_bytes());
        for (clave, valor) in pares {
            escribir_par(&mut contenido, clave, valor);
        }

        let mut offset = 0u64;
        let mut fin_datos = 0u64;
        for tensor in tensores {
            // Un tipo desconocido o unas dimensiones que desbordan cuentan como cero bytes de
            // datos, y no como un pánico: esta utilidad tiene que poder escribir justo los
            // ficheros imposibles con los que se comprueba que el lector los rechaza.
            let bytes = tipo_tensor(tensor.tipo)
                .and_then(|tipo| bytes_de_tensor(&tensor.dimensiones, tipo))
                .unwrap_or(0);
            escribir_tensor(&mut contenido, tensor, offset);
            fin_datos = offset + bytes;
            offset = fin_datos.div_ceil(alineacion) * alineacion;
        }

        let relleno = (alineacion - (contenido.len() as u64 % alineacion)) % alineacion;
        contenido.extend(std::iter::repeat_n(0u8, relleno as usize));
        contenido.extend(std::iter::repeat_n(0u8, fin_datos as usize));
        contenido
    }

    pub(crate) fn escribir_temporal(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("modelo.gguf");
        let mut fichero = std::fs::File::create(&ruta).unwrap();
        fichero.write_all(bytes).unwrap();
        (carpeta, ruta)
    }

    /// Un fichero de un modelo partido, con las claves y los tensores que va a llevar.
    pub(crate) struct ParteDePrueba {
        pub(crate) fichero: String,
        pub(crate) pares: Vec<(&'static str, ValorPrueba)>,
        pub(crate) tensores: Vec<TensorPrueba>,
    }

    impl ParteDePrueba {
        /// Cambia el valor de una clave, o la quita con `None`.
        pub(crate) fn poner(&mut self, clave: &'static str, valor: Option<ValorPrueba>) {
            self.pares.retain(|(otra, _)| *otra != clave);
            self.pares.extend(valor.map(|valor| (clave, valor)));
        }

        /// La que declara la propia parte, o la de la especificación.
        fn alineacion(&self) -> u64 {
            self.pares
                .iter()
                .find_map(|(clave, valor)| match (*clave, valor) {
                    ("general.alignment", ValorPrueba::U32(alineacion)) => Some(*alineacion),
                    _ => None,
                })
                .map_or(ALINEACION_POR_DEFECTO, u64::from)
        }
    }

    /// Parte un modelo como `llama-gguf-split`: `reparto` dice cuántos tensores van a cada fichero,
    /// los metadatos van solo en el primero y las claves `split.*`, en todos.
    pub(crate) fn partir(
        pares: &[(&'static str, ValorPrueba)],
        tensores: &[TensorPrueba],
        reparto: &[usize],
    ) -> Vec<ParteDePrueba> {
        assert_eq!(reparto.iter().sum::<usize>(), tensores.len());
        let mut quedan = tensores;
        reparto
            .iter()
            .enumerate()
            .map(|(numero, cuantos)| {
                let (suyos, resto) = quedan.split_at(*cuantos);
                quedan = resto;
                let mut de_la_parte = if numero == 0 { pares.to_vec() } else { vec![] };
                de_la_parte.extend([
                    ("split.no", ValorPrueba::U16(numero as u16)),
                    ("split.count", ValorPrueba::U16(reparto.len() as u16)),
                    (
                        "split.tensors.count",
                        ValorPrueba::I32(tensores.len() as i32),
                    ),
                ]);
                ParteDePrueba {
                    fichero: format!("modelo-{:05}-of-{:05}.gguf", numero + 1, reparto.len()),
                    pares: de_la_parte,
                    tensores: suyos.to_vec(),
                }
            })
            .collect()
    }

    /// Escribe las partes en una carpeta temporal y devuelve la ruta de la primera.
    pub(crate) fn escribir_partes(
        partes: &[ParteDePrueba],
    ) -> (tempfile::TempDir, std::path::PathBuf) {
        let carpeta = tempfile::tempdir().unwrap();
        for parte in partes {
            let bytes = fichero_con_tensores(&parte.pares, &parte.tensores, parte.alineacion());
            std::fs::write(carpeta.path().join(&parte.fichero), bytes).unwrap();
        }
        let primera = carpeta.path().join(&partes[0].fichero);
        (carpeta, primera)
    }

    pub(crate) fn pares_llama_completos() -> Vec<(&'static str, ValorPrueba)> {
        vec![
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("general.name", ValorPrueba::Cadena("Devstral-24B".into())),
            ("general.file_type", ValorPrueba::U32(2)),
            ("llama.block_count", ValorPrueba::U32(40)),
            ("llama.embedding_length", ValorPrueba::U32(5120)),
            ("llama.attention.head_count", ValorPrueba::U32(32)),
            ("llama.attention.head_count_kv", ValorPrueba::U32(8)),
            ("llama.context_length", ValorPrueba::U32(131072)),
        ]
    }

    /// Un GGUF mínimo pero coherente, pensado para las pruebas de `motor::encaje`: cuatro capas de
    /// 1 MiB, 256 KiB fuera de capa, y una cabecera de llama con 4 capas, 512 de embedding, 8
    /// cabezas de atención y 2 de KV (así `dim_cabeza` sale 64 redondo).
    // Se construyó antes de que existiera `motor::encaje`, que es quien lo usa.
    #[allow(dead_code)]
    pub(crate) fn gguf_de_juguete() -> (tempfile::TempDir, std::path::PathBuf) {
        gguf_de_juguete_de("llama")
    }

    /// El mismo GGUF de juguete con la arquitectura `arquitectura` en la cabecera.
    pub(crate) fn gguf_de_juguete_de(
        arquitectura: &str,
    ) -> (tempfile::TempDir, std::path::PathBuf) {
        let un_mib = 1024 * 1024 / 4; // en elementos F32, que ocupan cuatro bytes cada uno
        let tensores: Vec<TensorPrueba> = (0..4)
            .map(|capa| TensorPrueba {
                nombre: format!("blk.{capa}.attn_q.weight"),
                dimensiones: vec![un_mib],
                tipo: 0,
            })
            .chain(std::iter::once(TensorPrueba {
                nombre: "token_embd.weight".to_string(),
                dimensiones: vec![256 * 1024 / 4],
                tipo: 0,
            }))
            .collect();

        let clave = |sufijo: &str| format!("{arquitectura}.{sufijo}");
        let claves = [
            clave("block_count"),
            clave("embedding_length"),
            clave("attention.head_count"),
            clave("attention.head_count_kv"),
            clave("context_length"),
        ];
        let pares = vec![
            (
                "general.architecture",
                ValorPrueba::Cadena(arquitectura.into()),
            ),
            (claves[0].as_str(), ValorPrueba::U32(4)),
            (claves[1].as_str(), ValorPrueba::U32(512)),
            (claves[2].as_str(), ValorPrueba::U32(8)),
            (claves[3].as_str(), ValorPrueba::U32(2)),
            (claves[4].as_str(), ValorPrueba::U32(32_768)),
        ];

        escribir_temporal(&fichero_con_tensores(&pares, &tensores, 32))
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::leer_modelo;
    use super::pruebas_apoyo::*;
    use super::{clase_de, ClaseDeTensor, PesoDelModelo, TensorDelModelo};
    use crate::error::Error;

    fn tensor(nombre: &str, dimensiones: &[u64], tipo: u32) -> TensorPrueba {
        TensorPrueba {
            nombre: nombre.to_string(),
            dimensiones: dimensiones.to_vec(),
            tipo,
        }
    }

    /// Un modelo ya pesado con estos tensores: los de nombre `blk.<n>.` son de la capa `n`.
    fn pesado(tensores: &[(&str, u64)]) -> PesoDelModelo {
        let tensores: Vec<TensorDelModelo> = tensores
            .iter()
            .map(|(nombre, bytes)| TensorDelModelo {
                nombre: nombre.to_string(),
                bytes: *bytes,
                capa: super::capa_de(nombre),
            })
            .collect();
        let (por_capa, fuera_de_capa) = super::agregar_por_capa(&tensores);
        PesoDelModelo {
            tensores,
            por_capa,
            fuera_de_capa,
            inicio_datos: 0,
            fin_datos: 0,
        }
    }

    /// La entrada (embeddings de tokens y por capa) se queda en el equipo; lo demás de fuera de las
    /// capas sube con la salida.
    #[test]
    fn la_entrada_se_queda_en_el_equipo_y_la_salida_sube_a_la_tarjeta() {
        let pesos = pesado(&[
            ("token_embd.weight", 100),
            ("per_layer_token_embd.weight", 1_000),
            ("output.weight", 50),
            ("output_norm.weight", 5),
            ("blk.0.attn_q.weight", 10),
        ]);
        assert_eq!(pesos.fuera_de_capa, 1_155);
        assert_eq!(pesos.bytes_de_la_entrada(), 1_100);
        assert_eq!(pesos.bytes_de_la_salida(), 55);
    }

    /// Sin `output.weight`, la salida es una copia de `token_embd`, que además sigue en la entrada.
    #[test]
    fn sin_tensor_de_salida_sube_una_copia_de_los_embeddings() {
        let pesos = pesado(&[
            ("token_embd.weight", 100),
            ("output_norm.weight", 5),
            ("blk.0.attn_q.weight", 10),
        ]);
        assert_eq!(pesos.bytes_de_la_entrada(), 100);
        assert_eq!(pesos.bytes_de_la_salida(), 105);
    }

    #[test]
    fn reparte_los_tensores_entre_sus_capas_y_lo_que_no_es_de_ninguna() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[
                tensor("token_embd.weight", &[256, 100], 0), // 102 400 bytes, fuera de capa
                tensor("blk.0.attn_q.weight", &[256, 2], 0), //   2 048 bytes, capa 0
                tensor("blk.0.ffn_up.weight", &[256, 3], 0), //   3 072 bytes, capa 0
                tensor("blk.1.attn_q.weight", &[256, 4], 0), //   4 096 bytes, capa 1
                tensor("output.weight", &[256, 5], 0),       //   5 120 bytes, fuera de capa
            ],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let informe = leer_modelo(&ruta).unwrap();

        assert_eq!(informe.pesos.por_capa, vec![5_120, 4_096]);
        assert_eq!(informe.pesos.fuera_de_capa, 102_400 + 5_120);
        assert_eq!(
            informe.metadatos.numero_capas,
            Some(40),
            "los metadatos de la cabecera se siguen leyendo igual"
        );
    }

    #[test]
    fn la_suma_de_los_tensores_cuadra_con_el_tamano_del_fichero() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[
                tensor("blk.0.attn_q.weight", &[256, 7], 12), // Q4_K
                tensor("blk.1.ffn_up.weight", &[256, 9], 14), // Q6_K
                tensor("output.weight", &[4096], 0),          // F32
            ],
            32,
        );
        let total = bytes.len() as u64;
        let (_dir, ruta) = escribir_temporal(&bytes);

        let informe = leer_modelo(&ruta).unwrap();

        assert_eq!(
            informe.pesos.inicio_datos + informe.pesos.fin_datos,
            total,
            "si esta igualdad falla, algún tamaño de la tabla de tipos está mal"
        );
    }

    #[test]
    fn un_contador_de_tensores_absurdo_se_rechaza_antes_de_reservar_nada() {
        let mut bytes = fichero_con_tensores(&pares_llama_completos(), &[], 32);
        bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        assert!(
            fallo.to_string().contains("tensores"),
            "el error debe decir qué contador es el absurdo: {fallo}"
        );
    }

    #[test]
    fn unas_dimensiones_que_desbordan_se_rechazan_sin_panico() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.0.a.weight", &[u64::MAX, 2], 0)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        assert!(
            leer_modelo(&ruta).is_err(),
            "un tensor imposible es un fichero inválido, no un pánico"
        );
    }

    #[test]
    fn un_tipo_de_tensor_desconocido_se_rechaza() {
        // El 200 no existe en ggml. Se escribe directamente en la tabla, sin parchear bytes a
        // mano: buscar un patrón dentro del fichero sería frágil, porque está lleno de ceros.
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.0.a.weight", &[256], 200)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        assert!(
            fallo.to_string().contains("200"),
            "el error debe nombrar el código desconocido: {fallo}"
        );
    }

    #[test]
    fn un_tipo_retirado_de_ggml_tampoco_se_acepta() {
        // El 31 fue Q4_0_4_4 y está retirado de los GGUF. Un fichero que lo traiga es antiguo o
        // falso.
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.0.a.weight", &[256], 31)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        assert!(leer_modelo(&ruta).is_err());
    }

    #[test]
    fn una_tabla_truncada_a_media_entrada_se_rechaza() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.0.a.weight", &[256], 0)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes[..bytes.len() / 2]);

        assert!(leer_modelo(&ruta).is_err());
    }

    #[test]
    fn un_indice_de_capa_descomunal_se_rechaza_sin_reservar_nada() {
        // `blk.4000000000.w`: sin la acotación, esto intentaría un `Vec::resize` de cuatro mil
        // millones de posiciones (32 GiB) y el asignador abortaría el proceso entero, que no es
        // un panic capturable por `unwrap_err`. `pares_llama_completos()` declara
        // `llama.block_count = 40`, así que el índice se rechaza contra ese tope declarado.
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.4000000000.w", &[30], 0)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        // Que no se reservó nada lo prueba el mensaje, no el reloj: esas dos frases solo las
        // escribe la guarda de la tabla de tensores, que devuelve el error dentro del bucle, antes
        // de `agregar_por_capa`, el único sitio que reserva por capa. No se exige
        // además un tope de reloj: en una máquina de Windows muy cargada, uno de 2 s falló una vez
        // de 50 sin que el código cambiara.
        //
        // `contains("40")` no basta: "40" es un prefijo literal de "4000000000", el propio
        // nombre del tensor, así que esa aserción se cumpliría por el eco del nombre incluso si
        // el mensaje no dijera nada del tope de capas. Se exige en cambio la frase completa que
        // solo puede salir de esta guarda: el índice visto con su contexto, y el tope aplicado
        // con el suyo. Ninguna de las dos frases es una subcadena de «blk.4000000000.w».
        let mensaje = fallo.to_string();
        assert!(
            mensaje.contains("declara la capa 4000000000"),
            "el error debe nombrar el índice visto: {fallo}"
        );
        assert!(
            mensaje.contains("solo declara 40 capas"),
            "el error debe nombrar el tope de capas aplicado: {fallo}"
        );
    }

    #[test]
    fn un_indice_que_excede_el_block_count_declarado_se_rechaza() {
        // Con `llama.block_count = 40` (el de `pares_llama_completos()`), las capas válidas son
        // 0..39. `blk.40` es el primer índice fuera de rango: pinza justo el `>=` que separa
        // «cabe» de «no cabe».
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.40.attn_q.weight", &[256], 0)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        // Igual que arriba: "40" también es una subcadena literal de "blk.40.attn_q.weight", así
        // que un `contains("40")` desnudo pasaría aunque el mensaje no mencionara el tope. Se
        // exige la frase completa del índice y la del tope, ninguna de las cuales aparece en el
        // nombre del tensor.
        let mensaje = fallo.to_string();
        assert!(
            mensaje.contains("declara la capa 40"),
            "el error debe nombrar el índice visto: {fallo}"
        );
        assert!(
            mensaje.contains("solo declara 40 capas"),
            "el error debe nombrar el tope de capas aplicado: {fallo}"
        );
    }

    #[test]
    fn un_gguf_que_miente_en_block_count_y_en_el_indice_de_capa_se_rechaza_sin_reservar_nada() {
        // El fichero miente dos veces a la vez: `llama.block_count = 5 000 000 000` (una cabecera
        // descomunal) y un único tensor que declara la capa 4 999 999 999 — menor que esa
        // mentira, así que pasaría sin problema una guarda que solo comparase contra
        // `block_count`. Pero un modelo no puede tener más capas que tensores, y este fichero
        // solo trae un tensor: el tope efectivo tiene que recortarse contra
        // `LIMITE_NUMERO_TENSORES`, no solo contra lo que diga la cabecera. Sin ese recorte, esto
        // volvería a intentar un `Vec::resize` de miles de millones de posiciones.
        let pares = vec![
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("llama.block_count", ValorPrueba::U64(5_000_000_000)),
        ];
        let bytes = fichero_con_tensores(&pares, &[tensor("blk.4999999999.w", &[30], 0)], 32);
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        assert!(
            matches!(fallo, Error::GgufInvalido { .. }),
            "un fichero que miente dos veces sigue siendo un GGUF inválido, no otra cosa: {fallo}"
        );
        // Como arriba, que no se reservó nada lo prueba que el error sea el de la guarda, que
        // vuelve antes de `agregar_por_capa`, y no el reloj. Sin el
        // recorte contra `LIMITE_NUMERO_TENSORES`, la guarda dejaría pasar la capa y no saldría
        // esta frase: o se reservarían miles de millones de posiciones, o el proceso abortaría.
        let mensaje = fallo.to_string();
        assert!(
            mensaje.contains(
                "declara la capa 4999999999, pero la cabecera solo declara 5000000000 capas"
            ),
            "el error debe ser el de la guarda, con el índice de capa visto: {fallo}"
        );
    }

    #[test]
    fn un_numero_de_dimensiones_absurdo_se_rechaza() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[tensor("blk.0.a.weight", &[2, 2, 2, 2, 2, 2, 2, 2, 2, 2], 0)],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let fallo = leer_modelo(&ruta).unwrap_err();

        assert!(
            fallo.to_string().contains("dimensiones"),
            "el error debe decir que sobran dimensiones: {fallo}"
        );
    }

    #[test]
    fn cada_tensor_se_conserva_con_su_nombre_sus_bytes_y_su_capa() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[
                tensor("token_embd.weight", &[256, 100], 0), // 102 400 bytes
                tensor("blk.1.ffn_up.weight", &[256, 3], 0), //   3 072 bytes
                tensor("blk.0.attn_q.weight", &[256, 2], 0), //   2 048 bytes
            ],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let pesos = leer_modelo(&ruta).unwrap().pesos;

        let vistos: Vec<(&str, u64, Option<usize>)> = pesos
            .tensores
            .iter()
            .map(|t| (t.nombre.as_str(), t.bytes, t.capa))
            .collect();
        assert_eq!(
            vistos,
            vec![
                ("token_embd.weight", 102_400, None),
                ("blk.1.ffn_up.weight", 3_072, Some(1)),
                ("blk.0.attn_q.weight", 2_048, Some(0)),
            ],
            "en el orden de la tabla, sin agregar"
        );
        assert_eq!(pesos.por_capa, vec![2_048, 3_072]);
        assert_eq!(pesos.fuera_de_capa, 102_400);
    }

    #[test]
    fn los_expertos_se_reconocen_como_los_reconoce_llama() {
        // `LLM_FFN_EXPS_REGEX` de b12977 y b13368: `\.ffn_(up|down|gate|gate_up)_(ch|)exps`, tras
        // `blk\.<n>`.
        for nombre in [
            "blk.0.ffn_up_exps.weight",
            "blk.7.ffn_down_exps.weight",
            "blk.12.ffn_gate_exps.weight",
            "blk.3.ffn_gate_up_exps.weight",
            "blk.3.ffn_down_chexps.weight",
        ] {
            assert_eq!(clase_de(nombre), ClaseDeTensor::Experto, "{nombre}");
        }
        for nombre in [
            "blk.0.ffn_up_shexp.weight",  // experto compartido: se queda
            "blk.0.ffn_gate_inp.weight",  // el enrutador
            "blk.0.ffn_norm_exps.weight", // otra proyección
            "ffn_up_exps.weight",         // sin capa
            "blk.x.ffn_up_exps.weight",   // capa que no es un número
        ] {
            assert_eq!(clase_de(nombre), ClaseDeTensor::Otro, "{nombre}");
        }
    }

    #[test]
    fn las_ffn_densas_se_reconocen_como_las_reconoce_llama() {
        // `LLM_FFN_DENSE_REGEX` de b12977 y b13368: `\.ffn_(up|down|gate)\.`, tras `blk\.<n>`.
        for nombre in [
            "blk.0.ffn_up.weight",
            "blk.39.ffn_down.weight",
            "blk.5.ffn_gate.weight",
        ] {
            assert_eq!(clase_de(nombre), ClaseDeTensor::FfnDensa, "{nombre}");
        }
        for nombre in [
            "blk.0.ffn_norm.weight",    // normalización
            "blk.0.ffn_gate_up.weight", // el patrón exige el punto tras la proyección
            "blk.0.ffn_up",             // sin punto detrás
            "blk.0.attn_q.weight",
            "output.weight",
        ] {
            assert_eq!(clase_de(nombre), ClaseDeTensor::Otro, "{nombre}");
        }
    }

    #[test]
    fn la_clase_de_un_tensor_leido_sale_de_su_nombre() {
        let bytes = fichero_con_tensores(
            &pares_llama_completos(),
            &[
                tensor("blk.0.ffn_up_exps.weight", &[256], 0),
                tensor("blk.0.ffn_down.weight", &[256], 0),
                tensor("blk.0.attn_k.weight", &[256], 0),
            ],
            32,
        );
        let (_dir, ruta) = escribir_temporal(&bytes);

        let clases: Vec<ClaseDeTensor> = leer_modelo(&ruta)
            .unwrap()
            .pesos
            .tensores
            .iter()
            .map(|t| t.clase())
            .collect();

        assert_eq!(
            clases,
            vec![
                ClaseDeTensor::Experto,
                ClaseDeTensor::FfnDensa,
                ClaseDeTensor::Otro
            ]
        );
    }
}
