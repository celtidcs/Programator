//! La clasificación de los ficheros de los repositorios encontrados: candidatos, descartados con
//! su motivo, y ya descargados sin medir.
//!
//! Puro: recibe los detalles ya pedidos, la tarjeta ya medida y lo que ya hay en el registro y en
//! `modelos/`, y no toca red, disco ni reloj.

use std::collections::BTreeSet;

use crate::calendario::Dia;
use serde::{Deserialize, Serialize};

use super::catalogo::{DetalleDeRepositorio, FicheroDelRepositorio};
use super::config::ConfigRevision;
use super::juegos_del_repositorio::partes_de;
use super::motor_del_equipo::MotorDelEquipo;
use super::propuesta::tiene_fichero;
use super::tabla::lista::{EnFicheros, FicheroGuardado, ModeloGuardado, PartesGuardadas};
use super::{BYTES_POR_MIB, FORMATO_DEL_DIA, LARGO_DE_LA_FECHA};
use crate::motor::partes::{agrupar, es_parte, LoAbre};
use crate::registro::modelo::Registro;

/// Con qué palabra empieza el nombre de lo que acompaña a un modelo y no se carga solo, aunque sea un
/// GGUF y lleve cuantización en el nombre:
/// - los proyectores de visión: `mmproj-F16.gguf`;
/// - las cabezas de predicción de varios tokens: `MTP/mtp-Qwen3.8-27B-Q4_0.gguf`, en
///   `unsloth/Qwen3.8-27B-GGUF`;
/// - los borradores para la decodificación especulativa: `eagle3-gpt-oss-20b-Q8_0.gguf`, en
///   `ggml-org/gpt-oss-20b-GGUF`; `dflash-gemma-4-26B-A4B-it-Q8_0.gguf`, en
///   `ggml-org/gemma-4-26B-A4B-it-GGUF`; `dspark-Inkling-2-Mini-Q8_0.gguf`, en
///   `unsloth/Inkling-2-Mini-GGUF`; `dfly-Hy4.1-flash-Q8_0.gguf`, en
///   `ISTA-DASLab/Hy4.1-flash-GSQ-RCO-GGUF`. Pesan menos de 1 GiB siendo de modelos de 20 000 a
///   120 000 millones de parámetros;
/// - los adaptadores: `lora/Lora-bf16.gguf`, en `ibm-granite/granitelib-rag-r1.0`.
///
/// Detrás del principio no se miran: un modelo entero puede llevar `MTP` o `lora` en su nombre.
const PALABRAS_DE_ACOMPANANTES: [&str; 7] = [
    "mmproj", "mtp", "eagle3", "dflash", "dspark", "dfly", "lora",
];
/// Las que lo dicen en cualquier parte del nombre: las tablas de memoria que van en un fichero aparte
/// (`ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf`, en `ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF`;
/// `Hy4.1-flash-Engram-BF16.gguf`) y los datos con que se cuantiza (`Qwen3.8-27B-imatrix.gguf`, en
/// `bartowski/Qwen3.8-27B-GGUF`).
///
/// Se comprobó el 27/12/2026 con los GGUF de los 442 repositorios con más likes de las procedencias de
/// fábrica y de ISTA-DASLab: entre los que llevan una de las cuantizaciones de fábrica, estas palabras
/// dejan fuera de más dos, el `dfly` y el `ngram`, y ningún modelo.
const PALABRAS_DE_TABLAS_Y_DATOS: [&str; 3] = ["ngram", "engram", "imatrix"];
/// Las subcarpetas donde los repositorios dejan el modelo sin cuantizar, en minúsculas
/// (`BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf`, en el mismo repositorio).
const CARPETAS_DE_PRECISION_COMPLETA: [&str; 3] = ["bf16", "f16", "f32"];

/// Las huellas del registro, en dos grupos: las que descartan «ya en el registro» y las de los
/// modelos que faltan, que descartan con su propio motivo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HuellasDelRegistro {
    /// De entradas con su fichero en `modelos/` o retiradas: un modelo retirado no se vuelve a
    /// ofrecer.
    pub registradas: BTreeSet<String>,
    /// De entradas sin retirar cuyo fichero no está, y que ninguna otra entrada registra.
    pub sin_fichero: BTreeSet<String>,
}

/// Reparte las huellas del registro según haya fichero en `en_modelos` (los ficheros de la
/// carpeta de modelos con su tamaño).
pub fn huellas_del_registro(
    registro: &Registro,
    en_modelos: &[(String, u64)],
) -> HuellasDelRegistro {
    let mut huellas = HuellasDelRegistro::default();
    for entrada in &registro.modelo {
        if entrada.retirado_el.is_some() || tiene_fichero(&entrada.nombre, en_modelos) {
            huellas.registradas.insert(entrada.huella_sha256.clone());
        }
    }
    for entrada in &registro.modelo {
        if !huellas.registradas.contains(&entrada.huella_sha256) {
            huellas.sin_fichero.insert(entrada.huella_sha256.clone());
        }
    }
    huellas
}

/// Con qué se clasifica.
pub struct Criterios<'a> {
    pub config: &'a ConfigRevision,
    /// La VRAM medida de la tarjeta, en MiB.
    pub vram_mib: u64,
    /// El margen de `[motor]`, en MiB.
    pub margen_vram_mib: u64,
    /// `[motor] vram_maxima_mib`: la VRAM que cuenta nunca pasa de él.
    pub vram_maxima_mib: Option<u64>,
    /// El tope de RAM que vale en este equipo (`motor::topes::tope_de_ram`), en MiB. Con él, lo
    /// que no cabe en la tarjeta puede ir a la RAM hasta ese tope; sin él, como en la 1.2.0.
    pub ram_mib: Option<u64>,
    /// Las huellas SHA-256 de los modelos del registro.
    pub huellas: &'a HuellasDelRegistro,
    /// Los nombres de los ficheros que hay en `modelos/` y no están en el registro.
    pub ficheros_en_modelos: &'a BTreeSet<String>,
    /// Si un nombre y el de uno de esos ficheros abren el mismo en `modelos/`.
    pub abren_el_mismo: LoAbre<'a>,
    pub hoy: Dia,
    /// El motor instalado: un modelo cuya arquitectura no carga no se propone probar.
    pub motor: &'a MotorDelEquipo,
}

impl Criterios<'_> {
    /// Lo que puede pesar un fichero para caber: lo que cabe en la tarjeta más el tope de RAM si
    /// lo hay, en MiB.
    pub fn cabe_mib(&self) -> u64 {
        self.cabe_en_la_tarjeta_mib()
            .saturating_add(self.ram_mib.unwrap_or(0))
    }

    /// Lo que puede pesar un fichero para ir entero en la tarjeta: la VRAM, como mucho
    /// `vram_maxima_mib`, menos el margen de `[motor]` y la reserva de `[revision]`, en MiB.
    pub fn cabe_en_la_tarjeta_mib(&self) -> u64 {
        cabe_en_la_tarjeta_mib(&LaTarjeta {
            vram_mib: self.vram_mib,
            margen_vram_mib: self.margen_vram_mib,
            vram_maxima_mib: self.vram_maxima_mib,
            reserva_mib: self.config.reserva_mib,
        })
    }
}

