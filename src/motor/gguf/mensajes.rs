//! Por qué un fichero GGUF no vale, tal como se le cuenta a una persona. Los lectores deciden; aquí
//! solo se redacta.

use crate::concordancia::cantidad;
use crate::motor::partes::final_de_la_primera_parte;
use std::fmt::Display;

/// Un número leído del fichero, con el sustantivo concordado.
fn cuantos(n: u64, singular: &str, plural: &str) -> String {
    // Solo decide entre uno y varios: el que no quepa en un `usize` es de los de varios.
    match usize::try_from(n) {
        Ok(n) => cantidad(n, singular, plural),
        Err(_) => format!("{n} {plural}"),
    }
}

/// Los cuatro primeros bytes no son `GGUF`.
pub(super) fn sin_numero_magico() -> String {
    "número mágico inválido: no empieza por «GGUF», no es un fichero GGUF".to_string()
}

/// Una versión del formato que este lector no conoce.
pub(super) fn version_desconocida(version: u32) -> String {
    format!("versión de GGUF desconocida: {version}")
}

/// La cabecera declara más tensores de los que se admiten.
pub(super) fn demasiados_tensores(declarados: u64, limite: u64) -> String {
    format!("la cabecera dice tener {declarados} tensores, más del límite de {limite}")
}

/// La cabecera declara más pares clave-valor de los que se admiten.
pub(super) fn demasiadas_claves(declaradas: u64, limite: u64) -> String {
    format!("la cabecera dice tener {declaradas} pares clave-valor, más del límite de {limite}")
}

/// Un valor de los metadatos con un tipo que no existe.
pub(super) fn tipo_de_valor_desconocido(clave: &str, codigo: u32) -> String {
    format!("tipo de valor desconocido para la clave «{clave}»: código {codigo}")
}

/// El inicio del bloque de datos más su tamaño no cabe en un `u64`.
pub(super) fn bloque_de_datos_desbordado() -> String {
    "el bloque de datos desborda al sumar su inicio y su tamaño".to_string()
}

/// Los metadatos pasan del tope de bytes que se leen.
pub(super) fn cabecera_demasiado_grande(limite: u64) -> String {
    format!("la cabecera supera el límite de {limite} bytes admitidos para metadatos")
}

/// El fichero se acabó o no se dejó leer a mitad de la cabecera.
pub(super) fn fichero_truncado(causa: &dyn Display) -> String {
    format!("fichero truncado o ilegible: {causa}")
}

/// Una cadena que dice medir más que el tope.
pub(super) fn cadena_demasiado_larga(longitud: u64, limite: u64) -> String {
    format!("una cadena de la cabecera dice medir {longitud} bytes, más del límite de {limite}")
}

/// Una cadena que dice medir más de lo que cabe en memoria en este sistema.
pub(super) fn cadena_que_no_cabe(longitud: u64) -> String {
    format!("una cadena de la cabecera dice medir {longitud} bytes, más de lo que cabe")
}

/// Una cadena que no es UTF-8.
pub(super) fn cadena_no_utf8(causa: &dyn Display) -> String {
    format!("una cadena de la cabecera no es UTF-8 válido: {causa}")
}

/// Listas dentro de listas más allá del tope.
pub(super) fn listas_demasiado_hondas(limite: u32) -> String {
    format!("arrays anidados más allá del límite de {limite} niveles")
}

/// Los elementos de una lista tienen un tipo que no existe.
pub(super) fn tipo_de_elemento_desconocido(codigo: u32) -> String {
    format!("tipo de elemento de array desconocido: código {codigo}")
}

/// Una lista con más elementos que el tope.
pub(super) fn lista_demasiado_larga(longitud: u64, limite: u64) -> String {
    format!("un array de la cabecera dice tener {longitud} elementos, más del límite de {limite}")
}

/// Un tensor con más dimensiones que el límite.
pub(super) fn demasiadas_dimensiones(nombre: &str, dimensiones: u32, limite: u32) -> String {
    format!("el tensor «{nombre}» dice tener {dimensiones} dimensiones, más del límite de {limite}")
}

/// Un tensor de una capa que no cabe: más de las que declara la cabecera (`declaradas`) o, si no
/// las declara, más del límite que se usa entonces.
pub(super) fn capa_de_mas(
    nombre: &str,
    capa: usize,
    declaradas: Option<u64>,
    limite: u64,
) -> String {
    match declaradas {
        Some(declaradas) => format!(
            "el tensor «{nombre}» declara la capa {capa}, pero la cabecera solo declara \
             {} (`block_count`)",
            cuantos(declaradas, "capa", "capas")
        ),
        None => format!(
            "el tensor «{nombre}» declara la capa {capa}, más del límite de {limite} capas que se \
             usa cuando la cabecera no trae `block_count`"
        ),
    }
}

