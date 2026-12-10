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
use super::motor_del_equipo::MotorDelEquipo;
use super::propuesta::tiene_fichero;
use super::tabla::lista::ModeloGuardado;
use super::{BYTES_POR_MIB, FORMATO_DEL_DIA, LARGO_DE_LA_FECHA};
use crate::registro::modelo::Registro;

/// Los proyectores de visión (`mmproj-…`) también son GGUF y llevan cuantización en el nombre,
/// pero no son un modelo que se pueda cargar solo.
const PREFIJO_DE_PROYECTOR: &str = "mmproj";
/// Las cabezas que acompañan al modelo para adelantar tokens, que no se cargan solas:
/// - de predicción de varios tokens: `MTP/mtp-Qwen3.8-27B-Q4_0.gguf`, en `unsloth/Qwen3.8-27B-GGUF`;
/// - de borrador para la decodificación especulativa: `eagle3-gpt-oss-20b-Q8_0.gguf`, en
///   `ggml-org/gpt-oss-20b-GGUF`; `dflash-gemma-4-26B-A4B-it-Q8_0.gguf`, en
///   `ggml-org/gemma-4-26B-A4B-it-GGUF`; `dspark-Inkling-2-Mini-Q8_0.gguf`, en
///   `unsloth/Inkling-2-Mini-GGUF`. Las tres salieron como candidatos en las pruebas
///   manuales de la 1.4.0, con menos de 1 GiB siendo de modelos de 20 000 a 120 000 millones de parámetros.
const PREFIJOS_DE_CABEZAS: [&str; 4] = ["mtp-", "eagle3-", "dflash-", "dspark-"];
/// Las subcarpetas donde los repositorios dejan el modelo sin cuantizar, en minúsculas
/// (`BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf`, en el mismo repositorio).
const CARPETAS_DE_PRECISION_COMPLETA: [&str; 3] = ["bf16", "f16", "f32"];
/// Un modelo partido se reparte en ficheros `-00001-of-00003.gguf`: el número de la parte y el
/// total, de cinco cifras cada uno, como los numera `llama-gguf-split`.
const SEPARADOR_DE_PARTES: &str = "-of-";
const CIFRAS_DEL_NUMERO_DE_PARTE: usize = 5;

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

/// Un fichero que se puede descargar, con lo que hace falta para decidirlo y para descargarlo.
/// Es también cada entrada de `candidatos.toml` (`lista`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheroCandidato {
    pub repositorio: String,
    pub fichero: String,
    pub cuantizacion: String,
    /// En bytes. Siempre está en los candidatos; puede faltar en un ya descargado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licencia: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultima_modificacion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descargas: Option<u64>,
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
    /// Está repartido en varios ficheros, y el motor y el lector GGUF trabajan con uno.
    Partido { partes: usize },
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

/// Lo que da un repositorio para una cuantización.
pub(crate) enum Eleccion<'a> {
    Entero(&'a FicheroDelRepositorio),
    Partido {
        primera: &'a FicheroDelRepositorio,
        partes: usize,
        tamano: Option<u64>,
    },
}

/// Clasifica cada fichero de cada repositorio, uno por cuantización y en el orden de la lista.
pub fn clasificar(detalles: &[DetalleDeRepositorio], criterios: &Criterios) -> Clasificacion {
    let mut clasificacion = Clasificacion::default();
    for detalle in detalles {
        let elecciones = criterios
            .config
            .cuantizaciones
            .iter()
            .filter_map(|cuantizacion| {
                elegir(&detalle.ficheros, cuantizacion).map(|e| (cuantizacion.as_str(), e))
            })
            .collect();
        // El detalle de un repositorio no trae su arquitectura: el motor no se mira aquí.
        clasificar_repositorio(detalle, None, elecciones, criterios, &mut clasificacion);
    }
    clasificacion
}

/// Clasifica los repositorios de la tabla de modelos, cuyos ficheros ya se eligieron por
/// cuantización al pedirla.
pub fn clasificar_la_tabla(modelos: &[ModeloGuardado], criterios: &Criterios) -> Clasificacion {
    let mut clasificacion = Clasificacion::default();
    for modelo in modelos {
        let detalle = detalle_de(modelo);
        let elecciones = modelo
            .ficheros
            .iter()
            .zip(&detalle.ficheros)
            .map(|(guardado, fichero)| {
                let eleccion = match guardado.partes {
                    None => Eleccion::Entero(fichero),
                    Some(partes) => Eleccion::Partido {
                        primera: fichero,
                        partes,
                        tamano: guardado.tamano,
                    },
                };
                (guardado.cuantizacion.as_str(), eleccion)
            })
            .collect();
        clasificar_repositorio(
            &detalle,
            modelo.arquitectura.as_deref(),
            elecciones,
            criterios,
            &mut clasificacion,
        );
    }
    clasificacion
}