/// Lo que cuenta de la tarjeta para saber qué cabe en ella, en MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaTarjeta {
    /// La VRAM medida.
    pub vram_mib: u64,
    /// `[motor] margen_vram_mib`.
    pub margen_vram_mib: u64,
    /// `[motor] vram_maxima_mib`: la VRAM que cuenta nunca pasa de él.
    pub vram_maxima_mib: Option<u64>,
    /// `[revision] reserva_mib`.
    pub reserva_mib: u64,
}

/// Lo que puede pesar un fichero para ir entero en la tarjeta: la VRAM, como mucho
/// `vram_maxima_mib`, menos el margen y la reserva. La misma cuenta para la revisión y la tabla.
pub fn cabe_en_la_tarjeta_mib(tarjeta: &LaTarjeta) -> u64 {
    let vram = tarjeta
        .vram_maxima_mib
        .map_or(tarjeta.vram_mib, |tope| tope.min(tarjeta.vram_mib));
    vram.saturating_sub(tarjeta.margen_vram_mib)
        .saturating_sub(tarjeta.reserva_mib)
}

/// Un modelo que se puede descargar, con lo que hace falta para decidirlo y para descargarlo.
/// Es también cada entrada de `candidatos.toml` (`lista`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheroCandidato {
    pub repositorio: String,
    /// El fichero o, si está partido, el de su primera parte.
    pub fichero: String,
    pub cuantizacion: String,
    /// En bytes, el de todas sus partes. Siempre está en los candidatos; puede faltar en un ya
    /// descargado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    /// La del fichero o, si está partido, la del conjunto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licencia: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultima_modificacion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descargas: Option<u64>,
    /// Sus ficheros por orden, si está partido en varios.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partes: Option<Vec<FicheroDelRepositorio>>,
}

impl From<FicheroCandidato> for FicheroGuardado {
    fn from(candidato: FicheroCandidato) -> Self {
        Self {
            nombre: candidato.fichero,
            cuantizacion: candidato.cuantizacion,
            tamano: candidato.tamano,
            huella_sha256: candidato.huella_sha256,
            partes: candidato.partes.map(PartesGuardadas::Detalle),
        }
    }
}

/// Por qué un fichero, o un repositorio entero, se queda fuera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotivoDeDescarte {
    /// El fichero más la reserva no cabe en la VRAM menos el margen. En bytes.
    NoCabe { tamano: u64, cabe: u64 },
    /// La API no dio el tamaño, y sin él no se puede decir si cabe.
    SinTamano,
    /// El repositorio no se ha modificado en el plazo, o la API no dio la fecha.
    FueraDePlazo { ultima_modificacion: Option<String> },
    /// Su huella ya está en el registro, se llame como se llame.
    YaRegistrado,
    /// Su huella es la de un modelo del registro cuyo fichero falta: ya está medido, y probarlo
    /// otra vez serían horas de banco para nada.
    RegistradoSinFichero,
    /// Está partido y al repositorio le falta alguna parte: así no lo carga el motor.
    PartidoIncompleto { que_le_pasa: String },
    /// Está partido y la tabla, de una versión anterior, no dice cuáles son sus partes.
    PartidoSinDetalle { partes: usize },
    /// El repositorio no tiene ningún fichero de las cuantizaciones que interesan.
    SinCuantizacion,
    /// El motor instalado no carga su arquitectura, según la da Hugging Face: no se evalúa, ni se
    /// descarga. Lleva el aviso que dice qué falta y qué compilación lo reconoce.
    ElMotorNoLoCarga { aviso: String },
}

/// Un descarte, con lo que se sabe del fichero para que se vea qué se dejó fuera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descartado {
    pub repositorio: String,
    /// `None` cuando el motivo es del repositorio entero.
    pub fichero: Option<String>,
    pub tamano: Option<u64>,
    pub motivo: MotivoDeDescarte,
}

/// Cómo quedan los ficheros de la búsqueda: candidatos, descartados y ya descargados.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clasificacion {
    pub candidatos: Vec<FicheroCandidato>,
    pub descartados: Vec<Descartado>,
    pub ya_descargados: Vec<FicheroCandidato>,
}

/// Clasifica cada fichero de cada repositorio, uno por cuantización y en el orden de la lista.
pub fn clasificar(detalles: &[DetalleDeRepositorio], criterios: &Criterios) -> Clasificacion {
    let mut clasificacion = Clasificacion::default();
    for detalle in detalles {
        let elegidos: Vec<FicheroGuardado> = criterios
            .config
            .cuantizaciones
            .iter()
            .filter_map(|cuantizacion| elegir(&detalle.ficheros, cuantizacion))
            .collect();
        // El detalle de un repositorio no trae su arquitectura: el motor no se mira aquí.
        clasificar_repositorio(detalle, None, &elegidos, criterios, &mut clasificacion);
    }
    clasificacion
}

/// Clasifica los repositorios de la tabla de modelos, cuyos ficheros ya se eligieron por
/// cuantización al pedirla.
pub fn clasificar_la_tabla(modelos: &[ModeloGuardado], criterios: &Criterios) -> Clasificacion {
    let mut clasificacion = Clasificacion::default();
    for modelo in modelos {
        clasificar_repositorio(
            &detalle_de(modelo),
            modelo.arquitectura.as_deref(),
            &modelo.ficheros,
            criterios,
            &mut clasificacion,
        );
    }
    clasificacion
}

/// Un repositorio de la tabla como el detalle que da Hugging Face, con los ficheros de los modelos
/// elegidos en el orden de la tabla. De uno partido, todas sus partes; si la tabla es de una versión
/// anterior, solo la primera, con el tamaño de todas y sin huella.
pub fn detalle_de(modelo: &ModeloGuardado) -> DetalleDeRepositorio {
    DetalleDeRepositorio {
        id: modelo.repositorio.clone(),
        ultima_modificacion: modelo.ultima_modificacion.clone(),
        descargas: modelo.descargas,
        licencia: modelo.licencia.clone(),
        ficheros: modelo.ficheros.iter().flat_map(ficheros_de).collect(),
    }
}

fn ficheros_de(guardado: &FicheroGuardado) -> Vec<FicheroDelRepositorio> {
    match &guardado.partes {
        Some(PartesGuardadas::Detalle(partes)) => partes.clone(),
        None | Some(PartesGuardadas::SinDetalle(_)) => vec![FicheroDelRepositorio {
            nombre: guardado.nombre.clone(),
            tamano: guardado.tamano,
            huella_sha256: guardado.huella_sha256.clone(),
        }],
    }
}

