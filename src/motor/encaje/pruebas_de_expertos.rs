//! Pruebas del reparto de los expertos entre la tarjeta y la RAM con `expertos_en_cpu = "auto"`:
//! qué cabe con tarjetas y RAM de tamaños distintos, cuándo vale la medida del banco y qué no
//! cambia respecto a no repartir nada. Todo con ficheros pequeños y tarjetas inventadas.

use super::*;
use crate::motor::gguf::tensores::pruebas_apoyo::{
    escribir_temporal, fichero_con_tensores, gguf_de_juguete, gguf_de_juguete_de, TensorPrueba,
    ValorPrueba,
};
use crate::motor::hardware::Ram;
use crate::motor::topes::{veredicto_de_ram, VeredictoDeRam};
use std::path::PathBuf;

const KIB: u64 = 1024;
const MIB: u64 = BYTES_POR_MIB;

/// Las capas del modelo de prueba.
const CAPAS: u32 = 8;
/// Lo que pesa la atención de cada capa y lo que pesa `token_embd`.
const ATENCION: u64 = 64 * KIB;
/// Lo que pesan los expertos de cada capa.
const EXPERTOS: u64 = MIB;

/// Un modelo de mezcla de expertos de ocho capas, cada una con 64 KiB de atención y 1 MiB de
/// expertos, y 64 KiB de entrada, que sube copiada como salida. Con contexto 512 y caché q8_0,
/// cada capa reserva además 136 KiB: entero pide 10 092 544 bytes y sin sus expertos 1 703 936.
pub(crate) fn gguf_de_expertos() -> (tempfile::TempDir, PathBuf) {
    let tensor = |nombre: String, bytes: u64| TensorPrueba {
        nombre,
        dimensiones: vec![bytes / 4],
        tipo: 0,
    };
    let tensores: Vec<TensorPrueba> = (0..CAPAS)
        .flat_map(|capa| {
            [
                tensor(format!("blk.{capa}.attn_q.weight"), ATENCION),
                tensor(format!("blk.{capa}.ffn_up_exps.weight"), EXPERTOS),
            ]
        })
        .chain(std::iter::once(tensor(
            "token_embd.weight".to_string(),
            ATENCION,
        )))
        .collect();
    let pares = vec![
        ("general.architecture", ValorPrueba::Cadena("llama".into())),
        ("llama.block_count", ValorPrueba::U32(CAPAS)),
        ("llama.embedding_length", ValorPrueba::U32(512)),
        ("llama.attention.head_count", ValorPrueba::U32(8)),
        ("llama.attention.head_count_kv", ValorPrueba::U32(2)),
        ("llama.context_length", ValorPrueba::U32(32_768)),
    ];
    escribir_temporal(&fichero_con_tensores(&pares, &tensores, 32))
}

/// La configuración de fábrica con las cifras de estas pruebas, 4 MiB de reserva de RAM y los
/// expertos como se digan.
pub(crate) fn config_con_expertos(expertos: CapasEnCpu) -> MotorConfig {
    let mut config: MotorConfig = toml::from_str("").unwrap();
    config.contexto = 512;
    config.cache_kv = "q8_0".to_string();
    config.margen_vram_mib = 0;
    config.reserva_ram_mib = 4;
    config.reparto.expertos_en_cpu = Some(expertos);
    config
}

/// La misma configuración sin escribir `expertos_en_cpu`: el `"auto"` de fábrica, que nunca pasa de
/// la RAM que el equipo puede dar.
pub(crate) fn auto() -> MotorConfig {
    let mut config = config_con_expertos(CapasEnCpu::Auto);
    config.reparto.expertos_en_cpu = None;
    config
}

/// `expertos_en_cpu = "auto"` escrito en la configuración.
fn auto_escrito() -> MotorConfig {
    config_con_expertos(CapasEnCpu::Auto)
}

pub(crate) fn tarjeta(bytes: u64) -> Gpu {
    Gpu {
        nombre: "inventada".to_string(),
        vram_total: bytes,
        vram_libre: bytes,
    }
}

/// Un equipo con `mib` de RAM, todos disponibles.
pub(crate) fn ram(mib: u64) -> Option<Ram> {
    Some(Ram {
        total: mib * MIB,
        disponible: mib * MIB,
    })
}

fn cabida(config: &MotorConfig, modelo: &Path, vram: u64, ram: Option<Ram>) -> Cabida {
    let ram = RamParaElModelo::nueva(config, ram);
    cabida_en_el_equipo(config, modelo, &tarjeta(vram), ram).cabida
}

fn en_parte(en_tarjeta: u32) -> Cabida {
    Cabida::EnParte {
        en_tarjeta,
        total: CAPAS,
    }
}

fn insuficiente(en_tarjeta: u32) -> Cabida {
    Cabida::Insuficiente {
        en_tarjeta,
        total: CAPAS,
    }
}

/// Lo que decide el encaje al cargar en un equipo con esta tarjeta y esta RAM.
fn resolver_en(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    ram: Option<Ram>,
    medida: Option<&MedidaDelBanco>,
) -> Result<Resolucion, String> {
    let ram = RamParaElModelo::nueva(config, ram);
    super::resolver(config, modelo, Some(gpu), medida, ram)
}

/// La resolución en un equipo con RAM de sobra.
fn resolver(
    config: &MotorConfig,
    modelo: &Path,
    gpu: Option<&Gpu>,
    medida: Option<&MedidaDelBanco>,
) -> Result<Resolucion, String> {
    let ram = RamParaElModelo::nueva(config, ram(64));
    super::resolver(config, modelo, gpu, medida, ram)
}

