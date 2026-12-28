//! Qué modelo gana cada clase y cada familia, cuáles se quedan y cuáles se propone retirar.
//!
//! Puro: recibe el registro, la tarjeta, lo que hay en la carpeta de modelos y el modelo en uso, y
//! no toca disco ni GPU. La redacción va aparte, en `redaccion`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::comparables::{repartir, Fuera};
use super::dudas::{dudas_de, Duda};
use super::que_medir::PorMedir;
use super::suplente::{provisional, suplente_de, Respaldo, Suplente};
use super::una_por_modelo::las_que_cuentan;
use crate::banco::ficha::{forma_de_puntuar, Familia, FormaDePuntuar};
use crate::banco::resultados::{FilaDeDesempeno, FAMILIAS, FILAS_DE_DESEMPENO};
use crate::motor::fichero_de_modelo::nombre_sin_extension;
use crate::motor::partes::{es_parte, nombre_del_modelo};
use crate::registro::modelo::{CodigoPuntuadoCon, EntradaDeModelo, Registro};

/// Lo que se compara: una fila de desempeño o una familia del banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Categoria {
    Clase(FilaDeDesempeno),
    Familia(Familia),
}

impl Categoria {
    /// Si su nota sale, en todo o en parte, de encargos de código: los que se puntúan con pruebas
    /// ocultas o, si no dan nota, con su rúbrica. Se deduce de cómo se puntúa cada familia y cada
    /// clase, para que no haya una lista que se quede vieja.
    pub fn depende_del_codigo(self) -> bool {
        let es_de_codigo = |familia, clase| {
            forma_de_puntuar(familia, clase) == Some(FormaDePuntuar::Comprobaciones)
        };
        let clases_de = |fila: FilaDeDesempeno| fila.clases().iter().copied();
        match self {
            Categoria::Clase(fila) => clases_de(fila).any(|c| es_de_codigo(Familia::Uso, Some(c))),
            Categoria::Familia(familia) => {
                es_de_codigo(familia, None)
                    || FILAS_DE_DESEMPENO
                        .iter()
                        .flat_map(|&fila| clases_de(fila))
                        .any(|c| es_de_codigo(familia, Some(c)))
            }
        }
    }
}

/// Las seis clases y después las tres familias, en el orden en que se cuentan.
pub fn categorias() -> Vec<Categoria> {
    FILAS_DE_DESEMPENO
        .iter()
        .map(|&fila| Categoria::Clase(fila))
        .chain(FAMILIAS.iter().map(|&familia| Categoria::Familia(familia)))
        .collect()
}

/// Lo que manda la propuesta.
pub struct Entrada<'a> {
    pub registro: &'a Registro,
    /// La tarjeta de esta máquina: solo cuentan sus cifras.
    pub tarjeta: &'a str,
    /// Los modelos de la carpeta: el fichero con que se carga cada uno y su tamaño en bytes.
    pub en_modelos: &'a [(String, u64)],
    /// El nombre, sin extensión, del modelo de `programator.toml`.
    pub modelo_en_uso: Option<&'a str>,
    /// Si el motor instalado carga el modelo que se llama así, sin extensión
    /// (`donde_se_cargan::DondeSeCargan::lo_carga`). Lo que no carga no cuenta, como lo
    /// que no tiene fichero.
    pub lo_carga: &'a dyn Fn(&str) -> bool,
}

/// Para quien no tiene motor que mirar: todo lo carga. Sirve donde los ficheros no están, como
/// al decidir qué modelos que faltan se reponen, y en las pruebas.
pub fn lo_carga_todo(_: &str) -> bool {
    true
}

/// El mejor de una categoría, o nadie si nadie tiene nota.
#[derive(Debug, Clone, PartialEq)]
pub struct Ganador {
    pub categoria: Categoria,
    pub ganador: Option<Vencedor>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vencedor {
    pub nombre: String,
    pub nota: f64,
}

/// Un modelo que gana algo, o el que está en uso aunque no gane nada.
#[derive(Debug, Clone, PartialEq)]
pub struct SeQueda {
    pub nombre: String,
    pub gana: Vec<Categoria>,
    pub en_uso: bool,
}

/// Un modelo que no gana nada, con su mejor nota y quién le gana ahí.
#[derive(Debug, Clone, PartialEq)]
pub struct ParaRetirar {
    pub nombre: String,
    /// La huella con que se midió: con otra, el fichero de la carpeta no es el que se comparó.
    pub huella_sha256: String,
    pub mejor_nota: f64,
    pub en: Categoria,
    pub le_gana: Vencedor,
    /// Todos los que le ganan en alguna categoría: se retira por las notas de todos ellos.
    pub le_ganan: Vec<String>,
}

/// El modelo en uso cuando no gana nada: se queda, y se dice cuál lo sustituiría.
#[derive(Debug, Clone, PartialEq)]
pub struct EnUsoSinVictorias {
    pub nombre: String,
    pub sustituto: Option<String>,
    /// Todos los que le ganan en alguna categoría.
    pub le_ganan: Vec<String>,
}

/// De qué tanda sale cada cifra.
#[derive(Debug, Clone, PartialEq)]
pub struct Procedencia {
    pub nombre: String,
    pub tanda: String,
    pub medido_el: String,
    /// Lo que se midió: la huella y, si se sabe, los bytes.
    pub huella_sha256: String,
    pub tamano: Option<u64>,
}

/// Una categoría que depende del código y no se compara, porque sus notas no se puntuaron igual:
/// unas ejecutando las pruebas ocultas, otras leyendo el código con la rúbrica, o no se sabe.
#[derive(Debug, Clone, PartialEq)]
pub struct Excluida {
    pub categoria: Categoria,
    /// Cada modelo con nota en ella, y cómo se puntuó su código (`None`: no se sabe).
    pub formas: Vec<(String, Option<CodigoPuntuadoCon>)>,
    /// Los encargos que no se puntuaron igual a todos, o de los que no se sabe.
    pub encargos: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Propuesta {
    pub tarjeta: String,
    pub procedencia: Vec<Procedencia>,
    /// Todas las categorías; las excluidas, sin ganador.
    pub ganadores: Vec<Ganador>,
    /// Las categorías que no se comparan, y por qué.
    pub excluidas: Vec<Excluida>,
    /// Los modelos que no entran en una categoría, porque su nota sale de otros encargos.
    pub fuera: Vec<Fuera>,
    /// Modelos con alguna nota sin comparar: ni se retiran ni los sustituye otro, aunque no ganen
    /// nada.
    pub sin_decidir: Vec<String>,
    /// Dónde y por qué no se ha podido comparar cada uno de los de `sin_decidir`.
    pub dudas: Vec<Duda>,
    /// Qué modelos hay que medir para resolverlas ([`super::que_medir`]). [`proponer`] lo deja vacío:
    /// hace falta mirar el banco.
    pub por_medir: Vec<PorMedir>,
    /// Quién ocuparía el sitio del modelo por defecto si faltara su fichero y no ganara nadie.
    pub provisional: Option<Suplente>,
    pub se_quedan: Vec<SeQueda>,
    pub para_retirar: Vec<ParaRetirar>,
    /// Modelos con notas solo en categorías excluidas: no se decide nada sobre ellos.
    pub sin_comparar: Vec<String>,
    /// Ficheros de la carpeta de modelos sin cifras en esta tarjeta.
    pub sin_medir: Vec<String>,
    /// Los modelos de esta tarjeta, sin retirar, que están en el registro y no tienen fichero en
    /// la carpeta de modelos: no cuentan para nada hasta que se repongan.
    pub sin_fichero: Vec<String>,
    pub en_uso_sin_victorias: Option<EnUsoSinVictorias>,
    /// Hay cifras que no se comparan y no queda ninguna categoría con ganador: no se propone ninguna
    /// sustitución ni retirada, y se dice por qué.
    pub sin_datos_para_decidir: bool,
}

/// Lo que se compara de un modelo en una categoría.
struct Medida<'a> {
    nombre: &'a str,
    nota: f64,
    inventados: usize,
    tokens_por_segundo: Option<f64>,
    tamano: Option<u64>,
}

/// Lo que sale de comparar los modelos en todas las categorías.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comparacion {
    pub ganadores: Vec<Ganador>,
    pub excluidas: Vec<Excluida>,
    pub fuera: Vec<Fuera>,
}

impl Comparacion {
    /// Si la nota de ese modelo en la categoría, si la tiene, se ha comparado con las de los demás.
    pub fn se_compara(&self, categoria: Categoria, nombre: &str) -> bool {
        let excluida = self.excluidas.iter().any(|x| x.categoria == categoria);
        let fuera = self
            .fuera
            .iter()
            .filter(|f| f.categoria == categoria)
            .any(|f| f.modelos.iter().any(|(modelo, _)| modelo == nombre));
        !excluida && !fuera
    }
}

