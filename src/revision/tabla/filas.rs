//! Cómo se cuenta cada fila de la tabla: de qué modelo base sale, dónde cabe y en qué destaca
//! (apartados 4.2, 4.5 y 4.6).
//!
//! Puro: recibe lo ya leído y lo ya medido, y no toca red, disco ni reloj.

use std::collections::BTreeMap;

use crate::revision::catalogo::ModeloDeLaLista;
use crate::unidades::BYTES_POR_MIB;

/// La etiqueta con la que un repositorio de GGUF dice de qué modelo es la cuantización:
/// `base_model:quantized:mistralai/Devstral-Small-2507`, en las respuestas reales del 28/11/2026.
const PREFIJO_DEL_MODELO_BASE: &str = "base_model:quantized:";

/// Dónde cabe un fichero, estimado por su tamaño (apartado 4.5). Las cifras van en MiB.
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