/// La carga de un modelo si el equipo lo carga, con los mismos pasos que el ciclo: la cabida antes
/// de elegirlo, el encaje y, antes de lanzar el motor, lo que va a la RAM.
fn se_carga(
    config: &MotorConfig,
    modelo: &Path,
    gpu: &Gpu,
    medida_la_ram: Option<Ram>,
    medida: Option<&MedidaDelBanco>,
) -> Option<Resolucion> {
    let ram = RamParaElModelo::nueva(config, medida_la_ram);
    if por_que_no_se_atiende(config, modelo, Some(gpu), ram).is_some() {
        return None;
    }
    let resolucion = resolver_en(config, modelo, gpu, medida_la_ram, medida).ok()?;
    let en_ram = resolucion
        .capas
        .numero()
        .and_then(|capas| ram_calculada(config, modelo, capas, resolucion.en_cpu));
    let limite = ram.limite(resolucion.en_cpu.expertos);
    match veredicto_de_ram(en_ram, limite, medida_la_ram) {
        VeredictoDeRam::NoCabe(_) => None,
        _ => Some(resolucion),
    }
}

/// Una medida tomada por el banco con `config` y `en_cpu`, tal como la guarda.
fn medida_con(capas: u32, config: &MotorConfig, en_cpu: EnCpu) -> MedidaDelBanco {
    MedidaDelBanco {
        capas,
        vram_ocupada_mib: 1,
        contexto: config.contexto,
        cache_kv: config.cache_kv.clone(),
        paralelo: config.paralelo,
        reparto: RepartoMedido::de(config, en_cpu),
    }
}

fn con_expertos(en_tarjeta: u32, expertos: u32, en_ram_mib: u64) -> Cabida {
    Cabida::ConExpertosEnLaRam {
        en_tarjeta,
        total: CAPAS,
        expertos,
        en_ram_mib,
    }
}

/// Cada tarjeta manda a la RAM los expertos justos, y lo que va a la RAM tiene que caber en ella.
#[test]
fn con_auto_cada_tarjeta_deja_en_la_ram_los_expertos_justos_si_caben() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = auto();
    let casos = [
        // (tarjeta, MiB de RAM del equipo, cabida)
        (12 * MIB, 6, Cabida::Entero),
        (12 * MIB, 64, Cabida::Entero),
        // Faltan 1 703 936 bytes: los expertos de dos capas. En la RAM, 2 MiB y la entrada.
        (8 * MIB, 64, con_expertos(8, 2, 2)),
        (8 * MIB, 7, con_expertos(8, 2, 2)),
        (3 * MIB, 64, con_expertos(8, 7, 7)),
        (2 * MIB, 64, con_expertos(8, 8, 8)),
        // Sin ningún experto en la tarjeta suben siete de las ocho capas: más de tres cuartos.
        (3 * MIB / 2, 64, con_expertos(7, 8, 8)),
        // Con 6 MiB de RAM y 4 de reserva quedan 2, y los expertos piden algo más de 2: no se
        // mueve ninguno, y suben las capas enteras que caben.
        (8 * MIB, 6, en_parte(6)),
        (2 * MIB, 8, insuficiente(1)),
        // Ni sin expertos llega a los tres cuartos.
        (
            MIB,
            64,
            Cabida::InsuficienteConExpertos {
                en_tarjeta: 4,
                total: 8,
                expertos: 8,
            },
        ),
        (200 * KIB, 64, Cabida::Nada),
    ];
    for (vram, mib, esperada) in casos {
        assert_eq!(
            cabida(&config, &modelo, vram, ram(mib)),
            esperada,
            "tarjeta de {vram} bytes y {mib} MiB de RAM"
        );
    }
}

/// El límite de la RAM del equipo, al byte: los expertos que la llenan justo se mueven, y con uno
/// menos, no.
#[test]
fn lo_que_llena_justo_la_ram_del_equipo_cabe() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = auto();
    let en_cpu = EnCpu {
        expertos: 2,
        ffn: 0,
    };
    let en_ram = ram_calculada(&config, &modelo, CAPAS + 1, en_cpu).unwrap();
    let con_ram = |para_el_modelo: u64| {
        let total = config.reserva_ram_mib * MIB + para_el_modelo;
        let ram = Ram {
            total,
            disponible: total,
        };
        cabida(&config, &modelo, 8 * MIB, Some(ram))
    };
    assert_eq!(con_ram(en_ram), con_expertos(CAPAS, 2, 2));
    assert_eq!(con_ram(en_ram - 1), en_parte(6));
}

/// La lista, el ciclo y la carga deciden lo mismo: lo que cabe se atiende, y lo que no, dice qué
/// falta.
#[test]
fn el_ciclo_atiende_lo_que_cabe_con_expertos_y_dice_por_que_no_lo_demas() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = auto();
    let motivo = |vram: u64, ram: Option<Ram>| {
        let ram = RamParaElModelo::nueva(&config, ram);
        por_que_no_se_atiende(&config, &modelo, Some(&tarjeta(vram)), ram)
    };
    assert_eq!(motivo(8 * MIB, ram(64)), None);
    assert_eq!(motivo(8 * MIB, ram(6)), None);
    assert_eq!(motivo(8 * MIB, None), None);
    // Con 4 MiB de tarjeta solo suben tres capas enteras, y los expertos de seis no caben en la
    // RAM: el motivo es el de siempre, y dice por qué no se han movido.
    let sin_ram = motivo(4 * MIB, ram(6)).unwrap();
    for dice in [
        "3 de sus 8 capas",
        "no se mueven expertos",
        "7 MiB",
        "reserva_ram_mib",
    ] {
        assert!(sin_ram.contains(dice), "falta «{dice}»: {sin_ram}");
    }
    let sin_medir = motivo(4 * MIB, None).unwrap();
    for dice in [
        "3 de sus 8 capas",
        "no se mueven expertos",
        "ram_maxima_mib",
    ] {
        assert!(sin_medir.contains(dice), "falta «{dice}»: {sin_medir}");
    }
    let poca = motivo(MIB, ram(64)).unwrap();
    assert!(poca.contains("4 de sus 8 capas"), "{poca}");
    assert!(
        poca.contains("los expertos de las 8 primeras capas"),
        "{poca}"
    );
    assert!(poca.contains("al menos 6"), "{poca}");
    assert!(
        !poca.contains("expertos_en_cpu"),
        "ya están todos en la RAM: {poca}"
    );
}

