//! Cómo se cuenta cada fila de la tabla: de qué modelo base sale, dónde cabe y en qué destaca.
//!
//! Puro: recibe lo ya leído y lo ya medido, y no toca red, disco ni reloj.

use std::collections::BTreeMap;

use crate::revision::catalogo::ModeloDeLaLista;
use crate::unidades::BYTES_POR_MIB;

/// La etiqueta con la que un repositorio de GGUF dice de qué modelo es la cuantización:
/// `base_model:quantized:mistralai/Devstral-Small-2507`, en las respuestas reales del 28/11/2026.
const PREFIJO_DEL_MODELO_BASE: &str = "base_model:quantized:";

/// Las etiquetas de Hugging Face de los modelos de mezcla de expertos.
const ETIQUETAS_DE_EXPERTOS: [&str; 2] = ["moe", "mixture-of-experts"];
/// En qué acaba la etiqueta que Hugging Face pone con el `model_type` de `transformers` de muchos de
/// ellos: `qwen4_moe`, `qwen3_5_moe`. No basta con que la lleve dentro: `granitemoehybrid` está
/// también en modelos densos.
const FINAL_DE_ETIQUETA_DE_EXPERTOS: &str = "_moe";
/// Las arquitecturas que solo pueden ser de expertos, aunque su nombre no lo diga: llama.cpp no carga
/// ninguna sin ellos, porque lo comprueba o porque exige sus tensores
/// (https://github.com/ggml-org/llama.cpp/tree/b13368/src/models). Las que admiten las dos cosas no
/// están aquí, sino en [`ARQUITECTURAS_CON_Y_SIN_EXPERTOS`].
const ARQUITECTURAS_DE_EXPERTOS: [&str; 32] = [
    "arctic",
    "dbrx",
    "deepseek",
    "deepseek2",
    "deepseek2-ocr",
    "deepseek32",
    "deepseek4",
    "deepseek41",
    "dots1",
    "dots3note",
    "flint",
    "glm-dsa",
    "glm5-next",
    "gpt-oss",
    "grok",
    "hy_v4",
    "hy_v4_flash",
    "inkling2",
    "inkling2_loop",
    "kimi-k3",
    "kimi-linear",
    "laguna",
    "llama4",
    "maion-coder",
    "maple",
    "mellum",
    "minimax-m2",
    "minimax-m3",
    "mistral-large4",
    "qwen3next",
    "rnd1",
    "xing4_0",
];
/// Las que llama.cpp carga con expertos y sin ellos: `gemma4` es la del 26B-A4B y la del
/// 31B, que es denso. De estas solo se sabe si además lo dice el nombre ([`tiene_nombre_de_expertos`]).
const ARQUITECTURAS_CON_Y_SIN_EXPERTOS: [&str; 5] =
    ["gemma4", "granitehybrid", "llama", "mistral3", "qwen4exp"];
/// Lo que lleva en el nombre la arquitectura de muchos de ellos: `qwen3moe`, `glm4moe`
/// (`LLM_ARCH_NAMES`, https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-arch.cpp).
const EXPERTOS_EN_LA_ARQUITECTURA: &str = "moe";

/// Dónde cabe un fichero, estimado por su tamaño. Las cifras van en MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DondeCabe {
    EnteroEnLaTarjeta,
    /// Lo que no cabe en la tarjeta va a la RAM, dentro del tope.
    ConRam {
        en_ram_mib: u64,
    },
    /// Sin tope de RAM no se sabe si cabe: lo que sobra de la tarjeta iría a la RAM.
    EnParteSinTope {
        en_ram_mib: u64,
    },
    NoCabe {
        falta_mib: u64,
    },
}

/// La RAM que cuenta al decir dónde cabe un fichero, en MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RamDelEquipo {
    /// El tope del usuario, ya recortado; vale para cualquier modelo.
    pub tope: Option<u64>,
    /// Sin tope, lo que puede ir a ella de un modelo de mezcla de expertos.
    pub para_los_expertos: Option<u64>,
}