/// Un repositorio de la tabla como el detalle que da Hugging Face, con sus ficheros elegidos en
/// el orden de la tabla. De uno partido queda la primera parte, con el tamaño de todas.
pub fn detalle_de(modelo: &ModeloGuardado) -> DetalleDeRepositorio {
    DetalleDeRepositorio {
        id: modelo.repositorio.clone(),
        ultima_modificacion: modelo.ultima_modificacion.clone(),
        descargas: modelo.descargas,
        licencia: modelo.licencia.clone(),
        ficheros: modelo
            .ficheros
            .iter()
            .map(|guardado| FicheroDelRepositorio {
                nombre: guardado.nombre.clone(),
                tamano: guardado.tamano,
                huella_sha256: guardado.huella_sha256.clone(),
            })
            .collect(),
    }
}

/// Clasifica los ficheros elegidos de un repositorio. `arquitectura`: la que da Hugging Face, si
/// se sabe.
fn clasificar_repositorio(
    detalle: &DetalleDeRepositorio,
    arquitectura: Option<&str>,
    elecciones: Vec<(&str, Eleccion)>,
    criterios: &Criterios,
    clasificacion: &mut Clasificacion,
) {
    if elecciones.is_empty() {
        clasificacion.descartados.push(Descartado {
            repositorio: detalle.id.clone(),
            fichero: None,
            tamano: None,
            motivo: MotivoDeDescarte::SinCuantizacion,
        });
        return;
    }
    let en_plazo = esta_en_plazo(
        detalle.ultima_modificacion.as_deref(),
        criterios.config.modificados_en_los_ultimos_dias,
        criterios.hoy,
    );
    let no_lo_carga = criterios.motor.lo_que_no_carga(arquitectura, None);
    for (cuantizacion, eleccion) in elecciones {
        let fichero = match eleccion {
            Eleccion::Entero(fichero) => fichero,
            Eleccion::Partido {
                primera,
                partes,
                tamano,
            } => {
                let motivo = if en_plazo {
                    MotivoDeDescarte::Partido { partes }
                } else {
                    fuera_de_plazo(detalle)
                };
                clasificacion
                    .descartados
                    .push(descarte(detalle, primera, tamano, motivo));
                continue;
            }
        };
        if esta_registrado(fichero, &criterios.huellas.registradas) {
            let motivo = MotivoDeDescarte::YaRegistrado;
            clasificacion
                .descartados
                .push(descarte(detalle, fichero, fichero.tamano, motivo));
        } else if esta_registrado(fichero, &criterios.huellas.sin_fichero) {
            let motivo = MotivoDeDescarte::RegistradoSinFichero;
            clasificacion
                .descartados
                .push(descarte(detalle, fichero, fichero.tamano, motivo));
        } else if let Some(no_lo_carga) = &no_lo_carga {
            let motivo = MotivoDeDescarte::ElMotorNoLoCarga {
                aviso: no_lo_carga.aviso.clone(),
            };
            clasificacion
                .descartados
                .push(descarte(detalle, fichero, fichero.tamano, motivo));
        } else if esta_en_modelos(fichero, criterios.ficheros_en_modelos) {
            clasificacion.ya_descargados.push(candidato(
                detalle,
                fichero,
                cuantizacion,
                fichero.tamano,
            ));
        } else if !en_plazo {
            let motivo = fuera_de_plazo(detalle);
            clasificacion
                .descartados
                .push(descarte(detalle, fichero, fichero.tamano, motivo));
        } else {
            match decidir_si_cabe(fichero.tamano, criterios) {
                Ok(tamano) => clasificacion.candidatos.push(candidato(
                    detalle,
                    fichero,
                    cuantizacion,
                    Some(tamano),
                )),
                Err(motivo) => clasificacion.descartados.push(descarte(
                    detalle,
                    fichero,
                    fichero.tamano,
                    motivo,
                )),
            }
        }
    }
}

/// El fichero entero de una cuantización y, si no lo hay, sus partes.
pub(crate) fn elegir<'a>(
    ficheros: &'a [FicheroDelRepositorio],
    cuantizacion: &str,
) -> Option<Eleccion<'a>> {
    let de_la_cuantizacion: Vec<&FicheroDelRepositorio> = ficheros
        .iter()
        .filter(|f| es_modelo(&f.nombre) && lleva_la_cuantizacion(&f.nombre, cuantizacion))
        .collect();
    if let Some(entero) = de_la_cuantizacion.iter().find(|f| !es_parte(&f.nombre)) {
        return Some(Eleccion::Entero(entero));
    }
    let partes: Vec<&FicheroDelRepositorio> = de_la_cuantizacion
        .into_iter()
        .filter(|f| es_parte(&f.nombre))
        .collect();
    let primera = partes.first()?;
    Some(Eleccion::Partido {
        primera,
        partes: partes.len(),
        tamano: partes.iter().map(|f| f.tamano).sum(),
    })
}