/// Quién gana cada categoría, y qué no se compara. Es la regla única de comparar modelos: la usan
/// la propuesta de la revisión y la elección del modelo para cada encargo.
pub fn comparar(entrada: &Entrada) -> Comparacion {
    let cuentan = que_cuentan(entrada);
    let tamanos: BTreeMap<&str, u64> = entrada
        .en_modelos
        .iter()
        .filter_map(|(fichero, tamano)| Some((nombre_en_la_carpeta(fichero)?, *tamano)))
        .collect();
    let mut comparacion = Comparacion::default();
    for categoria in categorias() {
        let con_nota: Vec<&EntradaDeModelo> = cuentan
            .iter()
            .copied()
            .filter(|e| tiene_nota(e, categoria))
            .collect();
        let reparto = repartir(categoria, &con_nota, entrada.modelo_en_uso);
        comparacion.ganadores.push(Ganador {
            categoria,
            ganador: match reparto.excluida {
                Some(_) => None,
                None => ganador_de(categoria, &reparto.deciden, &tamanos),
            },
        });
        comparacion.excluidas.extend(reparto.excluida);
        comparacion.fuera.extend(reparto.fuera);
    }
    comparacion
}

/// El nombre del modelo de un fichero de la carpeta. Los de una carpeta de verdad no llevan barras,
/// pero al decidir qué se repone llegan también los que salen de un nombre del registro, que alguien
/// pudo editar: ese se compara entero, para que `../m` no pase por `m`.
fn nombre_en_la_carpeta(fichero: &str) -> Option<&str> {
    if fichero.contains('/') {
        nombre_sin_extension(fichero)
    } else {
        nombre_del_modelo(fichero)
    }
}

/// Si el modelo que se llama `nombre` tiene su fichero en la carpeta de modelos (`en_modelos`, con
/// su tamaño en bytes). Se compara por el nombre del modelo, que es como lo guardan el registro y la
/// tanda.
pub fn tiene_fichero(nombre: &str, en_modelos: &[(String, u64)]) -> bool {
    tamano_en_la_carpeta(nombre, en_modelos).is_some()
}

/// Lo que pesa en la carpeta el modelo que se llama `nombre`, si está.
pub(super) fn tamano_en_la_carpeta(nombre: &str, en_modelos: &[(String, u64)]) -> Option<u64> {
    fichero_en_la_carpeta(nombre, en_modelos).map(|(_, tamano)| *tamano)
}

/// El fichero con que se carga el modelo que se llama `nombre`, y lo que pesa el modelo, si está.
pub(super) fn fichero_en_la_carpeta<'a>(
    nombre: &str,
    en_modelos: &'a [(String, u64)],
) -> Option<&'a (String, u64)> {
    en_modelos
        .iter()
        .find(|(fichero, _)| nombre_en_la_carpeta(fichero) == Some(nombre))
}

/// Las entradas que cuentan: las de esta tarjeta que no se han retirado, tienen su fichero en la
/// carpeta de modelos y el motor instalado las carga. Un modelo sin fichero, o que el motor no
/// carga, no se puede cargar: no gana, no se queda, no se propone retirar y no sustituye a nadie.
pub(super) fn que_cuentan<'a>(entrada: &Entrada<'a>) -> Vec<&'a EntradaDeModelo> {
    de_esta_tarjeta_sin_retirar(entrada)
        .into_iter()
        .filter(|e| tiene_fichero(&e.nombre, entrada.en_modelos) && (entrada.lo_carga)(&e.nombre))
        .collect()
}

/// Las de esta tarjeta, sin retirar, que no tienen fichero: se dicen aparte, para reponerlas.
fn sin_fichero(entrada: &Entrada) -> Vec<String> {
    de_esta_tarjeta_sin_retirar(entrada)
        .into_iter()
        .filter(|e| !tiene_fichero(&e.nombre, entrada.en_modelos))
        .map(|e| e.nombre.clone())
        .collect()
}

/// Una por modelo ([`super::una_por_modelo`]).
fn de_esta_tarjeta_sin_retirar<'a>(entrada: &Entrada<'a>) -> Vec<&'a EntradaDeModelo> {
    las_que_cuentan(entrada.registro, entrada.tarjeta, entrada.en_modelos)
}

/// Si las notas de una entrada valen en `tarjeta`: se midió en ella y no se ha retirado.
pub(super) fn vale_en(entrada: &EntradaDeModelo, tarjeta: &str) -> bool {
    entrada.tarjeta == tarjeta && entrada.retirado_el.is_none()
}

pub fn proponer(entrada: &Entrada) -> Propuesta {
    let cuentan = que_cuentan(entrada);
    let comparacion = comparar(entrada);
    let Comparacion {
        ganadores,
        excluidas,
        fuera,
    } = &comparacion;
    let sin_datos_para_decidir = !(excluidas.is_empty() && fuera.is_empty())
        && ganadores.iter().all(|g| g.ganador.is_none());
    let el_que_mas_gana = el_que_mas_gana(&cuentan, ganadores);
    let mut se_quedan = Vec::new();
    let mut para_retirar = Vec::new();
    let mut sin_comparar = Vec::new();
    let mut sin_notas = Vec::new();
    let mut sin_decidir = Vec::new();
    let mut dudas = Vec::new();
    for modelo in &cuentan {
        let en_uso = entrada.modelo_en_uso == Some(modelo.nombre.as_str());
        let gana = victorias_de(&modelo.nombre, ganadores);
        let tiene_notas = media_de_las_notas(modelo).is_some();
        let retirar = para_retirar_a(modelo, ganadores);
        let las_suyas = if gana.is_empty() && (en_uso || tiene_notas) {
            let sustituto = el_que_mas_gana.as_deref().filter(|_| en_uso);
            dudas_de(modelo, &comparacion, sustituto, &cuentan)
        } else {
            Vec::new()
        };
        let en_duda = !las_suyas.is_empty();
        if en_duda {
            sin_decidir.push(modelo.nombre.clone());
        }
        dudas.extend(las_suyas);
        if !gana.is_empty() || en_uso {
            se_quedan.push(SeQueda {
                nombre: modelo.nombre.clone(),
                gana,
                en_uso,
            });
        } else if !tiene_notas {
            sin_notas.push(modelo.nombre.clone());
        } else if !en_duda {
            para_retirar.extend(retirar);
        } else if retirar.is_none()
            && excluidas
                .iter()
                .any(|x| x.formas.iter().any(|(nombre, _)| *nombre == modelo.nombre))
        {
            sin_comparar.push(modelo.nombre.clone());
        }
    }
    // Sin nada que comparar no se propone sustituir al modelo en uso: no gana nada porque nadie
    // gana nada, no porque otro sea mejor. Tampoco si le falta alguna nota que otros tienen.
    let en_uso_sin_victorias = se_quedan
        .iter()
        .find(|q| q.en_uso && q.gana.is_empty())
        .filter(|q| !sin_datos_para_decidir && !sin_decidir.contains(&q.nombre))
        .map(|q| EnUsoSinVictorias {
            nombre: q.nombre.clone(),
            sustituto: el_que_mas_gana,
            le_ganan: cuentan
                .iter()
                .find(|e| e.nombre == q.nombre)
                .map(|e| los_que_le_ganan(e, &comparacion.ganadores))
                .unwrap_or_default(),
        });
    Propuesta {
        tarjeta: entrada.tarjeta.to_string(),
        procedencia: cuentan
            .iter()
            .map(|e| Procedencia {
                nombre: e.nombre.clone(),
                tanda: e.tanda.clone(),
                medido_el: e.medido_el.clone(),
                huella_sha256: e.huella_sha256.clone(),
                tamano: e.pesaba(),
            })
            .collect(),
        ganadores: comparacion.ganadores,
        excluidas: comparacion.excluidas,
        fuera: comparacion.fuera,
        sin_decidir,
        dudas,
        por_medir: Vec::new(),
        provisional: provisional(&cuentan),
        se_quedan,
        para_retirar,
        sin_comparar,
        sin_medir: sin_medir(entrada, &sin_notas),
        sin_fichero: sin_fichero(entrada),
        en_uso_sin_victorias,
        sin_datos_para_decidir,
    }
}

/// El mejor por nota; si empatan, el que inventó menos; luego el más rápido; luego el más pequeño.
fn ganador_de(
    categoria: Categoria,
    cuentan: &[&EntradaDeModelo],
    tamanos: &BTreeMap<&str, u64>,
) -> Option<Vencedor> {
    cuentan
        .iter()
        .filter_map(|e| medida(e, categoria, tamanos.get(e.nombre.as_str()).copied()))
        .min_by(mejor_primero)
        .map(|m| Vencedor {
            nombre: m.nombre.to_string(),
            nota: m.nota,
        })
}

fn medida<'a>(
    entrada: &'a EntradaDeModelo,
    categoria: Categoria,
    tamano: Option<u64>,
) -> Option<Medida<'a>> {
    let (nota, inventados, tokens_por_segundo) = match categoria {
        Categoria::Clase(fila) => {
            let clase = entrada.clase.iter().find(|c| c.clase == fila)?;
            (clase.nota?, clase.inventados, clase.tokens_por_segundo)
        }
        Categoria::Familia(familia) => (
            nota_de_familia(entrada, familia)?,
            entrada.clase.iter().map(|c| c.inventados).sum(),
            entrada.generando_tokens_por_segundo,
        ),
    };
    Some(Medida {
        nombre: &entrada.nombre,
        nota,
        inventados,
        tokens_por_segundo,
        tamano,
    })
}

