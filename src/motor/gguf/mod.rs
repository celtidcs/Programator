//! Lector de ficheros GGUF: cabecera, metadatos y tabla de tensores.
//!
//! Formato: <https://github.com/ggml-org/ggml/blob/master/docs/gguf.md> (especificación oficial
//! de `ggml-org`, consultada el 15-09-2026). Un `.gguf` empieza por el número mágico `GGUF`
//! (cuatro bytes), la versión (u32), el número de tensores (u64) y el número de pares
//! clave-valor (u64), todo en little-endian. Después vienen esos pares: cada uno es una cadena
//! (longitud u64 + bytes UTF-8) seguida de un tipo (u32) y un valor cuya codificación depende del
//! tipo. Justo después de los pares viene la tabla de tensores, y después de esa tabla, en la
//! primera posición alineada, el bloque de datos.
//!
//! La maquinaria de bytes —contar, acotar, descodificar— vive en [`lector`]: no sabe qué es un
//! modelo ni una capa. Este módulo sabe qué significan esos bytes; [`tensores`] sabe a qué capa
//! pertenece cada uno; [`division`], qué parte es cada fichero de un modelo partido.

mod division;
mod lector;
mod mensajes;
#[cfg(test)]
mod pruebas_de_partidos;
pub(super) mod tensores;
#[cfg(test)]
pub(crate) use tensores::pruebas_apoyo;

use super::partes::{ParteDeModelo, PRIMERA_PARTE};
use crate::error::{Error, Resultado};
use division::{juego_que_empieza_en, Division};
use lector::{LectorAcotado, TipoValor, ValorLeido};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use tensores::{PesoDelModelo, TablaDeTensores, LIMITE_NUMERO_TENSORES};

/// Número mágico que identifica un fichero GGUF: los cuatro bytes ASCII «GGUF».
const MAGIA_GGUF: u32 = 0x4655_4747; // "GGUF" leído como u32 little-endian.

/// Versiones de GGUF que este lector entiende. El resto de la cabecera no cambia entre 1 y 3; una
/// versión futura sí podría cambiarlo, así que se rechaza en vez de arriesgarse a malinterpretar.
const VERSIONES_SOPORTADAS: std::ops::RangeInclusive<u32> = 1..=3;

/// Tope de una cadena de la cabecera. Los nombres de modelo y plantillas de chat reales miden
/// como mucho unos pocos kilobytes; 1 MiB da margen de sobra sin aceptar la mentira de «esta
/// cadena mide varios exabytes» que cabría en un `u64`.
const LIMITE_LONGITUD_CADENA: u64 = crate::unidades::BYTES_POR_MIB;

/// Tope de elementos de un array. El array real más grande de un GGUF es el vocabulario del
/// tokenizador (cientos de miles de entradas); cinco millones da veinte veces ese margen sin
/// quedarse iterando ante un contador inventado.
const LIMITE_ELEMENTOS_LISTA: u64 = 5_000_000;

/// Tope de pares clave-valor. Los GGUF reales traen de una decena a un par de centenares; cien
/// mil es generoso sin dejar que un contador absurdo obligue a iterar sin fin.
const LIMITE_NUMERO_CLAVES: u64 = 100_000;

/// Profundidad máxima de arrays anidados. Ningún GGUF real anida arrays: el tope solo evita que
/// un fichero adversario fuerce una recursión sin fondo repitiendo array-de-array.
const LIMITE_PROFUNDIDAD_LISTA: u32 = 8;

/// Tope total de bytes que este lector consume de la cabecera, se guarden o se descarten. La
/// cabecera de un GGUF real se queda en pocos megabytes; 64 MiB da margen amplio y, sobre todo,
/// no depende de acertar con ningún límite individual: por muchas claves y arrays que alguien
/// encadene, el total nunca se acerca a los gigabytes de los pesos del modelo.
const LIMITE_BYTES_METADATOS: u64 = 64 * crate::unidades::BYTES_POR_MIB;

/// Tope de elementos de una lista cuyos valores se guardan. Las listas que interesan llevan un
/// valor por capa, y ningún modelo se acerca a las sesenta y cinco mil capas; el vocabulario, que
/// sí pasa de ahí, solo se cuenta.
const LIMITE_ELEMENTOS_CONSERVADOS: u64 = 65_536;

/// Una clave que llama.cpp admite como un valor para todas las capas o como una lista con uno por
/// capa (`get_key_or_arr` en `src/llama-model-loader.cpp`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L1727).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PorCapa {
    /// El mismo valor en todas las capas.
    Todas(u64),
    /// Un valor por capa, en orden.
    Cada(Vec<u64>),
}

impl PorCapa {
    /// El valor de la capa `capa`, o `None` si la lista no llega a ella.
    pub fn de_la_capa(&self, capa: usize) -> Option<u64> {
        match self {
            PorCapa::Todas(valor) => Some(*valor),
            PorCapa::Cada(valores) => valores.get(capa).copied(),
        }
    }
}

/// Lo que se puede extraer de la cabecera de un GGUF. Todo opcional: hay arquitecturas raras que
/// no traen alguna clave, y quien use esto tiene que poder distinguir «no cabe» de «no lo sé».
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MetadatosModelo {
    pub arquitectura: Option<String>,
    pub nombre: Option<String>,
    pub tipo_archivo: Option<u64>,
    pub numero_capas: Option<u64>,
    pub longitud_embedding: Option<u64>,
    pub cabezas_atencion: Option<u64>,
    pub cabezas_atencion_kv: Option<PorCapa>,
    /// El tamaño de cada cabeza en las claves (`attention.key_length`). Si falta, llama.cpp usa
    /// `embedding_length / head_count`.
    pub longitud_clave: Option<u64>,
    /// El tamaño de cada cabeza en los valores (`attention.value_length`), con el mismo valor por
    /// defecto que las claves.
    pub longitud_valor: Option<u64>,
    /// Qué capas son recurrentes, sin caché KV (`attention.recurrent_layers`, una por capa).
    pub capas_recurrentes: Option<Vec<bool>>,
    /// Cada cuántas capas hay una de atención completa (`full_attention_interval`); las demás son
    /// recurrentes. Solo cuenta si falta `attention.recurrent_layers`.
    pub intervalo_de_atencion_completa: Option<u64>,
    /// Cuántas de las últimas capas de `block_count` son de predicción de varios tokens (MTP o
    /// NextN, `nextn_predict_layers`). llama.cpp no las usa al servir sin borrador MTP.
    pub capas_mtp: Option<u64>,
    /// Los tokens del vocabulario (la longitud de `tokenizer.ggml.tokens`).
    pub vocabulario: Option<u64>,
    /// El pre-tokenizador (`tokenizer.ggml.pre`): el motor que no lo conoce no carga el modelo.
    pub pre_tokenizador: Option<String>,
    pub longitud_contexto: Option<u64>,
    pub alineacion: Option<u64>,
    /// La ventana deslizante, en tokens (`attention.sliding_window`).
    pub ventana_deslizante: Option<u64>,
    /// Qué capas usan la ventana (`attention.sliding_window_pattern`): un periodo (`Todas`) o una
    /// lista con un 1 en cada capa SWA (`Cada`).
    pub patron_de_la_ventana: Option<PorCapa>,
    /// El tamaño de cada cabeza de las claves en las capas SWA (`attention.key_length_swa`).
    pub longitud_clave_swa: Option<u64>,
    /// El tamaño de cada cabeza de los valores en las capas SWA (`attention.value_length_swa`).
    pub longitud_valor_swa: Option<u64>,
    /// `attention.key_length_mla`: con `value_length_mla`, dice si el modelo es MLA.
    pub longitud_clave_mla: Option<u64>,
    /// `attention.value_length_mla`.
    pub longitud_valor_mla: Option<u64>,
    /// Las últimas capas que usan la caché de otra (`attention.shared_kv_layers`).
    pub capas_con_cache_compartida: Option<u64>,
    /// Si la atención es causal (`attention.causal`); llama.cpp la toma por causal si falta.
    pub atencion_causal: Option<bool>,
    /// Las últimas capas que forman la cabeza de decisión (`decision.block_count`).
    pub capas_de_decision: Option<u64>,
    /// Las claves del estado de las capas recurrentes.
    pub recurrente: ClavesRecurrentes,
}

