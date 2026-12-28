//! Lo que el banco midió en esta tarjeta de cada fila de la tabla.
//!
//! Puro: recibe el registro ya leído y no toca disco ni GPU. El modelo que se marca lo decide
//! `propuesta::el_que_quedaria_por_defecto`, la regla de la revisión.

use crate::registro::modelo::{EntradaDeModelo, Registro};

/// Las cifras de un modelo medido.
#[derive(Debug, Clone, PartialEq)]
pub struct Medido {
    /// El nombre con que lo guarda el registro: el del fichero sin extensión.
    pub nombre: String,
    pub huella_sha256: String,
    pub oficio: Option<f64>,
    pub criterio: Option<f64>,
    pub uso: Option<f64>,
    pub tokens_por_segundo: Option<f64>,
    pub medido_el: String,
    pub retirado_el: Option<String>,
}

impl Medido {
    /// Si es del mismo modelo que `entrada`: del mismo fichero y con el mismo nombre.
    pub fn es_de(&self, entrada: &EntradaDeModelo) -> bool {
        self.nombre == entrada.nombre
            && self
                .huella_sha256
                .eq_ignore_ascii_case(&entrada.huella_sha256)
    }
}

/// El fichero de una fila, tal como lo da Hugging Face.
pub struct FicheroDeLaFila<'a> {
    pub repositorio: &'a str,
    pub fichero: &'a str,
    pub huella_sha256: Option<&'a str>,
}

/// Lo último que el banco midió en `tarjeta` del fichero de una fila: el de su misma huella o, si
/// la entrada no la puede comparar, el que salió del mismo repositorio y fichero. `None`: sin
/// probar, o sin tarjeta medida. Lo retirado solo vale si no hay otra cosa: de dos copias del mismo
/// modelo se puede retirar una y seguir usando la otra.
pub fn lo_medido(
    registro: &Registro,
    tarjeta: Option<&str>,
    fila: &FicheroDeLaFila,
) -> Option<Medido> {
    let tarjeta = tarjeta?;
    registro
        .modelo
        .iter()
        .filter(|entrada| entrada.tarjeta == tarjeta && es_el_de(entrada, fila))
        .max_by_key(|entrada| (entrada.retirado_el.is_none(), entrada.medido_el.as_str()))
        .map(|entrada| Medido {
            nombre: entrada.nombre.clone(),
            huella_sha256: entrada.huella_sha256.clone(),
            oficio: entrada.familias.oficio,
            criterio: entrada.familias.criterio,
            uso: entrada.familias.uso,
            tokens_por_segundo: entrada.generando_tokens_por_segundo,
            medido_el: entrada.medido_el.clone(),
            retirado_el: entrada.retirado_el.clone(),
        })
}