/// Si es seguro que el modelo es de mezcla de expertos, por lo que dice Hugging Face: sus etiquetas, su
/// arquitectura o, si esa admite las dos cosas, alguno de sus `nombres` (el del repositorio y el del
/// modelo base). Si no es seguro se cuenta como denso, que promete menos: el encaje lo mira en el
/// fichero al descargarlo.
pub fn es_de_expertos(etiquetas: &[String], arquitectura: Option<&str>, nombres: &[&str]) -> bool {
    let por_etiqueta = etiquetas.iter().any(|etiqueta| {
        let etiqueta = etiqueta.to_ascii_lowercase();
        ETIQUETAS_DE_EXPERTOS.contains(&etiqueta.as_str())
            || etiqueta.ends_with(FINAL_DE_ETIQUETA_DE_EXPERTOS)
    });
    let por_arquitectura = arquitectura.is_some_and(|arquitectura| {
        arquitectura.contains(EXPERTOS_EN_LA_ARQUITECTURA)
            || ARQUITECTURAS_DE_EXPERTOS.contains(&arquitectura)
            || (ARQUITECTURAS_CON_Y_SIN_EXPERTOS.contains(&arquitectura)
                && nombres
                    .iter()
                    .any(|nombre| tiene_nombre_de_expertos(nombre)))
    });
    por_etiqueta || por_arquitectura
}

/// Si el nombre dice cuántos parámetros tiene y cuántos usa a la vez, como `Qwen4-35B-A3B`: 35 000
/// millones, y 3000 millones activos.
fn tiene_nombre_de_expertos(nombre: &str) -> bool {
    let palabras: Vec<String> = nombre
        .split(['-', '_', '/', ' '])
        .map(str::to_ascii_lowercase)
        .collect();
    palabras.windows(2).any(|dos| {
        let activos = dos[1].strip_prefix('a');
        son_miles_de_millones(&dos[0]) && activos.is_some_and(son_miles_de_millones)
    })
}

/// `35b` o `1.5b`.
fn son_miles_de_millones(palabra: &str) -> bool {
    palabra.strip_suffix('b').is_some_and(|cifra| {
        cifra.starts_with(|c: char| c.is_ascii_digit()) && cifra.parse::<f64>().is_ok()
    })
}

/// De qué modelo es un repositorio: su etiqueta `base_model:quantized:`, o él mismo si no la
/// lleva.
pub fn modelo_base(modelo: &ModeloDeLaLista) -> String {
    modelo
        .etiquetas
        .iter()
        .find_map(|etiqueta| etiqueta.strip_prefix(PREFIJO_DEL_MODELO_BASE))
        .filter(|base| !base.is_empty())
        .unwrap_or(&modelo.id)
        .to_string()
}

/// Dónde cabe un fichero de `tamano` bytes, con lo que cabe en la tarjeta
/// (`Criterios::cabe_en_la_tarjeta_mib`) y el tope de RAM, si lo hay, en MiB.
pub fn donde_cabe(tamano: u64, en_la_tarjeta_mib: u64, tope_de_ram_mib: Option<u64>) -> DondeCabe {
    let tamano_mib = tamano.div_ceil(BYTES_POR_MIB);
    let Some(en_ram_mib) = tamano_mib.checked_sub(en_la_tarjeta_mib).filter(|&r| r > 0) else {
        return DondeCabe::EnteroEnLaTarjeta;
    };
    match tope_de_ram_mib {
        None => DondeCabe::EnParteSinTope { en_ram_mib },
        Some(tope) if en_ram_mib <= tope => DondeCabe::ConRam { en_ram_mib },
        Some(tope) => DondeCabe::NoCabe {
            falta_mib: en_ram_mib - tope,
        },
    }
}

