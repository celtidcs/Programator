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
mod reparto;

pub use arquitecturas::{trato_de_la_memoria, TratoDeLaMemoria};
pub use en_cpu::EnCpu;

use super::cabida::{cabida, por_que_no_se_puede_usar, Cabida, FicheroDelModelo};
use super::gguf;
use super::hardware::Gpu;
use super::mensajes::{
    self, aviso_capas_bajadas, aviso_capas_bajadas_por_los_pesos, aviso_con_en_cpu, aviso_con_tope,
    aviso_de_medida, aviso_tope_sin_tarjeta, redactar_aviso,
};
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
    /// memoria Programator no calcula y nada repartido a la CPU.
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
/// `Err` trae el motivo, ya redactado, cuando con esta configuración no se puede cargar el modelo
/// ([`pide_un_numero`]). Es lo único que decide si se carga: todo el que lanza el motor o cuenta
/// cómo se lanzaría pasa por aquí.
pub fn resolver(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
) -> Result<Resolucion, String> {
    let tope = config
        .vram_maxima_mib
        .map(|mib| mib.saturating_mul(BYTES_POR_MIB));
    match config.capas_gpu {
        CapasGpu::Fijas(n) => Ok(resolver_fijas(config, modelo, gpu, n, tope)),
        CapasGpu::Auto => resolver_auto(config, modelo, gpu, medida, tope),
    }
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
    let tope = config
        .vram_maxima_mib
        .map(|mib| mib.saturating_mul(BYTES_POR_MIB));
    calcular(config, modelo, Some(&con_tope(&entera, tope)))
}