fn nota_de_familia(entrada: &EntradaDeModelo, familia: Familia) -> Option<f64> {
    match familia {
        Familia::Oficio => entrada.familias.oficio,
        Familia::Criterio => entrada.familias.criterio,
        Familia::Uso => entrada.familias.uso,
    }
}

/// Si el modelo tiene una nota que cuente en la categoría.
pub(super) fn tiene_nota(entrada: &EntradaDeModelo, categoria: Categoria) -> bool {
    medida(entrada, categoria, None).is_some()
}

/// La media de las notas que cuentan, de todas las categorías. `None` si no tiene ninguna.
pub(super) fn media_de_las_notas(entrada: &EntradaDeModelo) -> Option<f64> {
    let notas: Vec<f64> = categorias()
        .into_iter()
        .filter_map(|categoria| Some(medida(entrada, categoria, None)?.nota))
        .collect();
    (!notas.is_empty()).then(|| notas.iter().sum::<f64>() / notas.len() as f64)
}

/// `Less` si `a` va delante. Lo que falta va detrás; al final, el nombre, para que no dependa del
/// orden del registro.
fn mejor_primero(a: &Medida, b: &Medida) -> Ordering {
    b.nota
        .total_cmp(&a.nota)
        .then(a.inventados.cmp(&b.inventados))
        .then(lo_que_falta_detras(
            a.tokens_por_segundo,
            b.tokens_por_segundo,
            |x, y| y.total_cmp(x),
        ))
        .then(lo_que_falta_detras(a.tamano, b.tamano, |x, y| x.cmp(y)))
        .then(a.nombre.cmp(b.nombre))
}