/// Un número escrito, también el cero, se respeta: con cero, la regla de los tres cuartos sin
/// mirar la RAM.
#[test]
fn con_cero_escrito_no_se_mueve_ningun_experto_ni_se_mira_la_ram() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = config_con_expertos(CapasEnCpu::Fijas(0));
    for ram in [None, ram(5), ram(64)] {
        assert_eq!(
            cabida(&config, &modelo, 8 * MIB, ram),
            Cabida::EnParte {
                en_tarjeta: 6,
                total: 8
            }
        );
        assert_eq!(
            cabida(&config, &modelo, 4 * MIB, ram),
            Cabida::Insuficiente {
                en_tarjeta: 3,
                total: 8
            }
        );
    }
}

/// Un número mayor que cero se respeta siempre: si lo que manda a la RAM no cabe en la del equipo,
/// se carga y se avisa. Solo `ram_maxima_mib` lo impide.
#[test]
fn un_numero_escrito_se_carga_aunque_no_quepa_en_la_ram_y_se_avisa() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = config_con_expertos(CapasEnCpu::Fijas(5));
    assert_eq!(
        cabida(&config, &modelo, 12 * MIB, ram(64)),
        con_expertos(8, 5, 5)
    );
    assert_eq!(
        cabida(&config, &modelo, 12 * MIB, None),
        con_expertos(8, 5, 5)
    );
    // Con 8 MiB y 4 de reserva quedan 4, y hacen falta algo más de 5.
    assert_eq!(
        cabida(&config, &modelo, 12 * MIB, ram(8)),
        con_expertos(8, 5, 5)
    );
    let gpu = tarjeta(12 * MIB);
    let carga = se_carga(&config, &modelo, &gpu, ram(8), None).expect("se respeta el número");
    assert_eq!(carga.en_cpu.expertos, 5);
    let veredicto = |mib: u64| {
        let limite = RamParaElModelo::nueva(&config, ram(mib)).limite(5);
        let en_ram = ram_calculada(&config, &modelo, CAPAS + 1, carga.en_cpu);
        veredicto_de_ram(en_ram, limite, ram(mib))
    };
    let VeredictoDeRam::CabeConAviso(aviso) = veredicto(8) else {
        panic!("se esperaba un aviso: {:?}", veredicto(8));
    };
    assert!(aviso.contains("6 MiB") && aviso.contains(" 4,"), "{aviso}");
    assert_eq!(veredicto(64), VeredictoDeRam::Cabe);
    let mut con_tope = config.clone();
    con_tope.ram_maxima_mib = Some(4);
    assert!(se_carga(&con_tope, &modelo, &gpu, ram(64), None).is_none());
}

/// Sin poder medir la RAM, `"auto"` no manda expertos a ella: suben las capas enteras de siempre.
#[test]
fn sin_medir_la_ram_auto_no_manda_expertos_a_ella() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = auto();
    assert_eq!(cabida(&config, &modelo, 12 * MIB, None), Cabida::Entero);
    assert_eq!(cabida(&config, &modelo, 8 * MIB, None), en_parte(6));
    let mut con_tope = config;
    con_tope.ram_maxima_mib = Some(3);
    assert_eq!(
        cabida(&con_tope, &modelo, 8 * MIB, None),
        con_expertos(8, 2, 2),
        "un tope escrito dice cuánta se puede usar"
    );
}

/// Con `ram_maxima_mib`, manda el tope: ni la regla de los tres cuartos ni la RAM del equipo.
#[test]
fn con_tope_de_ram_los_expertos_caben_si_no_lo_pasan() {
    let (_dir, modelo) = gguf_de_expertos();
    let con_tope = |mib: u64| {
        let mut config = auto();
        config.ram_maxima_mib = Some(mib);
        config
    };
    assert_eq!(
        cabida(&con_tope(3), &modelo, 8 * MIB, ram(64)),
        con_expertos(8, 2, 2)
    );
    assert!(matches!(
        cabida(&con_tope(2), &modelo, 8 * MIB, ram(64)),
        Cabida::NoCabeEnLaRam { tope_mib: 2, .. }
    ));
    let Cabida::ConExpertosEnLaRam {
        en_tarjeta,
        expertos,
        ..
    } = cabida(&con_tope(32), &modelo, MIB, ram(64))
    else {
        panic!("con tope no se aplica la regla de los tres cuartos");
    };
    assert_eq!((en_tarjeta, expertos), (4, 8));
}

/// Si no se mueven expertos, las capas son las de no mover ninguno y el aviso dice por qué en una
/// frase; si se mueven, o si no hacía falta, no la lleva.
#[test]
fn si_no_se_mueven_expertos_el_aviso_dice_por_que() {
    const LA_FRASE: &str = "no se mueven expertos";
    let (_dir, modelo) = gguf_de_expertos();
    let gpu = tarjeta(8 * MIB);
    let con_tope = |tope: Option<u64>| {
        let mut config = auto();
        config.ram_maxima_mib = tope;
        config
    };
    let resuelta = |tope: Option<u64>, ram: Option<Ram>| {
        resolver_en(&con_tope(tope), &modelo, &gpu, ram, None).unwrap()
    };
    for (tope, ram, dice) in [
        (None, ram(6), "reserva_ram_mib"),
        (None, None, "no se ha podido medir"),
        (Some(1), ram(64), "ram_maxima_mib es 1"),
    ] {
        let resolucion = resuelta(tope, ram);
        assert_eq!(resolucion.en_cpu, EnCpu::default());
        assert_eq!(resolucion.capas, 7, "seis capas y la salida");
        let aviso = resolucion.aviso;
        assert_eq!(aviso.matches(LA_FRASE).count(), 1, "{aviso}");
        assert!(aviso.contains(dice), "falta «{dice}»: {aviso}");
    }
    let movidos = resuelta(None, ram(64));
    assert_eq!(movidos.en_cpu.expertos, 2);
    assert!(!movidos.aviso.contains(LA_FRASE), "{}", movidos.aviso);
    let entero = resolver_en(&auto(), &modelo, &tarjeta(12 * MIB), None, None).unwrap();
    assert!(!entero.aviso.contains(LA_FRASE), "{}", entero.aviso);
}