/// Como [`donde_cabe`], con lo que cambia en un modelo de mezcla de expertos: sin tope, lo que no
/// cabe en la tarjeta va a la RAM que el equipo puede dar. Si no cabe en ella, no se mueven
/// expertos y va en parte, como un modelo denso.
pub fn donde_cabe_con_expertos(
    tamano: u64,
    en_la_tarjeta_mib: u64,
    de_expertos: bool,
    ram: RamDelEquipo,
) -> DondeCabe {
    let de_siempre = donde_cabe(tamano, en_la_tarjeta_mib, ram.tope);
    match (&de_siempre, ram.para_los_expertos) {
        (DondeCabe::EnParteSinTope { en_ram_mib }, Some(ram))
            if de_expertos && *en_ram_mib <= ram =>
        {
            DondeCabe::ConRam {
                en_ram_mib: *en_ram_mib,
            }
        }
        _ => de_siempre,
    }
}

/// En qué destaca un modelo, por sus etiquetas y las de `[revision] destaca_en`, sin distinguir
/// mayúsculas y sin repetir. Vacío: no destaca en nada concreto.
pub fn en_que_destaca(etiquetas: &[String], tabla: &BTreeMap<String, String>) -> Vec<String> {
    let mut textos: Vec<String> = Vec::new();
    for (etiqueta, texto) in tabla {
        let la_lleva = etiquetas.iter().any(|e| e.eq_ignore_ascii_case(etiqueta));
        if la_lleva && !textos.contains(texto) {
            textos.push(texto.clone());
        }
    }
    textos
}