/// Con huella en la fila, solo vale la huella: un fichero vuelto a subir con el mismo nombre es
/// otro modelo. Sin ella, el origen.
fn es_el_de(entrada: &EntradaDeModelo, fila: &FicheroDeLaFila) -> bool {
    match fila.huella_sha256 {
        Some(huella) => huella.eq_ignore_ascii_case(&entrada.huella_sha256),
        None => entrada
            .origen
            .as_ref()
            .is_some_and(|o| o.repositorio == fila.repositorio && o.fichero == fila.fichero),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::{NotasDeFamilia, Origen};
    use crate::revision::pruebas_comunes::TARJETA;

    const REPOSITORIO: &str = "mistralai/Devstral-Small-2507_gguf";
    const FICHERO: &str = "Devstral-Small-2507-Q4_K_M.gguf";

    fn entrada(huella: &str, medido_el: &str, origen: Option<(&str, &str)>) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = format!("medido-{medido_el}");
        e.tarjeta = TARJETA.into();
        e.huella_sha256 = huella.into();
        e.medido_el = medido_el.into();
        e.familias = NotasDeFamilia {
            oficio: Some(4.0),
            criterio: Some(3.5),
            uso: None,
        };
        e.generando_tokens_por_segundo = Some(42.0);
        e.origen = origen.map(|(repositorio, fichero)| Origen {
            repositorio: repositorio.into(),
            fichero: fichero.into(),
            tamano: None,
            partes: None,
        });
        e
    }

    fn fila(huella: Option<&'static str>) -> FicheroDeLaFila<'static> {
        FicheroDeLaFila {
            repositorio: REPOSITORIO,
            fichero: FICHERO,
            huella_sha256: huella,
        }
    }

    #[test]
    fn t7_un_modelo_medido_aqui_da_sus_notas_y_su_velocidad() {
        let registro = Registro {
            modelo: vec![entrada("abc", "2026-11-20 10:00", None)],
        };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("ABC"))),
            Some(Medido {
                nombre: "medido-2026-11-20 10:00".into(),
                huella_sha256: "abc".into(),
                oficio: Some(4.0),
                criterio: Some(3.5),
                uso: None,
                tokens_por_segundo: Some(42.0),
                medido_el: "2026-11-20 10:00".into(),
                retirado_el: None,
            })
        );
    }

    #[test]
    fn t7_sin_huella_se_reconoce_por_su_origen() {
        let registro = Registro {
            modelo: vec![entrada("abc", "2026-11-20", Some((REPOSITORIO, FICHERO)))],
        };
        assert!(lo_medido(&registro, Some(TARJETA), &fila(None)).is_some());
        let otro = Registro {
            modelo: vec![entrada(
                "abc",
                "2026-11-20",
                Some((REPOSITORIO, "otro.gguf")),
            )],
        };
        assert_eq!(lo_medido(&otro, Some(TARJETA), &fila(None)), None);
    }

    #[test]
    fn t7_en_otra_tarjeta_o_sin_tarjeta_esta_sin_probar() {
        let mut otra = entrada("abc", "2026-11-20", None);
        otra.tarjeta = "otra tarjeta".into();
        let registro = Registro { modelo: vec![otra] };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("abc"))),
            None
        );
        let aqui = Registro {
            modelo: vec![entrada("abc", "2026-11-20", None)],
        };
        assert_eq!(lo_medido(&aqui, None, &fila(Some("abc"))), None);
    }

    /// El mismo repositorio y fichero con otra huella es otro modelo.
    #[test]
    fn con_otra_huella_el_mismo_origen_no_cuenta() {
        let registro = Registro {
            modelo: vec![entrada("abc", "2026-11-20", Some((REPOSITORIO, FICHERO)))],
        };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("def"))),
            None
        );
    }

    #[test]
    fn t7_otra_huella_esta_sin_probar() {
        let registro = Registro {
            modelo: vec![entrada("abc", "2026-11-20", None)],
        };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("def"))),
            None
        );
    }

    #[test]
    fn t7_de_varias_tandas_vale_la_ultima() {
        let registro = Registro {
            modelo: vec![
                entrada("abc", "2026-11-25", None),
                entrada("abc", "2026-11-27", None),
                entrada("abc", "2026-11-26", None),
            ],
        };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("abc"))).map(|m| m.medido_el),
            Some("2026-11-27".into())
        );
    }

    /// Dos copias del mismo modelo, y la que se retira se midió después que la que se sigue usando.
    #[test]
    fn una_copia_retirada_no_tapa_la_que_se_queda() {
        let mut retirada = entrada("abc", "2026-11-27", None);
        retirada.retirado_el = Some("2026-11-28".into());
        let registro = Registro {
            modelo: vec![entrada("abc", "2026-11-20", None), retirada],
        };
        let medido = lo_medido(&registro, Some(TARJETA), &fila(Some("abc"))).unwrap();
        assert_eq!(medido.medido_el, "2026-11-20");
        assert_eq!(medido.retirado_el, None);
    }

    #[test]
    fn t7_un_modelo_retirado_sale_medido_con_su_retirada() {
        let mut retirado = entrada("abc", "2026-11-20", None);
        retirado.retirado_el = Some("2026-11-21".into());
        let registro = Registro {
            modelo: vec![retirado],
        };
        assert_eq!(
            lo_medido(&registro, Some(TARJETA), &fila(Some("abc"))).and_then(|m| m.retirado_el),
            Some("2026-11-21".into())
        );
    }
}