/// Las claves de las que sale el estado de las capas recurrentes y las cachés que lo acompañan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClavesRecurrentes {
    /// `ssm.conv_kernel`.
    pub nucleo_de_convolucion: Option<u64>,
    /// `ssm.inner_size`.
    pub dimension_interna: Option<u64>,
    /// `ssm.state_size`.
    pub dimension_del_estado: Option<u64>,
    /// `ssm.group_count`.
    pub grupos: Option<u64>,
    /// `wkv.head_size`.
    pub cabeza_wkv: Option<u64>,
    /// `token_shift_count`.
    pub desplazamientos_de_token: Option<u64>,
    /// `shortconv.l_cache`.
    pub cache_de_convolucion_corta: Option<u64>,
    /// `attention.indexer.key_length`.
    pub clave_del_indexador: Option<u64>,
    /// `attention.compress_ratios`, uno para todas las capas o uno por capa.
    pub ratios_de_compresion: Option<PorCapa>,
    /// `ple.layers`.
    pub capas_ple: Option<Vec<u64>>,
    /// `ple.ngram_size`.
    pub ngrama_ple: Option<u64>,
    /// `ple.heads_per_ngram`.
    pub cabezas_por_ngrama_ple: Option<u64>,
    /// `ple.conv_kernel`.
    pub nucleo_ple: Option<u64>,
    /// `hyper_connection.count`.
    pub hiperconexiones: Option<u64>,
}

fn error_gguf(ruta: &Path, causa: String) -> Error {
    Error::GgufInvalido {
        ruta: ruta.to_path_buf(),
        causa,
        cortado: false,
    }
}

/// El fichero acaba antes de lo que dice.
fn error_gguf_cortado(ruta: &Path, causa: String) -> Error {
    Error::GgufInvalido {
        ruta: ruta.to_path_buf(),
        causa,
        cortado: true,
    }
}

/// Lo que trae la primera mitad del fichero: el número de tensores que la tabla va a declarar y
/// los pares clave-valor ya interpretados, los del modelo y los que dicen qué parte es.
struct Cabecera {
    numero_tensores: u64,
    metadatos: MetadatosModelo,
    division: Division,
}

fn leer_cabecera_de<R: Read>(lector: &mut LectorAcotado<R>, ruta: &Path) -> Resultado<Cabecera> {
    let (numero_tensores, numero_claves) = leer_preambulo(lector, ruta)?;
    let mut metadatos = MetadatosModelo::default();
    let mut division = Division::default();
    for _ in 0..numero_claves {
        let (clave, tipo, valor) = leer_un_par(lector, ruta)?;
        division.apuntar(&clave, tipo, &valor);
        asignar_campo(&mut metadatos, &clave, valor);
    }

    Ok(Cabecera {
        numero_tensores,
        metadatos,
        division,
    })
}

/// El número mágico, la versión y los dos contadores, ya acotados: el de tensores y el de pares
/// clave-valor.
fn leer_preambulo<R: Read>(lector: &mut LectorAcotado<R>, ruta: &Path) -> Resultado<(u64, u64)> {
    let magia = lector.leer_u32(ruta)?;
    if magia != MAGIA_GGUF {
        return Err(error_gguf(ruta, mensajes::sin_numero_magico()));
    }

    let version = lector.leer_u32(ruta)?;
    if !VERSIONES_SOPORTADAS.contains(&version) {
        return Err(error_gguf(ruta, mensajes::version_desconocida(version)));
    }

    // Antes se descartaba. Ahora hace falta, y se acota aquí mismo: la prueba del contador
    // absurdo exige que se rechace antes de empezar a iterar, no dentro del bucle.
    let numero_tensores = lector.leer_u64(ruta)?;
    if numero_tensores > LIMITE_NUMERO_TENSORES {
        return Err(error_gguf(
            ruta,
            mensajes::demasiados_tensores(numero_tensores, LIMITE_NUMERO_TENSORES),
        ));
    }

    let numero_claves = lector.leer_u64(ruta)?;
    if numero_claves > LIMITE_NUMERO_CLAVES {
        return Err(error_gguf(
            ruta,
            mensajes::demasiadas_claves(numero_claves, LIMITE_NUMERO_CLAVES),
        ));
    }
    Ok((numero_tensores, numero_claves))
}

/// Un par clave-valor, con el tipo que declara el fichero.
fn leer_un_par<R: Read>(
    lector: &mut LectorAcotado<R>,
    ruta: &Path,
) -> Resultado<(String, TipoValor, ValorLeido)> {
    let clave = lector.leer_cadena(ruta)?;
    let codigo_tipo = lector.leer_u32(ruta)?;
    let tipo = TipoValor::desde_codigo(codigo_tipo).ok_or_else(|| {
        error_gguf(
            ruta,
            mensajes::tipo_de_valor_desconocido(&clave, codigo_tipo),
        )
    })?;
    let valor = lector.consumir_valor(tipo, 0, ruta)?;
    Ok((clave, tipo, valor))
}

/// El nombre con que se citaría el principio descargado en un error, que nunca sale de aquí: lo
/// que no se lee del principio se deja sin saber.
const ORIGEN_DEL_PRINCIPIO: &str = "principio del fichero";

