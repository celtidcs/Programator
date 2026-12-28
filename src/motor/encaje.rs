//! Decide cuántas capas del modelo se piden a la GPU para una configuración, un modelo y una
//! tarjeta concretos, y explica por qué.
//!
//! Aquí vive la resolución: aplica el tope de `vram_maxima_mib`, elige entre la medida del banco y
//! el cálculo, y es el único punto que abre el fichero de pesos —solo su cabecera y su tabla de
//! tensores, nunca los pesos en sí— a través de `gguf::leer_modelo`. El resto es puro y se reparte
//! por submódulos: el tamaño del caché KV (`cache`), la política del reparto (`reparto`) y el
//! encaje de un modelo ya leído (`calculo`). Los textos para una persona se redactan en
//! `motor::mensajes`. Lo que este módulo **no** hace en ningún punto: preguntar al sistema gráfico
//! (la GPU llega por parámetro, nunca por `hardware::describir_gpu()`) ni lanzar ningún proceso.

mod arquitecturas;
mod cache;
mod calculo;
mod en_cpu;
mod estado;
mod memoria;
#[cfg(test)]
pub(crate) mod pruebas_de_expertos;
mod reparto;
mod reparto_medido;

pub use arquitecturas::{trato_de_la_memoria, TratoDeLaMemoria};
pub use en_cpu::EnCpu;
pub use reparto_medido::RepartoMedido;

use super::cabida::{
    cabida, por_que_no_se_puede_usar, Cabida, FicheroDelModelo,
    PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA,
};
use super::gguf;
use super::hardware::Gpu;
use super::mensajes::{
    self, aviso_capas_bajadas, aviso_capas_bajadas_por_los_pesos, aviso_con_en_cpu, aviso_con_tope,
    aviso_de_medida, aviso_tope_sin_tarjeta, en_el_tope_de_vram, redactar_aviso, redactar_aviso_en,
};
use super::modelo_entero::por_que_no_esta_entero;
use super::topes::{ExpertosQueNoCaben, PorQueNoCaben, RamParaElModelo};
use crate::config::{CapasEnCpu, CapasGpu, MotorConfig, RepartoDeMemoria};
use crate::unidades::BYTES_POR_MIB;
use calculo::{calcular_con_el_informe, Calculo};
use reparto::{capas_para_llama, capas_que_caben, capas_que_caben_por_los_pesos};
use std::path::Path;

/// Cuánto del modelo cabe en la GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Encaje {
    /// Cabe entero, capa de salida incluida. `total` son las capas que tiene el modelo.
    Completo { total: u32 },
    /// Las `en_gpu` últimas capas de las `total` del modelo, con la de salida; el resto irá por
    /// CPU. `0 < en_gpu < total`: llama.cpp sube la salida en cuanto sube alguna capa, así que no
    /// hay carga con todas las capas en la tarjeta y la salida fuera.
    Parcial { en_gpu: u32, total: u32 },
    /// No cabe ni la primera capa.
    NadaEnGpu,
    /// La arquitectura `arquitectura` reserva su memoria de una forma que Programator no calcula
    /// (`MEMORIA_SIN_CALCULAR`), pero los pesos se leyeron. `por_los_pesos` son las capas que
    /// caben contando solo los pesos y la salida, sin caché ni búfer de cálculo: una cota, porque
    /// con la memoria de verdad nunca caben más.
    SinCalcularLaMemoria {
        arquitectura: String,
        por_los_pesos: CapasPorLosPesos,
    },
    /// Falta un dato para calcular (sin tarjeta medida, o un GGUF que no se deja leer). Quien
    /// llame usa el valor configurado.
    NoCalculable { motivo: String },
}

/// Cuántas de las `total` capas de un modelo caben en la tarjeta contando solo sus pesos y los de
/// la salida. `en_gpu <= total`; con `en_gpu == total` caben todas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapasPorLosPesos {
    pub en_gpu: u32,
    pub total: u32,
}

/// Lo que Programator pedía antes de que existiera el encaje. Es el valor al que se vuelve cuando
/// `"auto"` no puede calcular nada: degradar a lo de siempre es mejor que negarse a arrancar.
pub(crate) const CAPAS_SI_NO_SE_SABE: u32 = 99;

/// Lo que se pide a `llama-server` para las capas de la tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapasPedidas {
    /// Este número en `--n-gpu-layers`, decidido por el encaje o escrito en `capas_gpu`. Como lo
    /// decide Programator, el ajuste de `llama-server` se apaga.
    Fijas(u32),
    /// Las ajusta `llama-server` (`--n-gpu-layers auto --fit on`) dejando libres `margen_mib` MiB
    /// de la tarjeta (`--fit-target`). Solo con `capas_gpu = "auto"`, una arquitectura cuya
    /// memoria Programator no calcula y nada repartido a la CPU (en ella, `"auto"` no reparte).
    AjustaElMotor { margen_mib: u64 },
}

impl CapasPedidas {
    /// El número que va a `--n-gpu-layers`, si lo decidió Programator; `None` si lo ajusta el
    /// motor y no se sabe hasta que carga.
    pub fn numero(self) -> Option<u32> {
        match self {
            CapasPedidas::Fijas(capas) => Some(capas),
            CapasPedidas::AjustaElMotor { .. } => None,
        }
    }
}

/// Un número fijo de capas es igual a ese número; las que ajusta el motor no son iguales a
/// ninguno.
impl PartialEq<u32> for CapasPedidas {
    fn eq(&self, otro: &u32) -> bool {
        self.numero() == Some(*otro)
    }
}

/// Las capas que van a `--n-gpu-layers` y la explicación de por qué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolucion {
    pub capas: CapasPedidas,
    /// Qué contar al usuario. Nunca vacío: si no hay nada que avisar, dice que cabe entero.
    pub aviso: String,
    /// Las capas cuyos expertos y cuyas FFN se quedan en la CPU, con `"auto"` ya resuelto.
    pub en_cpu: EnCpu,
}

/// Lo que el banco midió de un modelo en esta tarjeta: con cuántas capas lo cargó y cuánta VRAM
/// ocupó de verdad, y con qué contexto y caché. Sale del registro de modelos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MedidaDelBanco {
    pub capas: u32,
    pub vram_ocupada_mib: u64,
    pub contexto: u32,
    pub cache_kv: String,
    /// Las conversaciones en paralelo con que midió. La medida solo vale con las mismas: la caché
    /// se reserva una vez por conversación.
    pub paralelo: u32,
    /// Lo que quedó en la CPU al medir. La medida solo vale con el mismo reparto: con otro, la
    /// tarjeta ocupa otra cosa.
    pub reparto: RepartoMedido,
}

/// Decide el número de capas para este modelo, esta GPU y esta configuración.
///
/// Recibe la GPU en vez de preguntarla para poder probarse con tarjetas inventadas; `main` le pasa
/// la de verdad. El contexto configurado **no se toca nunca**: es una garantía funcional del arnés,
/// y recortarlo trunca encargos sin que nadie se entere, mientras que unas capas en CPU solo cuestan
/// lentitud, que se ve.
///
/// Con `vram_maxima_mib`, el tope manda: `"auto"` reparte la
/// menor entre la libre y el tope, y un número fijo que no quepa en el tope se baja a lo que cabe.
/// Con `"auto"` y una medida del banco que valga para esta configuración y quepa, se usan las capas
/// medidas: salen de lo que ocupó de verdad, no de un cálculo.
///
/// Con `expertos_en_cpu = "auto"`, si el banco cargó el modelo entero en la tarjeta, no se mueve
/// ninguno. Si no, los expertos solo van a la RAM si se sabe que caben en ella
/// (`ram`). Si no, el reparto es el de no mover ninguno y el aviso dice por qué: `"auto"` nunca
/// impide cargar lo que se cargaría sin él. Con el `"auto"` escrito hay una excepción: si sin
/// moverlos el modelo no se cargaría, se mueven aunque no quepan ([`solo_se_carga_moviendolos`]) y
/// lo avisa quien carga, como con un número.
///
/// `Err` trae el motivo, ya redactado, cuando con esta configuración no se puede cargar el modelo
/// ([`pide_un_numero`]). Es lo único que decide si se carga: todo el que lanza el motor o cuenta
/// cómo se lanzaría pasa por aquí.
pub fn resolver(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
    ram: RamParaElModelo,
) -> Result<Resolucion, String> {
    let resuelta = resolver_sin_mirar_la_ram(config, modelo, gpu, medida)?;
    let por_que = resuelta
        .capas
        .numero()
        .and_then(|capas| por_que_no_caben(config, modelo, capas, resuelta.en_cpu, ram));
    let Some(por_que) = por_que else {
        return Ok(resuelta);
    };
    if solo_se_carga_moviendolos(config, modelo, gpu, ram, por_que) {
        return Ok(resuelta);
    }
    let sin_mover = resolver_sin_mirar_la_ram(&sin_mover_expertos(config), modelo, gpu, medida)?;
    let decision = Some(ExpertosQueNoCaben::NoSeMueven(por_que));
    Ok(Resolucion {
        aviso: mensajes::con_los_expertos_que_no_caben(&sin_mover.aviso, decision),
        ..sin_mover
    })
}

/// Si, con `expertos_en_cpu = "auto"` escrito, el modelo solo se carga moviendo los expertos aunque
/// no quepan en la RAM (`por_que`). La 1.7.1 los movía sin mirarla, y quien escribió la clave no
/// pierde lo que ya cargaba. El tope de `ram_maxima_mib` sí manda, igual que entonces.
///
/// Sin moverlos no se carga si el equipo no llega a la cabida, o si las capas escritas en
/// `capas_gpu` no caben en la tarjeta con los expertos dentro.
fn solo_se_carga_moviendolos(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    ram: RamParaElModelo,
    por_que: PorQueNoCaben,
) -> bool {
    let Some(gpu) = gpu.filter(|_| config.reparto.auto_escrito()) else {
        return false;
    };
    if matches!(por_que, PorQueNoCaben::PasanDelTope { .. }) {
        return false;
    }
    let se_atiende = |config: &MotorConfig| {
        let calculo = calculo_en_tarjeta(config, modelo, gpu);
        let cabida = cabida_del_calculo(config, modelo, &calculo, ram.tope());
        por_que_no_se_puede_usar(modelo, FicheroDelModelo::Esta, Some(&cabida)).is_none()
    };
    let sin_mover = sin_mover_expertos(config);
    let se_carga_sin_moverlos =
        se_atiende(&sin_mover) && caben_las_escritas(&sin_mover, modelo, gpu);
    !se_carga_sin_moverlos && se_atiende(config)
}

/// Si las capas que se pedirían con un número en `capas_gpu` caben en la tarjeta. Con `"auto"`
/// siempre: se piden las que caben.
fn caben_las_escritas(config: &MotorConfig, modelo: &Path, gpu: &Gpu) -> bool {
    let CapasGpu::Fijas(escritas) = config.capas_gpu else {
        return true;
    };
    let tope = tope_de_vram(config);
    let Resolucion { capas, en_cpu, .. } =
        resolver_fijas(config, modelo, Some(gpu), escritas, tope);
    capas
        .numero()
        .is_some_and(|capas| caben_en_la_tarjeta(config, modelo, gpu, capas, en_cpu, tope))
}

/// Si una carga con `capas` y `en_cpu` en la CPU cabe, con el margen, en la memoria de que se
/// dispone para un número de capas: el tope, que nunca es mayor que la tarjeta, o la libre.
fn caben_en_la_tarjeta(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    capas: u32,
    en_cpu: EnCpu,
    tope: Option<u64>,
) -> bool {
    let margen = config.margen_vram_mib.saturating_mul(BYTES_POR_MIB);
    let memoria = tope.map_or(gpu.vram_libre, |tope| tope.min(gpu.vram_total));
    vram_calculada(config, modelo, capas, en_cpu)
        .is_some_and(|piden| piden.saturating_add(margen) <= memoria)
}