/// Los puntos de la rejilla: tarjeta entera y libre, RAM, tope de RAM, tope de tarjeta y capas.
fn rejilla() -> Vec<(Gpu, Option<Ram>, MotorConfig)> {
    let mut puntos = Vec::new();
    for vram in [
        0,
        200 * KIB,
        MIB,
        3 * MIB / 2,
        2 * MIB,
        3 * MIB,
        4 * MIB,
        8 * MIB,
        12 * MIB,
    ] {
        for libre in [vram, vram / 2] {
            for ram in [None, ram(5), ram(6), ram(8), ram(64)] {
                for tope in [None, Some(0), Some(3)] {
                    for (capas, vram_maxima) in [
                        (CapasGpu::Auto, None),
                        (CapasGpu::Auto, Some(3)),
                        (CapasGpu::Fijas(5), None),
                        (CapasGpu::Fijas(9), Some(3)),
                    ] {
                        let mut config = auto();
                        config.ram_maxima_mib = tope;
                        config.capas_gpu = capas;
                        config.vram_maxima_mib = vram_maxima;
                        let mut gpu = tarjeta(vram);
                        gpu.vram_libre = libre;
                        puntos.push((gpu, ram, config));
                    }
                }
            }
        }
    }
    puntos
}

/// Con `"auto"`, nada que se cargue sin mover expertos deja de cargarse; y cuando no se mueve
/// ninguno, el veredicto y las capas son los mismos que con cero. Con la medida del banco, igual.
#[test]
fn auto_carga_todo_lo_que_se_carga_sin_mover_expertos() {
    let (_d, denso) = gguf_de_juguete();
    let (_d2, de_expertos) = gguf_de_expertos();
    let (_d3, sin_calcular) = gguf_de_juguete_de("kimi-linear");
    let (mut igual, mut movidos, mut ganados, mut retenidos) = (0, 0, 0, 0);
    for (gpu, ram, config) in rejilla() {
        let mut cero = config.clone();
        cero.reparto.expertos_en_cpu = Some(CapasEnCpu::Fijas(0));
        let medida = medida_con(4, &cero, EnCpu::default());
        for modelo in [&denso, &de_expertos, &sin_calcular] {
            let punto = format!(
                "{} con {gpu:?}, {ram:?}, tope {:?}, {:?} y {:?}",
                modelo.display(),
                config.ram_maxima_mib,
                config.capas_gpu,
                config.vram_maxima_mib
            );
            for medida in [None, Some(&medida)] {
                let antes = se_carga(&cero, modelo, &gpu, ram, medida);
                let ahora = se_carga(&config, modelo, &gpu, ram, medida);
                match (antes, ahora) {
                    (Some(_), None) => panic!("dejó de cargarse {punto}"),
                    (None, Some(_)) => ganados += 1,
                    (Some(antes), Some(ahora)) if ahora.en_cpu.expertos == 0 => {
                        assert_eq!(antes.capas, ahora.capas, "{punto}");
                        retenidos += usize::from(ahora.aviso.contains("no se mueven expertos"));
                        igual += 1;
                    }
                    (Some(_), Some(_)) => movidos += 1,
                    (None, None) => {}
                }
            }
            let para = |config: &MotorConfig| RamParaElModelo::nueva(config, ram);
            let veredicto = cabida_en_el_equipo(&config, modelo, &gpu, para(&config)).cabida;
            if !matches!(
                veredicto,
                Cabida::ConExpertosEnLaRam { .. } | Cabida::InsuficienteConExpertos { .. }
            ) {
                let de_siempre = cabida_en_el_equipo(&cero, modelo, &gpu, para(&cero)).cabida;
                assert_eq!(veredicto, de_siempre, "{punto}");
            }
        }
    }
    // Sin esto, la rejilla podría no pasar por ninguno de los casos y salir verde.
    for (cuantos, que) in [
        (igual, "sin mover expertos"),
        (retenidos, "sin moverlos por falta de RAM"),
        (movidos, "con expertos en la RAM"),
        (ganados, "que antes no se cargaban"),
    ] {
        assert!(cuantos > 10, "solo {cuantos} puntos {que}");
    }
}

/// Un número escrito mayor que cero carga lo mismo sea cual sea la RAM del equipo: sin tope, la RAM
/// solo da un aviso.
#[test]
fn un_numero_escrito_no_depende_de_la_ram_del_equipo() {
    let (_dir, modelo) = gguf_de_expertos();
    for (gpu, _, mut config) in rejilla() {
        if config.ram_maxima_mib.is_some() {
            continue;
        }
        config.reparto.expertos_en_cpu = Some(CapasEnCpu::Fijas(5));
        let sin_medir = se_carga(&config, &modelo, &gpu, None, None);
        for ram in [ram(5), ram(8), ram(64)] {
            assert_eq!(
                se_carga(&config, &modelo, &gpu, ram, None),
                sin_medir,
                "{gpu:?} con {ram:?}"
            );
        }
    }
}

/// Una medida tomada con algo en la CPU no vale para una configuración que no lo tiene: pediría
/// unas capas que no caben. Vale con el mismo reparto, y al revés tampoco se cruza.
#[test]
fn la_medida_del_banco_vale_solo_con_el_mismo_reparto() {
    const DE_LA_MEDIDA: u32 = 42;
    let (_dir, modelo) = gguf_de_juguete();
    let gpu = tarjeta(64 * MIB);
    let con = |cambio: &dyn Fn(&mut MotorConfig)| {
        let mut config = auto();
        cambio(&mut config);
        config
    };
    let repartos = [
        con(&|_| ()),
        con(&|c| c.reparto.ffn_en_cpu = CapasEnCpu::Fijas(2)),
        con(&|c| c.reparto.cache_en_cpu = true),
        con(&|c| c.reparto.tensores_en_cpu = vec!["output".into()]),
        con(&|c| c.reparto.cache_k = Some("q4_0".into())),
        con(&|c| c.reparto.cache_v = Some("q4_0".into())),
    ];
    for (i, al_medir) in repartos.iter().enumerate() {
        let en_cpu = resolver_en(al_medir, &modelo, &gpu, ram(64), None)
            .unwrap()
            .en_cpu;
        let medida = medida_con(DE_LA_MEDIDA, al_medir, en_cpu);
        for (j, al_cargar) in repartos.iter().enumerate() {
            let capas = resolver_en(al_cargar, &modelo, &gpu, ram(64), Some(&medida))
                .unwrap()
                .capas;
            assert_eq!(
                capas == DE_LA_MEDIDA,
                i == j,
                "medida con {:?} y cargada con {:?}",
                al_medir.reparto,
                al_cargar.reparto
            );
        }
    }
}