/// Lo que dicen del modelo los primeros bytes de un GGUF, que pueden venir cortados: lo leído
/// hasta el corte, hasta un par que no se entiende o hasta tener la arquitectura y el
/// pre-tokenizador, lo que llegue antes. Si no es un GGUF, no dice nada. Sirve para mirar un
/// modelo antes de descargarlo entero.
pub fn leer_el_principio<R: Read>(lector: R) -> MetadatosModelo {
    let ruta = Path::new(ORIGEN_DEL_PRINCIPIO);
    let mut lector = LectorAcotado::nuevo(lector);
    let mut metadatos = MetadatosModelo::default();
    let Ok((_, numero_claves)) = leer_preambulo(&mut lector, ruta) else {
        return metadatos;
    };
    for _ in 0..numero_claves {
        let ya_lo_tiene = metadatos.arquitectura.is_some() && metadatos.pre_tokenizador.is_some();
        if ya_lo_tiene {
            break;
        }
        // Un par que no se lee es, casi siempre, el corte del principio: se para con lo leído.
        let Ok((clave, _, valor)) = leer_un_par(&mut lector, ruta) else {
            break;
        };
        asignar_campo(&mut metadatos, &clave, valor);
    }
    metadatos
}

/// Lee solo la cabecera de `ruta` y devuelve los metadatos que hacen falta para el encaje en
/// hardware. Nunca lee los pesos del tensor: se detiene en cuanto termina de recorrer los pares
/// clave-valor, mucho antes de llegar a la sección de tensores.
pub fn leer_metadatos(ruta: &Path) -> Resultado<MetadatosModelo> {
    let mut lector = LectorAcotado::nuevo(abrir(ruta)?);
    leer_metadatos_de(&mut lector, ruta)
}

/// El cuerpo real del lector, separado de `leer_metadatos` para poder probarlo contra cualquier
/// `Read` (un `Vec<u8>` en memoria en las pruebas) sin pasar por el sistema de ficheros.
fn leer_metadatos_de<R: Read>(
    lector: &mut LectorAcotado<R>,
    ruta: &Path,
) -> Resultado<MetadatosModelo> {
    Ok(leer_cabecera_de(lector, ruta)?.metadatos)
}

/// Todo lo que se puede saber de un GGUF sin leer sus pesos.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InformeGguf {
    pub metadatos: MetadatosModelo,
    pub pesos: tensores::PesoDelModelo,
}

/// Lee la cabecera **y** la tabla de tensores, y devuelve los metadatos junto con el peso de cada
/// capa. Sigue sin tocar un solo byte de los pesos: se detiene donde empieza el bloque de datos, y
/// solo comprueba con `metadata()` que ese bloque cabe en el fichero, sin leer su contenido.
///
/// Si `ruta` es la primera parte de un modelo partido, lee todas y da un solo informe, con los
/// metadatos, los tensores y los pesos del modelo entero: los metadatos salen de la primera, como en
/// el motor, y los tensores, de todas. Otra parte, o un juego que el motor no cargaría, es un error
/// que nombra el fichero que falla.
pub fn leer_modelo(ruta: &Path) -> Resultado<InformeGguf> {
    let mut lector = LectorAcotado::nuevo(abrir(ruta)?);
    let cabecera = leer_cabecera_de(&mut lector, ruta)?;
    // De un nombre que no es UTF-8 no se saca el de las demás partes: cuenta como uno sin numerar.
    let nombre = ruta.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let juego = juego_que_empieza_en(nombre, &cabecera.division)
        .map_err(|causa| error_gguf(ruta, causa))?;

    let primera = leer_tabla(
        &mut lector,
        &cabecera,
        cabecera.metadatos.numero_capas,
        ruta,
    )?;
    let tablas = match juego {
        None => {
            comprobar_que_caben(&primera, ruta)?;
            vec![primera]
        }
        Some(parte) => leer_las_demas(&parte, &cabecera, primera, lector.gastados(), ruta)?,
    };
    Ok(InformeGguf {
        metadatos: cabecera.metadatos,
        pesos: PesoDelModelo::de_las_tablas(tablas),
    })
}

/// El fichero del modelo de `ruta` que acaba antes de lo que dice su cabecera, y cómo se sabe. En un
/// partido, el de la primera parte que esté así. `None` si están enteros, o si el modelo no se deja
/// leer por otra cosa: puede ser de un formato más nuevo que este lector, y el motor sí lo cargaría.
pub fn fichero_cortado(ruta: &Path) -> Option<(PathBuf, String)> {
    match leer_modelo(ruta) {
        Err(Error::GgufInvalido {
            ruta,
            causa,
            cortado: true,
        }) => Some((ruta, causa)),
        _ => None,
    }
}

/// Las tablas de todas las partes de un juego, en orden, a partir de la ya leída de la primera.
/// `gastados` son los bytes de cabecera que llevó esa: los topes que protegen de un fichero
/// malicioso valen para el conjunto.
fn leer_las_demas(
    parte: &ParteDeModelo,
    cabecera: &Cabecera,
    primera: TablaDeTensores,
    mut gastados: u64,
    ruta: &Path,
) -> Resultado<Vec<TablaDeTensores>> {
    let mut nombres = HashSet::new();
    comprobar_la_tabla(&primera, &mut nombres, ruta)?;
    let mut tablas = vec![primera];
    for numero in PRIMERA_PARTE + 1..=parte.total {
        let ruta = ruta.with_file_name(parte.nombre_de_la_parte(numero));
        let mut lector =
            LectorAcotado::con_gasto_previo(abrir_la_parte(&ruta, numero, parte.total)?, gastados);
        let suya = leer_cabecera_de(&mut lector, &ruta)?;
        suya.division
            .comprobar(numero, parte.total)
            .map_err(|causa| error_gguf(&ruta, causa))?;
        let acumulados = suya.numero_tensores.saturating_add(nombres.len() as u64);
        if acumulados > LIMITE_NUMERO_TENSORES {
            return Err(error_gguf(
                &ruta,
                mensajes::demasiados_tensores_entre_las_partes(acumulados, LIMITE_NUMERO_TENSORES),
            ));
        }
        let tabla = leer_tabla(&mut lector, &suya, cabecera.metadatos.numero_capas, &ruta)?;
        comprobar_la_tabla(&tabla, &mut nombres, &ruta)?;
        gastados = lector.gastados();
        tablas.push(tabla);
    }
    cabecera
        .division
        .comprobar_los_tensores(nombres.len())
        .map_err(|causa| error_gguf(ruta, causa))?;
    Ok(tablas)
}

/// La tabla de tensores que sigue a `cabecera`. `numero_capas` son las del modelo, que en uno
/// partido solo las declara la primera parte.
fn leer_tabla<R: Read>(
    lector: &mut LectorAcotado<R>,
    cabecera: &Cabecera,
    numero_capas: Option<u64>,
    ruta: &Path,
) -> Resultado<TablaDeTensores> {
    tensores::leer_tensores_de(
        lector,
        cabecera.numero_tensores,
        cabecera.metadatos.alineacion,
        numero_capas,
        ruta,
    )
}