/// Clasifica los modelos elegidos de un repositorio. `arquitectura`: la que da Hugging Face, si se
/// sabe.
fn clasificar_repositorio(
    detalle: &DetalleDeRepositorio,
    arquitectura: Option<&str>,
    elegidos: &[FicheroGuardado],
    criterios: &Criterios,
    clasificacion: &mut Clasificacion,
) {
    if elegidos.is_empty() {
        clasificacion.descartados.push(Descartado {
            repositorio: detalle.id.clone(),
            fichero: None,
            tamano: None,
            motivo: MotivoDeDescarte::SinCuantizacion,
        });
        return;
    }
    let del_repositorio = DelRepositorio {
        en_plazo: esta_en_plazo(
            detalle.ultima_modificacion.as_deref(),
            criterios.config.modificados_en_los_ultimos_dias,
            criterios.hoy,
        ),
        ultima_modificacion: detalle.ultima_modificacion.as_deref(),
        no_lo_carga: criterios
            .motor
            .lo_que_no_carga(arquitectura, None)
            .map(|no_lo_carga| no_lo_carga.aviso),
    };
    for elegido in elegidos {
        match lo_que_es(elegido, &del_repositorio, criterios) {
            Ok(QueEs::Candidato) => clasificacion.candidatos.push(candidato(detalle, elegido)),
            Ok(QueEs::YaDescargado) => {
                clasificacion
                    .ya_descargados
                    .push(candidato(detalle, elegido));
            }
            Err(motivo) => clasificacion.descartados.push(Descartado {
                repositorio: detalle.id.clone(),
                fichero: Some(elegido.nombre.clone()),
                tamano: elegido.tamano,
                motivo,
            }),
        }
    }
}

/// Lo que vale para todos los modelos de un repositorio.
struct DelRepositorio<'a> {
    en_plazo: bool,
    ultima_modificacion: Option<&'a str>,
    /// El aviso, si el motor instalado no carga su arquitectura.
    no_lo_carga: Option<String>,
}

impl DelRepositorio<'_> {
    fn comprobar_el_plazo(&self) -> Result<(), MotivoDeDescarte> {
        if self.en_plazo {
            return Ok(());
        }
        Err(MotivoDeDescarte::FueraDePlazo {
            ultima_modificacion: self.ultima_modificacion.map(str::to_string),
        })
    }
}

/// Lo que no se descarta.
enum QueEs {
    Candidato,
    YaDescargado,
}

/// En qué queda un modelo elegido o por qué se descarta.
fn lo_que_es(
    elegido: &FicheroGuardado,
    del_repositorio: &DelRepositorio,
    criterios: &Criterios,
) -> Result<QueEs, MotivoDeDescarte> {
    // Sin todas sus partes no hay huella ni peso con que decidir nada más.
    let sin_todas = match elegido.en_ficheros() {
        EnFicheros::Incompleto(que_le_pasa) => {
            Some(MotivoDeDescarte::PartidoIncompleto { que_le_pasa })
        }
        EnFicheros::SinDetalle(partes) => Some(MotivoDeDescarte::PartidoSinDetalle { partes }),
        EnFicheros::Uno | EnFicheros::Partido(_) => None,
    };
    if let Some(motivo) = sin_todas {
        del_repositorio.comprobar_el_plazo()?;
        return Err(motivo);
    }
    if esta_registrado(elegido, &criterios.huellas.registradas) {
        return Err(MotivoDeDescarte::YaRegistrado);
    }
    if esta_registrado(elegido, &criterios.huellas.sin_fichero) {
        return Err(MotivoDeDescarte::RegistradoSinFichero);
    }
    if let Some(aviso) = &del_repositorio.no_lo_carga {
        return Err(MotivoDeDescarte::ElMotorNoLoCarga {
            aviso: aviso.clone(),
        });
    }
    if esta_en_modelos(elegido, criterios) {
        return Ok(QueEs::YaDescargado);
    }
    del_repositorio.comprobar_el_plazo()?;
    comprobar_que_cabe(elegido.tamano, criterios)?;
    Ok(QueEs::Candidato)
}

/// Lo que da un repositorio para una cuantización: el modelo en un solo fichero y, si no lo hay, el
/// partido con todas sus partes. De uno al que le faltan, las que hay, para poder decirlo.
pub(crate) fn elegir(
    ficheros: &[FicheroDelRepositorio],
    cuantizacion: &str,
) -> Option<FicheroGuardado> {
    let de_la_cuantizacion: Vec<&FicheroDelRepositorio> = ficheros
        .iter()
        .filter(|f| es_modelo(&f.nombre) && lleva_la_cuantizacion(&f.nombre, cuantizacion))
        .collect();
    if let Some(entero) = de_la_cuantizacion.iter().find(|f| !es_parte(&f.nombre)) {
        return Some(FicheroGuardado::entero(entero, cuantizacion));
    }
    let agrupados = agrupar(de_la_cuantizacion.iter().map(|f| f.nombre.as_str()));
    let completos = || agrupados.juegos.iter().filter(|j| j.esta_completo());
    let juego = completos()
        .find(|juego| !juego.esta_partido())
        .or_else(|| completos().next())
        .or(agrupados.juegos.first())?;
    let partes: Vec<FicheroDelRepositorio> = partes_de(juego, de_la_cuantizacion.iter().copied())
        .into_iter()
        .cloned()
        .collect();
    match &partes[..] {
        // De una sola parte: ese fichero es el modelo entero.
        [unica] if juego.esta_completo() => Some(FicheroGuardado::entero(unica, cuantizacion)),
        _ => FicheroGuardado::partido(partes, cuantizacion),
    }
}

/// Un GGUF que se carga solo: ni algo que acompaña a un modelo, ni lo que está en una subcarpeta de
/// precisión completa.
fn es_modelo(nombre: &str) -> bool {
    let minusculas = nombre.to_ascii_lowercase();
    let (carpetas, fichero) = minusculas.rsplit_once('/').unwrap_or(("", &minusculas));
    let en_palabras = |texto| str::split(texto, |c: char| !c.is_ascii_alphanumeric());
    crate::motor::fichero_de_modelo::es_gguf(&minusculas)
        && !en_palabras(fichero)
            .take(1)
            .any(|palabra| PALABRAS_DE_ACOMPANANTES.contains(&palabra))
        && !en_palabras(&minusculas).any(|palabra| PALABRAS_DE_TABLAS_Y_DATOS.contains(&palabra))
        && !carpetas
            .split('/')
            .any(|carpeta| CARPETAS_DE_PRECISION_COMPLETA.contains(&carpeta))
}