/// `vram_maxima_mib`, en bytes.
fn tope_de_vram(config: &MotorConfig) -> Option<u64> {
    config
        .vram_maxima_mib
        .map(|mib| mib.saturating_mul(BYTES_POR_MIB))
}

/// Por qué no caben en la RAM los expertos que `"auto"` decidió (`en_cpu`) para una carga con
/// `capas`. `None` si caben, si no movió ninguno o si el número lo escribió la persona.
fn por_que_no_caben(
    config: &MotorConfig,
    modelo: &Path,
    capas: u32,
    en_cpu: EnCpu,
    ram: RamParaElModelo,
) -> Option<PorQueNoCaben> {
    if config.reparto.expertos() != CapasEnCpu::Auto || en_cpu.expertos == 0 {
        return None;
    }
    ram.por_que_no_caben(ram_calculada(config, modelo, capas, en_cpu))
}

/// La misma configuración sin mandar expertos a la RAM: el reparto de capas enteras.
fn sin_mover_expertos(config: &MotorConfig) -> MotorConfig {
    let mut sin_mover = config.clone();
    sin_mover.reparto.expertos_en_cpu = Some(CapasEnCpu::Fijas(0));
    sin_mover
}

/// La resolución con el reparto que dice la configuración, quepa o no en la RAM lo que va a ella.
fn resolver_sin_mirar_la_ram(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
) -> Result<Resolucion, String> {
    let tope = tope_de_vram(config);
    let entero = el_banco_lo_cargo_entero(config, modelo, gpu, medida, tope);
    let sin_mover = entero.then(|| sin_mover_expertos(config));
    let config = sin_mover.as_ref().unwrap_or(config);
    match config.capas_gpu {
        CapasGpu::Fijas(n) => Ok(resolver_fijas(config, modelo, gpu, n, tope)),
        CapasGpu::Auto => resolver_auto(config, modelo, gpu, medida, tope),
    }
}

/// Si `"auto"` no tiene nada que mover porque el banco cargó el modelo entero en la tarjeta sin
/// ningún experto en la RAM y esa medida vale aquí. Lo que ocupó de verdad manda sobre el cálculo,
/// que es una estimación y puede contar de más.
fn el_banco_lo_cargo_entero(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
    tope: Option<u64>,
) -> bool {
    let (Some(gpu), Some(medida), CapasEnCpu::Auto) = (gpu, medida, config.reparto.expertos())
    else {
        return false;
    };
    let sin_mover = sin_mover_expertos(config);
    let vista = con_tope(gpu, tope);
    let en_cpu = calcular(&sin_mover, modelo, Some(&vista)).en_cpu;
    medida_aplicable(&sin_mover, medida, en_cpu, vista.vram_libre)
        && gguf::leer_modelo(modelo)
            .is_ok_and(|informe| calculo::suben_todas(&informe, medida.capas))
}

/// Cuánto del modelo cabría en la tarjeta con toda su memoria, recortada al tope
/// (`vram_maxima_mib`) y descontado el margen. Sirve para saber si un modelo cabe en esta tarjeta,
/// no para cargarlo ahora: no mira la memoria libre de este momento.
pub fn encaje_en_tarjeta(config: &MotorConfig, modelo: &Path, gpu: &Gpu) -> Encaje {
    calculo_en_tarjeta(config, modelo, gpu).encaje
}

fn calculo_en_tarjeta(config: &MotorConfig, modelo: &Path, gpu: &Gpu) -> Calculo {
    let mut entera = gpu.clone();
    entera.vram_libre = gpu.vram_total;
    calcular(
        config,
        modelo,
        Some(&con_tope(&entera, tope_de_vram(config))),
    )
}

/// Si se puede trabajar con el modelo en este equipo: la regla de la elección, la de la lista de
/// modelos disponibles y la de la carga, que tienen que coincidir. Sin tope de RAM, la de la 1.2.0:
/// tres cuartos de las capas en la tarjeta. Con él, cabe si lo que deja en la RAM no pasa del tope.
/// Con `expertos_en_cpu = "auto"`, si los expertos no caben en la RAM, la de no mover ninguno, salvo
/// que solo se cargue moviéndolos y esté escrito, como en [`resolver`]. Si caben, no hace falta
/// comparar las dos: con parte de los expertos en la RAM las capas pesan menos en la tarjeta, así que
/// nunca suben menos que sin mover ninguno.
pub fn cabida_en_el_equipo(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    ram: RamParaElModelo,
) -> CabidaEnElEquipo {
    let calculo = calculo_en_tarjeta(config, modelo, gpu);
    let capas = capas_para_llama(&calculo.encaje, CAPAS_SI_NO_SE_SABE);
    let mut entera = gpu.clone();
    entera.vram_libre = gpu.vram_total;
    let decision = por_que_no_caben(config, modelo, capas, calculo.en_cpu, ram).map(|por_que| {
        if solo_se_carga_moviendolos(config, modelo, Some(&entera), ram, por_que) {
            ExpertosQueNoCaben::SeMueven(por_que)
        } else {
            ExpertosQueNoCaben::NoSeMueven(por_que)
        }
    });
    let cabida = if matches!(decision, Some(ExpertosQueNoCaben::NoSeMueven(_))) {
        let config = &sin_mover_expertos(config);
        let calculo = calculo_en_tarjeta(config, modelo, gpu);
        cabida_del_calculo(config, modelo, &calculo, ram.tope())
    } else {
        cabida_del_calculo(config, modelo, &calculo, ram.tope())
    };
    CabidaEnElEquipo {
        cabida,
        expertos_que_no_caben: decision,
    }
}

/// Si se puede trabajar con un modelo en este equipo y, si los expertos que `"auto"` movería no
/// caben en la RAM, qué se hace con ellos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CabidaEnElEquipo {
    pub cabida: Cabida,
    pub expertos_que_no_caben: Option<ExpertosQueNoCaben>,
}

/// La cabida de un modelo con el reparto de `calculo` y, si lo hay, con un tope de RAM en bytes.
fn cabida_del_calculo(
    config: &MotorConfig,
    modelo: &Path,
    calculo: &Calculo,
    tope: Option<u64>,
) -> Cabida {
    if let Some(arquitectura) = pide_un_numero(config, calculo) {
        return Cabida::NecesitaCapasFijas {
            arquitectura: arquitectura.to_string(),
        };
    }
    let con_expertos = capas_con_expertos_en_la_ram(calculo);
    let en_ram = con_expertos.and_then(|_| ram_del_encaje(config, modelo, calculo));
    if let (Some(capas), Some(en_ram)) = (con_expertos, en_ram) {
        return cabida_con_expertos(capas, en_ram, tope);
    }
    match tope {
        Some(tope) => cabida_con_tope(config, modelo, calculo, tope),
        None => cabida(&calculo.encaje),
    }
}

/// Las capas de un modelo que deja en la RAM los expertos de las primeras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CapasConExpertos {
    en_tarjeta: u32,
    total: u32,
    expertos: u32,
}

/// Cuántas capas suben y cuántas hay si suben algunas y hay expertos en la RAM. `None` si no va
/// ningún experto, si no sube nada o si la memoria de la arquitectura no se calcula: ahí no hay
/// reparto de expertos que contar.
fn capas_con_expertos_en_la_ram(calculo: &Calculo) -> Option<CapasConExpertos> {
    let expertos = calculo.en_cpu.expertos;
    if expertos == 0 {
        return None;
    }
    let (en_tarjeta, total) = match calculo.encaje {
        Encaje::Completo { total } => (total, total),
        Encaje::Parcial { en_gpu, total } => (en_gpu, total),
        Encaje::NadaEnGpu | Encaje::SinCalcularLaMemoria { .. } | Encaje::NoCalculable { .. } => {
            return None
        }
    };
    Some(CapasConExpertos {
        en_tarjeta,
        total,
        expertos,
    })
}

/// La cabida con expertos en la RAM, con las mismas reglas que sin ellos: con tope, que lo que va a
/// ella (`en_ram`, en bytes) no lo pase; sin él, los tres cuartos de las capas con lo que sube.
fn cabida_con_expertos(capas: CapasConExpertos, en_ram: u64, tope: Option<u64>) -> Cabida {
    let CapasConExpertos {
        en_tarjeta,
        total,
        expertos,
    } = capas;
    match tope {
        Some(tope) if en_ram > tope => Cabida::NoCabeEnLaRam {
            necesita_mib: en_ram / BYTES_POR_MIB,
            tope_mib: tope / BYTES_POR_MIB,
        },
        None if !PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.alcanzada(en_tarjeta, total) => {
            Cabida::InsuficienteConExpertos {
                en_tarjeta,
                total,
                expertos,
            }
        }
        _ => Cabida::ConExpertosEnLaRam {
            en_tarjeta,
            total,
            expertos,
            en_ram_mib: en_ram / BYTES_POR_MIB,
        },
    }
}

/// Lo que deja en la RAM la carga que decide `calculo`, en bytes.
fn ram_del_encaje(config: &MotorConfig, modelo: &Path, calculo: &Calculo) -> Option<u64> {
    let capas = capas_para_llama(&calculo.encaje, CAPAS_SI_NO_SE_SABE);
    ram_calculada(config, modelo, capas, calculo.en_cpu)
}

/// La cabida sin expertos en la RAM y con un tope de RAM, en bytes: cabe si lo que deja en ella no
/// pasa del tope.
fn cabida_con_tope(config: &MotorConfig, modelo: &Path, calculo: &Calculo, tope: u64) -> Cabida {
    match &calculo.encaje {
        Encaje::NoCalculable { motivo } => return Cabida::NoSeSabe(motivo.clone()),
        Encaje::SinCalcularLaMemoria {
            arquitectura,
            por_los_pesos,
        } => {
            let ram = ram_minima_de_los_pesos(modelo, *por_los_pesos, calculo.en_cpu);
            return cabida_con_la_ram_minima(arquitectura, ram, tope);
        }
        _ => {}
    }
    let Some(en_ram) = ram_del_encaje(config, modelo, calculo) else {
        return Cabida::NoSeSabe(mensajes::RAM_SIN_CALCULAR.to_string());
    };
    match (&calculo.encaje, en_ram <= tope) {
        (Encaje::Completo { .. }, true) => Cabida::Entero,
        (Encaje::Parcial { en_gpu, .. }, true) => Cabida::ConLaRam {
            en_tarjeta: *en_gpu,
            en_ram_mib: en_ram / BYTES_POR_MIB,
        },
        (_, true) => Cabida::ConLaRam {
            en_tarjeta: 0,
            en_ram_mib: en_ram / BYTES_POR_MIB,
        },
        (_, false) => Cabida::NoCabeEnLaRam {
            necesita_mib: en_ram / BYTES_POR_MIB,
            tope_mib: tope / BYTES_POR_MIB,
        },
    }
}

/// Por qué el ciclo no atendería un encargo con `modelo` en este equipo: falta su fichero o alguna
/// de sus partes, está cortado, o no cabe según [`cabida_en_el_equipo`]. Es la decisión que toma el
/// ciclo antes de cargar un modelo, y el arranque la usa para avisar en cuanto empieza. `None` si se
/// puede, o si no se sabe (sin tarjeta medida, o sin poder calcular el encaje): en la duda se intenta.
/// Abre el fichero del modelo, solo su cabecera y su tabla de tensores.
pub fn por_que_no_se_atiende(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    ram: RamParaElModelo,
) -> Option<String> {
    if let Some(motivo) = por_que_no_esta_entero(modelo) {
        return Some(motivo);
    }
    if !modelo.is_file() {
        return por_que_no_se_puede_usar(modelo, FicheroDelModelo::Falta, None);
    }
    let CabidaEnElEquipo {
        cabida,
        expertos_que_no_caben,
    } = cabida_en_el_equipo(config, modelo, gpu?, ram);
    por_que_no_se_puede_usar(modelo, FicheroDelModelo::Esta, Some(&cabida))
        .map(|motivo| mensajes::con_los_expertos_que_no_caben(&motivo, expertos_que_no_caben))
}