/// Comprueba una parte: sus datos caben en su fichero y ningún tensor suyo está ya en `nombres`,
/// adonde los añade. Una parte sin tensores no tiene datos, y el motor no exige ni el relleno que
/// los precede (https://github.com/ggml-org/llama.cpp/blob/b13368/ggml/src/gguf.cpp#L777).
fn comprobar_la_tabla(
    tabla: &TablaDeTensores,
    nombres: &mut HashSet<String>,
    ruta: &Path,
) -> Resultado<()> {
    if !tabla.tensores.is_empty() {
        comprobar_que_caben(tabla, ruta)?;
    }
    for tensor in &tabla.tensores {
        if !nombres.insert(tensor.nombre.clone()) {
            return Err(error_gguf(ruta, mensajes::tensor_repetido(&tensor.nombre)));
        }
    }
    Ok(())
}

/// Comprueba que los datos que declara la tabla caben en el fichero.
///
/// La tabla puede declarar tensores que no caben en el propio fichero —truncado o mentido—. No
/// hace falta leer ese bloque para saberlo: basta el tamaño que ya conoce el sistema de ficheros.
/// Detectarlo aquí evita que el encaje decida con un peso que no existe de verdad.
fn comprobar_que_caben(tabla: &TablaDeTensores, ruta: &Path) -> Resultado<()> {
    let fin_absoluto = tabla
        .inicio_datos
        .checked_add(tabla.fin_datos)
        .ok_or_else(|| error_gguf(ruta, mensajes::bloque_de_datos_desbordado()))?;
    let tamano_fichero = std::fs::metadata(ruta)
        .map_err(|causa| error_de_lectura(ruta, causa))?
        .len();
    if fin_absoluto > tamano_fichero {
        return Err(error_gguf_cortado(
            ruta,
            mensajes::datos_cortados(tamano_fichero, fin_absoluto),
        ));
    }
    Ok(())
}

/// Abre un GGUF para leer su cabecera. Solo un fichero normal, o un enlace a uno: abrir una tubería
/// sin nadie al otro lado se quedaría esperando.
fn abrir(ruta: &Path) -> Resultado<BufReader<File>> {
    let datos = std::fs::metadata(ruta).map_err(|causa| error_de_lectura(ruta, causa))?;
    if !datos.is_file() {
        return Err(error_gguf(ruta, mensajes::no_es_un_fichero_normal()));
    }
    File::open(ruta)
        .map(BufReader::new)
        .map_err(|causa| error_de_lectura(ruta, causa))
}

/// Abre una parte que no es la primera. Si no está, lo dice como lo que es: un juego incompleto.
fn abrir_la_parte(ruta: &Path, numero: u32, total: u32) -> Resultado<BufReader<File>> {
    abrir(ruta).map_err(|fallo| match fallo {
        Error::Lectura { causa, .. } if causa.kind() == ErrorKind::NotFound => {
            error_gguf(ruta, mensajes::falta_la_parte(numero, total))
        }
        otro => otro,
    })
}

fn error_de_lectura(ruta: &Path, causa: std::io::Error) -> Error {
    Error::Lectura {
        ruta: ruta.to_path_buf(),
        causa,
    }
}

/// Reparte el valor recién leído entre los campos de `metadatos` según el nombre de la clave.
/// Se compara lo que va detrás del prefijo (`.block_count`, etc.) en vez de exigir el prefijo exacto
/// de la arquitectura: así no importa en qué orden aparezcan las claves, y `general.architecture`
/// puede venir antes o después de las claves prefijadas con su propio nombre. Lo de detrás tiene
/// que ser entero: `lfm2.decision.block_count` o `wavtokenizer-dec.posnet.block_count` no son las
/// capas del modelo.
fn asignar_campo(metadatos: &mut MetadatosModelo, clave: &str, valor: ValorLeido) {
    let terminada_en = |sufijo: &str| {
        clave
            .split_once('.')
            .is_some_and(|(_, resto)| Some(resto) == sufijo.strip_prefix('.'))
    };
    match (clave, valor) {
        ("general.architecture", ValorLeido::Cadena(t)) => metadatos.arquitectura = Some(t),
        ("general.name", ValorLeido::Cadena(t)) => metadatos.nombre = Some(t),
        ("general.file_type", ValorLeido::Numero(n)) => metadatos.tipo_archivo = Some(n),
        ("general.alignment", ValorLeido::Numero(n)) => metadatos.alineacion = Some(n),
        (_, ValorLeido::Numero(n)) if terminada_en(".block_count") => {
            metadatos.numero_capas = Some(n)
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".embedding_length") => {
            metadatos.longitud_embedding = Some(n)
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".attention.head_count") => {
            metadatos.cabezas_atencion = Some(n)
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".attention.head_count_kv") => {
            metadatos.cabezas_atencion_kv = Some(PorCapa::Todas(n))
        }
        (
            _,
            ValorLeido::Lista {
                numeros: Some(lista),
                ..
            },
        ) if terminada_en(".attention.head_count_kv") => {
            metadatos.cabezas_atencion_kv = Some(PorCapa::Cada(lista))
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".attention.key_length") => {
            metadatos.longitud_clave = Some(n)
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".attention.value_length") => {
            metadatos.longitud_valor = Some(n)
        }
        (
            _,
            ValorLeido::Lista {
                numeros: Some(lista),
                ..
            },
        ) if terminada_en(".attention.recurrent_layers") => {
            metadatos.capas_recurrentes = Some(lista.into_iter().map(|n| n != 0).collect())
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".full_attention_interval") => {
            metadatos.intervalo_de_atencion_completa = Some(n)
        }
        (_, ValorLeido::Numero(n)) if terminada_en(".nextn_predict_layers") => {
            metadatos.capas_mtp = Some(n)
        }
        ("tokenizer.ggml.tokens", ValorLeido::Lista { longitud, .. }) => {
            metadatos.vocabulario = Some(longitud)
        }
        ("tokenizer.ggml.pre", ValorLeido::Cadena(t)) => metadatos.pre_tokenizador = Some(t),
        (_, ValorLeido::Numero(n)) if terminada_en(".context_length") => {
            metadatos.longitud_contexto = Some(n)
        }
        (_, valor) => asignar_campo_de_memoria(metadatos, clave, valor),
    }
}

