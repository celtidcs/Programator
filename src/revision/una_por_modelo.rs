//! Qué entrada del registro cuenta de cada modelo. Puro.
//!
//! El registro guarda una por huella y tarjeta: si un modelo se vuelve a bajar con el mismo nombre y
//! otro contenido, quedan dos. En la carpeta solo hay un fichero con ese nombre, así que solo cuenta
//! una; la otra sigue en el registro.

use super::propuesta::{tamano_en_la_carpeta, vale_en};
use crate::registro::modelo::{la_que_cuenta, EntradaDeModelo, Registro};

/// La de cada modelo que cuenta en `tarjeta`, sin las retiradas, en el orden del registro.
pub(super) fn las_que_cuentan<'a>(
    registro: &'a Registro,
    tarjeta: &str,
    en_modelos: &[(String, u64)],
) -> Vec<&'a EntradaDeModelo> {
    registro
        .modelo
        .iter()
        .filter(|e| vale_en(e, tarjeta) && es_la_que_cuenta(e, registro, en_modelos))
        .collect()
}

/// El registro sin las entradas que ha dejado atrás otra del mismo modelo en la misma tarjeta. Para
/// lo que se cuenta del registro: el fichero no se toca.
pub fn solo_las_que_cuentan(registro: &Registro, en_modelos: &[(String, u64)]) -> Registro {
    Registro {
        modelo: registro
            .modelo
            .iter()
            .filter(|e| e.retirado_el.is_some() || es_la_que_cuenta(e, registro, en_modelos))
            .cloned()
            .collect(),
    }
}

/// Si es la que cuenta ([`la_que_cuenta`]) de las que se llaman igual en la misma tarjeta.
fn es_la_que_cuenta(
    entrada: &EntradaDeModelo,
    registro: &Registro,
    en_modelos: &[(String, u64)],
) -> bool {
    let las_de_su_nombre = registro
        .modelo
        .iter()
        .filter(|otra| vale_en(otra, &entrada.tarjeta) && otra.nombre == entrada.nombre);
    la_que_cuenta(
        las_de_su_nombre,
        tamano_en_la_carpeta(&entrada.nombre, en_modelos),
    )
    .is_some_and(|la_que_cuenta| std::ptr::eq(la_que_cuenta, entrada))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::Origen;

    const T: &str = "T";

    fn medida(tanda: &str, medido_el: &str, tamano: Option<u64>) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = "m".into();
        e.tarjeta = T.into();
        e.tanda = tanda.into();
        e.huella_sha256 = format!("huella-{tanda}");
        e.medido_el = medido_el.into();
        e.retirado_el = None;
        e.origen = tamano.map(|tamano| Origen {
            repositorio: "r/m".into(),
            fichero: "m.gguf".into(),
            tamano: Some(tamano),
            partes: None,
        });
        e
    }

    fn cuentan(modelos: Vec<EntradaDeModelo>, fichero: &str, tarjeta: &str) -> Vec<String> {
        let en_modelos = [(fichero.to_string(), 100)];
        let registro = Registro { modelo: modelos };
        las_que_cuentan(&registro, tarjeta, &en_modelos)
            .iter()
            .map(|e| e.tanda.clone())
            .collect()
    }

    #[test]
    fn cuenta_la_que_pesa_lo_que_el_fichero_y_si_no_se_sabe_la_ultima() {
        let (antes, despues) = ("2026-11-01 10:00", "2026-12-01 10:00");
        for (pesa_la_vieja, pesa_la_nueva, esperada) in [
            (None, None, "nueva"),
            (Some(100), None, "nueva"),
            (Some(7), None, "nueva"),
            (None, Some(7), "vieja"),
            (Some(100), Some(7), "vieja"),
            (Some(100), Some(100), "nueva"),
            (Some(7), Some(8), "nueva"),
        ] {
            // Lo que pesa un modelo partido es la suma de sus partes, en los dos sitios.
            for fichero in ["m.gguf", "m-00001-of-00002.gguf"] {
                let vieja = || medida("vieja", antes, pesa_la_vieja);
                let nueva = || medida("nueva", despues, pesa_la_nueva);
                for modelos in [vec![vieja(), nueva()], vec![nueva(), vieja()]] {
                    assert_eq!(cuentan(modelos, fichero, T), [esperada]);
                }
            }
        }
    }

    #[test]
    fn ni_la_de_otra_tarjeta_ni_una_retirada_quitan_el_sitio() {
        let vieja = medida("vieja", "2026-11-01 10:00", None);
        let mut de_otra = medida("de-otra", "2026-12-01 10:00", None);
        de_otra.tarjeta = "otra".into();
        let mut retirada = medida("retirada", "2026-12-02 10:00", None);
        retirada.retirado_el = Some("2026-12-03".into());
        let modelos = vec![vieja, de_otra, retirada];
        assert_eq!(cuentan(modelos.clone(), "m.gguf", T), ["vieja"]);
        assert_eq!(cuentan(modelos.clone(), "m.gguf", "otra"), ["de-otra"]);
        let registro = Registro { modelo: modelos };
        assert_eq!(solo_las_que_cuentan(&registro, &[]), registro);
    }
}