/// Lo mínimo que deja en la RAM un modelo cuya memoria no se calcula: los pesos que se quedan
/// fuera aunque suban todas las capas que caben contando solo los pesos (`por_los_pesos`). La
/// caché y lo demás que reserve el motor van aparte, así que la RAM de verdad nunca es menor.
/// `None` si el modelo no se deja leer.
fn ram_minima_de_los_pesos(
    modelo: &Path,
    por_los_pesos: CapasPorLosPesos,
    en_cpu: EnCpu,
) -> Option<u64> {
    let informe = gguf::leer_modelo(modelo).ok()?;
    let capas = capas_para_llama(&encaje_de_los_pesos(por_los_pesos), 0);
    calculo::ram_de_los_pesos(&informe, capas, en_cpu)
}

/// El encaje que corresponde a las capas que caben contando solo los pesos.
fn encaje_de_los_pesos(por_los_pesos: CapasPorLosPesos) -> Encaje {
    let CapasPorLosPesos { en_gpu, total } = por_los_pesos;
    match en_gpu {
        0 => Encaje::NadaEnGpu,
        _ if en_gpu >= total => Encaje::Completo { total },
        _ => Encaje::Parcial { en_gpu, total },
    }
}

/// La cabida de un modelo cuya memoria no se calcula, con un tope de RAM: si lo mínimo que deja
/// en la RAM (`ram`) ya pasa del tope, no cabe, como cualquier otro modelo; si no, no se sabe y
/// en la duda se intenta.
fn cabida_con_la_ram_minima(arquitectura: &str, ram: Option<u64>, tope: u64) -> Cabida {
    match ram {
        Some(ram) if ram > tope => Cabida::NoCabeEnLaRam {
            necesita_mib: ram / BYTES_POR_MIB,
            tope_mib: tope / BYTES_POR_MIB,
        },
        _ => Cabida::NoSeSabe(mensajes::memoria_sin_calcular(arquitectura)),
    }
}

/// La arquitectura del modelo si, con esta configuración, no hay forma segura de decidir sus capas:
/// `capas_gpu = "auto"`, una arquitectura cuya memoria Programator no calcula y algo repartido a la
/// CPU, que impide a `llama-server` ajustarlas. Hace falta un número en `capas_gpu`. Es la única
/// condición: la usan la carga ([`resolver`]) y la cabida ([`cabida_en_el_equipo`]).
fn pide_un_numero<'a>(config: &MotorConfig, calculo: &'a Calculo) -> Option<&'a str> {
    match &calculo.encaje {
        Encaje::SinCalcularLaMemoria { arquitectura, .. }
            if config.capas_gpu == CapasGpu::Auto
                && !el_motor_puede_ajustar(config, calculo.en_cpu) =>
        {
            Some(arquitectura)
        }
        _ => None,
    }
}

/// Si `llama-server` puede ajustar las capas: su ajuste se cancela en cuanto algo reparte tensores
/// a la CPU (`--n-cpu-moe`, `--n-cpu-ffn` u `--override-tensor`, que ponen
/// `tensor_buft_overrides`;
/// https://github.com/ggml-org/llama.cpp/blob/b13368/common/fit.cpp#L571-L572, igual en b10993,
/// #L484-L485). `en_cpu` son los expertos y las FFN ya resueltos.
fn el_motor_puede_ajustar(config: &MotorConfig, en_cpu: EnCpu) -> bool {
    en_cpu == EnCpu::default() && config.reparto.tensores_en_cpu.is_empty()
}

/// Lo que se deja libre en la tarjeta cuando ajusta las capas `llama-server` (`--fit-target`, en
/// MiB): el margen de Programator más lo que el tope `vram_maxima_mib` deja fuera de la memoria
/// libre, redondeado hacia arriba para no pasarse del tope.
fn margen_del_ajuste(config: &MotorConfig, gpu: &Gpu) -> u64 {
    let fuera_del_tope = config
        .vram_maxima_mib
        .map(|mib| {
            gpu.vram_libre
                .saturating_sub(mib.saturating_mul(BYTES_POR_MIB))
        })
        .unwrap_or(0)
        .div_ceil(BYTES_POR_MIB);
    config.margen_vram_mib.saturating_add(fuera_del_tope)
}

/// Los bytes que deja en la RAM una carga con `capas` en la tarjeta y `en_cpu` en la CPU. `None`
/// si el modelo no se deja leer o le falta algún dato.
pub fn ram_calculada(
    config: &MotorConfig,
    modelo: &Path,
    capas: u32,
    en_cpu: EnCpu,
) -> Option<u64> {
    let informe = gguf::leer_modelo(modelo).ok()?;
    calculo::ram_de_la_carga(config, &informe, capas, en_cpu)
}

/// Los bytes de tarjeta que el cálculo atribuye a una carga ya hecha, con `capas` en la tarjeta y
/// `en_cpu` en la CPU. El banco la compara con lo que ocupó de verdad para medir el margen de esa
/// máquina. `None` si el modelo no se deja leer o le falta algún dato.
pub fn vram_calculada(
    config: &MotorConfig,
    modelo: &Path,
    capas: u32,
    en_cpu: EnCpu,
) -> Option<u64> {
    let informe = gguf::leer_modelo(modelo).ok()?;
    calculo::vram_de_la_carga(config, &informe, capas, en_cpu)
}

/// La tarjeta tal como la ve el reparto: con la memoria libre recortada al tope, si lo hay.
fn con_tope(gpu: &Gpu, tope: Option<u64>) -> Gpu {
    let mut vista = gpu.clone();
    if let Some(tope) = tope {
        vista.vram_libre = vista.vram_libre.min(tope);
    }
    vista
}

/// El `vram_maxima_mib` que limita de verdad: no uno mayor que la tarjeta, que se recorta a ella y
/// ya se avisa al arrancar (en las pruebas manuales: el encaje decía «con el tope de 999999 MiB»). Sin
/// tarjeta medida no se sabe, y se nombra tal cual.
fn tope_que_se_aplica(config: &MotorConfig, gpu: Option<&Gpu>) -> Option<u64> {
    config
        .vram_maxima_mib
        .filter(|mib| gpu.is_none_or(|gpu| mib.saturating_mul(BYTES_POR_MIB) <= gpu.vram_total))
}

fn resolver_auto(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
    tope: Option<u64>,
) -> Result<Resolucion, String> {
    let vista = gpu.map(|g| con_tope(g, tope));
    let tope_que_cuenta = tope_que_se_aplica(config, gpu);
    let calculo = calcular(config, modelo, vista.as_ref());
    if let Some(arquitectura) = pide_un_numero(config, &calculo) {
        return Err(mensajes::necesita_capas_fijas(arquitectura));
    }
    if let (Some(vista), Some(medida)) = (vista.as_ref(), medida) {
        if medida_aplicable(config, medida, calculo.en_cpu, vista.vram_libre) {
            return Ok(Resolucion {
                capas: CapasPedidas::Fijas(medida.capas),
                // El aviso cuenta la libre de verdad, no la recortada al tope: el tope va aparte.
                aviso: aviso_de_medida(medida, gpu.unwrap_or(vista), tope_que_cuenta),
                en_cpu: calculo.en_cpu,
            });
        }
    }
    let mut aviso = aviso_del_calculo(&calculo, vista.as_ref(), &config.reparto);
    if let Some(mib) = tope_que_cuenta {
        aviso = if gpu.is_some() {
            aviso_con_tope(&aviso, mib)
        } else {
            aviso_tope_sin_tarjeta(&aviso, mib)
        };
    }
    let (capas, aviso) = match (&calculo.encaje, gpu) {
        // Con una arquitectura cuya memoria Programator no calcula, las capas las ajusta
        // `llama-server`, que mide la memoria con el propio llama.cpp. El contexto lo fija
        // Programator (`--ctx-size`), y el ajuste no lo toca
        // (https://github.com/ggml-org/llama.cpp/blob/b13368/common/fit.cpp#L542).
        (Encaje::SinCalcularLaMemoria { .. }, Some(gpu)) => {
            let margen_mib = margen_del_ajuste(config, gpu);
            (
                CapasPedidas::AjustaElMotor { margen_mib },
                mensajes::aviso_con_el_ajuste_del_motor(&aviso, margen_mib),
            )
        }
        _ => (
            CapasPedidas::Fijas(capas_para_llama(&calculo.encaje, CAPAS_SI_NO_SE_SABE)),
            aviso,
        ),
    };
    Ok(Resolucion {
        capas,
        aviso,
        en_cpu: calculo.en_cpu,
    })
}

/// El aviso del cálculo, con lo que `"auto"` dejó en la CPU.
fn aviso_del_calculo(calculo: &Calculo, gpu: Option<&Gpu>, reparto: &RepartoDeMemoria) -> String {
    let aviso = redactar_aviso(&calculo.encaje, calculo.coste, gpu);
    con_lo_que_dejo_auto(&aviso, calculo, reparto)
}

/// El aviso con las capas cuyos expertos y cuyas FFN dejó `"auto"` en la CPU.
fn con_lo_que_dejo_auto(aviso: &str, calculo: &Calculo, reparto: &RepartoDeMemoria) -> String {
    let si_es_auto = |capas: CapasEnCpu, n: u32| (capas == CapasEnCpu::Auto).then_some(n);
    aviso_con_en_cpu(
        aviso,
        si_es_auto(reparto.expertos(), calculo.en_cpu.expertos),
        si_es_auto(reparto.ffn_en_cpu, calculo.en_cpu.ffn),
    )
}

/// La configuración con la que se carga un número de capas escrito en `capas_gpu`: `"auto"` solo
/// mueve expertos si esas capas no caben con ellos dentro. Si caben, no hace falta, y la carga no
/// cambia. Con un tope de VRAM, tienen que caber en el tope, que nunca es mayor que la tarjeta.
fn con_los_expertos_de_las_fijadas(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    fijadas: u32,
    tope: Option<u64>,
) -> MotorConfig {
    if config.reparto.expertos() != CapasEnCpu::Auto {
        return config.clone();
    }
    let sin_mover = sin_mover_expertos(config);
    let en_cpu = EnCpu::sin_calcular(&sin_mover.reparto);
    if gpu.is_some_and(|gpu| caben_en_la_tarjeta(&sin_mover, modelo, gpu, fijadas, en_cpu, tope)) {
        sin_mover
    } else {
        config.clone()
    }
}

fn resolver_fijas(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    fijadas: u32,
    tope: Option<u64>,
) -> Resolucion {
    let config = &con_los_expertos_de_las_fijadas(config, modelo, gpu, fijadas, tope);
    if let (Some(gpu), Some(mib)) = (gpu, config.vram_maxima_mib) {
        return resolver_fijas_con_tope(config, modelo, gpu, fijadas, mib);
    }
    // Sin tope, o sin tarjeta con que aplicarlo, un número escrito en el TOML se transcribe tal
    // cual: como mucho se avisa.
    let calculo = calcular(config, modelo, gpu);
    let aviso = aviso_del_calculo(&calculo, gpu, &config.reparto);
    let aviso = aviso_de_las_fijadas(&calculo, &aviso, fijadas);
    Resolucion {
        capas: CapasPedidas::Fijas(fijadas),
        aviso: match config.vram_maxima_mib {
            Some(mib) => aviso_tope_sin_tarjeta(&aviso, mib),
            None => aviso,
        },
        en_cpu: calculo.en_cpu,
    }
}