/// Un GGUF que se carga solo: ni un proyector de visión, ni una cabeza de predicción múltiple, ni
/// lo que está en una subcarpeta de precisión completa.
fn es_modelo(nombre: &str) -> bool {
    let minusculas = nombre.to_ascii_lowercase();
    let (carpetas, fichero) = minusculas.rsplit_once('/').unwrap_or(("", &minusculas));
    crate::motor::fichero_de_modelo::es_gguf(&minusculas)
        && !fichero.starts_with(PREFIJO_DE_PROYECTOR)
        && !PREFIJOS_DE_CABEZAS
            .iter()
            .any(|prefijo| fichero.starts_with(prefijo))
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

/// `…-00001-of-00003.gguf`.
fn es_parte(nombre: &str) -> bool {
    let minusculas = nombre.to_ascii_lowercase();
    let Some(base) = crate::motor::fichero_de_modelo::nombre_sin_extension(&minusculas) else {
        return false;
    };
    let Some((izquierda, total)) = base.rsplit_once(SEPARADOR_DE_PARTES) else {
        return false;
    };
    let Some((_, parte)) = izquierda.rsplit_once('-') else {
        return false;
    };
    [parte, total]
        .iter()
        .all(|n| n.len() == CIFRAS_DEL_NUMERO_DE_PARTE && n.bytes().all(|b| b.is_ascii_digit()))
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

fn esta_registrado(fichero: &FicheroDelRepositorio, huellas: &BTreeSet<String>) -> bool {
    fichero
        .huella_sha256
        .as_deref()
        .is_some_and(|huella| huellas.iter().any(|h| h.eq_ignore_ascii_case(huella)))
}

/// Por el nombre, sin distinguir mayúsculas, como los compara el sistema de ficheros de Windows.
fn esta_en_modelos(fichero: &FicheroDelRepositorio, en_modelos: &BTreeSet<String>) -> bool {
    en_modelos
        .iter()
        .any(|nombre| nombre.eq_ignore_ascii_case(&fichero.nombre))
}

/// El tamaño, si el fichero más la reserva cabe en la VRAM menos el margen; si no, el motivo.
fn decidir_si_cabe(tamano: Option<u64>, criterios: &Criterios) -> Result<u64, MotivoDeDescarte> {
    let tamano = tamano.ok_or(MotivoDeDescarte::SinTamano)?;
    let cabe = criterios.cabe_mib().saturating_mul(BYTES_POR_MIB);
    if tamano <= cabe {
        Ok(tamano)
    } else {
        Err(MotivoDeDescarte::NoCabe { tamano, cabe })
    }
}

fn fuera_de_plazo(detalle: &DetalleDeRepositorio) -> MotivoDeDescarte {
    MotivoDeDescarte::FueraDePlazo {
        ultima_modificacion: detalle.ultima_modificacion.clone(),
    }
}

fn descarte(
    detalle: &DetalleDeRepositorio,
    fichero: &FicheroDelRepositorio,
    tamano: Option<u64>,
    motivo: MotivoDeDescarte,
) -> Descartado {
    Descartado {
        repositorio: detalle.id.clone(),
        fichero: Some(fichero.nombre.clone()),
        tamano,
        motivo,
    }
}

fn candidato(
    detalle: &DetalleDeRepositorio,
    fichero: &FicheroDelRepositorio,
    cuantizacion: &str,
    tamano: Option<u64>,
) -> FicheroCandidato {
    FicheroCandidato {
        repositorio: detalle.id.clone(),
        fichero: fichero.nombre.clone(),
        cuantizacion: cuantizacion.to_string(),
        tamano,
        huella_sha256: fichero.huella_sha256.clone(),
        licencia: detalle.licencia.clone(),
        ultima_modificacion: detalle.ultima_modificacion.clone(),
        descargas: detalle.descargas,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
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
    fn un_modelo_solo_partido_se_descarta_y_dice_cuantas_partes() {
        let detalle = repositorio(
            "a/b",
            "2026-11-01",
            vec![
                fichero("m-Q4_K_M-00001-of-00002.gguf", GIB, "a"),
                fichero("m-Q4_K_M-00002-of-00002.gguf", GIB, "b"),
            ],
        );
        let resultado = clasificar_con(&[detalle], &ConfigRevision::default(), &[], &[]);
        assert_eq!(
            motivos(&resultado),
            [&MotivoDeDescarte::Partido { partes: 2 }]
        );
        let descartado = &resultado.descartados[0];
        assert_eq!(
            descartado.fichero.as_deref(),
            Some("m-Q4_K_M-00001-of-00002.gguf")
        );
        assert_eq!(descartado.tamano, Some(2 * GIB));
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
        ] {
            assert!(!es_modelo(cabeza), "{cabeza}");
        }
        assert!(es_modelo("gpt-oss-20b-Q8_0.gguf"));
        assert!(
            es_modelo("Eagle-7B-Q4_K_M.gguf"),
            "un modelo que se llama Eagle sí lo es"
        );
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