/// Un modelo denso no tiene expertos que mover: con `"auto"` todo sale como con cero, sea cual sea
/// la tarjeta y la RAM.
#[test]
fn un_modelo_denso_sale_igual_con_auto_que_con_cero() {
    let (_dir, modelo) = gguf_de_juguete();
    let cero = config_con_expertos(CapasEnCpu::Fijas(0));
    for vram in [0, MIB, 11 * 256 * KIB, 4 * MIB, 5 * MIB, 64 * MIB] {
        for ram in [None, ram(5), ram(64)] {
            assert_eq!(
                cabida(&auto(), &modelo, vram, ram),
                cabida(&cero, &modelo, vram, ram),
                "tarjeta de {vram}"
            );
        }
        assert_eq!(
            resolver(&auto(), &modelo, Some(&tarjeta(vram)), None),
            resolver(&cero, &modelo, Some(&tarjeta(vram)), None),
            "tarjeta de {vram}"
        );
    }
}

/// Un número de expertos en un modelo que no los tiene no manda nada a la RAM: ni cuenta como
/// reparto ni invalida la medida.
#[test]
fn un_numero_de_expertos_en_un_modelo_denso_no_reparte_nada() {
    let (_dir, modelo) = gguf_de_juguete();
    let config = config_con_expertos(CapasEnCpu::Fijas(3));
    let resolucion = resolver(&config, &modelo, Some(&tarjeta(64 * MIB)), None).unwrap();
    assert_eq!(resolucion.en_cpu, EnCpu::default());
    assert_eq!(cabida(&config, &modelo, 64 * MIB, ram(64)), Cabida::Entero);
}

/// Si ni sin expertos sube una capa, no se mueve ninguno: la carga es la de siempre, en la CPU.
#[test]
fn si_no_sube_ni_una_capa_no_se_mueve_ningun_experto() {
    let (_dir, modelo) = gguf_de_expertos();
    let cero = config_con_expertos(CapasEnCpu::Fijas(0));
    let poca = tarjeta(200 * KIB);
    let resolucion = resolver(&auto(), &modelo, Some(&poca), None).unwrap();
    assert_eq!(resolucion.en_cpu, EnCpu::default());
    assert_eq!(Ok(resolucion), resolver(&cero, &modelo, Some(&poca), None));
}

/// Con una arquitectura cuya memoria no se calcula, `"auto"` no reparte nada: no pide un número en
/// `capas_gpu`, las capas las sigue ajustando `llama-server` y la cabida es la misma que con cero.
#[test]
fn sin_calcular_la_memoria_auto_sigue_con_el_ajuste_del_motor() {
    let (_dir, modelo) = gguf_de_juguete_de("kimi-linear");
    let cero = config_con_expertos(CapasEnCpu::Fijas(0));
    for vram in [MIB, 5 * MIB / 2, 8 * MIB, 64 * MIB] {
        let resolucion = resolver(&auto(), &modelo, Some(&tarjeta(vram)), None).unwrap();
        assert!(
            matches!(resolucion.capas, CapasPedidas::AjustaElMotor { .. }),
            "{resolucion:?}"
        );
        assert_eq!(resolucion.en_cpu, EnCpu::default());
        for ram in [None, ram(5), ram(64)] {
            assert_eq!(
                cabida(&auto(), &modelo, vram, ram),
                cabida(&cero, &modelo, vram, ram),
                "tarjeta de {vram}"
            );
        }
    }
}

fn medida(capas: u32, expertos_en_cpu: u32) -> MedidaDelBanco {
    MedidaDelBanco {
        capas,
        vram_ocupada_mib: 1,
        contexto: 512,
        cache_kv: "q8_0".to_string(),
        paralelo: 1,
        reparto: RepartoMedido {
            expertos_en_cpu,
            ..Default::default()
        },
    }
}

/// La medida del banco vale con `"auto"` si lo que se resuelve es lo mismo que cuando se midió: en
/// un modelo denso o que cabe entero, nada en la RAM; con expertos en ella, los mismos.
#[test]
fn la_medida_del_banco_vale_solo_con_el_mismo_reparto_de_expertos() {
    let (_dir, denso) = gguf_de_juguete();
    let (_dir2, expertos) = gguf_de_expertos();
    // Unas capas que el cálculo no daría nunca aquí, para saber que salen de la medida.
    const DE_LA_MEDIDA: u32 = 42;
    let capas = |modelo: &Path, vram: u64, medida: &MedidaDelBanco| {
        let resolucion = resolver(&auto(), modelo, Some(&tarjeta(vram)), Some(medida)).unwrap();
        (resolucion.capas.numero(), resolucion.en_cpu.expertos)
    };
    let sin_reparto = medida(DE_LA_MEDIDA, 0);
    let con_dos = medida(DE_LA_MEDIDA, 2);
    assert_eq!(
        capas(&denso, 64 * MIB, &sin_reparto),
        (Some(DE_LA_MEDIDA), 0)
    );
    assert_eq!(
        capas(&expertos, 12 * MIB, &sin_reparto),
        (Some(DE_LA_MEDIDA), 0)
    );
    assert_eq!(
        capas(&expertos, 8 * MIB, &con_dos),
        (Some(DE_LA_MEDIDA), 2),
        "se midió con los mismos dos"
    );
    // Siete capas, cinco del modelo y la salida, sin reparto: no dice que quepa entero.
    assert_eq!(
        capas(&expertos, 8 * MIB, &medida(7, 0)),
        (Some(CAPAS + 1), 2),
        "se midió sin reparto y ahora hay dos capas con los expertos en la RAM"
    );
    assert_eq!(
        capas(&expertos, 12 * MIB, &con_dos),
        (Some(CAPAS + 1), 0),
        "se midió con reparto y ahora cabe entero"
    );
    assert_eq!(capas(&expertos, 3 * MIB, &con_dos), (Some(CAPAS + 1), 7));
}