/// Un número de capas escrito con un tope de tarjeta de `mib` MiB: se respeta si cabe en el tope, y
/// si no, se baja. `config` ya dice si hay que mover expertos
/// ([`con_los_expertos_de_las_fijadas`]).
fn resolver_fijas_con_tope(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    fijadas: u32,
    mib: u64,
) -> Resolucion {
    let tope = mib.saturating_mul(BYTES_POR_MIB);
    // Lo que cabe en el tope se calcula con el tope como memoria: si el número cabe en él pero no
    // en la libre, se respeta, como cualquier número fijo.
    let con_memoria = |config: &MotorConfig, bytes: u64| {
        let mut vista = gpu.clone();
        vista.vram_libre = bytes;
        calcular(config, modelo, Some(&vista))
    };
    let del_tope = con_memoria(config, tope);
    // Un tope mayor que la tarjeta no la agranda: los expertos que mueve "auto" son los que hacen
    // falta para que quepa en ella. Lo demás se respeta tal como se escribió.
    let en_la_tarjeta = con_memoria(config, tope.min(gpu.vram_total)).en_cpu;
    let mueve_expertos =
        config.reparto.expertos() == CapasEnCpu::Auto && en_la_tarjeta.expertos > 0;
    let del_tope_en_cpu = if mueve_expertos {
        en_la_tarjeta
    } else {
        del_tope.en_cpu
    };
    // El aviso cuenta esa misma carga con esa misma memoria, no con la libre.
    let contado = con_memoria(
        &con_lo_decidido(config, del_tope_en_cpu),
        tope.min(gpu.vram_total),
    );
    let aviso = redactar_aviso_en(
        &contado.encaje,
        contado.coste,
        &en_el_tope_de_vram(gpu, mib),
    );
    let aviso = con_lo_que_dejo_auto(&aviso, &contado, &config.reparto);
    // Con tope, lo que va a la CPU se decide contra el tope, igual que las capas: un "auto"
    // calculado con toda la memoria libre podría no caber en él. Con una arquitectura cuya memoria
    // no se calcula, la cota son los pesos: con ellos solos ya no caben más.
    let calculadas = capas_que_caben(&del_tope.encaje);
    let por_los_pesos = capas_que_caben_por_los_pesos(&del_tope.encaje);
    match (calculadas, por_los_pesos) {
        (Some(caben), _) if fijadas > caben => Resolucion {
            capas: CapasPedidas::Fijas(caben),
            aviso: aviso_capas_bajadas(&aviso, mib, fijadas, caben),
            en_cpu: del_tope_en_cpu,
        },
        (_, Some(caben)) if fijadas > caben => Resolucion {
            capas: CapasPedidas::Fijas(caben),
            aviso: aviso_capas_bajadas_por_los_pesos(&aviso, mib, fijadas, caben),
            en_cpu: del_tope_en_cpu,
        },
        _ => Resolucion {
            capas: CapasPedidas::Fijas(fijadas),
            aviso: aviso_de_las_fijadas(&contado, &aviso, fijadas),
            en_cpu: del_tope_en_cpu,
        },
    }
}

/// La configuración con lo que va a la CPU ya decidido, en números.
fn con_lo_decidido(config: &MotorConfig, en_cpu: EnCpu) -> MotorConfig {
    let mut decidido = config.clone();
    decidido.reparto.expertos_en_cpu = Some(CapasEnCpu::Fijas(en_cpu.expertos));
    decidido.reparto.ffn_en_cpu = CapasEnCpu::Fijas(en_cpu.ffn);
    decidido
}

/// El aviso de un número de capas fijado en `capas_gpu`: lo que dice el cálculo y las capas que de
/// verdad se piden (en el banco, con `capas_gpu = 34`: «caben 24…» y se pidieron 34). Si no se
/// pudo calcular, el aviso del cálculo hablaría de las capas de cuando no se sabe, y no son las
/// que se piden.
fn aviso_de_las_fijadas(calculo: &Calculo, aviso: &str, fijadas: u32) -> String {
    match &calculo.encaje {
        Encaje::NoCalculable { motivo } => mensajes::fijadas_sin_calculo(motivo, fijadas),
        _ => mensajes::aviso_con_las_fijadas(aviso, fijadas),
    }
}

/// Si la medida del banco vale aquí: mismo contexto, las mismas conversaciones en paralelo, el mismo
/// reparto (`en_cpu`, ya resuelto) y la misma caché, y lo que ocupó, más el margen, cabe en la
/// memoria de que se dispone. Con otro reparto, lo que ocupó deja de valer.
fn medida_aplicable(
    config: &MotorConfig,
    medida: &MedidaDelBanco,
    en_cpu: EnCpu,
    disponible: u64,
) -> bool {
    let ocupa = medida.vram_ocupada_mib.saturating_mul(BYTES_POR_MIB);
    let margen = config.margen_vram_mib.saturating_mul(BYTES_POR_MIB);
    medida.contexto == config.contexto
        && config.paralelo.max(1) == medida.paralelo.max(1)
        && medida.reparto.es_el_de(&medida.cache_kv, config, en_cpu)
        && ocupa.saturating_add(margen) <= disponible
}

/// Junta las piezas: sin tarjeta no hay nada que calcular; con ella, lee la cabecera y la tabla de
/// tensores del GGUF —la única E/S del encaje— y deja el cálculo a `calcular_con_el_informe`. Un
/// modelo que no se deja leer produce un `NoCalculable` que lo dice.
fn calcular(config: &MotorConfig, modelo: &Path, gpu: Option<&Gpu>) -> Calculo {
    let sin_calcular = |motivo: String| Calculo {
        encaje: Encaje::NoCalculable { motivo },
        coste: None,
        en_cpu: EnCpu::sin_calcular(&config.reparto),
    };
    let Some(gpu) = gpu else {
        return sin_calcular(mensajes::SIN_GPU.to_string());
    };

    match gguf::leer_modelo(modelo) {
        Ok(informe) => calcular_con_el_informe(config, &informe, gpu.vram_libre),
        Err(fallo) => sin_calcular(mensajes::modelo_sin_pesar(&fallo)),
    }
}

#[cfg(test)]
mod apoyo_de_pruebas {
    //! La cabida y la decisión del ciclo con un tope de RAM suelto, para las pruebas que no
    //! reparten expertos.

    use super::*;

    /// La cabida con un tope de RAM, en bytes, o sin ninguno.
    pub(super) fn cabida_en_el_equipo(
        config: &MotorConfig,
        modelo: &Path,
        gpu: &Gpu,
        tope_ram: Option<u64>,
    ) -> Cabida {
        super::cabida_en_el_equipo(
            config,
            modelo,
            gpu,
            RamParaElModelo::solo_con_tope(tope_ram),
        )
        .cabida
    }

    /// La resolución en un equipo con RAM para todo lo que se mande a ella.
    pub(super) fn resolver_con_todo(
        config: &MotorConfig,
        modelo: &Path,
        gpu: Option<&Gpu>,
        medida: Option<&MedidaDelBanco>,
    ) -> Result<Resolucion, String> {
        let de_sobra = RamParaElModelo::solo_con_tope(Some(u64::MAX));
        super::resolver(config, modelo, gpu, medida, de_sobra)
    }

    /// La decisión del ciclo con un tope de RAM, en bytes, o sin ninguno.
    pub(super) fn por_que_no_se_atiende(
        config: &MotorConfig,
        modelo: &Path,
        gpu: Option<&Gpu>,
        tope_ram: Option<u64>,
    ) -> Option<String> {
        super::por_que_no_se_atiende(
            config,
            modelo,
            gpu,
            RamParaElModelo::solo_con_tope(tope_ram),
        )
    }
}

#[cfg(test)]
mod pruebas_resolver {
    use super::apoyo_de_pruebas::{cabida_en_el_equipo, por_que_no_se_atiende, resolver_con_todo};
    use super::*;
    use crate::motor::gguf::tensores::pruebas_apoyo::{
        escribir_temporal, fichero_con_tensores, gguf_de_juguete, ValorPrueba,
    };

    /// `resolver` cuando carga: las pruebas de este módulo esperan una carga, no el rechazo.
    fn resolver(
        config: &MotorConfig,
        modelo: &Path,
        gpu: Option<&Gpu>,
        medida: Option<&MedidaDelBanco>,
    ) -> Resolucion {
        resolver_con_todo(config, modelo, gpu, medida).unwrap()
    }

    /// El GGUF de juguete tiene cuatro capas de 1 MiB, 256 KiB fuera de capa, 512 de embedding,
    /// 8 cabezas y 2 de KV. Con `contexto` bajo, el caché es despreciable y manda el peso.
    fn config(capas_gpu: CapasGpu, contexto: u32) -> MotorConfig {
        MotorConfig {
            binario: None,
            modelo: None,
            puerto: 8080,
            contexto,
            capas_gpu,
            cache_kv: "q8_0".to_string(),
            paralelo: 1,
            empezar_en_frio: true,
            margen_vram_mib: 0,
            umbral_aviso_contexto: 70,
            bytes_por_token: 4,
            tope_novedades_porcentaje:
                crate::config::ventana::TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE,
            reserva_para_la_respuesta:
                crate::config::ventana::RESERVA_PARA_LA_RESPUESTA_POR_DEFECTO,
            tiempo_lectura_segundos: crate::config::tiempo_lectura_motor_segundos_por_defecto(),
            tiempo_escritura_segundos: crate::config::tiempo_escritura_motor_segundos_por_defecto(),
            tiempo_total_respuesta_segundos:
                crate::config::tiempo_total_respuesta_segundos_por_defecto(),
            soltar_modelo: crate::config::SoltarModelo::Auto,
            vram_maxima_mib: None,
            ram_maxima_mib: None,
            reserva_ram_mib: crate::config::RESERVA_RAM_POR_DEFECTO_MIB,
            espera_de_carga_segundos: crate::config::ESPERA_DE_CARGA_POR_DEFECTO_SEGUNDOS,
            atencion_rapida: crate::config::AtencionRapida::default(),
            clave: crate::config::ClaveConfigurada::Auto,
            reparto: Default::default(),
        }
    }

    fn gpu(vram: u64) -> Gpu {
        Gpu {
            nombre: "inventada".to_string(),
            vram_total: vram,
            vram_libre: vram,
        }
    }

    /// Cuatro capas, cada una con 64 KiB de atención y 1 MiB de FFN llamada `blk.<i>.<ffn>.weight`,
    /// y 64 KiB fuera de capa. Con contexto 512 y caché q8_0, cada capa reserva además 136 KiB de
    /// caché: el modelo entero pide 5 079 040 bytes.
    fn gguf_con_ffn(ffn: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        use crate::motor::gguf::tensores::pruebas_apoyo::TensorPrueba;
        let f32_de = |bytes: u64| vec![bytes / 4];
        let mut tensores: Vec<TensorPrueba> = (0..4)
            .flat_map(|capa| {
                [
                    TensorPrueba {
                        nombre: format!("blk.{capa}.attn_q.weight"),
                        dimensiones: f32_de(64 * 1024),
                        tipo: 0,
                    },
                    TensorPrueba {
                        nombre: format!("blk.{capa}.{ffn}.weight"),
                        dimensiones: f32_de(1024 * 1024),
                        tipo: 0,
                    },
                ]
            })
            .collect();
        tensores.push(TensorPrueba {
            nombre: "token_embd.weight".to_string(),
            dimensiones: f32_de(64 * 1024),
            tipo: 0,
        });
        let pares = vec![
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("llama.block_count", ValorPrueba::U32(4)),
            ("llama.embedding_length", ValorPrueba::U32(512)),
            ("llama.attention.head_count", ValorPrueba::U32(8)),
            ("llama.attention.head_count_kv", ValorPrueba::U32(2)),
            ("llama.context_length", ValorPrueba::U32(32_768)),
        ];
        escribir_temporal(&fichero_con_tensores(&pares, &tensores, 32))
    }

    fn con_reparto(reparto: RepartoDeMemoria) -> MotorConfig {
        let mut config = config(CapasGpu::Auto, 512);
        config.reparto = reparto;
        config
    }

    #[test]
    fn auto_en_expertos_deja_en_la_cpu_las_capas_justas_para_que_quepa_entero() {
        // Hay que liberar 2 079 040 bytes de los 5 079 040: dos capas de expertos de 1 MiB.
        let (_dir, ruta) = gguf_con_ffn("ffn_up_exps");
        let config = con_reparto(RepartoDeMemoria {
            expertos_en_cpu: Some(CapasEnCpu::Auto),
            ..Default::default()
        });

        let resolucion = resolver(&config, &ruta, Some(&gpu(3_000_000)), None);

        assert_eq!(
            resolucion.en_cpu,
            EnCpu {
                expertos: 2,
                ffn: 0
            }
        );
        assert_eq!(resolucion.capas, 5, "cabe entero, capa de salida incluida");
        assert!(
            resolucion
                .aviso
                .contains("los expertos de las 2 primeras capas"),
            "{}",
            resolucion.aviso
        );
    }

