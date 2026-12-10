//! Las piezas de la revisión con su entorno de verdad, montado desde `programator.toml`: la tarjeta
//! medida, Hugging Face, el disco y el reloj. Las usan las órdenes a mano (`--revision-buscar`,
//! `--revision-proponer`, `--retirar-modelo`, `--descargar-modelo`) y la revisión que se pide por
//! el canal, para que las dos hagan exactamente lo mismo.

use std::time::Duration;

use super::buscar::{self, BusquedaHecha};
use super::candidatos::{cabe_en_la_tarjeta_mib, LaTarjeta};
use super::catalogo::HuggingFace;
use super::descarga::{
    agente_de_descarga, espacio_libre, url_del_fichero, Aviso, Fuente, FuenteHttp,
};
use super::motor_del_equipo::MotorDelEquipo;
use super::proponer::ficheros_con_tamano;
use super::proponer::{self, PropuestaHecha};
use super::reponer::AvisoDeReposicion;
use super::retirada::{self, Retirada};
use super::tabla::{self, TablaHecha};
use super::traer::{self, Permiso, QuienDescarga, Traido};
use crate::config::Config;
use crate::error::{Error, Resultado};
use crate::motor::hardware::describir_gpu;
use crate::motor::hardware::Gpu;
use crate::registro::modelo;
use crate::unidades::BYTES_POR_MIB;

/// Busca candidatos en Hugging Face y deja la lista en la carpeta del mes. Antes de clasificar,
/// repone los modelos útiles del registro que faltan, y `avisar` cuenta cómo va.
pub fn buscar(
    config: &Config,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Resultado<BusquedaHecha> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let catalogo = HuggingFace::nuevo(
        ajustes.api.clone(),
        Duration::from_secs(ajustes.tiempo_espera_segundos),
    );
    let fuente_de = fuente_de_hugging_face(ajustes);
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let entorno = buscar::Entorno {
        catalogo: &catalogo,
        tarjeta: describir_gpu(),
        margen_vram_mib: config.motor.margen_vram_mib,
        vram_maxima_mib: config.motor.vram_maxima_mib,
        ram_mib: crate::motor::topes::tope_de_ram(
            &config.motor,
            crate::motor::hardware::describir_ram(),
        )
        .map(|bytes| bytes / crate::unidades::BYTES_POR_MIB),
        ruta_del_registro: config.resolver(&config.agente.registro_de_modelos),
        carpeta_de_revisiones: config.resolver(&ajustes.carpeta),
        carpeta_de_modelos: config.resolver(&ajustes.carpeta_de_modelos),
        ahora: crate::calendario::ahora(),
        para_reponer: buscar::ParaReponer {
            fuente_de: &fuente_de,
            espacio_libre: &espacio_libre,
            margen_disco_mib: ajustes.margen_disco_mib,
            avisar_cada_mib: ajustes.avisar_cada_mib,
            modelo_en_uso: config.motor.nombre_del_modelo(),
        },
        motor: &motor,
    };
    buscar::buscar(ajustes, &entorno, avisar)
}

/// Escribe o reutiliza la tabla de modelos para este equipo (`--modelos` y `modelos:`).
pub fn modelos(config: &Config) -> Resultado<TablaHecha> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let catalogo = HuggingFace::nuevo(
        ajustes.api.clone(),
        Duration::from_secs(ajustes.tiempo_espera_segundos),
    );
    let registro = modelo::leer(&config.resolver(&config.agente.registro_de_modelos))?;
    let carpeta_de_modelos = config.resolver(&ajustes.carpeta_de_modelos);
    let en_modelos = if carpeta_de_modelos.is_dir() {
        ficheros_con_tamano(&carpeta_de_modelos)?
    } else {
        Vec::new()
    };
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let entorno = tabla::Entorno {
        catalogo: &catalogo,
        carpeta_de_revisiones: config.resolver(&ajustes.carpeta),
        registro: &registro,
        equipo: equipo(config, describir_gpu()),
        en_modelos,
        carpeta_de_modelos,
        modelo_en_uso: config.motor.nombre_del_modelo(),
        ahora: crate::calendario::ahora(),
        motor: &motor,
    };
    tabla::pedir(ajustes, &entorno)
}

/// Lo que cuenta de este equipo para la tabla, con la tarjeta medida y los topes de `[motor]`.
pub fn equipo(config: &Config, tarjeta: Option<Gpu>) -> tabla::Equipo {
    let en_la_tarjeta_mib = tarjeta.as_ref().map(|gpu| {
        cabe_en_la_tarjeta_mib(&LaTarjeta {
            vram_mib: gpu.vram_total / BYTES_POR_MIB,
            margen_vram_mib: config.motor.margen_vram_mib,
            vram_maxima_mib: config.motor.vram_maxima_mib,
            reserva_mib: config.revision.reserva_mib,
        })
    });
    tabla::Equipo {
        tarjeta: tarjeta.map(|gpu| gpu.nombre),
        en_la_tarjeta_mib,
        tope_de_ram_mib: crate::motor::topes::tope_de_ram(
            &config.motor,
            crate::motor::hardware::describir_ram(),
        )
        .map(|bytes| bytes / BYTES_POR_MIB),
    }
}