/// Si se puede trabajar con el modelo en este equipo: la regla de la elección, la de la lista de
/// modelos disponibles y la de la carga, que tienen que coincidir. Sin tope de RAM (`tope_ram`,
/// ya recortado con `motor::topes::tope_de_ram`), la de la 1.2.0: tres cuartos de las capas en la
/// tarjeta. Con él, cabe si lo que deja en la RAM no pasa del tope.
pub fn cabida_en_el_equipo(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    tope_ram: Option<u64>,
) -> Cabida {
    let calculo = calculo_en_tarjeta(config, modelo, gpu);
    if let Some(arquitectura) = pide_un_numero(config, &calculo) {
        return Cabida::NecesitaCapasFijas {
            arquitectura: arquitectura.to_string(),
        };
    }
    let Some(tope) = tope_ram else {
        return cabida(&calculo.encaje);
    };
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
    let capas = capas_para_llama(&calculo.encaje, CAPAS_SI_NO_SE_SABE);
    let Some(en_ram) = ram_calculada(config, modelo, capas, calculo.en_cpu) else {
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

/// Por qué el ciclo no atendería un encargo con `modelo` en este equipo: falta su fichero, o no
/// cabe según [`cabida_en_el_equipo`]. Es la decisión que toma el ciclo antes de cargar un modelo,
/// y el arranque la usa para avisar en cuanto empieza. `None` si se puede, o si no se sabe (sin
/// tarjeta medida, o sin poder calcular el encaje): en la duda se intenta. Abre el fichero del
/// modelo, solo su cabecera y su tabla de tensores.
pub fn por_que_no_se_atiende(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    tope_ram: Option<u64>,
) -> Option<String> {
    if !modelo.is_file() {
        return por_que_no_se_puede_usar(modelo, FicheroDelModelo::Falta, None);
    }
    let cabida = gpu.map(|gpu| cabida_en_el_equipo(config, modelo, gpu, tope_ram));
    por_que_no_se_puede_usar(modelo, FicheroDelModelo::Esta, cabida.as_ref())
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
    if let (Some(vista), Some(medida)) = (vista.as_ref(), medida) {
        if medida_aplicable(config, medida, vista.vram_libre) {
            return Ok(Resolucion {
                capas: CapasPedidas::Fijas(medida.capas),
                // El aviso cuenta la libre de verdad, no la recortada al tope: el tope va aparte.
                aviso: aviso_de_medida(medida, gpu.unwrap_or(vista), tope_que_cuenta),
                en_cpu: EnCpu::default(),
            });
        }
    }
    let calculo = calcular(config, modelo, vista.as_ref());
    if let Some(arquitectura) = pide_un_numero(config, &calculo) {
        return Err(mensajes::necesita_capas_fijas(arquitectura));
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
    let si_es_auto = |capas: CapasEnCpu, n: u32| (capas == CapasEnCpu::Auto).then_some(n);
    aviso_con_en_cpu(
        &aviso,
        si_es_auto(reparto.expertos_en_cpu, calculo.en_cpu.expertos),
        si_es_auto(reparto.ffn_en_cpu, calculo.en_cpu.ffn),
    )
}

fn resolver_fijas(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    fijadas: u32,
    tope: Option<u64>,
) -> Resolucion {
    let calculo = calcular(config, modelo, gpu);
    let aviso = aviso_del_calculo(&calculo, gpu, &config.reparto);
    let de_las_fijadas = aviso_de_las_fijadas(&calculo, &aviso, fijadas);
    let en_cpu = calculo.en_cpu;
    let (Some(tope), Some(mib)) = (tope, config.vram_maxima_mib) else {
        // Sin tope, un número escrito en el TOML se transcribe tal cual: como mucho se avisa.
        return Resolucion {
            capas: CapasPedidas::Fijas(fijadas),
            aviso: de_las_fijadas,
            en_cpu,
        };
    };
    let Some(gpu) = gpu else {
        return Resolucion {
            capas: CapasPedidas::Fijas(fijadas),
            aviso: aviso_tope_sin_tarjeta(&de_las_fijadas, mib),
            en_cpu,
        };
    };
    // Lo que cabe en el tope se calcula con el tope como memoria: si el número cabe en él pero no
    // en la libre, se respeta, como cualquier número fijo.
    let mut en_el_tope = gpu.clone();
    en_el_tope.vram_libre = tope;
    let del_tope = calcular(config, modelo, Some(&en_el_tope));
    // Con tope, lo que va a la CPU se decide contra el tope, igual que las capas: un "auto"
    // calculado con toda la memoria libre podría no caber en él. Con una arquitectura cuya memoria
    // no se calcula, la cota son los pesos: con ellos solos ya no caben más.
    let calculadas = capas_que_caben(&del_tope.encaje);
    let por_los_pesos = capas_que_caben_por_los_pesos(&del_tope.encaje);
    match (calculadas, por_los_pesos) {
        (Some(caben), _) if fijadas > caben => Resolucion {
            capas: CapasPedidas::Fijas(caben),
            aviso: aviso_capas_bajadas(&aviso, mib, fijadas, caben),
            en_cpu: del_tope.en_cpu,
        },
        (_, Some(caben)) if fijadas > caben => Resolucion {
            capas: CapasPedidas::Fijas(caben),
            aviso: aviso_capas_bajadas_por_los_pesos(&aviso, mib, fijadas, caben),
            en_cpu: del_tope.en_cpu,
        },
        _ => Resolucion {
            capas: CapasPedidas::Fijas(fijadas),
            aviso: de_las_fijadas,
            en_cpu: del_tope.en_cpu,
        },
    }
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

/// Si la medida del banco vale aquí: mismo contexto, misma caché, las mismas conversaciones en
/// paralelo, nada en la CPU, y lo que ocupó, más el margen, cabe en la memoria de que se dispone.
/// El banco mide sin reparto: con algo en la CPU, lo que ocupó deja de valer.
fn medida_aplicable(config: &MotorConfig, medida: &MedidaDelBanco, disponible: u64) -> bool {
    let ocupa = medida.vram_ocupada_mib.saturating_mul(BYTES_POR_MIB);
    let margen = config.margen_vram_mib.saturating_mul(BYTES_POR_MIB);
    medida.contexto == config.contexto
        && medida.cache_kv.eq_ignore_ascii_case(config.cache_k())
        && medida.cache_kv.eq_ignore_ascii_case(config.cache_v())
        && config.paralelo.max(1) == medida.paralelo.max(1)
        && sin_nada_en_cpu(&config.reparto)
        && ocupa.saturating_add(margen) <= disponible
}

/// Si el reparto deja todo en la tarjeta, como cuando mide el banco.
fn sin_nada_en_cpu(reparto: &RepartoDeMemoria) -> bool {
    !reparto.cache_en_cpu
        && reparto.expertos_en_cpu == CapasEnCpu::Fijas(0)
        && reparto.ffn_en_cpu == CapasEnCpu::Fijas(0)
        && reparto.tensores_en_cpu.is_empty()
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
mod pruebas_resolver {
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
        super::resolver(config, modelo, gpu, medida).unwrap()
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
            expertos_en_cpu: CapasEnCpu::Auto,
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
            expertos_en_cpu: CapasEnCpu::Auto,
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
            expertos_en_cpu: CapasEnCpu::Auto,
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
                expertos_en_cpu: CapasEnCpu::Auto,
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
        super::resolver(config, modelo, gpu, medida).unwrap()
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
            let motivo = super::resolver(&motor(0, reparto), &kimi, Some(&poca), None)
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
                super::resolver(&config, &kimi, Some(&tarjeta), None),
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