    #[test]
    fn auto_en_ffn_hace_lo_mismo_con_un_modelo_denso() {
        // Con un modelo denso: auto en los expertos no encuentra nada que mover.
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let config = con_reparto(RepartoDeMemoria {
            expertos_en_cpu: Some(CapasEnCpu::Auto),
            ffn_en_cpu: CapasEnCpu::Auto,
            ..Default::default()
        });

        let resolucion = resolver(&config, &ruta, Some(&gpu(3_000_000)), None);

        assert_eq!(
            resolucion.en_cpu,
            EnCpu {
                expertos: 0,
                ffn: 2
            }
        );
        assert_eq!(resolucion.capas, 5);
    }

    #[test]
    fn sin_reparto_el_mismo_modelo_pierde_capas() {
        let (_dir, ruta) = gguf_con_ffn("ffn_up");

        let resolucion = resolver(
            &con_reparto(Default::default()),
            &ruta,
            Some(&gpu(3_000_000)),
            None,
        );

        assert_eq!(resolucion.en_cpu, EnCpu::default());
        assert!(
            resolucion.capas.numero().is_some_and(|capas| capas < 4),
            "{resolucion:?}"
        );
    }

    #[test]
    fn la_cache_en_cpu_deja_sitio_para_mas_ffn_en_la_tarjeta() {
        // Con 3 600 000 bytes: con la caché en la tarjeta hacen falta dos capas de FFN fuera; sin
        // ella, basta una.
        let (_dir, ruta) = gguf_con_ffn("ffn_down");
        let en_la_tarjeta = con_reparto(RepartoDeMemoria {
            ffn_en_cpu: CapasEnCpu::Auto,
            ..Default::default()
        });
        let en_cpu = con_reparto(RepartoDeMemoria {
            ffn_en_cpu: CapasEnCpu::Auto,
            cache_en_cpu: true,
            ..Default::default()
        });
        let tarjeta = gpu(3_600_000);

        assert_eq!(
            resolver(&en_la_tarjeta, &ruta, Some(&tarjeta), None)
                .en_cpu
                .ffn,
            2
        );
        assert_eq!(resolver(&en_cpu, &ruta, Some(&tarjeta), None).en_cpu.ffn, 1);
    }

    #[test]
    fn la_cache_de_claves_y_la_de_valores_cuentan_cada_una_con_su_tipo() {
        // Con f16 en las claves (64 bytes cada 32 valores frente a los 34 de q8_0), la caché crece
        // y en la misma tarjeta hay que sacar más FFN: tres capas con q8_0, las cuatro con f16.
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let mut q8 = con_reparto(RepartoDeMemoria {
            ffn_en_cpu: CapasEnCpu::Auto,
            ..Default::default()
        });
        q8.contexto = 4096;
        let mut f16_en_claves = q8.clone();
        f16_en_claves.reparto.cache_k = Some("f16".into());
        let mut f16_en_valores = q8.clone();
        f16_en_valores.reparto.cache_v = Some("f16".into());
        let tarjeta = gpu(6_000_000);
        let ffn = |config: &MotorConfig| resolver(config, &ruta, Some(&tarjeta), None).en_cpu.ffn;

        assert_eq!(ffn(&q8), 3);
        assert_eq!(ffn(&f16_en_claves), 4);
        assert_eq!(
            ffn(&f16_en_valores),
            4,
            "los valores cuentan con su propio tipo"
        );
    }

    #[test]
    fn con_capas_fijas_y_tope_lo_que_va_a_la_cpu_se_decide_contra_el_tope() {
        // Con 100 MB libres cabría todo sin mover nada; el tope de 3 MiB (3 145 728 bytes) obliga
        // a sacar dos capas de FFN, como en `auto_en_ffn_hace_lo_mismo_con_un_modelo_denso`.
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let mut config = con_reparto(RepartoDeMemoria {
            ffn_en_cpu: CapasEnCpu::Auto,
            ..Default::default()
        });
        config.capas_gpu = CapasGpu::Fijas(99);
        config.vram_maxima_mib = Some(3);

        let resolucion = resolver(&config, &ruta, Some(&gpu(100_000_000)), None);

        assert_eq!(resolucion.en_cpu.ffn, 2, "{resolucion:?}");
        assert_eq!(
            resolucion.capas, 99,
            "con todo cabiendo en el tope, el número se respeta"
        );
    }

    #[test]
    fn la_vram_calculada_de_una_carga_cuenta_lo_que_va_a_la_tarjeta() {
        // Las cifras de `gguf_con_ffn`: 1 114 112 de pesos y 139 264 de caché por capa, y 65 536
        // de `token_embd`, que se queda en el equipo y, como no hay `output.weight`, sube copiado
        // como salida. Con `--n-gpu-layers n` suben las n - 1 últimas capas y la salida.
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let config = con_reparto(Default::default());
        let nada = EnCpu::default();
        let dos_ffn = EnCpu {
            expertos: 0,
            ffn: 2,
        };
        let calculada =
            |config: &MotorConfig, capas, en_cpu| vram_calculada(config, &ruta, capas, en_cpu);

        assert_eq!(
            calculada(&config, 5, nada),
            Some(5_079_040),
            "entero, con la salida"
        );
        assert_eq!(
            calculada(&config, 4, nada),
            Some(3 * 1_253_376 + 65_536),
            "tres capas y la salida"
        );
        assert_eq!(
            calculada(&config, 1, nada),
            Some(65_536),
            "solo la salida, sin ninguna capa"
        );
        assert_eq!(calculada(&config, 0, nada), Some(0));
        assert_eq!(calculada(&config, 5, dos_ffn), Some(2_981_888));
        let mut sin_cache = config.clone();
        sin_cache.reparto.cache_en_cpu = true;
        assert_eq!(calculada(&sin_cache, 5, nada), Some(4_521_984));
        assert_eq!(
            vram_calculada(&config, Path::new("no-existe.gguf"), 5, nada),
            None
        );
    }

    #[test]
    fn el_aviso_solo_cuenta_lo_que_decidio_auto() {
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let fijas = con_reparto(RepartoDeMemoria {
            ffn_en_cpu: CapasEnCpu::Fijas(2),
            ..Default::default()
        });

        let resolucion = resolver(&fijas, &ruta, Some(&gpu(3_000_000)), None);

        assert_eq!(resolucion.en_cpu.ffn, 2);
        assert!(
            !resolucion.aviso.contains("primeras capas"),
            "un número escrito en el TOML ya lo sabe quien lo escribió: {}",
            resolucion.aviso
        );
    }

    #[test]
    fn sin_tarjeta_auto_no_manda_nada_a_la_cpu_y_un_numero_fijo_se_respeta() {
        let (_dir, ruta) = gguf_con_ffn("ffn_up");
        let config = con_reparto(RepartoDeMemoria {
            expertos_en_cpu: Some(CapasEnCpu::Auto),
            ffn_en_cpu: CapasEnCpu::Fijas(3),
            ..Default::default()
        });

        let resolucion = resolver(&config, &ruta, None, None);

        assert_eq!(
            resolucion.en_cpu,
            EnCpu {
                expertos: 0,
                ffn: 3
            }
        );
    }

    /// `vram_maxima_mib = 0` deja todo en la CPU, como en la 1.2.0.
    #[test]
    fn a6_con_tope_de_vram_cero_nada_va_a_la_tarjeta() {
        let (_dir, ruta) = gguf_de_juguete();
        let mut config = config(CapasGpu::Auto, 512);
        config.vram_maxima_mib = Some(0);
        let tarjeta = gpu(100 * BYTES_POR_MIB);
        assert_eq!(
            encaje_en_tarjeta(&config, &ruta, &tarjeta),
            Encaje::NadaEnGpu
        );
        assert_eq!(resolver(&config, &ruta, Some(&tarjeta), None).capas, 0);
    }

    /// Con 2,75 MiB caben dos capas del modelo de juguete (1 MiB de pesos y unos 136 KiB de caché
    /// cada una) y la salida, que es la copia de los 256 KiB de `token_embd`. En la RAM quedan las
    /// otras dos, los 256 KiB de fuera de capa y su caché: algo más de 2,5 MiB.
    #[test]
    fn a4_a5_con_tope_de_ram_cabe_lo_que_deja_en_la_ram_dentro_del_tope() {
        let (_dir, ruta) = gguf_de_juguete();
        let config = config(CapasGpu::Auto, 512);
        let tarjeta = gpu(11 * 256 * 1024);
        let mib = BYTES_POR_MIB;

        assert_eq!(
            cabida_en_el_equipo(&config, &ruta, &tarjeta, None),
            Cabida::Insuficiente {
                en_tarjeta: 2,
                total: 4
            },
            "sin tope, la regla de los tres cuartos de la 1.2.0"
        );
        assert!(matches!(
            cabida_en_el_equipo(&config, &ruta, &tarjeta, Some(0)),
            Cabida::NoCabeEnLaRam { tope_mib: 0, .. }
        ));
        assert!(matches!(
            cabida_en_el_equipo(&config, &ruta, &tarjeta, Some(2 * mib)),
            Cabida::NoCabeEnLaRam { tope_mib: 2, .. }
        ));
        assert_eq!(
            cabida_en_el_equipo(&config, &ruta, &tarjeta, Some(3 * mib)),
            Cabida::ConLaRam {
                en_tarjeta: 2,
                en_ram_mib: 2
            }
        );
        assert_eq!(
            cabida_en_el_equipo(&config, &ruta, &gpu(100 * mib), Some(mib)),
            Cabida::Entero,
            "el que cabe entero en la tarjeta solo deja en la RAM la entrada, 256 KiB"
        );
        assert!(
            matches!(
                cabida_en_el_equipo(&config, &ruta, &gpu(100 * mib), Some(0)),
                Cabida::NoCabeEnLaRam { tope_mib: 0, .. }
            ),
            "la entrada no sube nunca a la tarjeta: con tope 0 no cabe ni entero"
        );
    }

    #[test]
    fn la_ram_de_la_carga_cuenta_los_pesos_fuera_y_la_cache_de_sus_capas() {
        let (_dir, ruta) = gguf_de_juguete();
        let config = config(CapasGpu::Auto, 512);
        let fuera = 256 * 1024;
        let capa = BYTES_POR_MIB;
        let en_ram = |capas| ram_calculada(&config, &ruta, capas, EnCpu::default()).unwrap();
        let cache = (en_ram(0) - 4 * capa - fuera) / 4;
        assert!(cache > 0, "la caché de una capa");
        assert_eq!(
            en_ram(5),
            fuera,
            "entero en la tarjeta: en la RAM solo la entrada, que llama.cpp nunca sube"
        );
        assert_eq!(
            en_ram(3),
            2 * capa + fuera + 2 * cache,
            "con 3 suben dos capas y la salida"
        );
        let mut cache_fuera = config.clone();
        cache_fuera.reparto.cache_en_cpu = true;
        assert_eq!(
            ram_calculada(&cache_fuera, &ruta, 5, EnCpu::default()),
            Some(fuera + 4 * cache)
        );
    }