/// Si están los dos, `orden` dice cuál va delante (`Less`, el de `a`); si falta uno, va detrás.
fn lo_que_falta_detras<T>(
    a: Option<T>,
    b: Option<T>,
    orden: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => orden(&x, &y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn victorias_de(nombre: &str, ganadores: &[Ganador]) -> Vec<Categoria> {
    ganadores
        .iter()
        .filter(|g| g.ganador.as_ref().is_some_and(|v| v.nombre == nombre))
        .map(|g| g.categoria)
        .collect()
}

/// Los que ganan las categorías en las que `modelo`, que no gana ninguna, tiene nota.
fn los_que_le_ganan(modelo: &EntradaDeModelo, ganadores: &[Ganador]) -> Vec<String> {
    let nombres: BTreeSet<&String> = ganadores
        .iter()
        .filter(|g| tiene_nota(modelo, g.categoria))
        .filter_map(|g| Some(&g.ganador.as_ref()?.nombre))
        .collect();
    nombres.into_iter().cloned().collect()
}

/// Su mejor nota y quién le gana en esa categoría. Sin ninguna nota, nada: no se propone retirar
/// un modelo sin medir.
fn para_retirar_a(modelo: &EntradaDeModelo, ganadores: &[Ganador]) -> Option<ParaRetirar> {
    // Solo donde alguien gana: en una categoría excluida hay notas pero no ganador, y no sirve
    // para decir quién le gana.
    ganadores
        .iter()
        .filter(|g| g.ganador.is_some())
        .filter_map(|g| {
            let nota = medida(modelo, g.categoria, None)?.nota;
            Some((g, nota))
        })
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .and_then(|(g, nota)| {
            Some(ParaRetirar {
                nombre: modelo.nombre.clone(),
                huella_sha256: modelo.huella_sha256.clone(),
                mejor_nota: nota,
                en: g.categoria,
                le_gana: g.ganador.clone()?,
                le_ganan: los_que_le_ganan(modelo, ganadores),
            })
        })
}

/// El modelo que la revisión dejaría por defecto en esta tarjeta: el que está en uso si gana algo
/// o no se ha podido comparar en todo y, si no, o si no hay ninguno en uso, el que lo sustituiría al
/// cerrarla (`cerrar.rs`), que si falta el fichero del que está en uso puede ser uno provisional.
pub fn el_que_quedaria_por_defecto(entrada: &Entrada) -> Option<String> {
    let propuesta = proponer(entrada);
    match propuesta
        .se_quedan
        .iter()
        .find(|q| q.en_uso && (!q.gana.is_empty() || propuesta.sin_decidir.contains(&q.nombre)))
    {
        Some(en_uso) => Some(en_uso.nombre.clone()),
        None if entrada
            .modelo_en_uso
            .is_some_and(|uso| propuesta.sin_fichero.iter().any(|falta| falta == uso)) =>
        {
            suplente_de(&propuesta)
                .filter(|suplente| suplente.respaldo != Respaldo::SinNotas)
                .map(|suplente| suplente.nombre)
        }
        None => sustituto(&propuesta.se_quedan),
    }
}

fn el_que_mas_gana(cuentan: &[&EntradaDeModelo], ganadores: &[Ganador]) -> Option<String> {
    let con_sus_victorias: Vec<SeQueda> = cuentan
        .iter()
        .map(|e| SeQueda {
            nombre: e.nombre.clone(),
            gana: victorias_de(&e.nombre, ganadores),
            en_uso: false,
        })
        .collect();
    sustituto(&con_sus_victorias)
}

/// El que más categorías gana, de los que se quedan; si empatan, el primero en el registro.
pub(crate) fn sustituto(se_quedan: &[SeQueda]) -> Option<String> {
    se_quedan
        .iter()
        .filter(|q| !q.gana.is_empty())
        .fold(None::<&SeQueda>, |mejor, q| match mejor {
            Some(m) if m.gana.len() >= q.gana.len() => Some(m),
            _ => Some(q),
        })
        .map(|q| q.nombre.clone())
}

/// Los modelos de la carpeta sin entrada de esta tarjeta, y los que la tienen sin ninguna nota.
fn sin_medir(entrada: &Entrada, sin_notas: &[String]) -> Vec<String> {
    let con_entrada: Vec<&str> = entrada
        .registro
        .modelo
        .iter()
        .filter(|e| e.tarjeta == entrada.tarjeta)
        .map(|e| e.nombre.as_str())
        .collect();
    entrada
        .en_modelos
        .iter()
        .filter_map(|(fichero, _)| {
            let nombre = nombre_en_la_carpeta(fichero)?;
            let medido = con_entrada.contains(&nombre) && !sin_notas.iter().any(|s| s == nombre);
            // Un partido se nombra por su modelo, que es como se le pide al banco.
            let como_se_pide = if es_parte(fichero) { nombre } else { fichero };
            (!medido).then(|| como_se_pide.to_string())
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::resultados::PuntuadaCon;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::{NotaDeClase, NotasDeFamilia};
    use crate::revision::comparables::Diferencia;
    use crate::revision::dudas::PorQue;

    use crate::revision::pruebas_comunes::TARJETA;

    /// Un modelo con la misma nota en todo, sin inventados, a 10 tokens por segundo, y con su
    /// código puntuado ejecutando las pruebas ocultas, como todos los demás de estas pruebas:
    /// así sus cifras de código se comparan.
    fn modelo(nombre: &str, nota: f64) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::PruebasOcultas);
        e.nombre = nombre.into();
        e.tanda = format!("tanda-{nombre}");
        e.huella_sha256 = format!("huella-{nombre}");
        e.familias = NotasDeFamilia {
            oficio: Some(nota),
            criterio: Some(nota),
            uso: Some(nota),
        };
        e.generando_tokens_por_segundo = Some(10.0);
        e.clase = FILAS_DE_DESEMPENO
            .iter()
            .map(|&fila| NotaDeClase {
                clase: fila,
                nota: Some(nota),
                inventados: 0,
                tokens_por_segundo: Some(10.0),
            })
            .collect();
        e
    }

    fn con_nota_en(mut e: EntradaDeModelo, fila: FilaDeDesempeno, nota: f64) -> EntradaDeModelo {
        for clase in &mut e.clase {
            if clase.clase == fila {
                clase.nota = Some(nota);
            }
        }
        e
    }

    /// El tamaño del fichero que el montaje pone a los modelos cuyo fichero la prueba no nombra.
    /// El mayor posible: en el desempate por tamaño va detrás de cualquier tamaño que la prueba
    /// pase, y entre dos así decide el nombre, como cuando el tamaño faltaba.
    const TAMANO_DEL_MONTAJE: u64 = u64::MAX;

    /// La propuesta con el fichero de cada modelo de esta tarjeta en la carpeta de modelos: los que
    /// la prueba nombra en `en_modelos`, con su tamaño, y los demás con [`TAMANO_DEL_MONTAJE`].
    fn proponer_con(
        modelos: Vec<EntradaDeModelo>,
        en_modelos: &[(&str, u64)],
        en_uso: Option<&str>,
    ) -> Propuesta {
        let mut todos: Vec<(String, u64)> = en_modelos
            .iter()
            .map(|(f, t)| (f.to_string(), *t))
            .collect();
        for m in modelos.iter().filter(|m| m.tarjeta == TARJETA) {
            if !tiene_fichero(&m.nombre, &todos) {
                todos.push((format!("{}.gguf", m.nombre), TAMANO_DEL_MONTAJE));
            }
        }
        let todos: Vec<(&str, u64)> = todos.iter().map(|(f, t)| (f.as_str(), *t)).collect();
        proponer_exactamente_con(modelos, &todos, en_uso)
    }

    /// La propuesta con la carpeta de modelos tal como la da la prueba: un modelo cuyo fichero
    /// no está en `en_modelos` falta.
    fn proponer_exactamente_con(
        modelos: Vec<EntradaDeModelo>,
        en_modelos: &[(&str, u64)],
        en_uso: Option<&str>,
    ) -> Propuesta {
        let registro = Registro { modelo: modelos };
        let en_modelos: Vec<(String, u64)> = en_modelos
            .iter()
            .map(|(f, t)| (f.to_string(), *t))
            .collect();
        proponer(&Entrada {
            registro: &registro,
            tarjeta: TARJETA,
            en_modelos: &en_modelos,
            modelo_en_uso: en_uso,
            lo_carga: &lo_carga_todo,
        })
    }

    fn ganador(propuesta: &Propuesta, categoria: Categoria) -> Option<&str> {
        propuesta
            .ganadores
            .iter()
            .find(|g| g.categoria == categoria)
            .and_then(|g| g.ganador.as_ref())
            .map(|v| v.nombre.as_str())
    }

    const FORMAS: Categoria = Categoria::Clase(FilaDeDesempeno::Formas);

    #[test]
    fn tiene_fichero_compara_por_el_nombre_sin_extension() {
        let en_modelos = vec![
            ("modelo-a.gguf".to_string(), 1),
            ("modelo-b.GGUF".to_string(), 2),
            ("modelo-c.bin".to_string(), 3),
        ];

        assert!(tiene_fichero("modelo-a", &en_modelos));
        assert!(tiene_fichero("modelo-b", &en_modelos));
        assert!(!tiene_fichero("modelo-a.gguf", &en_modelos));
        assert!(!tiene_fichero("modelo-c.bin", &en_modelos));
        assert!(!tiene_fichero("modelo-c", &en_modelos));
        assert!(!tiene_fichero("modelo-a", &[]));
    }

    #[test]
    fn un_partido_cuenta_por_el_nombre_de_su_modelo() {
        let en_modelos = [("fuerte-00001-of-00002.gguf", 9), ("flojo.gguf", 1)];
        let medidos = proponer_exactamente_con(
            vec![modelo("fuerte", 4.0), modelo("flojo", 2.0)],
            &en_modelos,
            None,
        );
        assert_eq!(ganador(&medidos, FORMAS), Some("fuerte"));
        assert_eq!(medidos.sin_medir, Vec::<String>::new());

        let sin_medir = proponer_exactamente_con(vec![modelo("flojo", 2.0)], &en_modelos, None);
        assert_eq!(sin_medir.sin_medir, ["fuerte"]);
    }

    /// Un modelo sin fichero no se puede cargar, así que no gana nada aunque sus cifras sean las
    /// mejores.
    #[test]
    fn un_ausente_que_ganaria_no_gana_y_gana_el_mejor_presente() {
        let propuesta = proponer_exactamente_con(
            vec![modelo("fuerte", 4.0), modelo("flojo", 2.0)],
            &[("flojo.gguf", 1)],
            None,
        );
        assert_eq!(ganador(&propuesta, FORMAS), Some("flojo"));
        assert!(propuesta.se_quedan.iter().all(|q| q.nombre != "fuerte"));
    }

    #[test]
    fn un_ausente_que_no_gana_nada_no_se_propone_retirar() {
        let propuesta = proponer_exactamente_con(
            vec![modelo("fuerte", 4.0), modelo("flojo", 2.0)],
            &[("fuerte.gguf", 1)],
            None,
        );
        assert!(propuesta.para_retirar.is_empty(), "{propuesta:?}");
    }

    #[test]
    fn un_ausente_no_puede_ser_el_sustituto_del_modelo_en_uso() {
        let propuesta = proponer_exactamente_con(
            vec![
                modelo("en-uso", 1.0),
                modelo("mejor", 4.0),
                modelo("medio", 2.0),
            ],
            &[("en-uso.gguf", 1), ("medio.gguf", 1)],
            Some("en-uso"),
        );
        assert_eq!(
            propuesta.en_uso_sin_victorias,
            Some(EnUsoSinVictorias {
                nombre: "en-uso".into(),
                sustituto: Some("medio".into()),
                le_ganan: vec!["medio".into()],
            })
        );
    }

    #[test]
    fn sin_fichero_lista_los_ausentes_de_esta_tarjeta_sin_retirar() {
        let mut retirado = modelo("retirado", 3.0);
        retirado.retirado_el = Some("2026-10-01".into());
        let mut de_otra = modelo("de-otra", 3.0);
        de_otra.tarjeta = "Otra tarjeta".into();
        let propuesta = proponer_exactamente_con(
            vec![modelo("a", 3.0), modelo("b", 3.0), retirado, de_otra],
            &[("a.gguf", 1)],
            None,
        );
        assert_eq!(propuesta.sin_fichero, ["b"]);
    }

    #[test]
    fn hay_seis_clases_y_tres_familias() {
        assert_eq!(categorias().len(), 9);
    }

    #[test]
    fn gana_la_mejor_nota() {
        let propuesta = proponer_con(vec![modelo("a", 2.0), modelo("b", 3.0)], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("b"));
        assert_eq!(
            ganador(&propuesta, Categoria::Familia(Familia::Uso)),
            Some("b")
        );
    }

    #[test]
    fn si_empatan_gana_el_que_invento_menos() {
        let mut a = modelo("a", 3.0);
        a.clase[0].inventados = 2;
        let propuesta = proponer_con(vec![a, modelo("b", 3.0)], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("b"));
        // En las familias cuentan los inventados de todas sus clases.
        assert_eq!(
            ganador(&propuesta, Categoria::Familia(Familia::Oficio)),
            Some("b")
        );
    }

    #[test]
    fn si_siguen_empatados_gana_el_mas_rapido() {
        // Por nombre ganaría «lento»: si gana «rapido» es por la velocidad.
        let mut rapido = modelo("rapido", 3.0);
        rapido.clase[0].tokens_por_segundo = Some(20.0);
        let mut lento = modelo("lento", 3.0);
        lento.clase[0].tokens_por_segundo = Some(5.0);
        let propuesta = proponer_con(vec![lento.clone(), rapido.clone()], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("rapido"));
        lento.clase[0].tokens_por_segundo = None;
        let propuesta = proponer_con(vec![lento, rapido], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("rapido"));
    }

    #[test]
    fn si_aun_empatan_gana_el_mas_pequeno() {
        let propuesta = proponer_con(
            vec![modelo("a", 3.0), modelo("b", 3.0), modelo("c", 3.0)],
            &[("a.gguf", 300), ("b.gguf", 100)],
            None,
        );
        assert_eq!(ganador(&propuesta, FORMAS), Some("b"));
    }

    #[test]
    fn una_clase_sin_nota_de_nadie_queda_sin_ganador() {
        let mut a = modelo("a", 3.0);
        a.clase[0].nota = None;
        let propuesta = proponer_con(vec![a], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), None);
        assert_eq!(
            ganador(&propuesta, Categoria::Clase(FilaDeDesempeno::Diagnostico)),
            Some("a")
        );
    }

    #[test]
    fn otra_tarjeta_y_los_retirados_no_cuentan() {
        let mut otra = modelo("otra", 5.0);
        otra.tarjeta = "Otra tarjeta".into();
        let mut retirado = modelo("retirado", 5.0);
        retirado.retirado_el = Some("2026-10-01".into());
        let propuesta = proponer_con(vec![otra, retirado, modelo("a", 1.0)], &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("a"));
        assert_eq!(propuesta.procedencia.len(), 1);
        assert_eq!(propuesta.procedencia[0].tanda, "tanda-a");
    }

    #[test]
    fn se_quedan_los_que_ganan_algo_y_los_demas_se_proponen_con_su_mejor_nota() {
        let fuerte = modelo("fuerte", 4.0);
        let especialista = con_nota_en(
            modelo("especialista", 1.0),
            FilaDeDesempeno::Diagnostico,
            5.0,
        );
        let flojo = con_nota_en(modelo("flojo", 1.0), FilaDeDesempeno::Formas, 3.0);
        let propuesta = proponer_con(vec![fuerte, especialista, flojo], &[], None);
        let quedan: Vec<&str> = propuesta
            .se_quedan
            .iter()
            .map(|q| q.nombre.as_str())
            .collect();
        assert_eq!(quedan, ["fuerte", "especialista"]);
        assert_eq!(
            propuesta.se_quedan[1].gana,
            [Categoria::Clase(FilaDeDesempeno::Diagnostico)]
        );
        assert_eq!(
            propuesta.para_retirar,
            [ParaRetirar {
                nombre: "flojo".into(),
                huella_sha256: "huella-flojo".into(),
                mejor_nota: 3.0,
                en: FORMAS,
                le_gana: Vencedor {
                    nombre: "fuerte".into(),
                    nota: 4.0
                },
                le_ganan: vec!["especialista".into(), "fuerte".into()],
            }]
        );
    }

    #[test]
    fn un_fichero_sin_entrada_sale_sin_medir_y_no_se_propone_retirar() {
        let propuesta = proponer_con(
            vec![modelo("a", 3.0)],
            &[("a.gguf", 1), ("nuevo.gguf", 1), ("notas.txt", 1)],
            None,
        );
        assert_eq!(propuesta.sin_medir, ["nuevo.gguf"]);
        assert!(propuesta.para_retirar.is_empty());
    }

    #[test]
    fn uno_medido_en_otra_tarjeta_aqui_esta_sin_medir() {
        let mut otra = modelo("b", 5.0);
        otra.tarjeta = "Otra tarjeta".into();
        let propuesta = proponer_con(vec![otra], &[("b.gguf", 1)], None);
        assert_eq!(propuesta.sin_medir, ["b.gguf"]);
    }

    #[test]
    fn el_modelo_en_uso_nunca_se_propone_y_si_lo_pierde_todo_se_dice_quien_lo_sustituiria() {
        let propuesta = proponer_con(
            vec![modelo("en-uso", 1.0), modelo("mejor", 4.0)],
            &[],
            Some("en-uso"),
        );
        assert!(propuesta.para_retirar.is_empty());
        assert!(propuesta
            .se_quedan
            .iter()
            .any(|q| q.nombre == "en-uso" && q.en_uso && q.gana.is_empty()));
        assert_eq!(
            propuesta.en_uso_sin_victorias,
            Some(EnUsoSinVictorias {
                nombre: "en-uso".into(),
                sustituto: Some("mejor".into()),
                le_ganan: vec!["mejor".into()],
            })
        );
    }

    /// Lo que la tabla marca como «el que elegiría», con la carpeta montada como en `proponer_con`.
    fn quedaria(modelos: Vec<EntradaDeModelo>, en_uso: Option<&str>) -> Option<String> {
        let en_modelos: Vec<(String, u64)> = modelos
            .iter()
            .map(|m| (format!("{}.gguf", m.nombre), TAMANO_DEL_MONTAJE))
            .collect();
        el_que_quedaria_por_defecto(&Entrada {
            registro: &Registro { modelo: modelos },
            tarjeta: TARJETA,
            en_modelos: &en_modelos,
            modelo_en_uso: en_uso,
            lo_carga: &lo_carga_todo,
        })
    }

    /// Un modelo que el motor instalado no carga no gana ni queda por defecto, aunque sea el
    /// mejor: el siguiente ocupa su sitio.
    #[test]
    fn lo_que_el_motor_instalado_no_carga_no_cuenta() {
        let modelos = vec![modelo("peor", 1.0), modelo("nuevo", 4.0)];
        let en_modelos: Vec<(String, u64)> = modelos
            .iter()
            .map(|m| (format!("{}.gguf", m.nombre), TAMANO_DEL_MONTAJE))
            .collect();
        let registro = Registro { modelo: modelos };
        let no_carga_el_nuevo = |nombre: &str| nombre != "nuevo";
        let entrada = Entrada {
            registro: &registro,
            tarjeta: TARJETA,
            en_modelos: &en_modelos,
            modelo_en_uso: None,
            lo_carga: &no_carga_el_nuevo,
        };
        assert_eq!(
            el_que_quedaria_por_defecto(&entrada).as_deref(),
            Some("peor")
        );
        let propuesta = proponer(&entrada);
        assert!(
            propuesta.se_quedan.iter().all(|q| q.nombre != "nuevo"),
            "{propuesta:?}"
        );
    }

    #[test]
    fn t7_el_modelo_en_uso_que_gana_algo_se_queda_por_defecto() {
        let en_uso = con_nota_en(modelo("en-uso", 3.0), FilaDeDesempeno::Formas, 5.0);
        let modelos = vec![modelo("mejor", 4.0), en_uso];
        assert_eq!(quedaria(modelos, Some("en-uso")).as_deref(), Some("en-uso"));
    }

    #[test]
    fn t7_el_que_no_gana_nada_lo_sustituye_el_que_mas_gana() {
        let modelos = vec![modelo("en-uso", 1.0), modelo("mejor", 4.0)];
        assert_eq!(quedaria(modelos, Some("en-uso")).as_deref(), Some("mejor"));
    }

    #[test]
    fn t7_sin_modelo_en_uso_queda_el_que_mas_gana() {
        let modelos = vec![modelo("peor", 1.0), modelo("mejor", 4.0)];
        assert_eq!(quedaria(modelos, None).as_deref(), Some("mejor"));
    }

    #[test]
    fn t7_sin_nada_medido_no_queda_ninguno() {
        assert_eq!(quedaria(Vec::new(), Some("en-uso")), None);
    }

    /// Sin los encargos de `quitados`, como con un banco más corto o sin un lenguaje instalado.
    fn sin_encargos(mut e: EntradaDeModelo, quitados: &[&str]) -> EntradaDeModelo {
        if let Some(encargos) = &mut e.encargos_evaluados {
            encargos.retain(|encargo| !quitados.contains(&encargo.id.as_str()));
        }
        e
    }

    /// Con una repetición menos de cada encargo: no queda igual ninguna categoría.
    fn con_una_semilla_menos(mut e: EntradaDeModelo) -> EntradaDeModelo {
        for encargo in e.encargos_evaluados.iter_mut().flatten() {
            encargo.semillas.pop();
        }
        e
    }

    /// Como los registros de antes de la 1.8.0, sin la carpeta de su tanda.
    fn sin_saberse(mut e: EntradaDeModelo) -> EntradaDeModelo {
        e.encargos_evaluados = None;
        e
    }

    fn quedan(propuesta: &Propuesta) -> Vec<&str> {
        propuesta
            .se_quedan
            .iter()
            .map(|q| q.nombre.as_str())
            .collect()
    }

    /// Un modelo nuevo con un banco más corto y mejor nota no gana, no borra a nadie y no quita la
    /// elección que ya había.
    #[test]
    fn uno_medido_con_menos_encargos_se_queda_fuera_y_no_cambia_lo_que_habia() {
        let de_antes = || vec![modelo("en-uso", 3.0), modelo("mejor", 4.0)];
        let antes = proponer_con(de_antes(), &[], None);
        let mut con_el_nuevo = de_antes();
        con_el_nuevo.push(sin_encargos(
            modelo("corto", 5.0),
            &["U02", "U03", "U04", "U05"],
        ));
        for en_uso in [None, Some("mejor")] {
            let despues = proponer_con(con_el_nuevo.clone(), &[], en_uso);
            for categoria in [FORMAS, Categoria::Familia(Familia::Uso)] {
                let comparable = categoria == FORMAS;
                let esperado = if comparable { "corto" } else { "mejor" };
                assert_eq!(ganador(&despues, categoria), Some(esperado), "{en_uso:?}");
            }
            assert!(quedan(&despues).contains(&"mejor"));
            assert!(despues.fuera.iter().all(|f| f.modelos[0].0 == "corto"));
        }

        let del_todo = |en_uso| {
            let mut modelos = de_antes();
            modelos.push(con_una_semilla_menos(modelo("corto", 5.0)));
            proponer_con(modelos, &[], en_uso)
        };
        let despues = del_todo(None);
        assert_eq!(despues.ganadores, antes.ganadores);
        assert_eq!(despues.para_retirar, antes.para_retirar);
        assert_eq!(despues.sin_decidir, ["corto"]);
        let despues = del_todo(Some("mejor"));
        assert_eq!(despues.ganadores, antes.ganadores);
        assert_eq!(quedan(&despues), ["mejor"]);
        assert_eq!(despues.en_uso_sin_victorias, None);
    }

    /// Los encargos que decide el modelo en uso mandan aunque los suyos sean menos.
    #[test]
    fn deciden_los_encargos_del_modelo_en_uso() {
        let modelos = vec![
            con_una_semilla_menos(modelo("en-uso", 2.0)),
            modelo("a", 4.0),
            modelo("b", 3.0),
        ];
        let propuesta = proponer_con(modelos.clone(), &[], Some("en-uso"));
        assert!(propuesta
            .ganadores
            .iter()
            .all(|g| g.ganador.as_ref().is_some_and(|v| v.nombre == "en-uso")));
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_decidir, ["a", "b"]);
        assert_eq!(
            quedaria(modelos.clone(), Some("en-uso")).as_deref(),
            Some("en-uso")
        );

        // Sin modelo en uso, los que salen de más encargos; el de menos no se retira.
        let sin_uso = proponer_con(modelos, &[], None);
        assert_eq!(ganador(&sin_uso, FORMAS), Some("a"));
        assert_eq!(sin_uso.sin_decidir, ["en-uso"]);
        assert_eq!(sin_uso.para_retirar.len(), 1);
        assert_eq!(sin_uso.para_retirar[0].nombre, "b");
    }

    /// Dos grupos con otros encargos pero los mismos: ninguno decide, y no se propone nada.
    #[test]
    fn si_empatan_en_encargos_no_decide_nadie() {
        let mut otros = modelo("b", 5.0);
        for encargo in otros.encargos_evaluados.iter_mut().flatten() {
            encargo.id = format!("{}-otro", encargo.id);
        }
        let propuesta = proponer_con(vec![modelo("a", 2.0), otros], &[], None);
        assert!(propuesta.ganadores.iter().all(|g| g.ganador.is_none()));
        assert!(propuesta.para_retirar.is_empty());
        assert!(propuesta.sin_datos_para_decidir);
        assert_eq!(propuesta.sin_decidir, ["a", "b"]);
        assert_eq!(
            propuesta.fuera[0].modelos[0].1,
            Diferencia::Encargos {
                faltan: vec!["U01-otro".into()],
                sobran: Vec::new(),
            }
        );
    }

    /// Sin saberse de qué encargos salen, dos notas no se comparan ni entre ellas: no se retira ni
    /// se cambia nada, y el modelo en uso sigue atendiendo.
    #[test]
    fn sin_saberse_los_encargos_no_se_retira_ni_se_sustituye_a_nadie() {
        let modelos = vec![
            sin_saberse(modelo("en-uso", 1.0)),
            sin_saberse(modelo("a", 5.0)),
            modelo("nuevo", 4.0),
        ];
        let propuesta = proponer_con(modelos.clone(), &[], Some("en-uso"));
        assert_eq!(ganador(&propuesta, FORMAS), Some("en-uso"));
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.en_uso_sin_victorias, None);
        assert_eq!(
            propuesta.fuera[0].modelos[0],
            ("a".into(), Diferencia::NoSeSabe)
        );

        // Sin modelo en uso gana lo que se sabe, y los otros no se retiran.
        let propuesta = proponer_con(modelos, &[], None);
        assert_eq!(ganador(&propuesta, FORMAS), Some("nuevo"));
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_decidir, ["en-uso", "a"]);
    }

    /// Al que le falta la nota de una categoría que otros tienen puede ser el mejor en ella: aunque
    /// pierda en las demás, no se retira ni se sustituye.
    #[test]
    fn al_que_le_falta_una_nota_que_otros_tienen_no_se_le_retira_ni_se_le_sustituye() {
        let mut a_medias = sin_encargos(modelo("a-medias", 1.0), &["E03"]);
        a_medias.familias.oficio = None;
        let modelos = vec![modelo("mejor", 4.0), a_medias];

        let propuesta = proponer_con(modelos.clone(), &[], None);
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_decidir, ["a-medias"]);

        let en_uso = proponer_con(modelos.clone(), &[], Some("a-medias"));
        assert_eq!(en_uso.en_uso_sin_victorias, None);
        assert_eq!(en_uso.sin_decidir, ["a-medias"]);
        assert_eq!(
            quedaria(modelos, Some("a-medias")).as_deref(),
            Some("a-medias")
        );
    }

    /// La nota que le falta solo cuenta si la tiene quien le gana: que otro se midiera con una clase de
    /// más no deja a los demás sin decidir.
    #[test]
    fn la_nota_que_no_tiene_quien_le_gana_no_se_echa_en_falta() {
        let sin_formas = |nombre, nota| {
            let mut e = sin_encargos(modelo(nombre, nota), &["U01"]);
            e.clase.retain(|c| c.clase != FilaDeDesempeno::Formas);
            e
        };
        let mut con_formas = modelo("d", 1.0);
        for encargos in con_formas.encargos_evaluados.iter_mut() {
            encargos.retain(|encargo| encargo.id == "U01");
        }
        con_formas
            .clase
            .retain(|c| c.clase == FilaDeDesempeno::Formas);
        con_formas.familias = NotasDeFamilia::default();
        let modelos = vec![
            sin_formas("a", 2.0),
            sin_formas("b", 4.0),
            sin_formas("c", 1.0),
            con_formas,
        ];
        let propuesta = proponer_con(modelos.clone(), &[], Some("a"));
        assert_eq!(ganador(&propuesta, FORMAS), Some("d"));
        assert_eq!(propuesta.dudas, []);
        let cambio = propuesta.en_uso_sin_victorias.and_then(|e| e.sustituto);
        assert_eq!(cambio.as_deref(), Some("b"));
        assert_eq!(propuesta.para_retirar[0].nombre, "c");

        // Si la tiene el que lo sustituiría, sí, aunque ahí no gane nadie.
        let del_codigo = |mut e: EntradaDeModelo| {
            e.familias.oficio = None;
            sin_encargos(e, &["E03"])
        };
        let modelos = vec![
            del_codigo(modelo("a", 2.0)),
            modelo("b", 4.0),
            con_codigo(solo_con_notas_de_codigo(modelo("c", 1.0)), None),
        ];
        let propuesta = proponer_con(modelos, &[], Some("a"));
        let oficio = Categoria::Familia(Familia::Oficio);
        assert_eq!(ganador(&propuesta, oficio), None);
        let duda = propuesta
            .dudas
            .iter()
            .find(|d| d.categoria == oficio && d.modelo == "a");
        assert_eq!(duda.map(|d| d.porque), Some(PorQue::SinNota));
        assert_eq!(propuesta.en_uso_sin_victorias, None);
    }

    /// El que lo sustituiría puede no ser ninguno de los que le ganan: con ese tampoco se cambia sin
    /// compararlos. Al que no está en uso no lo sustituye nadie: basta con los que le ganan.
    #[test]
    fn no_se_cambia_por_uno_que_no_se_ha_medido_en_lo_mismo() {
        let solo_criterio = |nombre, nota| {
            let mut e = modelo(nombre, nota);
            e.clase.clear();
            (e.familias.oficio, e.familias.uso) = (None, None);
            for encargos in e.encargos_evaluados.iter_mut() {
                encargos.retain(|encargo| encargo.id == "E01");
            }
            e
        };
        let mut sin_criterio = sin_encargos(modelo("s", 3.0), &["E01"]);
        sin_criterio.familias.criterio = None;
        let modelos = vec![
            solo_criterio("a", 2.0),
            solo_criterio("w", 4.0),
            sin_criterio,
        ];
        let propuesta = proponer_con(modelos.clone(), &[], Some("a"));
        assert_eq!(ganador(&propuesta, FORMAS), Some("s"));
        assert_eq!(propuesta.sin_decidir, ["a"]);
        assert_eq!(propuesta.en_uso_sin_victorias, None);
        let propuesta = proponer_con(modelos, &[], Some("w"));
        assert_eq!(ganador(&propuesta, FORMAS), Some("s"));
        assert_eq!(propuesta.sin_decidir, Vec::<String>::new());
        let se_retiran = propuesta.para_retirar.iter().map(|r| r.nombre.as_str());
        assert_eq!(se_retiran.collect::<Vec<_>>(), ["a"]);
    }

    /// Uno solo con el código puntuado de otra forma se queda fuera, y los demás se comparan. Si es
    /// el que está en uso, no hay con quién compararlo y no decide nadie.
    #[test]
    fn uno_solo_puntuado_de_otra_forma_no_impide_comparar_a_los_demas() {
        let rubrica = Some(CodigoPuntuadoCon::Rubrica);
        let modelos = |raro: &str| -> Vec<EntradaDeModelo> {
            [("a", 2.0), ("b", 4.0), ("c", 1.0)]
                .into_iter()
                .map(|(nombre, nota)| {
                    let e = modelo(nombre, nota);
                    if nombre == raro {
                        con_codigo(e, rubrica)
                    } else {
                        e
                    }
                })
                .collect()
        };
        for al_reves in [false, true] {
            let proponer = |raro, en_uso| {
                let mut modelos = modelos(raro);
                if al_reves {
                    modelos.reverse();
                }
                proponer_con(modelos, &[], en_uso)
            };
            for en_uso in [None, Some("a")] {
                let propuesta = proponer("c", en_uso);
                assert_eq!(propuesta.excluidas, []);
                assert_eq!(ganador(&propuesta, FUNCION_ACOTADA), Some("b"));
                assert_eq!(propuesta.sin_decidir, ["c"]);
                assert!(propuesta.fuera.iter().all(|f| f.modelos.len() == 1
                    && matches!(f.modelos[0].1, Diferencia::CodigoDeOtraForma(_))));
                assert_eq!(propuesta.en_uso_sin_victorias.is_some(), en_uso.is_some());
            }
            let propuesta = proponer("a", Some("a"));
            assert_eq!(categorias_excluidas(&propuesta), las_de_codigo());
            assert!(propuesta.sin_decidir.contains(&"a".to_string()));
            assert_eq!(propuesta.en_uso_sin_victorias, None);
        }
    }

    /// El que no entregó nada se compara con las dos formas, que no se comparan entre sí: no une los
    /// dos grupos ni desempata.
    #[test]
    fn el_que_no_entrego_no_junta_a_los_que_no_se_comparan() {
        let con = |nombre, nota, forma| con_codigo(modelo(nombre, nota), Some(forma));
        let modelos = vec![
            con("nada", 0.0, CodigoPuntuadoCon::SinEntregas),
            con("r", 2.0, CodigoPuntuadoCon::Rubrica),
            con("p", 3.0, CodigoPuntuadoCon::PruebasOcultas),
        ];
        for en_uso in [None, Some("nada")] {
            let propuesta = proponer_con(modelos.clone(), &[], en_uso);
            assert_eq!(categorias_excluidas(&propuesta), las_de_codigo());
        }
        let mut con_otro = modelos.clone();
        con_otro.push(con("q", 1.0, CodigoPuntuadoCon::PruebasOcultas));
        let propuesta = proponer_con(con_otro, &[], None);
        assert_eq!(ganador(&propuesta, FUNCION_ACOTADA), Some("p"));
        assert_eq!(propuesta.sin_decidir, ["r"]);
    }

    /// El que solo se queda fuera en una clase se compara en las demás, pero tampoco se retira.
    #[test]
    fn quedar_fuera_en_una_clase_basta_para_no_retirarlo() {
        let modelos = vec![
            modelo("mejor", 4.0),
            sin_encargos(modelo("a", 1.0), &["U01"]),
        ];
        let propuesta = proponer_con(modelos, &[], Some("mejor"));
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_decidir, ["a"]);
        let donde: Vec<Categoria> = propuesta.fuera.iter().map(|f| f.categoria).collect();
        assert_eq!(
            donde,
            [
                FORMAS,
                Categoria::Clase(FilaDeDesempeno::AuditoriasJuntas),
                Categoria::Familia(Familia::Uso),
            ]
        );
    }

    #[test]
    fn el_modelo_en_uso_que_gana_algo_no_necesita_sustituto() {
        let propuesta = proponer_con(vec![modelo("en-uso", 4.0)], &[], Some("en-uso"));
        assert_eq!(propuesta.en_uso_sin_victorias, None);
    }

    const FUNCION_ACOTADA: Categoria = Categoria::Clase(FilaDeDesempeno::FuncionAcotada);

    fn con_codigo(mut e: EntradaDeModelo, forma: Option<CodigoPuntuadoCon>) -> EntradaDeModelo {
        e.codigo_puntuado_con = forma;
        e
    }

    /// Las categorías cuyas notas salen de encargos de código.
    fn las_de_codigo() -> Vec<Categoria> {
        categorias()
            .into_iter()
            .filter(|c| c.depende_del_codigo())
            .collect()
    }

    /// Sin más notas que las que dependen del código.
    fn solo_con_notas_de_codigo(mut e: EntradaDeModelo) -> EntradaDeModelo {
        e.familias.criterio = None;
        for clase in &mut e.clase {
            if !Categoria::Clase(clase.clase).depende_del_codigo() {
                clase.nota = None;
            }
        }
        e
    }

    fn categorias_excluidas(propuesta: &Propuesta) -> Vec<Categoria> {
        propuesta.excluidas.iter().map(|x| x.categoria).collect()
    }

    #[test]
    fn dependen_del_codigo_el_oficio_el_uso_y_la_funcion_acotada() {
        assert_eq!(
            las_de_codigo(),
            [
                FUNCION_ACOTADA,
                Categoria::Familia(Familia::Oficio),
                Categoria::Familia(Familia::Uso),
            ]
        );
    }

    #[test]
    fn con_la_misma_forma_de_puntuar_el_codigo_se_compara_como_siempre() {
        let rubrica = Some(CodigoPuntuadoCon::Rubrica);
        let propuesta = proponer_con(
            vec![
                con_codigo(modelo("a", 2.0), rubrica),
                con_codigo(modelo("b", 3.0), rubrica),
            ],
            &[],
            None,
        );
        assert!(propuesta.excluidas.is_empty());
        for categoria in las_de_codigo() {
            assert_eq!(ganador(&propuesta, categoria), Some("b"), "{categoria:?}");
        }
        assert!(!propuesta.sin_datos_para_decidir);
    }

    #[test]
    fn con_formas_distintas_las_cifras_de_codigo_se_dejan_fuera_y_se_dice_de_quien() {
        let propuesta = proponer_con(
            vec![
                con_codigo(modelo("a", 2.0), Some(CodigoPuntuadoCon::PruebasOcultas)),
                con_codigo(modelo("b", 3.0), Some(CodigoPuntuadoCon::Rubrica)),
            ],
            &[],
            None,
        );
        assert_eq!(categorias_excluidas(&propuesta), las_de_codigo());
        for categoria in las_de_codigo() {
            assert_eq!(ganador(&propuesta, categoria), None, "{categoria:?}");
        }
        assert_eq!(
            propuesta.excluidas[0].formas,
            [
                ("a".to_string(), Some(CodigoPuntuadoCon::PruebasOcultas)),
                ("b".to_string(), Some(CodigoPuntuadoCon::Rubrica)),
            ]
        );
        // Lo que no depende del código se sigue comparando, y decide.
        assert_eq!(ganador(&propuesta, FORMAS), Some("b"));
        assert!(!propuesta.sin_datos_para_decidir);
        // A «a» no le gana nadie en las de código, así que tampoco se retira.
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_decidir, ["a"]);
        let donde: Vec<Categoria> = propuesta.dudas.iter().map(|d| d.categoria).collect();
        assert_eq!(donde, las_de_codigo());
        let otra_forma = |d: &Duda| d.modelo == "a" && d.porque == PorQue::PuntuadoDeOtraForma;
        assert!(propuesta.dudas.iter().all(otra_forma));
    }

    /// El mejor en una categoría que no se compara no se retira ni se cambia por otro que solo le
    /// gana en las demás.
    #[test]
    fn el_mejor_en_lo_que_no_se_compara_no_se_retira_ni_se_sustituye() {
        let con_notas = |nombre, codigo, criterio, forma| {
            let mut e = con_codigo(modelo(nombre, codigo), Some(forma));
            e.familias.criterio = Some(criterio);
            e
        };
        let modelos = || {
            vec![
                con_notas("a", 5.0, 2.0, CodigoPuntuadoCon::Rubrica),
                con_notas("b", 1.0, 4.0, CodigoPuntuadoCon::PruebasOcultas),
            ]
            .into_iter()
            .map(|mut e| {
                e.clase
                    .retain(|c| Categoria::Clase(c.clase) == FUNCION_ACOTADA);
                e
            })
            .collect::<Vec<_>>()
        };
        let sin_uso = proponer_con(modelos(), &[], None);
        assert!(sin_uso.para_retirar.is_empty());
        assert_eq!(sin_uso.sin_decidir, ["a"]);
        let en_uso = proponer_con(modelos(), &[], Some("a"));
        assert_eq!(en_uso.en_uso_sin_victorias, None);
        assert_eq!(en_uso.sin_decidir, ["a"]);
        assert_eq!(quedaria(modelos(), Some("a")).as_deref(), Some("a"));
    }

    /// El modelo en uso se volvió a bajar con el mismo nombre: cuenta la medida del que hay, y se
    /// compara con ella aunque de la antigua no se sepan los encargos.
    #[test]
    fn la_medida_antigua_de_un_modelo_bajado_otra_vez_no_impide_compararlo() {
        let mut antigua = sin_saberse(modelo("a", 3.0));
        antigua.huella_sha256 = "la de antes".into();
        antigua.medido_el = "2026-01-01 10:00".into();
        for modelos in [
            vec![antigua.clone(), modelo("a", 2.0), modelo("b", 4.0)],
            vec![modelo("a", 2.0), modelo("b", 4.0), antigua],
        ] {
            let propuesta = proponer_con(modelos.clone(), &[], Some("a"));
            assert!(propuesta.fuera.is_empty(), "{:?}", propuesta.fuera);
            let en_uso = propuesta.en_uso_sin_victorias.unwrap();
            assert_eq!(en_uso.sustituto.as_deref(), Some("b"));
            assert_eq!(quedaria(modelos, Some("a")).as_deref(), Some("b"));
        }
    }

    /// Falta el que está en uso y los demás solo tienen código puntuado de dos formas: nadie gana,
    /// pero hay suplente.
    #[test]
    fn con_el_codigo_puntuado_de_dos_formas_tambien_hay_suplente() {
        let propuesta = proponer_con(
            vec![
                solo_con_notas_de_codigo(modelo("b", 4.0)),
                solo_con_notas_de_codigo(con_codigo(
                    modelo("c", 5.0),
                    Some(CodigoPuntuadoCon::Rubrica),
                )),
            ],
            &[],
            Some("falta"),
        );
        assert!(propuesta.ganadores.iter().all(|g| g.ganador.is_none()));
        assert_eq!(
            suplente_de(&propuesta),
            Some(Suplente {
                nombre: "c".into(),
                respaldo: Respaldo::SinComparar,
            })
        );
    }

    /// La regla, sobre muchos registros: a quien se retira o se cambia, en cada categoría en que
    /// tiene nota le gana otro con una nota de los mismos encargos y con el código puntuado igual.
    #[test]
    fn a_nadie_se_le_retira_sin_haberse_comparado_en_todas_sus_categorias() {
        let formas = [
            Some(CodigoPuntuadoCon::PruebasOcultas),
            Some(CodigoPuntuadoCon::Rubrica),
            None,
        ];
        let variante = |nombre: &str, nota: f64, n: usize| {
            let mut e = con_codigo(modelo(nombre, nota), formas[n % 3]);
            e = match n / 3 {
                0 => e,
                1 => con_una_semilla_menos(e),
                2 => sin_saberse(e),
                _ => {
                    e.familias.criterio = None;
                    sin_encargos(e, &["E01"])
                }
            };
            e
        };
        const VARIANTES: usize = 12;
        let mut retirados = 0;
        for n in 0..VARIANTES.pow(3) {
            let modelos = [
                variante("a", 2.0, n % VARIANTES),
                variante("b", 3.0, n / VARIANTES % VARIANTES),
                variante("c", 4.0, n / VARIANTES.pow(2)),
            ];
            for en_uso in [None, Some("a")] {
                let propuesta = proponer_con(modelos.to_vec(), &[], en_uso);
                let cambiado = propuesta.en_uso_sin_victorias.iter().map(|e| &e.nombre);
                for nombre in propuesta
                    .para_retirar
                    .iter()
                    .map(|r| &r.nombre)
                    .chain(cambiado)
                {
                    retirados += 1;
                    let suyo = modelos.iter().find(|m| m.nombre == *nombre).unwrap();
                    for g in &propuesta.ganadores {
                        let gana = g.ganador.as_ref().map(|v| &v.nombre);
                        let otro = modelos.iter().find(|m| Some(&m.nombre) == gana);
                        let Some(otro) = otro else {
                            assert!(!tiene_nota(suyo, g.categoria), "{n} {en_uso:?} {nombre}");
                            continue;
                        };
                        // Donde no tiene nota, el que la gana no es de los que le ganan a él.
                        if !tiene_nota(suyo, g.categoria) {
                            let le_gana = propuesta.ganadores.iter().any(|otra| {
                                let gana = otra.ganador.as_ref().map(|v| &v.nombre);
                                tiene_nota(suyo, otra.categoria) && gana == Some(&otro.nombre)
                            });
                            assert!(!le_gana, "{n} {en_uso:?} {nombre}");
                            continue;
                        }
                        assert!(suyo.encargos_evaluados.is_some(), "{n} {en_uso:?} {nombre}");
                        let encargos = |m: &EntradaDeModelo| {
                            let suyos = m.encargos_evaluados.clone().unwrap_or_default();
                            suyos.first().map(|e| e.semillas.clone())
                        };
                        assert_eq!(encargos(suyo), encargos(otro), "{n} {en_uso:?} {nombre}");
                        if g.categoria.depende_del_codigo() {
                            let forma = suyo.codigo_puntuado_con;
                            assert!(forma.is_some(), "{n} {en_uso:?} {nombre}");
                            assert_eq!(forma, otro.codigo_puntuado_con, "{n} {en_uso:?}");
                        }
                    }
                }
            }
        }
        assert!(retirados > 0, "la prueba no ha visto retirar a nadie");
    }

    #[test]
    fn una_forma_desconocida_deja_fuera_las_cifras_de_codigo() {
        let propuesta = proponer_con(
            vec![modelo("a", 2.0), con_codigo(modelo("antiguo", 3.0), None)],
            &[],
            None,
        );
        assert_eq!(categorias_excluidas(&propuesta), las_de_codigo());
        assert_eq!(
            ganador(&propuesta, Categoria::Familia(Familia::Oficio)),
            None
        );
    }

    #[test]
    fn uno_que_no_entrego_codigo_se_compara_con_cualquier_forma() {
        let sin_entregas = Some(CodigoPuntuadoCon::SinEntregas);
        for forma in [
            Some(CodigoPuntuadoCon::PruebasOcultas),
            Some(CodigoPuntuadoCon::Rubrica),
            sin_entregas,
        ] {
            let propuesta = proponer_con(
                vec![
                    con_codigo(modelo("nada", 0.0), sin_entregas),
                    con_codigo(modelo("a", 2.0), forma),
                    con_codigo(modelo("b", 3.0), forma),
                ],
                &[],
                None,
            );
            assert!(propuesta.excluidas.is_empty(), "{forma:?}");
            assert_eq!(ganador(&propuesta, FUNCION_ACOTADA), Some("b"), "{forma:?}");
        }
    }

    #[test]
    fn no_entregar_no_hace_comparables_formas_que_no_lo_son() {
        let sin_entregas = Some(CodigoPuntuadoCon::SinEntregas);
        for otras in [
            [
                Some(CodigoPuntuadoCon::PruebasOcultas),
                Some(CodigoPuntuadoCon::Rubrica),
            ],
            [Some(CodigoPuntuadoCon::PruebasOcultas), None],
            [None, None],
            [
                Some(CodigoPuntuadoCon::Mixto),
                Some(CodigoPuntuadoCon::Mixto),
            ],
        ] {
            let propuesta = proponer_con(
                vec![
                    con_codigo(modelo("nada", 0.0), sin_entregas),
                    con_codigo(modelo("a", 2.0), otras[0]),
                    con_codigo(modelo("b", 3.0), otras[1]),
                ],
                &[],
                None,
            );
            assert_eq!(
                categorias_excluidas(&propuesta),
                las_de_codigo(),
                "{otras:?}"
            );
        }
    }

    #[test]
    fn la_propuesta_dice_que_no_entrego_sin_hablar_de_tandas_antiguas() {
        let texto =
            crate::revision::mensajes::forma_del_codigo(Some(CodigoPuntuadoCon::SinEntregas));
        assert!(texto.contains("sin entregar"), "{texto}");
        assert!(!texto.contains("antes del"), "{texto}");
    }

    #[test]
    fn una_forma_mezclada_no_se_compara_ni_con_otra_mezclada() {
        let mixto = Some(CodigoPuntuadoCon::Mixto);
        let propuesta = proponer_con(
            vec![
                con_codigo(modelo("a", 2.0), mixto),
                con_codigo(modelo("b", 3.0), mixto),
            ],
            &[],
            None,
        );
        assert_eq!(categorias_excluidas(&propuesta), las_de_codigo());
    }

    /// Falta un lenguaje: el oficio se puntuó con la rúbrica y la función acotada con pruebas. Se
    /// compara lo que se puntuó igual en todos, encargo a encargo.
    #[test]
    fn un_codigo_mezclado_se_compara_donde_cada_encargo_se_puntuo_igual() {
        let con = |nombre, nota, del_oficio| {
            let mut e = con_codigo(modelo(nombre, nota), Some(CodigoPuntuadoCon::Mixto));
            for encargo in e.encargos_evaluados.iter_mut().flatten() {
                let forma = match (encargo.id.as_str(), encargo.familia) {
                    ("U03", _) => PuntuadaCon::PruebasOcultas,
                    (_, Familia::Oficio) => del_oficio,
                    _ => continue,
                };
                encargo.puntuadas_con = Some(vec![forma; encargo.semillas.len()]);
            }
            e
        };
        let oficio = Categoria::Familia(Familia::Oficio);
        let (rubrica, pruebas) = (PuntuadaCon::Rubrica, PuntuadaCon::PruebasOcultas);
        for (el_del_otro, fuera) in [
            (rubrica, vec![]),
            (PuntuadaCon::SinEntrega, vec![]),
            (pruebas, vec![oficio]),
        ] {
            let modelos = vec![con("a", 2.0, rubrica), con("b", 4.0, el_del_otro)];
            let propuesta = proponer_con(modelos, &[], Some("a"));
            assert_eq!(categorias_excluidas(&propuesta), fuera, "{el_del_otro:?}");
            let cambia = propuesta.en_uso_sin_victorias.is_some();
            assert_eq!(cambia, fuera.is_empty(), "{el_del_otro:?}");
            assert_eq!(ganador(&propuesta, FUNCION_ACOTADA), Some("b"));
            if let Some(excluida) = propuesta.excluidas.first() {
                assert_eq!(excluida.encargos, ["E03"]);
            }
        }
    }

    #[test]
    fn uno_solo_no_tiene_con_quien_compararse_y_su_forma_no_importa() {
        let propuesta = proponer_con(vec![con_codigo(modelo("a", 2.0), None)], &[], None);
        assert!(propuesta.excluidas.is_empty());
        assert_eq!(ganador(&propuesta, FUNCION_ACOTADA), Some("a"));
    }

    #[test]
    fn si_todo_lo_que_hay_se_deja_fuera_no_se_propone_nada() {
        let en_uso = solo_con_notas_de_codigo(modelo("en-uso", 1.0));
        let otro = solo_con_notas_de_codigo(con_codigo(
            modelo("otro", 4.0),
            Some(CodigoPuntuadoCon::Rubrica),
        ));
        let propuesta = proponer_con(vec![en_uso, otro], &[], Some("en-uso"));
        assert!(propuesta.sin_datos_para_decidir);
        assert!(propuesta.ganadores.iter().all(|g| g.ganador.is_none()));
        assert_eq!(propuesta.en_uso_sin_victorias, None);
        assert!(propuesta.para_retirar.is_empty());
        assert_eq!(propuesta.sin_comparar, ["otro"]);
        assert!(propuesta.sin_medir.is_empty());
    }
}