/// El nombre lleva la cuantización como palabra suelta, sin distinguir mayúsculas: `Q6_K` no está
/// en `Q6_K_L`, ni `Q4_K_M` en `IQ4_K_M`.
fn lleva_la_cuantizacion(nombre: &str, cuantizacion: &str) -> bool {
    let nombre = nombre.to_ascii_lowercase();
    let buscada = cuantizacion.to_ascii_lowercase();
    nombre.match_indices(&buscada).any(|(inicio, _)| {
        let antes = nombre[..inicio].chars().next_back();
        let despues = nombre[inicio + buscada.len()..].chars().next();
        !antes.is_some_and(|c| c.is_ascii_alphanumeric())
            && matches!(despues, Some('.') | Some('-'))
    })
}

/// Modificado en los últimos `dias` días, contando el día del borde. 0 quita el filtro; sin
/// fecha no se puede decir que esté en plazo.
fn esta_en_plazo(ultima_modificacion: Option<&str>, dias: u32, hoy: Dia) -> bool {
    if dias == 0 {
        return true;
    }
    let Some(fecha) = ultima_modificacion
        .and_then(|texto| texto.get(..LARGO_DE_LA_FECHA))
        .and_then(|dia| crate::calendario::leer_dia(dia, FORMATO_DEL_DIA).ok())
    else {
        return false;
    };
    hoy.duration_since(fecha) <= crate::calendario::dias(i64::from(dias))
}

fn esta_registrado(elegido: &FicheroGuardado, huellas: &BTreeSet<String>) -> bool {
    elegido
        .huella_sha256
        .as_deref()
        .is_some_and(|huella| huellas.iter().any(|h| h.eq_ignore_ascii_case(huella)))
}

/// Por el nombre, sin distinguir las mayúsculas ASCII ni las demás si el sistema abre el mismo fichero,
/// y sin la carpeta del repositorio: en la de modelos no se entra en subcarpetas.
fn esta_en_modelos(elegido: &FicheroGuardado, criterios: &Criterios) -> bool {
    let nombre = elegido
        .nombre
        .rsplit_once('/')
        .map_or(elegido.nombre.as_str(), |(_, nombre)| nombre);
    criterios
        .ficheros_en_modelos
        .iter()
        .any(|m| m.eq_ignore_ascii_case(nombre) || (criterios.abren_el_mismo)(nombre, m))
}

/// Si el modelo más la reserva cabe en la VRAM menos el margen; si no, el motivo.
fn comprobar_que_cabe(tamano: Option<u64>, criterios: &Criterios) -> Result<(), MotivoDeDescarte> {
    let tamano = tamano.ok_or(MotivoDeDescarte::SinTamano)?;
    let cabe = criterios.cabe_mib().saturating_mul(BYTES_POR_MIB);
    if tamano <= cabe {
        Ok(())
    } else {
        Err(MotivoDeDescarte::NoCabe { tamano, cabe })
    }
}