    #[test]
    fn la_medida_del_banco_no_vale_con_algo_en_la_cpu() {
        let (_dir, ruta) = gguf_de_juguete();
        let medida = MedidaDelBanco {
            capas: 2,
            vram_ocupada_mib: 1,
            contexto: 512,
            cache_kv: "q8_0".into(),
            paralelo: 1,
            reparto: RepartoMedido::default(),
        };
        let tarjeta = gpu(100_000_000);
        let sin_reparto = con_reparto(Default::default());
        assert_eq!(
            resolver(&sin_reparto, &ruta, Some(&tarjeta), Some(&medida)).capas,
            2,
            "sin reparto, la medida manda"
        );
        for reparto in [
            RepartoDeMemoria {
                cache_en_cpu: true,
                ..Default::default()
            },
            RepartoDeMemoria {
                ffn_en_cpu: CapasEnCpu::Fijas(1),
                ..Default::default()
            },
            RepartoDeMemoria {
                tensores_en_cpu: vec!["output".into()],
                ..Default::default()
            },
            RepartoDeMemoria {
                cache_v: Some("f16".into()),
                ..Default::default()
            },
        ] {
            let config = con_reparto(reparto.clone());
            assert_ne!(
                resolver(&config, &ruta, Some(&tarjeta), Some(&medida)).capas,
                2,
                "con {reparto:?} la medida no vale"
            );
        }
    }

    #[test]
    fn mas_conversaciones_en_paralelo_se_reparten_la_misma_cache() {
        // `llama-server` reparte el contexto entre las secuencias de `--parallel`: cada una tiene
        // `contexto / paralelo` celdas, y la caché entera es la del contexto, no la del contexto
        // por cada conversación. Contarla una vez por conversación pedía cuatro veces la memoria
        // con cuatro, y dejaba en la CPU capas que cabían.
        // El modelo de juguete son cuatro capas de 1 MiB. Con contexto 2048 y caché q8_0, cada
        // capa carga además unos 0,53 MiB de caché, haya una conversación o cuatro.
        let (_dir, ruta) = gguf_de_juguete();
        let tarjeta = gpu(5_000_000);

        let mut una = config(CapasGpu::Auto, 2048);
        una.paralelo = 1;
        let mut cuatro = config(CapasGpu::Auto, 2048);
        cuatro.paralelo = 4;

        let con_una = resolver(&una, &ruta, Some(&tarjeta), None)
            .capas
            .numero()
            .unwrap();
        let con_cuatro = resolver(&cuatro, &ruta, Some(&tarjeta), None)
            .capas
            .numero()
            .unwrap();

        assert!(con_una > 0, "con 5 MB tiene que subir algo: {con_una}");
        assert_eq!(
            con_cuatro, con_una,
            "cuatro secuencias se reparten la misma caché: con paralelo=1 salieron {con_una} y \
             con paralelo=4, {con_cuatro}"
        );
    }

    #[test]
    fn un_numero_configurado_se_respeta_aunque_el_calculo_diga_que_no_cabe() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(
            &config(CapasGpu::Fijas(99), 512),
            &ruta,
            Some(&gpu(1_000)),
            None,
        );

        assert_eq!(resolucion.capas, 99, "lo escrito en el TOML manda");
        assert!(
            !resolucion.aviso.is_empty(),
            "pero el aviso tiene que contar que con eso no cabe"
        );
    }

    #[test]
    fn sin_gpu_medible_auto_cae_al_99_de_siempre_diciendo_por_que() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(&config(CapasGpu::Auto, 512), &ruta, None, None);

        assert_eq!(resolucion.capas, 99);
        assert!(
            resolucion.aviso.to_lowercase().contains("gpu"),
            "tiene que decir que el dato que faltó es la GPU: {}",
            resolucion.aviso
        );
    }

    #[test]
    fn con_un_modelo_ilegible_auto_cae_al_99_sin_tumbar_el_arranque() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("no-existe.gguf");

        let resolucion = resolver(
            &config(CapasGpu::Auto, 512),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );

        assert_eq!(resolucion.capas, 99);
        assert!(!resolucion.aviso.is_empty());
    }

    #[test]
    fn con_vram_de_sobra_auto_sube_el_modelo_entero_y_la_salida() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(
            &config(CapasGpu::Auto, 512),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );

        assert_eq!(resolucion.capas, 5, "cuatro capas más la salida");
        assert!(
            resolucion.aviso.contains("piden") && resolucion.aviso.contains("GiB"),
            "el aviso de «cabe entero» tiene que decir cuánto pide el modelo, no solo cuánto \
             hay libre: {}",
            resolucion.aviso
        );
    }

    /// La decisión del ciclo antes de cargar: el fichero que falta, la cabida de la tarjeta entera
    /// con la regla de los tres cuartos o con el tope de RAM, y en la duda se intenta.
    #[test]
    fn el_ciclo_no_atiende_lo_que_falta_o_no_cabe_y_en_la_duda_si() {
        let (dir, ruta) = gguf_de_juguete();
        let config = config(CapasGpu::Auto, 512);
        // Ocupada ahora: la decisión cuenta con la tarjeta entera, no con la memoria libre.
        let tarjeta = Gpu {
            vram_libre: 0,
            ..gpu(11 * 256 * 1024)
        };
        let motivo = por_que_no_se_atiende(&config, &ruta, Some(&tarjeta), None).unwrap();
        assert!(motivo.contains("2 de sus 4 capas"), "{motivo}");
        assert_eq!(
            por_que_no_se_atiende(&config, &ruta, Some(&tarjeta), Some(3 * BYTES_POR_MIB)),
            None
        );
        assert_eq!(por_que_no_se_atiende(&config, &ruta, None, None), None);
        let falta = dir.path().join("no-esta.gguf");
        let motivo = por_que_no_se_atiende(&config, &falta, Some(&tarjeta), None).unwrap();
        assert!(motivo.contains("falta el fichero"), "{motivo}");
        let incompleto = dir.path().join("p-00001-of-00002.gguf");
        std::fs::copy(&ruta, &incompleto).unwrap();
        let motivo = por_que_no_se_atiende(&config, &incompleto, None, None).unwrap();
        assert!(motivo.contains("falta la parte 2 de 2"), "{motivo}");
    }

    /// Visto en el banco con `capas_gpu = 34`: la línea decía «caben 24…» y se pidieron 34. Con
    /// un número fijo, el aviso dice las capas que de verdad se piden y que las fija la
    /// configuración.
    #[test]
    fn con_capas_fijas_el_aviso_dice_las_que_se_piden() {
        let (_dir, ruta) = gguf_de_juguete();
        let tarjeta = gpu(11 * 256 * 1024);
        let resolucion = resolver(
            &config(CapasGpu::Fijas(3), 512),
            &ruta,
            Some(&tarjeta),
            None,
        );
        assert_eq!(resolucion.capas, 3);
        assert!(
            resolucion.aviso.contains("caben 2 de 4"),
            "{}",
            resolucion.aviso
        );
        assert!(
            resolucion
                .aviso
                .contains("se piden 3 capas, las que fija capas_gpu"),
            "{}",
            resolucion.aviso
        );

        // Con un tope en el que caben, también.
        let mut con_tope = config(CapasGpu::Fijas(3), 512);
        con_tope.vram_maxima_mib = Some(100);
        let resolucion = resolver(&con_tope, &ruta, Some(&gpu(100 * BYTES_POR_MIB)), None);
        assert_eq!(resolucion.capas, 3);
        assert!(
            resolucion
                .aviso
                .contains("se piden 3 capas, las que fija capas_gpu"),
            "{}",
            resolucion.aviso
        );

        // Sin cálculo, no habla de las 99 capas de cuando no se sabe: se piden las fijadas.
        let mut sin_calculo = config(CapasGpu::Fijas(11), 512);
        sin_calculo.cache_kv = "q3_k".to_string();
        let resolucion = resolver(&sin_calculo, &ruta, Some(&tarjeta), None);
        assert_eq!(resolucion.capas, 11);
        assert!(!resolucion.aviso.contains("99"), "{}", resolucion.aviso);
        assert!(
            resolucion
                .aviso
                .contains("se piden 11 capas, las que fija capas_gpu"),
            "{}",
            resolucion.aviso
        );
    }

    #[test]
    fn el_encaje_en_la_tarjeta_mira_la_memoria_total_y_el_tope_no_la_libre() {
        let (_dir, ruta) = gguf_de_juguete();
        let ocupada = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 16 << 30,
            vram_libre: 100,
        };

        assert_eq!(
            encaje_en_tarjeta(&config(CapasGpu::Auto, 512), &ruta, &ocupada),
            Encaje::Completo { total: 4 },
            "con la tarjeta llena ahora, el modelo cabe igual en ella"
        );

        // Con un tope de 3 MiB solo caben dos capas de 1 MiB y la salida de 256 KiB, aunque la
        // tarjeta tenga 16 GiB.
        let mut con_tope = config(CapasGpu::Auto, 0);
        con_tope.vram_maxima_mib = Some(3);
        con_tope.margen_vram_mib = 0;
        assert_eq!(
            encaje_en_tarjeta(&con_tope, &ruta, &ocupada),
            Encaje::Parcial {
                en_gpu: 2,
                total: 4
            }
        );
    }

    #[test]
    fn ni_la_primera_capa_cabe_y_el_aviso_dice_cuanto_pedia() {
        let (_dir, ruta) = gguf_de_juguete();
        // El GGUF de juguete tiene capas de 1 MiB; con 100 bytes libres no cabe ni una.
        let resolucion = resolver(&config(CapasGpu::Auto, 512), &ruta, Some(&gpu(100)), None);

        assert_eq!(resolucion.capas, 0);
        assert!(
            resolucion.aviso.contains("pide") && resolucion.aviso.contains("GiB"),
            "el aviso de «no cabe ninguna» tiene que decir cuánto pedía la capa que no cupo: {}",
            resolucion.aviso
        );
    }

    #[test]
    fn el_aviso_del_reparto_parcial_dice_cuantas_capas_van_a_cada_sitio() {
        let (_dir, ruta) = gguf_de_juguete();
        // Dos capas de 1 MiB, con su caché y la salida de 256 KiB, caben en 2,75 MiB; las cuatro,
        // no. Con dos capas y la salida, `--n-gpu-layers` es 3.
        let vram = 11 * 256 * 1024;

        let resolucion = resolver(&config(CapasGpu::Auto, 512), &ruta, Some(&gpu(vram)), None);

        assert_eq!(resolucion.capas, 3);
        assert!(
            resolucion.aviso.contains("de 4"),
            "el aviso tiene que decir cuántas de cuántas: {}",
            resolucion.aviso
        );
        assert!(
            resolucion.aviso.contains("piden") && resolucion.aviso.contains("GiB"),
            "el aviso de un reparto parcial tiene que decir cuánto pedían esas dos capas: {}",
            resolucion.aviso
        );
    }

    /// La configuración de juguete con un tope de VRAM.
    fn con_tope(capas: CapasGpu, tope_mib: u64) -> MotorConfig {
        let mut configuracion = config(capas, 512);
        configuracion.vram_maxima_mib = Some(tope_mib);
        configuracion
    }

    /// Lo que midió el banco con el modelo de juguete y la configuración de juguete.
    fn medida(capas: u32, vram_ocupada_mib: u64) -> MedidaDelBanco {
        MedidaDelBanco {
            capas,
            vram_ocupada_mib,
            contexto: 512,
            cache_kv: "q8_0".to_string(),
            paralelo: 1,
            reparto: RepartoMedido::default(),
        }
    }

    #[test]
    fn auto_no_pasa_del_tope_aunque_sobre_memoria() {
        let (_dir, ruta) = gguf_de_juguete();
        // Con 3 MiB caben dos capas de 1 MiB con su caché y la salida, que en llama.cpp es
        // `--n-gpu-layers 3`; la tarjeta tiene 16 GiB libres.
        let resolucion = resolver(
            &con_tope(CapasGpu::Auto, 3),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );

        assert_eq!(resolucion.capas, 3);
        assert!(
            resolucion.aviso.contains("tope de 3 MiB"),
            "{}",
            resolucion.aviso
        );
    }

    /// Visto en las pruebas manuales: un tope mayor que la tarjeta se recorta a ella, así que el encaje no
    /// lo nombra como si limitara. Uno igual a la tarjeta, sí.
    #[test]
    fn un_tope_mayor_que_la_tarjeta_no_sale_en_el_encaje() {
        let (_dir, ruta) = gguf_de_juguete();
        let tarjeta = gpu(16 << 20);

        let mayor = resolver(
            &con_tope(CapasGpu::Auto, 999_999),
            &ruta,
            Some(&tarjeta),
            None,
        );
        assert!(!mayor.aviso.contains("tope"), "{}", mayor.aviso);

        let igual = resolver(&con_tope(CapasGpu::Auto, 16), &ruta, Some(&tarjeta), None);
        assert!(igual.aviso.contains("tope de 16 MiB"), "{}", igual.aviso);
    }

    #[test]
    fn con_medida_y_tope_el_aviso_cuenta_la_libre_de_verdad_y_el_tope_aparte() {
        let (_dir, ruta) = gguf_de_juguete();
        let mut configuracion = config(CapasGpu::Auto, 512);
        configuracion.vram_maxima_mib = Some(1000);

        let resolucion = resolver(
            &configuracion,
            &ruta,
            Some(&gpu(16 << 30)),
            Some(&medida(3, 100)),
        );

        assert_eq!(resolucion.capas, 3);
        assert!(
            resolucion
                .aviso
                .contains("16,0 GiB libres, con el tope de 1000 MiB"),
            "{}",
            resolucion.aviso
        );
    }

    #[test]
    fn un_tope_mayor_que_la_libre_no_cambia_nada() {
        let (_dir, ruta) = gguf_de_juguete();
        let vram = 11 * 256 * 1024;

        let resolucion = resolver(
            &con_tope(CapasGpu::Auto, 1000),
            &ruta,
            Some(&gpu(vram)),
            None,
        );

        assert_eq!(resolucion.capas, 3, "manda la libre, que es menor");
    }

    #[test]
    fn auto_usa_lo_medido_por_el_banco_si_vale_y_cabe() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(
            &config(CapasGpu::Auto, 512),
            &ruta,
            Some(&gpu(16 << 30)),
            Some(&medida(3, 100)),
        );

        assert_eq!(
            resolucion.capas, 3,
            "las capas medidas, no las calculadas (5)"
        );
        assert!(
            resolucion.aviso.contains("midió el banco"),
            "{}",
            resolucion.aviso
        );
    }

    #[test]
    fn lo_medido_que_no_cabe_en_el_tope_no_se_usa() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(
            &con_tope(CapasGpu::Auto, 50),
            &ruta,
            Some(&gpu(16 << 30)),
            Some(&medida(3, 100)),
        );

        assert_eq!(
            resolucion.capas, 5,
            "se calcula: las capas caben enteras en 50 MiB"
        );
    }

    #[test]
    fn lo_medido_con_otro_contexto_otra_cache_o_mas_conversaciones_no_se_usa() {
        let (_dir, ruta) = gguf_de_juguete();
        let tarjeta = gpu(16 << 30);

        let mut otro_contexto = medida(3, 100);
        otro_contexto.contexto = 1024;
        let mut otra_cache = medida(3, 100);
        otra_cache.cache_kv = "f16".to_string();
        for medida in [otro_contexto, otra_cache] {
            let resolucion = resolver(
                &config(CapasGpu::Auto, 512),
                &ruta,
                Some(&tarjeta),
                Some(&medida),
            );
            assert_eq!(resolucion.capas, 5, "{medida:?}");
        }

        let mut dos = config(CapasGpu::Auto, 512);
        dos.paralelo = 2;
        let resolucion = resolver(&dos, &ruta, Some(&tarjeta), Some(&medida(3, 100)));
        assert_ne!(
            resolucion.capas, 3,
            "la medida es de una sola conversación y aquí hay dos"
        );
    }

    /// La medida se compara con el `paralelo` configurado, no con un 1 incrustado: con
    /// `paralelo = 2` vale si el banco midió también con dos.
    #[test]
    fn una_medida_con_las_mismas_conversaciones_en_paralelo_vale() {
        let (_dir, ruta) = gguf_de_juguete();
        let tarjeta = gpu(16 << 30);
        let mut dos = config(CapasGpu::Auto, 512);
        dos.paralelo = 2;
        let medida_con_dos = MedidaDelBanco {
            paralelo: 2,
            ..medida(3, 100)
        };

        let resolucion = resolver(&dos, &ruta, Some(&tarjeta), Some(&medida_con_dos));

        assert_eq!(resolucion.capas, 3, "{}", resolucion.aviso);
    }

    #[test]
    fn un_numero_fijo_que_no_cabe_en_el_tope_se_baja_y_se_avisa() {
        let (_dir, ruta) = gguf_de_juguete();

        let resolucion = resolver(
            &con_tope(CapasGpu::Fijas(4), 3),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );

        assert_eq!(resolucion.capas, 3, "dos capas y la salida");
        assert!(
            resolucion.aviso.contains("no caben en el tope"),
            "{}",
            resolucion.aviso
        );
    }

    #[test]
    fn un_numero_fijo_que_cabe_en_el_tope_se_respeta_aunque_no_quepa_en_la_libre() {
        let (_dir, ruta) = gguf_de_juguete();

        let dentro = resolver(
            &con_tope(CapasGpu::Fijas(2), 3),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );
        assert_eq!(dentro.capas, 2);

        let sin_libre = resolver(
            &con_tope(CapasGpu::Fijas(4), 100),
            &ruta,
            Some(&gpu(1024)),
            None,
        );
        assert_eq!(
            sin_libre.capas, 4,
            "el tope no se pasa; la libre la decide quien fija"
        );

        let todas = resolver(
            &con_tope(CapasGpu::Fijas(99), 100),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );
        assert_eq!(todas.capas, 99, "si cabe entero en el tope no se toca");
    }

    #[test]
    fn sin_tarjeta_medible_el_tope_no_se_aplica_y_se_dice() {
        let (_dir, ruta) = gguf_de_juguete();

        let fijas = resolver(&con_tope(CapasGpu::Fijas(4), 3), &ruta, None, None);
        assert_eq!(fijas.capas, 4);
        assert!(
            fijas.aviso.contains("no se ha podido aplicar"),
            "{}",
            fijas.aviso
        );

        let auto = resolver(&con_tope(CapasGpu::Auto, 3), &ruta, None, None);
        assert_eq!(auto.capas, 99);
        assert!(
            auto.aviso.contains("no se ha podido aplicar"),
            "{}",
            auto.aviso
        );
    }

    #[test]
    fn un_tipo_de_cache_que_llama_server_no_admite_no_es_calculable_y_lo_nombra() {
        let (_dir, ruta) = gguf_de_juguete();
        let mut configuracion = config(CapasGpu::Fijas(11), 512);
        // «q3_k» existe en ggml pero no está entre los tipos que `llama-server` admite para
        // `--cache-type-k`/`--cache-type-v` (ver `tipo_de_cache`): es el mismo caso que ya cubre
        // `un_tipo_de_cache_inventado_no_se_acepta` en `cache`, aquí visto desde `resolver`.
        configuracion.cache_kv = "q3_k".to_string();

        let resolucion = resolver(&configuracion, &ruta, Some(&gpu(16 << 30)), None);

        assert_eq!(
            resolucion.capas, 11,
            "sin cálculo se respeta lo configurado"
        );
        assert!(
            resolucion.aviso.contains("q3_k"),
            "el aviso tiene que nombrar el tipo de caché que rechazó: {}",
            resolucion.aviso
        );
        assert!(
            !resolucion.aviso.to_lowercase().contains("gpu dedicada"),
            "no puede confundirse con el motivo de falta de GPU, que es otra rama: {}",
            resolucion.aviso
        );
    }

    #[test]
    fn cero_cabezas_de_atencion_no_es_calculable_y_no_entra_en_panico() {
        // La guarda de `calculo` está antes de `embedding / cabezas`: sin ella, esta cabecera
        // dividiría por cero. Copia los pares del GGUF de juguete cambiando solo
        // `attention.head_count` a 0; sin tensores, porque la guarda actúa antes de pesar nada.
        let pares = vec![
            ("general.architecture", ValorPrueba::Cadena("llama".into())),
            ("llama.block_count", ValorPrueba::U32(4)),
            ("llama.embedding_length", ValorPrueba::U32(512)),
            ("llama.attention.head_count", ValorPrueba::U32(0)),
            ("llama.attention.head_count_kv", ValorPrueba::U32(2)),
            ("llama.context_length", ValorPrueba::U32(32_768)),
        ];
        let (_dir, ruta) = escribir_temporal(&fichero_con_tensores(&pares, &[], 32));

        let resolucion = resolver(
            &config(CapasGpu::Fijas(7), 512),
            &ruta,
            Some(&gpu(16 << 30)),
            None,
        );

        assert_eq!(resolucion.capas, 7, "sin cálculo se respeta lo configurado");
        assert!(
            resolucion.aviso.contains("cero cabezas"),
            "el aviso tiene que decir que las cabezas de atención no valen: {}",
            resolucion.aviso
        );
        assert!(
            !resolucion.aviso.to_lowercase().contains("gpu dedicada"),
            "no puede confundirse con el motivo de falta de GPU, que es otra rama: {}",
            resolucion.aviso
        );
    }
}