/// Las filas agrupadas por modelo base: los grupos, por los likes de su mejor repositorio, y
/// dentro, por los suyos, de más a menos. A igualdad, como llegaron.
pub fn agrupar<T>(
    filas: Vec<T>,
    base: impl Fn(&T) -> &str,
    me_gusta: impl Fn(&T) -> u64,
) -> Vec<(String, Vec<T>)> {
    let mut grupos: Vec<(String, Vec<T>)> = Vec::new();
    for fila in filas {
        match grupos.iter_mut().find(|(b, _)| b == base(&fila)) {
            Some((_, del_grupo)) => del_grupo.push(fila),
            None => grupos.push((base(&fila).to_string(), vec![fila])),
        }
    }
    for (_, del_grupo) in &mut grupos {
        del_grupo.sort_by_key(|fila| std::cmp::Reverse(me_gusta(fila)));
    }
    grupos.sort_by_key(|(_, del_grupo)| std::cmp::Reverse(del_grupo.first().map_or(0, &me_gusta)));
    grupos
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::catalogo::leer_lista;
    use crate::revision::config::ConfigRevision;

    const LISTA_MISTRALAI: &str = include_str!("../pruebas/lista-mistralai.json");
    const MIB: u64 = BYTES_POR_MIB;

    #[test]
    fn t4_el_modelo_base_sale_de_la_etiqueta_quantized_de_una_respuesta_real() {
        let modelos = leer_lista(LISTA_MISTRALAI).unwrap();
        let devstral = modelos
            .iter()
            .find(|m| m.id == "mistralai/Devstral-Small-2507_gguf")
            .unwrap();
        assert_eq!(modelo_base(devstral), "mistralai/Devstral-Small-2507");
    }

    #[test]
    fn t4_sin_la_etiqueta_el_modelo_base_es_el_propio_repositorio() {
        let texto = r#"[{"id":"a/b","tags":["base_model:a/c","base_model:quantized:"]}]"#;
        let modelo = &leer_lista(texto).unwrap()[0];
        assert_eq!(modelo_base(modelo), "a/b");
    }

    #[test]
    fn t4_se_agrupa_por_modelo_base_y_se_ordena_por_likes() {
        let filas = vec![
            ("x", "r1", 5),
            ("y", "r2", 50),
            ("x", "r3", 9),
            ("z", "r4", 9),
        ];
        let grupos = agrupar(filas, |f| f.0, |f| f.2);
        let orden: Vec<(&str, Vec<&str>)> = grupos
            .iter()
            .map(|(base, filas)| (base.as_str(), filas.iter().map(|f| f.1).collect()))
            .collect();
        assert_eq!(
            orden,
            [
                ("y", vec!["r2"]),
                ("x", vec!["r3", "r1"]),
                ("z", vec!["r4"])
            ]
        );
    }

    #[test]
    fn t5_entero_en_la_tarjeta_hasta_lo_justo() {
        assert_eq!(
            donde_cabe(1000 * MIB, 1000, Some(0)),
            DondeCabe::EnteroEnLaTarjeta
        );
        assert_eq!(
            donde_cabe(1000 * MIB, 1000, None),
            DondeCabe::EnteroEnLaTarjeta
        );
    }

    #[test]
    fn t5_un_byte_de_mas_ya_va_a_la_ram() {
        assert_eq!(
            donde_cabe(1000 * MIB + 1, 1000, Some(10)),
            DondeCabe::ConRam { en_ram_mib: 1 }
        );
    }

    #[test]
    fn t5_con_tope_cabe_hasta_el_tope_y_si_no_dice_cuanto_falta() {
        assert_eq!(
            donde_cabe(1500 * MIB, 1000, Some(500)),
            DondeCabe::ConRam { en_ram_mib: 500 }
        );
        assert_eq!(
            donde_cabe(1501 * MIB, 1000, Some(500)),
            DondeCabe::NoCabe { falta_mib: 1 }
        );
    }

    #[test]
    fn t5_sin_tope_de_ram_lo_que_sobra_va_en_parte_a_la_ram() {
        assert_eq!(
            donde_cabe(3000 * MIB, 1000, None),
            DondeCabe::EnParteSinTope { en_ram_mib: 2000 }
        );
    }

    /// De un modelo de expertos, lo que no cabe en la tarjeta va a la RAM del equipo si cabe en
    /// ella, y si no, va en parte, como siempre; con tope, manda el tope, y un modelo denso no
    /// cambia.
    #[test]
    fn de_un_modelo_de_expertos_lo_que_sobra_va_a_la_ram_del_equipo() {
        let ram = |tope, para_los_expertos| RamDelEquipo {
            tope,
            para_los_expertos,
        };
        for (tamano, esperado) in [
            (1000, DondeCabe::EnteroEnLaTarjeta),
            (3000, DondeCabe::ConRam { en_ram_mib: 2000 }),
            (3001, DondeCabe::EnParteSinTope { en_ram_mib: 2001 }),
        ] {
            assert_eq!(
                donde_cabe_con_expertos(tamano * MIB, 1000, true, ram(None, Some(2000))),
                esperado
            );
        }
        assert_eq!(
            donde_cabe_con_expertos(3000 * MIB, 1000, true, ram(Some(500), Some(9000))),
            DondeCabe::NoCabe { falta_mib: 1500 }
        );
        let sin_tope = DondeCabe::EnParteSinTope { en_ram_mib: 2000 };
        assert_eq!(
            donde_cabe_con_expertos(3000 * MIB, 1000, false, ram(None, Some(9000))),
            sin_tope
        );
        assert_eq!(
            donde_cabe_con_expertos(3000 * MIB, 1000, true, ram(None, None)),
            sin_tope,
            "sin medir la RAM o con un número escrito, como siempre"
        );
    }

    #[test]
    fn un_modelo_de_expertos_se_reconoce_por_sus_etiquetas_o_su_arquitectura() {
        let etiquetas = |e: &str| vec!["gguf".to_string(), e.to_string()];
        assert!(es_de_expertos(&etiquetas("MoE"), None, &[]));
        assert!(es_de_expertos(&etiquetas("mixture-of-experts"), None, &[]));
        assert!(es_de_expertos(&etiquetas("qwen4_moe"), None, &[]));
        assert!(es_de_expertos(&[], Some("qwen3moe"), &[]));
        assert!(es_de_expertos(&[], Some("gpt-oss"), &[]));
        assert!(!es_de_expertos(&etiquetas("code"), Some("llama"), &[]));
        assert!(!es_de_expertos(&etiquetas("granitemoehybrid"), None, &[]));
        assert!(!es_de_expertos(&[], None, &[]));
    }

    /// Con `qwen4exp` y `gemma4` hace falta que lo diga el nombre.
    #[test]
    fn con_una_arquitectura_que_admite_los_dos_decide_el_nombre() {
        let es = |arquitectura, nombre| es_de_expertos(&[], Some(arquitectura), &[nombre]);
        assert!(es("qwen4exp", "bartowski/Qwen4-35B-A3B-GGUF"));
        assert!(es("gemma4", "google/gemma-4-26b-a4b-it"));
        for nombre in [
            "google/gemma-4-31B-it",
            "a/Qwen4-35B-GGUF",
            "a/Qwen4-A3B",
            "a/Modelo-7B-Aleb",
            "a/Modelo-B-AB",
        ] {
            assert!(!es("qwen4exp", nombre), "{nombre}");
        }
        // Un denso destilado de uno de expertos puede llevar su nombre.
        assert!(!es("qwen3", "a/Qwen3-8B-Distill-30B-A3B"));
    }

    /// Contra lo que dice la cabecera de un GGUF de cada repositorio: ningún denso se toma por uno de
    /// expertos, y los de expertos que no se reconocen son estos.
    #[test]
    fn con_los_repositorios_de_hugging_face_no_se_equivoca_con_ninguno_denso() {
        let datos = include_str!("../pruebas/expertos-de-hugging-face.tsv");
        let mut densos = 0;
        let mut reconocidos = 0;
        let mut sin_reconocer = Vec::new();
        for linea in datos.lines().filter(|linea| !linea.starts_with('#')) {
            let campos: Vec<&str> = linea.split('\t').collect();
            let [id, arquitectura, base, etiquetas, expertos] = campos[..] else {
                panic!("{linea}");
            };
            let etiquetas: Vec<String> = etiquetas.split(',').map(str::to_string).collect();
            let es = es_de_expertos(&etiquetas, Some(arquitectura), &[id, base]);
            match (expertos != "0", es) {
                (false, true) => panic!("«{id}» es denso"),
                (false, false) => densos += 1,
                (true, true) => reconocidos += 1,
                (true, false) => sin_reconocer.push(arquitectura),
            }
        }
        assert!(densos > 50 && reconocidos > 60, "{densos} y {reconocidos}");
        sin_reconocer.sort_unstable();
        sin_reconocer.dedup();
        assert_eq!(sin_reconocer, SIN_RECONOCER);
    }

    /// `dflash` es un borrador, que la tabla no ofrece; `diffusion-gemma` y `nemochonk` no los carga la
    /// b13368. Los otros dos pueden ser densos, y ni las etiquetas ni el nombre de algunos de expertos
    /// lo dicen (`Qwen3.8-Flash-Next`).
    const SIN_RECONOCER: [&str; 5] = [
        "dflash",
        "diffusion-gemma",
        "granitehybrid",
        "nemochonk",
        "qwen4exp",
    ];

    #[test]
    fn t5_sin_sitio_en_la_tarjeta_todo_va_a_la_ram() {
        assert_eq!(
            donde_cabe(800 * MIB, 0, Some(1000)),
            DondeCabe::ConRam { en_ram_mib: 800 }
        );
    }

    #[test]
    fn t6_destaca_por_sus_etiquetas_sin_repetir_y_sin_mayusculas() {
        let tabla = ConfigRevision::default().destaca_en;
        let etiquetas: Vec<String> = ["Code", "coding", "MoE", "gguf"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            en_que_destaca(&etiquetas, &tabla),
            [
                "código",
                "mezcla de expertos (más rápido con parte en la RAM)"
            ]
        );
    }

    #[test]
    fn t6_sin_ninguna_etiqueta_de_la_tabla_no_destaca_en_nada() {
        let tabla = ConfigRevision::default().destaca_en;
        assert!(en_que_destaca(&["gguf".to_string()], &tabla).is_empty());
    }
}