/// Un tensor con un tipo que no está en la tabla de ggml.
pub(super) fn tipo_de_tensor_desconocido(nombre: &str, codigo: u32) -> String {
    format!("tipo de tensor desconocido en «{nombre}»: código {codigo}")
}

/// El producto de las dimensiones de un tensor no cabe en un `u64`.
pub(super) fn dimensiones_desbordadas(nombre: &str) -> String {
    format!("las dimensiones de «{nombre}» desbordan al multiplicarse")
}

/// El desplazamiento de un tensor más su tamaño no cabe en un `u64`.
pub(super) fn desplazamiento_desbordado(nombre: &str) -> String {
    format!("el desplazamiento de «{nombre}» más su tamaño desborda")
}

/// Alinear el inicio de los datos se sale de un `u64`.
pub(super) fn alineacion_desbordada(alineacion: u64) -> String {
    format!("la alineación {alineacion} lleva los datos más allá de lo que cabe")
}

/// El fichero acaba antes que los datos que declara su tabla de tensores.
pub(super) fn datos_cortados(tamano_del_fichero: u64, fin_de_los_datos: u64) -> String {
    format!(
        "el fichero mide {tamano_del_fichero} bytes pero la tabla de tensores declara datos hasta \
         el byte {fin_de_los_datos}: está truncado"
    )
}

/// Falta el fichero de una de las partes de un modelo partido.
pub(super) fn falta_la_parte(numero: u32, total: u32) -> String {
    format!(
        "el fichero no está: es la parte {numero} de {total} del modelo, y todas tienen que estar \
         en la misma carpeta"
    )
}

/// El fichero es de un modelo partido, pero no es su primera parte.
pub(super) fn no_es_la_primera_parte(numero: u32, total: u32, primera: &str) -> String {
    format!(
        "por su nombre es la parte {numero} de {total} de un modelo partido, y el motor solo lo \
         carga desde la primera, «{primera}»"
    )
}

/// Un modelo de `total` partes cuyo primer fichero no se llama como el motor necesita.
pub(super) fn partido_sin_nombre_de_parte(total: u64) -> String {
    format!(
        "es de un modelo partido en {total} ficheros, pero su nombre no acaba en «{}», y sin eso el \
         motor no encuentra los demás",
        final_de_la_primera_parte(total)
    )
}

/// Falta una de las claves de los modelos partidos.
pub(super) fn sin_clave_de_division(clave: &str) -> String {
    format!("es parte de un modelo partido, pero no trae la clave `{clave}`")
}

/// Una de las claves de los modelos partidos no tiene el tipo que exige el motor.
pub(super) fn clave_con_otro_tipo(clave: &str) -> String {
    format!("la clave `{clave}` no tiene el tipo que exige el motor, que no cargaría el modelo")
}

/// Una clave que cuenta algo y vale menos que cero.
pub(super) fn clave_negativa(clave: &str) -> String {
    format!("la clave `{clave}` vale un número negativo, y tendría que decir cuántos hay")
}

/// Lo que hay en la ruta no es un fichero: una carpeta, una tubería, un dispositivo.
pub(super) fn no_es_un_fichero_normal() -> String {
    "no es un fichero normal".to_string()
}

/// El fichero dice por dentro que el modelo tiene otro número de partes.
pub(super) fn otro_total_de_partes(por_dentro: u64, segun_el_nombre: u32) -> String {
    format!(
        "por dentro dice que el modelo tiene {} (`split.count`), y por su nombre son \
         {segun_el_nombre}",
        cuantos(por_dentro, "parte", "partes")
    )
}

/// El fichero dice por dentro que es otra parte.
pub(super) fn otro_numero_de_parte(por_dentro: u64, segun_el_nombre: u32) -> String {
    format!(
        "por dentro dice que es la parte {por_dentro} (`split.no`), y por su nombre es la \
         {segun_el_nombre}: los ficheros están cambiados"
    )
}

/// Un tensor que ya estaba en esta parte o en una anterior.
pub(super) fn tensor_repetido(nombre: &str) -> String {
    format!("el tensor «{nombre}» está repetido entre las partes del modelo")
}

/// Entre todas las partes no hay los tensores que declara la primera.
pub(super) fn otro_total_de_tensores(declarados: u64, leidos: usize) -> String {
    format!(
        "el modelo tiene {} (`split.tensors.count`), pero entre todas sus partes hay {leidos}",
        cuantos(declarados, "tensor", "tensores")
    )
}

/// Entre todas las partes hay más tensores de los que se admiten.
pub(super) fn demasiados_tensores_entre_las_partes(leidos: u64, limite: u64) -> String {
    format!("con esta parte, el modelo llega a {leidos} tensores, más del límite de {limite}")
}