#[cfg(test)]
mod pruebas_sin_calcular {
    //! Pruebas del encaje de las arquitecturas cuya memoria Programator no calcula: lo que caben
    //! por los pesos, las capas que ajusta `llama-server`, el reparto que se lo impide y la cota de
    //! la RAM.

    use super::apoyo_de_pruebas::{cabida_en_el_equipo, por_que_no_se_atiende, resolver_con_todo};
    use super::*;
    use crate::motor::gguf::tensores::pruebas_apoyo::{
        escribir_temporal, fichero_con_tensores, TensorPrueba, ValorPrueba,
    };

    /// `resolver` cuando carga: las pruebas de este módulo esperan una carga, no el rechazo.
    fn resolver(
        config: &MotorConfig,
        modelo: &Path,
        gpu: Option<&Gpu>,
        medida: Option<&MedidaDelBanco>,
    ) -> Resolucion {
        resolver_con_todo(config, modelo, gpu, medida).unwrap()
    }

    const MIB: u64 = BYTES_POR_MIB;

    /// La configuración del motor con un contexto pequeño, el margen `margen_mib` y lo que diga
    /// `resto`, escrito como en `[motor]`.
    fn motor(margen_mib: u64, resto: &str) -> MotorConfig {
        let toml = format!(
            "[motor]\nmodelo = \"m.gguf\"\ncontexto = 512\nmargen_vram_mib = {margen_mib}\n{resto}"
        );
        let config: crate::config::Config = toml::from_str(&toml).unwrap();
        config.motor
    }