fn candidato(detalle: &DetalleDeRepositorio, elegido: &FicheroGuardado) -> FicheroCandidato {
    FicheroCandidato {
        repositorio: detalle.id.clone(),
        fichero: elegido.nombre.clone(),
        cuantizacion: elegido.cuantizacion.clone(),
        tamano: elegido.tamano,
        huella_sha256: elegido.huella_sha256.clone(),
        licencia: detalle.licencia.clone(),
        ultima_modificacion: detalle.ultima_modificacion.clone(),
        descargas: detalle.descargas,
        partes: match elegido.en_ficheros() {
            EnFicheros::Partido(partes) => Some(partes.to_vec()),
            _ => None,
        },
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::partes::letra_por_letra;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::EntradaDeModelo;
    use crate::revision::catalogo::leer_detalle;

    use crate::revision::pruebas_comunes::GIB;

    fn hoy() -> Dia {
        crate::calendario::dia(2026, 11, 12)
    }

    fn fichero(nombre: &str, tamano: u64, huella: &str) -> FicheroDelRepositorio {
        FicheroDelRepositorio {
            nombre: nombre.into(),
            tamano: Some(tamano),
            huella_sha256: Some(huella.into()),
        }
    }

    fn repositorio(
        id: &str,
        fecha: &str,
        ficheros: Vec<FicheroDelRepositorio>,
    ) -> DetalleDeRepositorio {
        DetalleDeRepositorio {
            id: id.into(),
            ultima_modificacion: Some(format!("{fecha}T10:00:00.000Z")),
            descargas: Some(100),
            licencia: Some("mit".into()),
            ficheros,
        }
    }

    /// Una tarjeta de 16 GiB con 2 GiB de margen y 2 GiB de reserva: cabe hasta 12 GiB.
    fn clasificar_con(
        detalles: &[DetalleDeRepositorio],
        config: &ConfigRevision,
        registradas: &[&str],
        en_modelos: &[&str],
    ) -> Clasificacion {
        let huellas = HuellasDelRegistro {
            registradas: registradas.iter().map(|s| s.to_string()).collect(),
            sin_fichero: BTreeSet::new(),
        };
        clasificar_con_huellas(detalles, config, &huellas, en_modelos)
    }

    fn clasificar_con_huellas(
        detalles: &[DetalleDeRepositorio],
        config: &ConfigRevision,
        huellas: &HuellasDelRegistro,
        en_modelos: &[&str],
    ) -> Clasificacion {
        let modelos = en_modelos.iter().map(|s| s.to_string()).collect();
        clasificar(
            detalles,
            &Criterios {
                config,
                vram_mib: 16 * 1024,
                margen_vram_mib: 2048,
                vram_maxima_mib: None,
                ram_mib: None,
                huellas,
                ficheros_en_modelos: &modelos,
                abren_el_mismo: &letra_por_letra,
                hoy: hoy(),
                motor: &MotorDelEquipo::del_binario(None),
            },
        )
    }

    /// De la tabla, lo que el motor instalado no carga por su arquitectura se descarta con el
    /// aviso que lo explica, y no se propone probar; lo que carga, sí.
    #[test]
    fn de_la_tabla_lo_que_el_motor_no_carga_no_es_candidato() {
        use crate::revision::motor_del_equipo::pruebas_apoyo::motor_b1;
        use crate::revision::tabla::lista::pruebas::{fichero, modelo};
        let config = ConfigRevision::default();
        let huellas = HuellasDelRegistro::default();
        let modelos = BTreeSet::new();
        let motor = motor_b1();
        let con = |repositorio: &str, arquitectura: &str| {
            let mut guardado = modelo(
                repositorio,
                vec![fichero("m-Q4_K_M.gguf", Some(repositorio), Some(GIB))],
            );
            guardado.arquitectura = Some(arquitectura.into());
            guardado
        };
        let clasificacion = clasificar_la_tabla(
            &[con("a/nuevo", "qwen5"), con("b/viejo", "llama")],
            &Criterios {
                config: &config,
                vram_mib: 16 * 1024,
                margen_vram_mib: 2048,
                vram_maxima_mib: None,
                ram_mib: None,
                huellas: &huellas,
                ficheros_en_modelos: &modelos,
                abren_el_mismo: &letra_por_letra,
                hoy: hoy(),
                motor: &motor,
            },
        );
        let candidatos: Vec<&str> = clasificacion
            .candidatos
            .iter()
            .map(|c| c.repositorio.as_str())
            .collect();
        assert_eq!(candidatos, ["b/viejo"]);
        let [descartado] = clasificacion.descartados.as_slice() else {
            panic!("{:?}", clasificacion.descartados);
        };
        assert_eq!(descartado.repositorio, "a/nuevo");
        let MotivoDeDescarte::ElMotorNoLoCarga { aviso } = &descartado.motivo else {
            panic!("{descartado:?}");
        };
        assert!(
            aviso.contains("«qwen5»") && aviso.contains("(b1)"),
            "{aviso}"
        );
    }

    #[test]
    fn a7_la_revision_aplica_el_tope_de_vram_y_suma_el_de_ram() {
        let config = ConfigRevision::default();
        let huellas = HuellasDelRegistro::default();
        let modelos = BTreeSet::new();
        let sin_motor = MotorDelEquipo::del_binario(None);
        let criterios = |vram_maxima_mib, ram_mib| Criterios {
            config: &config,
            vram_mib: 16 * 1024,
            margen_vram_mib: 2048,
            vram_maxima_mib,
            ram_mib,
            huellas: &huellas,
            ficheros_en_modelos: &modelos,
            abren_el_mismo: &letra_por_letra,
            hoy: hoy(),
            motor: &sin_motor,
        };
        let reserva = config.reserva_mib;
        assert_eq!(criterios(None, None).cabe_mib(), 16 * 1024 - 2048 - reserva);
        assert_eq!(
            criterios(Some(8 * 1024), None).cabe_mib(),
            8 * 1024 - 2048 - reserva
        );
        assert_eq!(
            criterios(Some(64 * 1024), None).cabe_mib(),
            16 * 1024 - 2048 - reserva,
            "un tope mayor que la tarjeta no da más de la tarjeta"
        );
        assert_eq!(
            criterios(Some(8 * 1024), Some(4096)).cabe_mib(),
            8 * 1024 - 2048 - reserva + 4096
        );
    }

    fn motivos(clasificacion: &Clasificacion) -> Vec<&MotivoDeDescarte> {
        clasificacion
            .descartados
            .iter()
            .map(|d| &d.motivo)
            .collect()
    }

    #[test]
    fn un_fichero_por_cuantizacion_en_el_orden_de_la_lista() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![
                fichero("m-Q8_0.gguf", 8 * GIB, "c"),
                fichero("m-Q4_K_M.gguf", 4 * GIB, "a"),
                fichero("m-Q6_K_L.gguf", 7 * GIB, "d"),
                fichero("m-IQ4_XS.gguf", 3 * GIB, "e"),
            ],
        );
        let resultado = clasificar_con(&[detalle], &ConfigRevision::default(), &[], &[]);
        let nombres: Vec<_> = resultado
            .candidatos
            .iter()
            .map(|c| c.fichero.as_str())
            .collect();
        assert_eq!(nombres, ["m-Q4_K_M.gguf", "m-Q8_0.gguf"]);
        assert_eq!(resultado.candidatos[0].cuantizacion, "Q4_K_M");
        assert_eq!(resultado.candidatos[0].licencia.as_deref(), Some("mit"));
        assert!(resultado.descartados.is_empty());
    }

    #[test]
    fn el_borde_exacto_de_cabe() {
        let justo = repositorio(
            "a/justo",
            "2026-11-01",
            vec![fichero("j-Q4_K_M.gguf", 12 * GIB, "a")],
        );
        let uno_mas = repositorio(
            "a/uno-mas",
            "2026-11-01",
            vec![fichero("u-Q4_K_M.gguf", 12 * GIB + 1, "b")],
        );
        let resultado = clasificar_con(&[justo, uno_mas], &ConfigRevision::default(), &[], &[]);
        assert_eq!(resultado.candidatos.len(), 1);
        assert_eq!(resultado.candidatos[0].repositorio, "a/justo");
        assert_eq!(
            motivos(&resultado),
            [&MotivoDeDescarte::NoCabe {
                tamano: 12 * GIB + 1,
                cabe: 12 * GIB
            }]
        );
    }

    #[test]
    fn sin_tamano_no_se_puede_decir_si_cabe() {
        let mut sin = fichero("s-Q4_K_M.gguf", 0, "a");
        sin.tamano = None;
        let resultado = clasificar_con(
            &[repositorio("a/b", "2026-11-01", vec![sin])],
            &ConfigRevision::default(),
            &[],
            &[],
        );
        assert_eq!(motivos(&resultado), [&MotivoDeDescarte::SinTamano]);
    }

    #[test]
    fn fuera_de_plazo_se_descarta_y_el_dia_del_borde_cuenta() {
        // 62 días antes del 12/11/2026 es el 11/09/2026.
        let en_el_borde = repositorio(
            "a/borde",
            "2026-09-11",
            vec![fichero("b-Q4_K_M.gguf", GIB, "a")],
        );
        let viejo = repositorio(
            "a/viejo",
            "2026-09-10",
            vec![fichero("v-Q4_K_M.gguf", GIB, "b")],
        );
        let resultado = clasificar_con(&[en_el_borde, viejo], &ConfigRevision::default(), &[], &[]);
        assert_eq!(resultado.candidatos.len(), 1);
        assert_eq!(resultado.candidatos[0].repositorio, "a/borde");
        assert_eq!(
            motivos(&resultado),
            [&MotivoDeDescarte::FueraDePlazo {
                ultima_modificacion: Some("2026-09-10T10:00:00.000Z".into())
            }]
        );
    }

    #[test]
    fn sin_fecha_no_esta_en_plazo() {
        let mut sin_fecha = repositorio(
            "a/b",
            "2026-11-01",
            vec![fichero("m-Q4_K_M.gguf", GIB, "a")],
        );
        sin_fecha.ultima_modificacion = None;
        let resultado = clasificar_con(&[sin_fecha], &ConfigRevision::default(), &[], &[]);
        assert_eq!(
            motivos(&resultado),
            [&MotivoDeDescarte::FueraDePlazo {
                ultima_modificacion: None
            }]
        );
    }

    #[test]
    fn cero_dias_quita_el_filtro_del_plazo() {
        let config = ConfigRevision {
            modificados_en_los_ultimos_dias: 0,
            ..ConfigRevision::default()
        };
        let viejo = repositorio(
            "a/viejo",
            "2020-01-01",
            vec![fichero("v-Q4_K_M.gguf", GIB, "a")],
        );
        let resultado = clasificar_con(&[viejo], &config, &[], &[]);
        assert_eq!(resultado.candidatos.len(), 1);
    }

    #[test]
    fn uno_registrado_por_huella_se_descarta_aunque_tenga_otro_nombre() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![fichero("otro-nombre-Q4_K_M.gguf", GIB, "ABC123")],
        );
        let resultado = clasificar_con(&[detalle], &ConfigRevision::default(), &["abc123"], &[]);
        assert!(resultado.candidatos.is_empty());
        assert_eq!(motivos(&resultado), [&MotivoDeDescarte::YaRegistrado]);
    }

    /// Una entrada del registro de esta prueba: `nombre`, con su huella y retirada o no.
    fn entrada(nombre: &str, huella: &str, retirada: bool) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.huella_sha256 = huella.into();
        e.retirado_el = retirada.then(|| "2026-11-13".to_string());
        e
    }

    fn con_fichero(nombres: &[&str]) -> Vec<(String, u64)> {
        nombres.iter().map(|n| (format!("{n}.gguf"), 1)).collect()
    }

    #[test]
    fn un_fichero_con_la_huella_de_una_entrada_sin_fichero_no_sale_como_ya_registrado() {
        let registro = Registro {
            modelo: vec![
                entrada("falta", "abc123", false),
                entrada("esta", "def456", false),
            ],
        };
        let huellas = huellas_del_registro(&registro, &con_fichero(&["esta"]));
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![
                fichero("falta-Q4_K_M.gguf", GIB, "ABC123"),
                fichero("esta-Q8_0.gguf", GIB, "def456"),
            ],
        );
        let resultado =
            clasificar_con_huellas(&[detalle], &ConfigRevision::default(), &huellas, &[]);
        assert!(resultado.candidatos.is_empty());
        assert_eq!(
            motivos(&resultado),
            [
                &MotivoDeDescarte::RegistradoSinFichero,
                &MotivoDeDescarte::YaRegistrado
            ]
        );
    }

    #[test]
    fn con_la_entrada_retirada_sigue_saliendo_como_ya_registrado() {
        let registro = Registro {
            modelo: vec![entrada("retirado", "abc123", true)],
        };
        let huellas = huellas_del_registro(&registro, &[]);
        assert!(huellas.sin_fichero.is_empty());
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![fichero("retirado-Q4_K_M.gguf", GIB, "abc123")],
        );
        let resultado =
            clasificar_con_huellas(&[detalle], &ConfigRevision::default(), &huellas, &[]);
        assert_eq!(motivos(&resultado), [&MotivoDeDescarte::YaRegistrado]);
    }

    #[test]
    fn una_huella_registrada_con_fichero_en_otra_entrada_no_cuenta_como_sin_fichero() {
        // La misma huella medida en dos tarjetas con nombres distintos: con el fichero de una, el
        // modelo está.
        let registro = Registro {
            modelo: vec![
                entrada("viejo", "abc123", false),
                entrada("nuevo", "abc123", false),
            ],
        };
        let huellas = huellas_del_registro(&registro, &con_fichero(&["nuevo"]));
        assert_eq!(huellas.registradas, BTreeSet::from(["abc123".to_string()]));
        assert!(huellas.sin_fichero.is_empty());
    }

    /// Con otra «ñ» es el que ya está solo si el disco abre el mismo fichero con los dos nombres.
    #[test]
    fn uno_con_otra_enye_ya_esta_donde_el_disco_abre_los_dos_nombres() {
        let ficheros = vec![fichero("Q4/ÑU-Q4_K_M.gguf", GIB, "a")];
        let detalle = repositorio("a/b", "2026-11-01", ficheros);
        let config = ConfigRevision::default();
        let huellas = HuellasDelRegistro::default();
        let modelos = BTreeSet::from(["ñu-Q4_K_M.gguf".to_string()]);
        let motor = MotorDelEquipo::del_binario(None);
        let como_windows = |uno: &str, otro: &str| uno.to_lowercase() == otro.to_lowercase();
        let discos: [(LoAbre, usize); 2] = [(&letra_por_letra, 0), (&como_windows, 1)];
        for (abren_el_mismo, ya_descargados) in discos {
            let resultado = clasificar(
                std::slice::from_ref(&detalle),
                &Criterios {
                    config: &config,
                    vram_mib: 16 * 1024,
                    margen_vram_mib: 2048,
                    vram_maxima_mib: None,
                    ram_mib: None,
                    huellas: &huellas,
                    ficheros_en_modelos: &modelos,
                    abren_el_mismo,
                    hoy: hoy(),
                    motor: &motor,
                },
            );
            assert_eq!(resultado.ya_descargados.len(), ya_descargados);
            assert_eq!(resultado.candidatos.len(), 1 - ya_descargados);
        }
    }

    #[test]
    fn uno_ya_en_modelos_sin_medir_sale_como_ya_descargado() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![fichero("m-Q4_K_M.gguf", GIB, "a")],
        );
        let resultado = clasificar_con(
            &[detalle],
            &ConfigRevision::default(),
            &[],
            &["M-q4_k_m.gguf"],
        );
        assert!(resultado.candidatos.is_empty());
        assert!(resultado.descartados.is_empty());
        assert_eq!(resultado.ya_descargados[0].fichero, "m-Q4_K_M.gguf");
    }

    #[test]
    fn un_modelo_solo_partido_es_un_candidato_con_todas_sus_partes() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![
                fichero("m-Q4_K_M-00001-of-00002.gguf", GIB, "a"),
                fichero("m-Q4_K_M-00002-of-00002.gguf", GIB, "b"),
            ],
        );
        let resultado = clasificar_con(&[detalle], &ConfigRevision::default(), &[], &[]);
        assert!(resultado.descartados.is_empty());
        let candidato = &resultado.candidatos[0];
        assert_eq!(candidato.fichero, "m-Q4_K_M-00001-of-00002.gguf");
        assert_eq!(candidato.tamano, Some(2 * GIB));
        assert_eq!(candidato.partes.as_ref().map(Vec::len), Some(2));
    }

    const PARTIDO: [&str; 2] = [
        "Q4_K_M/m-Q4_K_M-00001-of-00002.gguf",
        "Q4_K_M/m-Q4_K_M-00002-of-00002.gguf",
    ];

    fn partido_de(tamano: u64) -> DetalleDeRepositorio {
        let ficheros = vec![
            fichero(PARTIDO[1], tamano / 2, "bb"),
            fichero(PARTIDO[0], tamano / 2, "aa"),
        ];
        repositorio("a/b", "2026-11-01", ficheros)
    }

    /// Del repositorio real se quitan los enteros para que queden las partes.
    #[test]
    fn de_un_repositorio_real_partido_se_toman_todas_sus_partes() {
        let mut detalle = leer_detalle(include_str!("pruebas/detalle-partido.json")).unwrap();
        detalle.ficheros.retain(|f| f.nombre.contains("-of-"));
        let q8 = elegir(&detalle.ficheros, "Q8_0").unwrap();
        assert_eq!(
            q8.nombre,
            "qwen2.5-coder-7b-instruct-q8_0-00001-of-00003.gguf"
        );
        let EnFicheros::Partido(partes) = q8.en_ficheros() else {
            panic!("{q8:?}");
        };
        let tamanos: Vec<_> = partes.iter().filter_map(|p| p.tamano).collect();
        assert_eq!(tamanos, [3_980_069_280, 3_942_935_680, 175_520_480]);
        assert_eq!(q8.tamano, Some(8_098_525_440));
        let huellas: Vec<_> = partes
            .iter()
            .filter_map(|p| p.huella_sha256.as_deref())
            .collect();
        assert_eq!(huellas.len(), 3);
        assert_eq!(
            q8.huella_sha256,
            Some(crate::motor::partes::huella_del_conjunto(&huellas))
        );
    }

    /// Como `ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF`, que publica solo la primera de dos.
    #[test]
    fn un_partido_sin_todas_sus_partes_se_descarta_y_dice_cual_falta() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![fichero("m-Q4_K_M-00001-of-00002.gguf", GIB, "a")],
        );
        let resultado = clasificar_con(
            std::slice::from_ref(&detalle),
            &ConfigRevision::default(),
            &["a"],
            &[],
        );
        match motivos(&resultado)[..] {
            [MotivoDeDescarte::PartidoIncompleto { que_le_pasa }] => {
                assert!(
                    que_le_pasa.contains("falta la parte 2 de 2"),
                    "{que_le_pasa}"
                );
            }
            ref otros => panic!("{otros:?}"),
        }
        let viejo = DetalleDeRepositorio {
            ultima_modificacion: Some("2020-01-01T10:00:00.000Z".into()),
            ..detalle
        };
        let resultado = clasificar_con(&[viejo], &ConfigRevision::default(), &[], &[]);
        assert!(matches!(
            motivos(&resultado)[..],
            [MotivoDeDescarte::FueraDePlazo { .. }]
        ));
    }

    #[test]
    fn un_completo_se_prefiere_a_uno_incompleto_y_el_de_una_sola_parte_es_un_entero() {
        let incompleto = fichero("a-Q4_K_M-00001-of-00003.gguf", 1, "a");
        let mut ficheros = partido_de(2).ficheros;
        ficheros.push(incompleto.clone());
        assert_eq!(elegir(&ficheros, "Q4_K_M").unwrap().nombre, PARTIDO[0]);
        ficheros.push(fichero("z-Q4_K_M-00001-of-00001.gguf", 5, "cc"));
        let elegido = elegir(&ficheros, "Q4_K_M").unwrap();
        assert_eq!(elegido.en_ficheros(), EnFicheros::Uno);
        assert_eq!(elegido.huella_sha256.as_deref(), Some("cc"));
        assert_eq!(elegido.tamano, Some(5));
        assert!(matches!(
            elegir(&[incompleto], "Q4_K_M").unwrap().en_ficheros(),
            EnFicheros::Incompleto(_)
        ));
    }

    /// Un partido se clasifica como cualquier otro, con la huella del conjunto y el peso de todas sus
    /// partes.
    #[test]
    fn un_partido_se_clasifica_con_su_huella_y_su_peso_enteros() {
        let conjunto = crate::motor::partes::huella_del_conjunto(&["aa", "bb"]);
        let config = ConfigRevision::default();
        let cabe = 2 * GIB;
        assert_eq!(
            motivos(&clasificar_con(
                &[partido_de(cabe)],
                &config,
                &[&conjunto],
                &[]
            )),
            [&MotivoDeDescarte::YaRegistrado]
        );
        // La de una parte no es la del modelo.
        let nuevo = clasificar_con(&[partido_de(cabe)], &config, &["aa"], &[]);
        assert!(nuevo.descartados.is_empty());
        assert_eq!(nuevo.candidatos[0].huella_sha256, Some(conjunto));
        assert!(matches!(
            motivos(&clasificar_con(&[partido_de(14 * GIB)], &config, &[], &[]))[..],
            [MotivoDeDescarte::NoCabe { tamano, .. }] if *tamano == 14 * GIB
        ));
        let puesto = clasificar_con(
            &[partido_de(cabe)],
            &config,
            &[],
            &["m-Q4_K_M-00001-of-00002.gguf"],
        );
        assert!(puesto.descartados.is_empty() && puesto.candidatos.is_empty());
        let ya = &puesto.ya_descargados[0];
        assert_eq!((ya.fichero.as_str(), ya.tamano), (PARTIDO[0], Some(cabe)));
        let partes = ya.partes.as_ref().unwrap();
        let nombres: Vec<&str> = partes.iter().map(|p| p.nombre.as_str()).collect();
        assert_eq!(nombres, PARTIDO);
    }

    /// Lo que sale de la tabla da el mismo resultado que lo que sale de Hugging Face.
    #[test]
    fn de_la_tabla_un_partido_se_clasifica_igual_y_uno_antiguo_pide_pedirla_otra_vez() {
        use crate::revision::tabla::lista::pruebas::modelo;
        let partido = partido_de(2 * GIB);
        let elegido = elegir(&partido.ficheros, "Q4_K_M").unwrap();
        let mut guardado = modelo("a/b", vec![elegido.clone()]);
        let detalle = detalle_de(&guardado);
        let nombres: Vec<&str> = detalle.ficheros.iter().map(|f| f.nombre.as_str()).collect();
        assert_eq!(nombres, PARTIDO);
        let clasificados = |guardado: &ModeloGuardado| {
            let huellas = HuellasDelRegistro::default();
            clasificar_la_tabla(
                std::slice::from_ref(guardado),
                &Criterios {
                    config: &ConfigRevision::default(),
                    vram_mib: 16 * 1024,
                    margen_vram_mib: 2048,
                    vram_maxima_mib: None,
                    ram_mib: None,
                    huellas: &huellas,
                    ficheros_en_modelos: &BTreeSet::new(),
                    abren_el_mismo: &letra_por_letra,
                    hoy: hoy(),
                    motor: &MotorDelEquipo::del_binario(None),
                },
            )
        };
        assert_eq!(
            clasificados(&guardado).candidatos,
            clasificar_con(&[detalle], &ConfigRevision::default(), &[], &[]).candidatos
        );
        guardado.ficheros[0].partes = Some(PartesGuardadas::SinDetalle(2));
        assert_eq!(
            motivos(&clasificados(&guardado)),
            [&MotivoDeDescarte::PartidoSinDetalle { partes: 2 }]
        );
    }

    #[test]
    fn si_hay_entero_y_partido_se_toma_el_entero() {
        let detalle = leer_detalle(include_str!("pruebas/detalle-partido.json")).unwrap();
        let config = ConfigRevision {
            modificados_en_los_ultimos_dias: 0,
            ..ConfigRevision::default()
        };
        let resultado = clasificar_con(&[detalle], &config, &[], &[]);
        let nombres: Vec<_> = resultado
            .candidatos
            .iter()
            .map(|c| c.fichero.as_str())
            .collect();
        assert_eq!(
            nombres,
            [
                "qwen2.5-coder-7b-instruct-q4_k_m.gguf",
                "qwen2.5-coder-7b-instruct-q8_0.gguf"
            ]
        );
        assert!(resultado.descartados.is_empty());
    }

    #[test]
    fn un_repositorio_sin_ninguna_cuantizacion_se_descarta_entero() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![
                fichero("m-F16.gguf", GIB, "a"),
                fichero("mmproj-m-Q8_0.gguf", GIB, "b"),
                fichero("README-Q4_K_M.md", 10, "c"),
            ],
        );
        let resultado = clasificar_con(&[detalle], &ConfigRevision::default(), &[], &[]);
        assert_eq!(
            resultado.descartados,
            [Descartado {
                repositorio: "a/b".into(),
                fichero: None,
                tamano: None,
                motivo: MotivoDeDescarte::SinCuantizacion,
            }]
        );
    }

    #[test]
    fn ni_las_cabezas_mtp_ni_las_subcarpetas_de_precision_completa_son_modelos() {
        let detalle = repositorio(
            "unsloth/Qwen3.8-27B-GGUF",
            "2026-11-01",
            vec![
                fichero("MTP/mtp-Qwen3.8-27B-Q4_0.gguf", GIB, "a"),
                fichero("BF16/Qwen3.8-27B-BF16-Q4_0.gguf", GIB, "b"),
                fichero("proyector/mmproj-Q4_0.gguf", GIB, "c"),
                fichero("Qwen3.8-27B-Q4_0.gguf", GIB, "d"),
            ],
        );
        let config = ConfigRevision {
            cuantizaciones: vec!["Q4_0".into()],
            ..ConfigRevision::default()
        };
        let resultado = clasificar_con(&[detalle], &config, &[], &[]);
        let nombres: Vec<&str> = resultado
            .candidatos
            .iter()
            .map(|c| c.fichero.as_str())
            .collect();
        assert_eq!(nombres, ["Qwen3.8-27B-Q4_0.gguf"]);
    }

    #[test]
    fn un_gguf_en_otra_subcarpeta_sigue_siendo_modelo() {
        assert!(es_modelo("Q4_K_M/m-Q4_K_M.gguf"));
        assert!(!es_modelo("f16/m-Q4_K_M.gguf"));
        assert!(!es_modelo("mmproj-F16.gguf"));
    }

    /// Visto en las pruebas manuales: las cabezas de borrador salían como candidatos.
    #[test]
    fn las_cabezas_de_borrador_no_son_modelos() {
        for cabeza in [
            "eagle3-gpt-oss-20b-Q8_0.gguf",
            "dflash-gemma-4-26B-A4B-it-Q8_0.gguf",
            "dspark-Inkling-2-Mini-Q8_0.gguf",
            "MTP/mtp-Qwen3.8-27B-Q4_0.gguf",
            "dfly-Hy4.1-flash-Q8_0.gguf",
        ] {
            assert!(!es_modelo(cabeza), "{cabeza}");
        }
        assert!(es_modelo("gpt-oss-20b-Q8_0.gguf"));
        assert!(
            es_modelo("Eagle-7B-Q4_K_M.gguf"),
            "un modelo que se llama Eagle sí lo es"
        );
    }

    /// Nombres reales de Hugging Face: unos acompañan a un modelo y los otros son modelos enteros con
    /// un nombre parecido o que no dice nada del repositorio.
    #[test]
    fn lo_que_acompana_a_un_modelo_no_es_un_modelo() {
        for pieza in [
            "ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf",
            "Hy4.1-flash-Engram-BF16.gguf",
            "DeepSeek-V4.1-Flash-1214-Engram-IQ4_NL.gguf",
            "Qwen3.8-27B-imatrix.gguf",
            "imatrix_unsloth.gguf",
            "answerability/granite4_micro/lora/Lora-bf16.gguf",
        ] {
            assert!(!es_modelo(pieza), "{pieza}");
        }
        for modelo in [
            "Qwen3.6-35B-A3B-MTP-Q8_0.gguf",
            "Nemotron-3.5-Bolt-E4B-DFlash-BF16.gguf",
            "Qwen3-Embedding-4B-Q4_K_M.gguf",
            "granite-vision-4.1-4b-Q4_K_M.gguf",
            "ggml-model-Q4_K_M.gguf",
            "q4_k_m.gguf",
        ] {
            assert!(es_modelo(modelo), "{modelo}");
        }
    }

    #[test]
    fn la_cuantizacion_va_como_palabra_suelta() {
        assert!(lleva_la_cuantizacion("m-Q6_K.gguf", "Q6_K"));
        assert!(lleva_la_cuantizacion(
            "m.q4_k_m-00001-of-00002.gguf",
            "Q4_K_M"
        ));
        assert!(!lleva_la_cuantizacion("m-Q6_K_L.gguf", "Q6_K"));
        assert!(!lleva_la_cuantizacion("m-IQ4_K_M.gguf", "Q4_K_M"));
    }

    #[test]
    fn las_partes_se_reconocen_por_sus_cinco_cifras() {
        assert!(es_parte("m-Q8_0-00001-of-00003.gguf"));
        assert!(!es_parte("m-Q8_0.gguf"));
        assert!(!es_parte("m-Q8_0-1-of-3.gguf"));
        assert!(!es_parte("m-Q8_0-00001-of-00003.bin"));
    }

    #[test]
    fn t11_un_repositorio_de_la_tabla_da_su_detalle_con_sus_ficheros_en_orden() {
        use crate::revision::tabla::lista::pruebas::{fichero, modelo};
        let guardado = modelo(
            "a/b",
            vec![
                fichero("b-Q4_K_M.gguf", Some("ab"), Some(5)),
                fichero("b-Q8_0.gguf", None, Some(9)),
            ],
        );
        assert_eq!(
            detalle_de(&guardado),
            DetalleDeRepositorio {
                id: "a/b".into(),
                ultima_modificacion: Some("2026-11-01T10:00:00.000Z".into()),
                descargas: Some(100),
                licencia: Some("apache-2.0".into()),
                ficheros: vec![
                    FicheroDelRepositorio {
                        nombre: "b-Q4_K_M.gguf".into(),
                        tamano: Some(5),
                        huella_sha256: Some("ab".into()),
                    },
                    FicheroDelRepositorio {
                        nombre: "b-Q8_0.gguf".into(),
                        tamano: Some(9),
                        huella_sha256: None,
                    },
                ],
            }
        );
    }
}