/// Escribe la propuesta del mes con el modelo en uso de la configuración.
pub fn proponer(config: &Config) -> Resultado<PropuestaHecha> {
    proponer_con(config, config.motor.nombre_del_modelo())
}

/// Escribe la propuesta del mes con otro modelo en uso: el que `revisión: cerrar` acaba de poner
/// por defecto.
pub fn proponer_con(config: &Config, modelo_en_uso: Option<String>) -> Resultado<PropuestaHecha> {
    let ruta_del_registro = config.resolver(&config.agente.registro_de_modelos);
    let registro = modelo::leer(&ruta_del_registro)?;
    let entorno = proponer::Entorno {
        registro: &registro,
        ruta_del_registro,
        tarjeta: describir_gpu().map(|gpu| gpu.nombre),
        carpeta_de_modelos: config.resolver(&config.revision.carpeta_de_modelos),
        carpeta_de_revisiones: config.resolver(&config.revision.carpeta),
        modelo_en_uso,
        ahora: crate::calendario::ahora(),
        entregas: ruta_de_las_entregas_del_proyecto(config),
        motor: MotorDelEquipo::de_la_configuracion(config),
    };
    proponer::proponer_y_escribir(&entorno)
}

/// El registro de entregas del proyecto donde trabaja Programator: el de la carpeta de
/// `[carpeta] ruta` o, si no la hay, el de la última carpeta en que se trabajó.
fn ruta_de_las_entregas_del_proyecto(config: &Config) -> Option<std::path::PathBuf> {
    let carpeta = config
        .carpeta
        .ruta
        .as_deref()
        .map(std::path::PathBuf::from)
        .or_else(|| crate::carpeta::recordada(config.carpeta_de_instalacion()))?;
    Some(crate::arnes::espacio::ruta_de_las_entregas(
        &carpeta,
        &config.agente.nombre,
    ))
}

/// Retira un modelo de la carpeta de modelos, que no puede ser el de la configuración.
pub fn retirar(config: &Config, fichero: &str) -> Resultado<Retirada> {
    retirar_con(config, fichero, config.motor.nombre_del_modelo())
}

/// Retira un modelo, que no puede ser `modelo_en_uso`.
pub fn retirar_con(
    config: &Config,
    fichero: &str,
    modelo_en_uso: Option<String>,
) -> Resultado<Retirada> {
    let entorno = retirada::Entorno {
        carpeta_de_modelos: config.resolver(&config.revision.carpeta_de_modelos),
        carpeta_de_revisiones: config.resolver(&config.revision.carpeta),
        ruta_del_registro: config.resolver(&config.agente.registro_de_modelos),
        modelo_en_uso,
        hoy: crate::calendario::hoy(),
    };
    retirada::retirar(fichero, &entorno)
}

/// Descarga un candidato de la lista del mes, o lo encuentra ya descargado. Si el motor de
/// `[motor] binario` no lo carga, decide `quien`: se pregunta a una persona, sin terminal se
/// niega y la revisión autónoma no lo baja.
pub fn descargar(
    config: &Config,
    repositorio: &str,
    fichero: &str,
    quien: QuienDescarga,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let fuente_de = fuente_de_hugging_face(ajustes);
    let entorno = traer::Entorno {
        carpeta_de_revisiones: config.resolver(&ajustes.carpeta),
        carpeta_de_modelos: config.resolver(&ajustes.carpeta_de_modelos),
        margen_disco_mib: ajustes.margen_disco_mib,
        avisar_cada_mib: ajustes.avisar_cada_mib,
        fuente_de: &fuente_de,
        espacio_libre: &espacio_libre,
    };
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let permiso = Permiso {
        motor: &motor,
        quien,
    };
    traer::traer(repositorio, fichero, &entorno, &permiso, avisar)
}

/// De dónde se descarga cada fichero de Hugging Face: el sitio y el tiempo de espera de
/// `[revision]`, con un solo agente HTTP para todas las descargas.
fn fuente_de_hugging_face(
    ajustes: &crate::revision::config::ConfigRevision,
) -> impl Fn(&str, &str) -> Box<dyn Fuente> + '_ {
    let agente = agente_de_descarga(Duration::from_secs(ajustes.tiempo_espera_segundos));
    move |repositorio: &str, fichero: &str| -> Box<dyn Fuente> {
        Box::new(FuenteHttp::nueva(
            url_del_fichero(&ajustes.sitio, repositorio, fichero),
            agente.clone(),
        ))
    }
}

fn exigir_la_revision_bien_configurada(config: &Config) -> Resultado<()> {
    match config.revision.problema() {
        Some(problema) => Err(Error::Configuracion(problema)),
        None => Ok(()),
    }
}