    /// Cuatro capas de 1 MiB de pesos y 64 KiB fuera de capa, con la arquitectura `arquitectura`.
    fn gguf(arquitectura: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let f32_de = |bytes: u64| vec![bytes / 4];
        let mut tensores: Vec<TensorPrueba> = (0..4)
            .map(|capa| TensorPrueba {
                nombre: format!("blk.{capa}.ffn_up.weight"),
                dimensiones: f32_de(MIB),
                tipo: 0,
            })
            .collect();
        tensores.push(TensorPrueba {
            nombre: "token_embd.weight".to_string(),
            dimensiones: f32_de(64 * 1024),
            tipo: 0,
        });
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

    fn tarjeta(libre: u64, total: u64) -> Gpu {
        Gpu {
            nombre: "inventada".to_string(),
            vram_total: total,
            vram_libre: libre,
        }
    }

    fn por_los_pesos(en_gpu: u32) -> Encaje {
        Encaje::SinCalcularLaMemoria {
            arquitectura: "kimi-linear".to_string(),
            por_los_pesos: CapasPorLosPesos { en_gpu, total: 4 },
        }
    }

    /// Sin saber la memoria de la arquitectura, el encaje cuenta las capas que caben con sus pesos
    /// y la salida, y no la confunde con un modelo que no se deja calcular.
    #[test]
    fn el_encaje_cuenta_las_capas_que_caben_por_los_pesos() {
        let (_d, kimi) = gguf("kimi-linear");
        let config = motor(0, "");
        let encaje = |bytes| encaje_en_tarjeta(&config, &kimi, &tarjeta(bytes, bytes));
        assert_eq!(encaje(8 * MIB), por_los_pesos(4));
        assert_eq!(encaje(5 * MIB / 2), por_los_pesos(2));
        assert_eq!(encaje(MIB), por_los_pesos(0));
        // El margen se descuenta también aquí: de 8 MiB, con 5 de margen, quedan 3.
        let con_margen = encaje_en_tarjeta(&motor(5, ""), &kimi, &tarjeta(8 * MIB, 8 * MIB));
        assert_eq!(con_margen, por_los_pesos(2));
    }

    /// El tope de VRAM baja también un número fijo de capas con una arquitectura cuya memoria no se
    /// calcula, con los pesos como cota, y lo dice; antes se pedían las 99 escritas.
    #[test]
    fn el_tope_baja_las_capas_fijas_tambien_sin_calcular_la_memoria() {
        let config = motor(0, "capas_gpu = 99\nvram_maxima_mib = 2\n");
        let grande = tarjeta(1 << 30, 1 << 30);
        for arquitectura in ["llama", "kimi-linear"] {
            let (_d, modelo) = gguf(arquitectura);
            let resolucion = resolver(&config, &modelo, Some(&grande), None);
            let pedidas = resolucion.capas.numero().unwrap();
            assert!(pedidas < 99, "{arquitectura}: {resolucion:?}");
            assert!(
                resolucion.aviso.contains("no caben en el tope"),
                "{arquitectura}: {}",
                resolucion.aviso
            );
        }
        let (_d, kimi) = gguf("kimi-linear");
        let resolucion = resolver(&config, &kimi, Some(&grande), None);
        let mut en_el_tope = grande.clone();
        en_el_tope.vram_libre = 2 * MIB;
        let cota = capas_que_caben_por_los_pesos(&encaje_en_tarjeta(&config, &kimi, &en_el_tope));
        assert_eq!(resolucion.capas.numero(), cota);
        assert!(
            resolucion.aviso.contains("contando solo sus pesos"),
            "{}",
            resolucion.aviso
        );
        // Si caben por los pesos, el número escrito se respeta, también si es justo la cota.
        let justas = cota.unwrap();
        let justo = motor(0, &format!("capas_gpu = {justas}\nvram_maxima_mib = 2\n"));
        let resolucion = resolver(&justo, &kimi, Some(&grande), None);
        assert_eq!(resolucion.capas, justas);
        assert!(
            !resolucion.aviso.contains("no caben en el tope"),
            "{}",
            resolucion.aviso
        );
        let holgado = motor(0, "capas_gpu = 3\nvram_maxima_mib = 64\n");
        let resolucion = resolver(&holgado, &kimi, Some(&grande), None);
        assert_eq!(resolucion.capas, 3u32);
    }

    /// Las capas que caben por los pesos se pasan a `--n-gpu-layers` como un encaje: todas, con la
    /// salida; algunas; o ninguna.
    #[test]
    fn las_capas_por_los_pesos_son_el_encaje_que_les_corresponde() {
        let encaje = |en_gpu| encaje_de_los_pesos(CapasPorLosPesos { en_gpu, total: 4 });
        assert_eq!(encaje(4), Encaje::Completo { total: 4 });
        assert_eq!(
            encaje(2),
            Encaje::Parcial {
                en_gpu: 2,
                total: 4
            }
        );
        assert_eq!(encaje(0), Encaje::NadaEnGpu);
    }

    /// Con `"auto"`, una arquitectura sin calcular deja las capas a llama-server con el margen de
    /// Programator; la misma tarjeta con una arquitectura que sí se calcula no sube ninguna.
    #[test]
    fn auto_deja_las_capas_a_llama_server_con_el_margen() {
        let (_d1, kimi) = gguf("kimi-linear");
        let (_d2, llama) = gguf("llama");
        let poca = tarjeta(MIB, 16 * MIB);
        let config = motor(300, "");

        let resolucion = resolver(&config, &kimi, Some(&poca), None);
        assert_eq!(
            resolucion.capas,
            CapasPedidas::AjustaElMotor { margen_mib: 300 }
        );
        assert!(
            resolucion.aviso.contains("las ajusta llama-server"),
            "{}",
            resolucion.aviso
        );
        assert!(
            resolucion.aviso.contains("libres 300 MiB"),
            "{}",
            resolucion.aviso
        );
        assert!(
            resolucion.aviso.contains("«kimi-linear»"),
            "{}",
            resolucion.aviso
        );
        assert_eq!(
            resolver(&config, &llama, Some(&poca), None).capas,
            CapasPedidas::Fijas(0)
        );
    }

    /// Con `vram_maxima_mib`, llama-server deja libre además lo que el tope quita de la memoria
    /// libre, redondeado hacia arriba para no pasarse del tope; un tope mayor que la libre no añade
    /// nada.
    #[test]
    fn el_tope_de_vram_se_suma_a_lo_que_deja_libre_llama_server() {
        let (_d, kimi) = gguf("kimi-linear");
        let con_tope = |tope_mib: u64, libre: u64| {
            let config = motor(1, &format!("vram_maxima_mib = {tope_mib}\n"));
            resolver(&config, &kimi, Some(&tarjeta(libre, 16 * MIB)), None).capas
        };
        assert_eq!(
            con_tope(4, 10 * MIB),
            CapasPedidas::AjustaElMotor { margen_mib: 7 }
        );
        assert_eq!(
            con_tope(4, 10 * MIB + 1),
            CapasPedidas::AjustaElMotor { margen_mib: 8 }
        );
        assert_eq!(
            con_tope(12, 10 * MIB),
            CapasPedidas::AjustaElMotor { margen_mib: 1 }
        );
    }

    /// Lo que se deja en la CPU cancela el ajuste de llama-server: no se sube ninguna capa y el
    /// aviso pide un número. Los expertos y las FFN en `"auto"` no dejan nada sin la memoria de
    /// cada capa, y no lo cancelan.
    #[test]
    fn lo_que_va_a_la_cpu_impide_el_ajuste_y_se_pide_un_numero() {
        let (_d, kimi) = gguf("kimi-linear");
        let poca = tarjeta(MIB, 16 * MIB);
        for reparto in [
            "expertos_en_cpu = 1\n",
            "ffn_en_cpu = 2\n",
            "tensores_en_cpu = [\"ffn_up\"]\n",
        ] {
            let motivo = resolver_con_todo(&motor(0, reparto), &kimi, Some(&poca), None)
                .expect_err("no se carga con ninguna cifra de capas");
            assert_eq!(
                motivo,
                mensajes::necesita_capas_fijas("kimi-linear"),
                "{reparto}"
            );
        }
        let en_auto = motor(0, "expertos_en_cpu = \"auto\"\nffn_en_cpu = \"auto\"\n");
        assert_eq!(
            resolver(&en_auto, &kimi, Some(&poca), None).capas,
            CapasPedidas::AjustaElMotor { margen_mib: 0 }
        );
    }

    /// Sin tarjeta medida se pide lo de siempre, y un número en `capas_gpu` se respeta.
    #[test]
    fn sin_tarjeta_o_con_un_numero_no_ajusta_llama_server() {
        let (_d, kimi) = gguf("kimi-linear");
        assert_eq!(
            resolver(&motor(0, ""), &kimi, None, None).capas,
            CapasPedidas::Fijas(CAPAS_SI_NO_SE_SABE)
        );
        let fijas = motor(0, "capas_gpu = 3\nexpertos_en_cpu = 1\n");
        assert_eq!(
            resolver(&fijas, &kimi, Some(&tarjeta(MIB, 16 * MIB)), None).capas,
            CapasPedidas::Fijas(3)
        );
    }

    /// Con `"auto"` y algo en la CPU no se trabaja con el modelo hasta que `capas_gpu` lleve un
    /// número; con el número, la cabida vuelve a ser la de los pesos.
    #[test]
    fn con_auto_y_algo_en_la_cpu_el_ciclo_pide_un_numero() {
        let (_d, kimi) = gguf("kimi-linear");
        let entera = tarjeta(8 * MIB, 8 * MIB);
        let config = motor(0, "expertos_en_cpu = 1\n");
        assert_eq!(
            cabida_en_el_equipo(&config, &kimi, &entera, None),
            Cabida::NecesitaCapasFijas {
                arquitectura: "kimi-linear".to_string()
            }
        );
        let motivo = por_que_no_se_atiende(&config, &kimi, Some(&entera), None).unwrap();
        assert!(motivo.contains("capas_gpu"), "{motivo}");
        // La carga decide con la misma condición y el mismo motivo, con la tarjeta llena o vacía.
        for libre in [0, 8 * MIB] {
            let tarjeta = tarjeta(libre, 8 * MIB);
            assert_eq!(
                resolver_con_todo(&config, &kimi, Some(&tarjeta), None),
                Err(motivo.clone())
            );
        }

        let fijas = motor(0, "capas_gpu = 3\nexpertos_en_cpu = 1\n");
        assert!(matches!(
            cabida_en_el_equipo(&fijas, &kimi, &entera, None),
            Cabida::NoSeSabe(_)
        ));
        assert_eq!(
            por_que_no_se_atiende(&fijas, &kimi, Some(&entera), None),
            None
        );
    }

    /// Sin tope de RAM, la regla de los tres cuartos con las capas que caben por los pesos.
    #[test]
    fn sin_tope_de_ram_los_pesos_deciden_los_tres_cuartos() {
        let (_d, kimi) = gguf("kimi-linear");
        let config = motor(0, "");
        let cabida = |bytes| cabida_en_el_equipo(&config, &kimi, &tarjeta(0, bytes), None);
        assert!(matches!(cabida(8 * MIB), Cabida::NoSeSabe(_)));
        assert_eq!(
            cabida(5 * MIB / 2),
            Cabida::Insuficiente {
                en_tarjeta: 2,
                total: 4
            }
        );
        assert_eq!(cabida(MIB), Cabida::Nada);
    }

    /// Con tope de RAM, los pesos que se quedan fuera aunque suban todas las capas que caben por
    /// los pesos son lo mínimo que deja en la RAM: si ya pasan del tope, no cabe, y si no, no se
    /// sabe.
    #[test]
    fn con_tope_de_ram_los_pesos_que_quedan_fuera_ponen_la_cota() {
        let (_d, kimi) = gguf("kimi-linear");
        let config = motor(0, "");
        let cabida = |tarjeta_bytes, tope| {
            cabida_en_el_equipo(&config, &kimi, &tarjeta(0, tarjeta_bytes), Some(tope))
        };

        let Cabida::NoCabeEnLaRam {
            necesita_mib,
            tope_mib,
        } = cabida(MIB, MIB)
        else {
            panic!("con 1 MiB de tarjeta, los 4 MiB de capas se quedan en la RAM");
        };
        assert_eq!((necesita_mib, tope_mib), (4, 1));
        assert!(matches!(cabida(MIB, 64 * MIB), Cabida::NoSeSabe(_)));
        assert!(
            matches!(cabida(8 * MIB, MIB), Cabida::NoSeSabe(_)),
            "con todas las capas en la tarjeta, en la RAM solo queda la entrada"
        );
        // Justo en el tope, cabe; un byte por debajo, no.
        let todo_fuera = CapasPorLosPesos {
            en_gpu: 0,
            total: 4,
        };
        let necesita = ram_minima_de_los_pesos(&kimi, todo_fuera, EnCpu::default()).unwrap();
        assert!(matches!(cabida(MIB, necesita), Cabida::NoSeSabe(_)));
        assert!(matches!(
            cabida(MIB, necesita - 1),
            Cabida::NoCabeEnLaRam { .. }
        ));

        let poca = tarjeta(0, MIB);
        assert!(
            por_que_no_se_atiende(&config, &kimi, Some(&poca), Some(MIB))
                .unwrap()
                .contains("ram_maxima_mib")
        );
        assert_eq!(
            por_que_no_se_atiende(&config, &kimi, Some(&poca), Some(64 * MIB)),
            None
        );
    }
}