/// El aviso de la medida dice también los expertos que van a la RAM.
#[test]
fn el_aviso_de_la_medida_dice_los_expertos_que_van_a_la_ram() {
    let (_dir, modelo) = gguf_de_expertos();
    let aviso = |vram: u64, medida: &MedidaDelBanco| {
        resolver(&auto(), &modelo, Some(&tarjeta(vram)), Some(medida))
            .unwrap()
            .aviso
    };
    let con_dos = aviso(8 * MIB, &medida(9, 2));
    assert!(con_dos.contains("midió el banco"), "{con_dos}");
    assert!(
        con_dos.contains("los expertos de las 2 primeras capas"),
        "{con_dos}"
    );
    let sin_reparto = aviso(12 * MIB, &medida(9, 0));
    assert!(!sin_reparto.contains("expertos"), "{sin_reparto}");
}

/// Lo que el banco cargó entero en la tarjeta no vale con un `vram_maxima_mib` en el que no cabe: se
/// mueven los expertos que hagan falta para no pasar de él.
#[test]
fn la_medida_de_una_carga_entera_respeta_el_tope_de_vram() {
    let (_dir, modelo) = gguf_de_expertos();
    let entera = MedidaDelBanco {
        vram_ocupada_mib: 9,
        ..medida(9, 0)
    };
    let expertos = |tope: Option<u64>| {
        let mut config = auto();
        config.vram_maxima_mib = tope;
        resolver(&config, &modelo, Some(&tarjeta(12 * MIB)), Some(&entera))
            .unwrap()
            .en_cpu
            .expertos
    };
    assert_eq!(expertos(None), 0);
    assert_eq!(expertos(Some(8)), 2);
}

/// La lista dice qué puede llevar el equipo, no lo que se cargará ahora: con un número en
/// `capas_gpu`, si esas capas caben se mira también con la tarjeta entera, no con lo que quede libre.
#[test]
fn con_capas_escritas_la_lista_cuenta_con_la_tarjeta_entera() {
    let (_dir, modelo) = gguf_de_expertos();
    let mut config = auto_escrito();
    config.capas_gpu = CapasGpu::Fijas(5);
    // Las cinco capas piden 5 079 040 bytes: caben en la tarjeta entera y no en la mitad libre. Los
    // dos expertos que haría falta mover no caben en el MiB que da la RAM.
    let libre = tarjeta(8 * MIB);
    let ocupada = Gpu {
        vram_libre: 4 * MIB,
        ..libre.clone()
    };
    let cabida_con = |gpu: &Gpu| {
        cabida_en_el_equipo(
            &config,
            &modelo,
            gpu,
            RamParaElModelo::nueva(&config, ram(5)),
        )
    };
    assert!(matches!(
        cabida_con(&libre).expertos_que_no_caben,
        Some(ExpertosQueNoCaben::NoSeMueven(_))
    ));
    assert_eq!(cabida_con(&ocupada), cabida_con(&libre));
}

/// Quien escribió `capas_gpu` no ve cambiar su carga si sus capas caben con los expertos dentro;
/// si no caben, `"auto"` deja fuera los que hagan falta.
#[test]
fn con_capas_escritas_los_expertos_solo_se_mueven_si_esas_capas_no_caben() {
    let (_dir, modelo) = gguf_de_expertos();
    let con_margen = |margen: u64, capas: u32, vram: u64, tope: Option<u64>| {
        let mut config = auto();
        config.margen_vram_mib = margen;
        config.capas_gpu = CapasGpu::Fijas(capas);
        config.vram_maxima_mib = tope;
        let resolucion = resolver(&config, &modelo, Some(&tarjeta(vram)), None).unwrap();
        assert_eq!(resolucion.capas, capas, "el número se respeta");
        resolucion.en_cpu.expertos
    };
    let expertos = |capas, vram, tope| con_margen(0, capas, vram, tope);
    // Con 5 suben cuatro capas y la salida: 5 079 040 bytes.
    assert_eq!(expertos(5, 8 * MIB, None), 0);
    assert_eq!(expertos(5, 12 * MIB, Some(8)), 0);
    assert_eq!(expertos(9, 8 * MIB, None), 2);
    assert_eq!(expertos(9, 12 * MIB, Some(8)), 2);
    // El margen también tiene que caber: con 3 MiB caben en 8, y con 4 ya no.
    assert_eq!(con_margen(3, 5, 8 * MIB, None), 0);
    assert!(con_margen(4, 5, 8 * MIB, None) > 0);
}

/// Un `vram_maxima_mib` mayor que la tarjeta no la agranda: si las capas escritas no caben en ella,
/// `"auto"` mueve los mismos expertos que con un tope igual a la tarjeta.
#[test]
fn un_tope_mayor_que_la_tarjeta_no_impide_mover_expertos() {
    let (_dir, modelo) = gguf_de_expertos();
    let gpu = tarjeta(8 * MIB);
    let con = |tope: Option<u64>, expertos: CapasEnCpu| {
        let mut config = config_con_expertos(expertos);
        config.capas_gpu = CapasGpu::Fijas(9);
        config.vram_maxima_mib = tope;
        resolver(&config, &modelo, Some(&gpu), None).unwrap()
    };
    for tope in [None, Some(8), Some(9), Some(9999)] {
        let resolucion = con(tope, CapasEnCpu::Auto);
        assert_eq!(resolucion.capas, 9, "tope {tope:?}");
        assert_eq!(resolucion.en_cpu.expertos, 2, "tope {tope:?}");
        assert!(
            resolucion.aviso.contains("los expertos de las 2 primeras"),
            "tope {tope:?}: {}",
            resolucion.aviso
        );
    }
    // Sin repartir, el número escrito se respeta como siempre con un tope que no limita.
    let sin_mover = con(Some(9999), CapasEnCpu::Fijas(0));
    assert_eq!(sin_mover.capas, 9);
    assert_eq!(sin_mover.en_cpu, EnCpu::default());
}