/// Las claves que deciden cuánta memoria reserva cada capa además de la caché corriente: ventana
/// deslizante, MLA, caché compartida y estado recurrente, con los nombres de
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-arch.cpp#L290-L477.
fn asignar_campo_de_memoria(metadatos: &mut MetadatosModelo, clave: &str, valor: ValorLeido) {
    let Some((_, sufijo)) = clave.split_once('.') else {
        return;
    };
    let recurrente = &mut metadatos.recurrente;
    match (sufijo, valor) {
        ("attention.sliding_window", ValorLeido::Numero(n)) => {
            metadatos.ventana_deslizante = Some(n)
        }
        ("attention.sliding_window_pattern", ValorLeido::Numero(n)) => {
            metadatos.patron_de_la_ventana = Some(PorCapa::Todas(n))
        }
        (
            "attention.sliding_window_pattern",
            ValorLeido::Lista {
                numeros: Some(lista),
                ..
            },
        ) => metadatos.patron_de_la_ventana = Some(PorCapa::Cada(lista)),
        ("attention.key_length_swa", ValorLeido::Numero(n)) => {
            metadatos.longitud_clave_swa = Some(n)
        }
        ("attention.value_length_swa", ValorLeido::Numero(n)) => {
            metadatos.longitud_valor_swa = Some(n)
        }
        ("attention.key_length_mla", ValorLeido::Numero(n)) => {
            metadatos.longitud_clave_mla = Some(n)
        }
        ("attention.value_length_mla", ValorLeido::Numero(n)) => {
            metadatos.longitud_valor_mla = Some(n)
        }
        ("attention.shared_kv_layers", ValorLeido::Numero(n)) => {
            metadatos.capas_con_cache_compartida = Some(n)
        }
        ("attention.causal", ValorLeido::Logico(causal)) => {
            metadatos.atencion_causal = Some(causal)
        }
        ("decision.block_count", ValorLeido::Numero(n)) => metadatos.capas_de_decision = Some(n),
        ("ssm.conv_kernel", ValorLeido::Numero(n)) => recurrente.nucleo_de_convolucion = Some(n),
        ("ssm.inner_size", ValorLeido::Numero(n)) => recurrente.dimension_interna = Some(n),
        ("ssm.state_size", ValorLeido::Numero(n)) => recurrente.dimension_del_estado = Some(n),
        ("ssm.group_count", ValorLeido::Numero(n)) => recurrente.grupos = Some(n),
        ("wkv.head_size", ValorLeido::Numero(n)) => recurrente.cabeza_wkv = Some(n),
        ("token_shift_count", ValorLeido::Numero(n)) => {
            recurrente.desplazamientos_de_token = Some(n)
        }
        ("shortconv.l_cache", ValorLeido::Numero(n)) => {
            recurrente.cache_de_convolucion_corta = Some(n)
        }
        ("attention.indexer.key_length", ValorLeido::Numero(n)) => {
            recurrente.clave_del_indexador = Some(n)
        }
        ("attention.compress_ratios", ValorLeido::Numero(n)) => {
            recurrente.ratios_de_compresion = Some(PorCapa::Todas(n))
        }
        (
            "attention.compress_ratios",
            ValorLeido::Lista {
                numeros: Some(lista),
                ..
            },
        ) => recurrente.ratios_de_compresion = Some(PorCapa::Cada(lista)),
        (
            "ple.layers",
            ValorLeido::Lista {
                numeros: Some(lista),
                ..
            },
        ) => recurrente.capas_ple = Some(lista),
        ("ple.ngram_size", ValorLeido::Numero(n)) => recurrente.ngrama_ple = Some(n),
        ("ple.heads_per_ngram", ValorLeido::Numero(n)) => {
            recurrente.cabezas_por_ngrama_ple = Some(n)
        }
        ("ple.conv_kernel", ValorLeido::Numero(n)) => recurrente.nucleo_ple = Some(n),
        ("hyper_connection.count", ValorLeido::Numero(n)) => recurrente.hiperconexiones = Some(n),
        _ => {}
    }
}

#[cfg(test)]
mod pruebas {
    use super::tensores::pruebas_apoyo::*;
    use super::*;