/// Con un tope, unas capas escritas que caben en él se piden con sus expertos dentro aunque ahora
/// no haya tanta memoria libre: el tope es la memoria con la que se cuenta.
#[test]
fn las_capas_escritas_que_caben_en_el_tope_no_mueven_expertos() {
    let (_dir, modelo) = gguf_de_expertos();
    let mut config = auto();
    // Cinco capas y la salida: algo más de 6 MiB. El modelo entero no cabe en el tope.
    config.capas_gpu = CapasGpu::Fijas(6);
    config.vram_maxima_mib = Some(8);
    let mut gpu = tarjeta(12 * MIB);
    gpu.vram_libre = 5 * MIB;
    let resolucion = resolver(&config, &modelo, Some(&gpu), None).unwrap();
    assert_eq!(resolucion.capas, 6);
    assert_eq!(resolucion.en_cpu.expertos, 0);
}

/// Si el banco cargó el modelo entero en la tarjeta sin mover expertos, `"auto"` no mueve ninguno
/// aunque el cálculo, que es una estimación, diga que no cabe. Vale también con las capas escritas.
#[test]
fn lo_que_el_banco_midio_entero_en_la_tarjeta_no_mueve_expertos() {
    let (_dir, modelo) = gguf_de_expertos();
    let gpu = tarjeta(8 * MIB);
    let con = |config: &MotorConfig, medida: &MedidaDelBanco| {
        let resolucion = resolver(config, &modelo, Some(&gpu), Some(medida)).unwrap();
        (resolucion.capas.numero(), resolucion.en_cpu.expertos)
    };
    let mut escritas = auto();
    escritas.capas_gpu = CapasGpu::Fijas(9);
    for config in [auto(), escritas.clone()] {
        assert_eq!(con(&config, &medida(9, 0)), (Some(9), 0), "entero");
        // Con ocho sube la salida y siete capas: no es entero.
        assert_eq!(con(&config, &medida(8, 0)), (Some(9), 2), "en parte");
        // Lo que ocupó ya no cabe en la tarjeta.
        let mut mayor = medida(9, 0);
        mayor.vram_ocupada_mib = 9;
        assert_eq!(con(&config, &mayor), (Some(9), 2), "no cabe");
        // Se midió con otro contexto.
        let mut otro = medida(9, 0);
        otro.contexto = 1024;
        assert_eq!(con(&config, &otro), (Some(9), 2), "otro contexto");
    }
    let aviso = resolver(&auto(), &modelo, Some(&gpu), Some(&medida(9, 0)))
        .unwrap()
        .aviso;
    assert!(aviso.contains("midió el banco"), "{aviso}");
    assert!(!aviso.contains("expertos"), "{aviso}");
}

/// Con `"auto"` escrito, un modelo que sin mover los expertos no se cargaría los mueve aunque no
/// quepan en la RAM o no se sepa cuánta hay, como la 1.7.1, y la lista lo cuenta. El de fábrica no
/// pasa nunca de la RAM del equipo.
#[test]
fn con_auto_escrito_no_se_pierde_lo_que_solo_carga_con_los_expertos_en_la_ram() {
    let (_dir, modelo) = gguf_de_expertos();
    // Con 4 MiB de tarjeta solo suben tres capas enteras, y hacen falta algo más de 6 MiB de RAM.
    let gpu = tarjeta(4 * MIB);
    let casos = [
        (
            ram(6),
            PorQueNoCaben::PasanDeLaRam {
                necesita_mib: 7,
                maximo_mib: 2,
            },
        ),
        (None, PorQueNoCaben::RamSinMedir { necesita_mib: 7 }),
    ];
    for (ram, por_que) in casos {
        let en = |config: &MotorConfig| {
            let para = RamParaElModelo::nueva(config, ram);
            cabida_en_el_equipo(config, &modelo, &gpu, para)
        };
        let escrito = en(&auto_escrito());
        assert_eq!(
            escrito.expertos_que_no_caben,
            Some(ExpertosQueNoCaben::SeMueven(por_que))
        );
        assert_eq!(escrito.cabida, con_expertos(8, 6, 6));
        let carga = se_carga(&auto_escrito(), &modelo, &gpu, ram, None).expect("se cargaba");
        assert_eq!((carga.capas.numero(), carga.en_cpu.expertos), (Some(9), 6));
        let de_fabrica = en(&auto());
        assert_eq!(
            de_fabrica.expertos_que_no_caben,
            Some(ExpertosQueNoCaben::NoSeMueven(por_que))
        );
        assert_eq!(de_fabrica.cabida, insuficiente(3));
        assert_eq!(se_carga(&auto(), &modelo, &gpu, ram, None), None);
    }
}

/// Si sin mover expertos el modelo se carga, el `"auto"` escrito tampoco pasa de la RAM. Y el tope
/// de `ram_maxima_mib` manda siempre.
#[test]
fn con_auto_escrito_solo_se_pasa_de_la_ram_si_no_hay_otra_forma() {
    let (_dir, modelo) = gguf_de_expertos();
    let config = auto_escrito();
    let carga = se_carga(&config, &modelo, &tarjeta(8 * MIB), ram(6), None).unwrap();
    assert_eq!((carga.capas.numero(), carga.en_cpu.expertos), (Some(7), 0));
    // Con 1 MiB de tarjeta no se atiende ni moviéndolos todos: el motivo es el de no moverlos.
    let para = RamParaElModelo::nueva(&config, ram(6));
    let ni_moviendolos = cabida_en_el_equipo(&config, &modelo, &tarjeta(MIB), para);
    assert!(matches!(
        ni_moviendolos.expertos_que_no_caben,
        Some(ExpertosQueNoCaben::NoSeMueven(_))
    ));
    let mut con_tope = config;
    con_tope.ram_maxima_mib = Some(1);
    for ram in [None, ram(6), ram(64)] {
        assert_eq!(
            se_carga(&con_tope, &modelo, &tarjeta(4 * MIB), ram, None),
            None
        );
    }
}