    #[test]
    fn lee_todos_los_campos_de_una_cabecera_completa() {
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares_llama_completos()));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.arquitectura.as_deref(), Some("llama"));
        assert_eq!(metadatos.nombre.as_deref(), Some("Devstral-24B"));
        assert_eq!(metadatos.tipo_archivo, Some(2));
        assert_eq!(metadatos.numero_capas, Some(40));
        assert_eq!(metadatos.longitud_embedding, Some(5120));
        assert_eq!(metadatos.cabezas_atencion, Some(32));
        assert_eq!(metadatos.cabezas_atencion_kv, Some(PorCapa::Todas(8)));
        assert_eq!(metadatos.longitud_contexto, Some(131072));
    }

    /// Las claves que hacen falta para la caché de un modelo híbrido, con los valores de la
    /// cabecera de Qwen4-35B-A3B en ocho capas: tamaño de cabeza propio, capas recurrentes por
    /// lista y por intervalo, y el vocabulario contado sin guardar sus tokens.
    #[test]
    fn lee_la_geometria_de_un_modelo_hibrido() {
        let recurrentes = [true, true, true, false, true, true, true, false];
        let pares = vec![
            (
                "general.architecture",
                ValorPrueba::Cadena("qwen4exp".into()),
            ),
            ("qwen4exp.block_count", ValorPrueba::U32(8)),
            ("qwen4exp.attention.head_count_kv", ValorPrueba::U32(2)),
            ("qwen4exp.attention.key_length", ValorPrueba::U32(256)),
            ("qwen4exp.attention.value_length", ValorPrueba::U32(192)),
            (
                "qwen4exp.attention.recurrent_layers",
                ValorPrueba::ListaLogica(recurrentes.to_vec()),
            ),
            ("qwen4exp.full_attention_interval", ValorPrueba::U32(4)),
            (
                "qwen4exp.attention.indexer.key_length",
                ValorPrueba::U32(128),
            ),
            (
                "tokenizer.ggml.tokens",
                ValorPrueba::ListaDeCadenas(vec!["a".into(), "b".into(), "c".into()]),
            ),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.cabezas_atencion_kv, Some(PorCapa::Todas(2)));
        assert_eq!(metadatos.longitud_clave, Some(256), "no la del indexador");
        assert_eq!(metadatos.longitud_valor, Some(192));
        assert_eq!(metadatos.capas_recurrentes, Some(recurrentes.to_vec()));
        assert_eq!(metadatos.intervalo_de_atencion_completa, Some(4));
        assert_eq!(metadatos.vocabulario, Some(3));
    }

    /// Las claves de la memoria de cada capa, con los valores de las cabeceras de Gemma 4 E4B
    /// (ventana, cabeza SWA y caché compartida), DeepSeek V2 Lite (MLA) y Qwen4-35B-A3B (estado
    /// recurrente, indexador y PLE). El `shared_kv_layers` de Gemma 3n es flotante (15.0): no se
    /// guarda, y Gemma 3n no lo usa.
    #[test]
    fn lee_las_claves_de_la_memoria_de_cada_capa() {
        let pares = vec![
            ("general.architecture", ValorPrueba::Cadena("gemma4".into())),
            ("gemma4.attention.sliding_window", ValorPrueba::U32(512)),
            (
                "gemma4.attention.sliding_window_pattern",
                ValorPrueba::ListaLogica(vec![true, false, true]),
            ),
            ("gemma4.attention.key_length_swa", ValorPrueba::U32(256)),
            ("gemma4.attention.value_length_swa", ValorPrueba::U32(192)),
            ("gemma4.attention.shared_kv_layers", ValorPrueba::U32(18)),
            ("gemma4.attention.key_length_mla", ValorPrueba::U32(192)),
            ("gemma4.attention.value_length_mla", ValorPrueba::U32(128)),
            ("gemma4.ssm.conv_kernel", ValorPrueba::U32(4)),
            ("gemma4.ssm.inner_size", ValorPrueba::U32(4_096)),
            ("gemma4.ssm.state_size", ValorPrueba::U32(128)),
            ("gemma4.ssm.group_count", ValorPrueba::U32(16)),
            ("gemma4.wkv.head_size", ValorPrueba::U32(64)),
            ("gemma4.token_shift_count", ValorPrueba::U32(1)),
            ("gemma4.shortconv.l_cache", ValorPrueba::U32(3)),
            ("gemma4.attention.indexer.key_length", ValorPrueba::U32(128)),
            (
                "gemma4.attention.compress_ratios",
                ValorPrueba::ListaU32(vec![0, 0, 4]),
            ),
            ("gemma4.ple.layers", ValorPrueba::ListaU32(vec![1])),
            ("gemma4.ple.ngram_size", ValorPrueba::U32(3)),
            ("gemma4.ple.heads_per_ngram", ValorPrueba::U32(8)),
            ("gemma4.ple.conv_kernel", ValorPrueba::U32(5)),
            ("gemma4.hyper_connection.count", ValorPrueba::U32(4)),
            ("gemma4.block_count", ValorPrueba::U32(3)),
            ("gemma4.embedding_length", ValorPrueba::U32(64)),
            ("gemma4.posnet.block_count", ValorPrueba::U32(9)),
            ("gemma4.convnext.embedding_length", ValorPrueba::U32(99)),
            ("gemma4.attention.causal", ValorPrueba::Logico(false)),
            ("gemma4.decision.block_count", ValorPrueba::U32(2)),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.ventana_deslizante, Some(512));
        assert_eq!(
            metadatos.patron_de_la_ventana,
            Some(PorCapa::Cada(vec![1, 0, 1]))
        );
        assert_eq!(metadatos.longitud_clave_swa, Some(256));
        assert_eq!(metadatos.longitud_valor_swa, Some(192));
        assert_eq!(metadatos.capas_con_cache_compartida, Some(18));
        assert_eq!(metadatos.atencion_causal, Some(false));
        assert_eq!(metadatos.capas_de_decision, Some(2));
        assert_eq!(
            metadatos.numero_capas,
            Some(3),
            "ni las de decisión ni las de posnet son las del modelo"
        );
        assert_eq!(metadatos.longitud_embedding, Some(64));
        assert_eq!(metadatos.longitud_clave_mla, Some(192));
        assert_eq!(metadatos.longitud_valor_mla, Some(128));
        assert_eq!(
            metadatos.longitud_clave, None,
            "no la de las capas SWA ni la MLA"
        );
        assert_eq!(
            metadatos.recurrente,
            ClavesRecurrentes {
                nucleo_de_convolucion: Some(4),
                dimension_interna: Some(4_096),
                dimension_del_estado: Some(128),
                grupos: Some(16),
                cabeza_wkv: Some(64),
                desplazamientos_de_token: Some(1),
                cache_de_convolucion_corta: Some(3),
                clave_del_indexador: Some(128),
                ratios_de_compresion: Some(PorCapa::Cada(vec![0, 0, 4])),
                capas_ple: Some(vec![1]),
                ngrama_ple: Some(3),
                cabezas_por_ngrama_ple: Some(8),
                nucleo_ple: Some(5),
                hiperconexiones: Some(4),
            }
        );
    }

    /// Un patrón de la ventana con un solo número es un periodo; `shared_kv_layers` flotante, como
    /// en Gemma 3n, no se guarda; un ratio de compresión único vale para todas las capas.
    #[test]
    fn el_patron_de_la_ventana_puede_ser_un_periodo() {
        let pares = vec![
            (
                "general.architecture",
                ValorPrueba::Cadena("gemma3n".into()),
            ),
            (
                "gemma3n.attention.sliding_window_pattern",
                ValorPrueba::U32(5),
            ),
            ("gemma3n.attention.shared_kv_layers", ValorPrueba::F32(15.0)),
            ("gemma3n.attention.compress_ratios", ValorPrueba::U32(4)),
            ("gemma3n.attention.sliding_window", ValorPrueba::U32(512)),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.patron_de_la_ventana, Some(PorCapa::Todas(5)));
        assert_eq!(metadatos.capas_con_cache_compartida, None);
        assert_eq!(
            metadatos.recurrente.ratios_de_compresion,
            Some(PorCapa::Todas(4))
        );
        assert_eq!(metadatos.ventana_deslizante, Some(512));
    }

    /// Las capas MTP salen de `<arquitectura>.nextn_predict_layers`, como las lee llama.cpp b13368
    /// (`src/llama-model.cpp:1650`); sin la clave, no hay.
    #[test]
    fn lee_las_capas_mtp() {
        let pares = vec![
            ("general.architecture", ValorPrueba::Cadena("qwen35".into())),
            ("qwen35.block_count", ValorPrueba::U32(41)),
            ("qwen35.nextn_predict_layers", ValorPrueba::U32(1)),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));
        assert_eq!(leer_metadatos(&ruta).unwrap().capas_mtp, Some(1));

        let sin_clave = vec![("general.architecture", ValorPrueba::Cadena("qwen35".into()))];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&sin_clave));
        assert_eq!(leer_metadatos(&ruta).unwrap().capas_mtp, None);
    }

    /// El pre-tokenizador sale de `tokenizer.ggml.pre`, como en la cabecera de Qwen4-35B-A3B.
    #[test]
    fn lee_el_pre_tokenizador() {
        let pares = vec![
            (
                "general.architecture",
                ValorPrueba::Cadena("qwen4exp".into()),
            ),
            ("tokenizer.ggml.pre", ValorPrueba::Cadena("qwen4".into())),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.arquitectura.as_deref(), Some("qwen4exp"));
        assert_eq!(metadatos.pre_tokenizador.as_deref(), Some("qwen4"));
    }

    /// Una cabecera con el pre-tokenizador delante de un vocabulario largo y, al final, el nombre.
    fn cabecera_con_vocabulario() -> Vec<u8> {
        let tokens = (0..2000).map(|n| format!("token-{n}")).collect();
        cabecera_valida(&[
            ("tokenizer.ggml.pre", ValorPrueba::Cadena("qwen4".into())),
            (
                "general.architecture",
                ValorPrueba::Cadena("qwen4exp".into()),
            ),
            ("tokenizer.ggml.tokens", ValorPrueba::ListaDeCadenas(tokens)),
            ("general.name", ValorPrueba::Cadena("Qwen4".into())),
        ])
    }

    /// Del principio cortado se saca lo que trae: la arquitectura y el pre-tokenizador, aunque el
    /// corte caiga en mitad del vocabulario; y se para al tenerlos, sin leer lo que sigue.
    #[test]
    fn el_principio_cortado_da_la_arquitectura_y_el_pre_tokenizador() {
        let entera = cabecera_con_vocabulario();
        let cortada = &entera[..entera.len() / 2];
        let metadatos = leer_el_principio(cortada);
        assert_eq!(metadatos.arquitectura.as_deref(), Some("qwen4exp"));
        assert_eq!(metadatos.pre_tokenizador.as_deref(), Some("qwen4"));
        let de_la_entera = leer_el_principio(entera.as_slice());
        assert_eq!(de_la_entera.nombre, None, "se para al tener las dos");
    }

    /// Un corte antes de las claves, o lo que no es un GGUF, no dice nada.
    #[test]
    fn un_principio_que_no_llega_o_no_es_gguf_no_dice_nada() {
        let entera = cabecera_con_vocabulario();
        assert_eq!(leer_el_principio(&entera[..30]), MetadatosModelo::default());
        // El preámbulo ocupa 24 bytes y el par del pre-tokenizador acaba en el 67; el de la
        // arquitectura, en el 115.
        let solo_el_pre = leer_el_principio(&entera[..80]);
        assert_eq!(solo_el_pre.pre_tokenizador.as_deref(), Some("qwen4"));
        assert_eq!(solo_el_pre.arquitectura, None);
        assert_eq!(
            leer_el_principio(&b"esto no es un modelo"[..]),
            MetadatosModelo::default()
        );
    }

    /// `attention.head_count_kv` como lista, un valor por capa; las listas que pasan del tope se
    /// cuentan pero no se guardan.
    #[test]
    fn las_cabezas_de_kv_por_capa_se_leen_como_lista() {
        let pares = vec![(
            "jamba.attention.head_count_kv",
            ValorPrueba::ListaI32(vec![0, 8, 0, 8]),
        )];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));
        assert_eq!(
            leer_metadatos(&ruta).unwrap().cabezas_atencion_kv,
            Some(PorCapa::Cada(vec![0, 8, 0, 8]))
        );

        let largo = usize::try_from(LIMITE_ELEMENTOS_CONSERVADOS).unwrap() + 1;
        let pares = vec![
            (
                "jamba.attention.head_count_kv",
                ValorPrueba::ListaU32(vec![8; largo]),
            ),
            (
                "tokenizer.ggml.tokens",
                ValorPrueba::ListaU32(vec![1; largo]),
            ),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));
        let metadatos = leer_metadatos(&ruta).unwrap();
        assert_eq!(metadatos.cabezas_atencion_kv, None);
        assert_eq!(metadatos.vocabulario, Some(largo as u64));
    }

    #[test]
    fn el_valor_de_cada_capa_sale_de_la_lista_o_del_valor_comun() {
        assert_eq!(PorCapa::Todas(4).de_la_capa(39), Some(4));
        assert_eq!(PorCapa::Cada(vec![0, 8]).de_la_capa(1), Some(8));
        assert_eq!(PorCapa::Cada(vec![0, 8]).de_la_capa(2), None);
    }

    #[test]
    fn a_una_cabecera_incompleta_le_faltan_solo_los_campos_ausentes() {
        let pares = vec![
            (
                "general.architecture",
                ValorPrueba::Cadena("gptneox".into()),
            ),
            ("gptneox.block_count", ValorPrueba::U32(24)),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        assert_eq!(metadatos.arquitectura.as_deref(), Some("gptneox"));
        assert_eq!(metadatos.numero_capas, Some(24));
        assert_eq!(metadatos.nombre, None);
        assert_eq!(metadatos.tipo_archivo, None);
        assert_eq!(metadatos.longitud_embedding, None);
        assert_eq!(metadatos.cabezas_atencion, None);
        assert_eq!(metadatos.cabezas_atencion_kv, None);
        assert_eq!(metadatos.longitud_contexto, None);
    }

    #[test]
    fn reconoce_los_doce_tipos_de_valor_y_no_se_descoloca_con_los_que_ignora() {
        let pares = vec![
            ("relleno.u8", ValorPrueba::U8(7)),
            ("relleno.i8", ValorPrueba::I8(-7)),
            ("relleno.u16", ValorPrueba::U16(700)),
            ("relleno.i16", ValorPrueba::I16(-700)),
            ("relleno.i32", ValorPrueba::I32(-70000)),
            ("relleno.f32", ValorPrueba::F32(1.5)),
            ("relleno.bool", ValorPrueba::Logico(true)),
            ("relleno.i64", ValorPrueba::I64(-70000)),
            ("relleno.f64", ValorPrueba::F64(2.5)),
            ("relleno.array", ValorPrueba::ListaU32(vec![1, 2, 3, 4, 5])),
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("llama.block_count", ValorPrueba::U64(32)),
        ];
        let (_dir, ruta) = escribir_temporal(&cabecera_valida(&pares));

        let metadatos = leer_metadatos(&ruta).unwrap();

        // Si el lector se hubiera descolocado al saltarse cualquiera de los tipos de relleno,
        // estos dos campos —que vienen justo después— habrían leído basura o habrían fallado.
        assert_eq!(metadatos.arquitectura.as_deref(), Some("llama"));
        assert_eq!(metadatos.numero_capas, Some(32));
    }

    #[test]
    fn magia_incorrecta_da_error_legible_sin_panico() {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"OTRA");
        contenido.extend_from_slice(&3u32.to_le_bytes());
        contenido.extend_from_slice(&0u64.to_le_bytes());
        contenido.extend_from_slice(&0u64.to_le_bytes());
        let (_dir, ruta) = escribir_temporal(&contenido);

        let error = leer_metadatos(&ruta).unwrap_err();

        assert!(matches!(error, Error::GgufInvalido { .. }));
    }

    #[test]
    fn fichero_truncado_a_mitad_de_una_cadena_da_error_legible() {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"GGUF");
        contenido.extend_from_slice(&3u32.to_le_bytes());
        contenido.extend_from_slice(&0u64.to_le_bytes());
        contenido.extend_from_slice(&1u64.to_le_bytes()); // dice que viene un par
        contenido.extend_from_slice(&20u64.to_le_bytes()); // la clave mide 20 bytes...
        contenido.extend_from_slice(b"corta"); // ...pero el fichero se acaba a los 5
        let (_dir, ruta) = escribir_temporal(&contenido);

        let error = leer_metadatos(&ruta).unwrap_err();

        assert!(matches!(error, Error::GgufInvalido { .. }));
    }

    #[test]
    fn longitud_de_cadena_absurda_da_error_en_vez_de_reservar_memoria() {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"GGUF");
        contenido.extend_from_slice(&3u32.to_le_bytes());
        contenido.extend_from_slice(&0u64.to_le_bytes());
        contenido.extend_from_slice(&1u64.to_le_bytes());
        contenido.extend_from_slice(&u64::MAX.to_le_bytes()); // «esta clave mide 18 exabytes»
        let (_dir, ruta) = escribir_temporal(&contenido);

        let error = leer_metadatos(&ruta).unwrap_err();

        assert!(matches!(error, Error::GgufInvalido { .. }));
    }

    #[test]
    fn lista_con_longitud_absurda_da_error_en_vez_de_colgarse() {
        let pares = vec![("general.architecture", ValorPrueba::Cadena("llama".into()))];
        let mut contenido = cabecera_valida(&pares);
        // Un segundo par a mano, con un array que dice tener u64::MAX elementos de tipo U8.
        escribir_cadena(&mut contenido, "otra.clave");
        contenido.extend_from_slice(&9u32.to_le_bytes()); // tipo ARRAY
        contenido.extend_from_slice(&0u32.to_le_bytes()); // elementos de tipo U8
        contenido.extend_from_slice(&u64::MAX.to_le_bytes()); // «con dieciocho trillones de elementos»
                                                              // Hay que corregir el contador de pares: eran 1 y ahora son 2.
        contenido[4 + 4 + 8..4 + 4 + 8 + 8].copy_from_slice(&2u64.to_le_bytes());
        let (_dir, ruta) = escribir_temporal(&contenido);

        let error = leer_metadatos(&ruta).unwrap_err();

        assert!(matches!(error, Error::GgufInvalido { .. }));
    }

    #[test]
    fn tipo_de_valor_inexistente_da_error_legible() {
        let mut contenido = Vec::new();
        contenido.extend_from_slice(b"GGUF");
        contenido.extend_from_slice(&3u32.to_le_bytes());
        contenido.extend_from_slice(&0u64.to_le_bytes());
        contenido.extend_from_slice(&1u64.to_le_bytes());
        escribir_cadena(&mut contenido, "clave.rara");
        contenido.extend_from_slice(&99u32.to_le_bytes()); // tipo que no existe en la especificación
        let (_dir, ruta) = escribir_temporal(&contenido);

        let error = leer_metadatos(&ruta).unwrap_err();

        assert!(matches!(error, Error::GgufInvalido { .. }));
    }

    #[test]
    fn no_lee_el_fichero_entero() {
        let mut contenido = cabecera_valida(&pares_llama_completos());
        let tamano_cabecera = contenido.len();
        // Cien megabytes de relleno detrás de la cabecera: si el lector los tocara, esta prueba
        // tardaría segundos en vez de milisegundos, y en un `.gguf` real serían gigabytes de
        // pesos.
        contenido.resize(tamano_cabecera + 100 * 1024 * 1024, 0xAA);
        let (_dir, ruta) = escribir_temporal(&contenido);

        let inicio = std::time::Instant::now();
        let metadatos = leer_metadatos(&ruta).unwrap();
        let transcurrido = inicio.elapsed();

        assert_eq!(metadatos.numero_capas, Some(40));
        assert!(
            transcurrido < std::time::Duration::from_secs(2),
            "leer la cabecera tardó {transcurrido:?}: parece que se leyó el relleno"
        );
    }

    /// Prueba manual, no de humo: pesa el Devstral real y comprueba que la suma que declara su
    /// propia tabla de tensores es coherente con el tamaño del fichero en disco. Necesita el
    /// modelo descargado en `modelos/devstral-small-2-24b-Q4_K_M.gguf` —el mismo nombre de fichero
    /// que fija `programator.ejemplo.toml`—, relativo a la raíz del paquete, que es desde donde
    /// corre `cargo test`. Se ignora por defecto: sin ese GGUF de varios gigabytes no hay nada que
    /// pesar, y si el fichero no está, no se deja reventar con un pánico de Rust y su traza —se
    /// ejecuta a mano, y un pánico ahí es mala guía—: se avisa y se sale. Se deja
    /// puesta para el futuro, igual que la sonda de `motor::hardware`.
    ///
    /// **La igualdad no puede ser exacta.** `fin_datos` es el máximo de `offset + bytes` **sin
    /// alinear**, pero un escritor GGUF real rellena hasta la alineación también después del
    /// último tensor, no solo entre tensores consecutivos. Con un último tensor en Q4_K
    /// (144 mod 32 = 16) o en Q6_K (210 mod 32 = 18) sobran entre 1 y 31 bytes de relleno final que
    /// `inicio_datos + fin_datos` no cuenta. Exigir la igualdad exacta habría dado un falso
    /// negativo con un cálculo correcto; se tolera cualquier diferencia menor que la alineación.
    #[test]
    #[ignore]
    fn el_peso_del_devstral_real_cuadra_con_el_tamano_del_fichero() {
        let ruta = Path::new("modelos/devstral-small-2-24b-Q4_K_M.gguf");
        if !ruta.exists() {
            println!(
                "«{}» no está en este equipo: prueba omitida.",
                ruta.display()
            );
            return;
        }
        let informe = leer_modelo(ruta).expect("no se pudo leer el Devstral real");
        let tamano_fichero = std::fs::metadata(ruta)
            .expect("no se pudo consultar el tamaño del Devstral real")
            .len();
        let suma = informe.pesos.inicio_datos + informe.pesos.fin_datos;
        // Mismo valor por defecto que `ALINEACION_POR_DEFECTO` en `tensores.rs`: no se importa esa
        // constante privada solo para repetir aquí el mismo `32` que ya fija la especificación.
        let alineacion = informe
            .metadatos
            .alineacion
            .filter(|a| *a > 0)
            .unwrap_or(32);
        let relleno = tamano_fichero.saturating_sub(suma);

        println!("inicio_datos + fin_datos = {suma} | tamaño del fichero = {tamano_fichero}");
        assert!(
            suma <= tamano_fichero && relleno < alineacion,
            "inicio_datos + fin_datos ({suma}) debería quedar a menos de {alineacion} bytes por \
             debajo del tamaño del fichero ({tamano_fichero}): la diferencia de {relleno} bytes \
             es el relleno de alineación que un escritor real deja tras el último tensor, y por \
             eso se tolera hasta una alineación entera; una diferencia mayor, o que la suma \
             supere al fichero, sí sería un tamaño mal calculado en la tabla de tipos"
        );
    }
}