/// Si los expertos pasan del tope de `ram_maxima_mib`, no se mueven ni con el `"auto"` escrito y
/// unas capas que ahora no caben: moverlos solo serviría para que el tope impidiera la carga.
#[test]
fn con_auto_escrito_lo_que_pasa_del_tope_de_ram_no_se_mueve() {
    let (_dir, modelo) = gguf_de_expertos();
    let mut config = auto_escrito();
    config.capas_gpu = CapasGpu::Fijas(9);
    config.ram_maxima_mib = Some(3);
    // Con la tarjeta entera bastan dos, que caben en el tope; con lo libre harían falta seis.
    let mut gpu = tarjeta(8 * MIB);
    gpu.vram_libre = 4 * MIB;
    let carga = se_carga(&config, &modelo, &gpu, ram(64), None).expect("el tope no la impide");
    assert_eq!((carga.capas.numero(), carga.en_cpu.expertos), (Some(9), 0));
}

/// Las capas escritas en `capas_gpu` no se bajan solas: si con los expertos dentro no caben en la
/// tarjeta, no moverlos dejaría sin cargar lo que cargaba. Con el `"auto"` de fábrica nada cambia
/// respecto a no repartir.
#[test]
fn con_auto_escrito_las_capas_escritas_que_no_caben_mueven_los_expertos() {
    let (_dir, modelo) = gguf_de_expertos();
    let gpu = tarjeta(8 * MIB);
    let carga = |mut config: MotorConfig, tope: Option<u64>| {
        config.capas_gpu = CapasGpu::Fijas(9);
        config.vram_maxima_mib = tope;
        let carga = se_carga(&config, &modelo, &gpu, ram(6), None).unwrap();
        (carga.capas.numero(), carga.en_cpu.expertos)
    };
    // Un tope mayor que la tarjeta no baja las capas.
    for tope in [None, Some(9999)] {
        assert_eq!(carga(auto_escrito(), tope), (Some(9), 2), "tope {tope:?}");
        assert_eq!(carga(auto(), tope), (Some(9), 0), "tope {tope:?}");
    }
    // Con uno que las baja a lo que cabe, no hace falta moverlos.
    assert_eq!(carga(auto_escrito(), Some(8)), (Some(7), 0));
}

/// Con `"auto"` escrito y sin tope de RAM, que un modelo se cargue no depende de la RAM del equipo,
/// como en la 1.7.1; y si con RAM de sobra cabía en la tarjeta, sin ella también.
#[test]
fn con_auto_escrito_la_ram_del_equipo_no_quita_ningun_modelo() {
    let (_dir, modelo) = gguf_de_expertos();
    let mut sin_caber = 0;
    for (gpu, _, mut config) in rejilla() {
        config.reparto.expertos_en_cpu = Some(CapasEnCpu::Auto);
        if config.ram_maxima_mib.is_some() {
            continue;
        }
        let cabe_en_la_tarjeta = |carga: &Resolucion| {
            carga
                .capas
                .numero()
                .and_then(|capas| vram_calculada(&config, &modelo, capas, carga.en_cpu))
                .is_some_and(|vram| vram <= gpu.vram_libre)
        };
        let con_ram = se_carga(&config, &modelo, &gpu, ram(64), None);
        for poca in [None, ram(5), ram(6), ram(8)] {
            let punto = format!("{gpu:?}, {poca:?} y {:?}", config.capas_gpu);
            let ahora = se_carga(&config, &modelo, &gpu, poca, None);
            assert_eq!(ahora.is_some(), con_ram.is_some(), "{punto}");
            if con_ram.as_ref().is_some_and(cabe_en_la_tarjeta) {
                assert!(ahora.as_ref().is_some_and(cabe_en_la_tarjeta), "{punto}");
            }
            let para = RamParaElModelo::nueva(&config, poca);
            let decision = cabida_en_el_equipo(&config, &modelo, &gpu, para).expertos_que_no_caben;
            sin_caber += usize::from(matches!(decision, Some(ExpertosQueNoCaben::SeMueven(_))));
        }
    }
    assert!(sin_caber > 10, "solo {sin_caber} puntos sin caber");
}

/// Con un tope y un número en `capas_gpu`, el aviso cuenta con la misma memoria que la carga, que
/// es el tope y no la libre: nombra los expertos que se mueven de verdad.
#[test]
fn el_aviso_de_las_capas_escritas_cuenta_con_el_tope_como_la_carga() {
    let (_dir, modelo) = gguf_de_expertos();
    let resuelta = |capas: u32, tope: u64, total: u64, libre: u64| {
        let mut config = auto();
        config.capas_gpu = CapasGpu::Fijas(capas);
        config.vram_maxima_mib = Some(tope);
        let mut gpu = tarjeta(total * MIB);
        gpu.vram_libre = libre * MIB;
        resolver(&config, &modelo, Some(&gpu), None).unwrap()
    };
    // Con 3 MiB libres harían falta siete; con los 8 del tope, dos.
    for (capas, tope, total, libre, dice) in [
        (9, 8, 12, 3, "el tope de 8 MiB de vram_maxima_mib"),
        (9, 8, 12, 12, "el tope de 8 MiB de vram_maxima_mib"),
        (9, 9999, 8, 3, "en total"),
    ] {
        let Resolucion { aviso, en_cpu, .. } = resuelta(capas, tope, total, libre);
        assert_eq!(en_cpu.expertos, 2);
        for dice in ["sus 8 capas caben", "de las 2 primeras capas", dice] {
            assert!(aviso.contains(dice), "falta «{dice}»: {aviso}");
        }
        assert!(!aviso.contains("libres"), "{aviso}");
    }
    let sin_mover = resuelta(6, 8, 12, 5);
    assert_eq!(sin_mover.en_cpu.expertos, 0);
    assert!(!sin_mover.aviso.contains("expertos"), "{}", sin_mover.aviso);
}
