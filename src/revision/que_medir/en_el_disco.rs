//! Lo que dicen el banco de ahora y las tandas guardadas sobre lo que hay que medir. Solo entrada y
//! salida.

use std::path::Path;

use super::TandaGuardada;
use crate::banco::config::ConfigBanco;
use crate::banco::ficha::cargar_encargos;
use crate::banco::resultados::EstadoDeNota;
use crate::banco::tanda::{CARPETA_DE_ENCARGOS, NOMBRE_BANCO_TOML};
use crate::registro::con_sus_tandas::la_que_lo_midio;
use crate::registro::encargos_evaluados::EncargoEvaluado;
use crate::registro::modelo::EntradaDeModelo;

/// Los encargos y las semillas que pide el banco. `None` si no se puede leer.
pub fn lo_que_pide(carpeta_del_banco: &Path) -> Option<Vec<EncargoEvaluado>> {
    let ruta = carpeta_del_banco.join(NOMBRE_BANCO_TOML);
    let banco = if ruta.is_file() {
        ConfigBanco::cargar(&ruta).ok()?
    } else {
        ConfigBanco::desde_texto("").ok()?
    };
    let encargos = cargar_encargos(&carpeta_del_banco.join(CARPETA_DE_ENCARGOS)).ok()?;
    Some(
        encargos
            .into_iter()
            .map(|encargo| EncargoEvaluado {
                id: encargo.ficha.id,
                familia: encargo.ficha.familia,
                clase: encargo.ficha.clase,
                semillas: banco.semillas.clone(),
                puntuadas_con: None,
            })
            .collect(),
    )
}

/// La tanda con que se midió el modelo, si sigue en `tandas`.
pub fn su_tanda(entrada: &EntradaDeModelo, tandas: &Path) -> Option<TandaGuardada> {
    let resultados = la_que_lo_midio(entrada, tandas)?;
    let sin_evaluar = resultados
        .encargos
        .iter()
        .flat_map(|encargo| {
            let sin_nota = encargo
                .semillas
                .iter()
                .filter(|s| s.estado == EstadoDeNota::NoEvaluado);
            sin_nota.map(|s| (encargo.id.clone(), s.semilla))
        })
        .collect();
    Some(TandaGuardada {
        carpeta: tandas.join(&entrada.tanda),
        sin_evaluar,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::resultados::{guardar, leer_con_las_rubricas, NOMBRE_RESULTADOS};
    use crate::registro::anotar_tanda::anotar_tanda;
    use crate::registro::anotar_tanda::pruebas::{escribir_encargos, guardar_tanda};
    use crate::registro::modelo;

    #[test]
    fn el_banco_pide_sus_encargos_con_sus_semillas() {
        let banco = tempfile::tempdir().unwrap();
        assert_eq!(lo_que_pide(&banco.path().join("no-esta")), None);
        escribir_encargos(banco.path(), 2);
        let pide = || -> Vec<(String, Vec<i64>)> {
            let encargos = lo_que_pide(banco.path()).unwrap();
            encargos.into_iter().map(|e| (e.id, e.semillas)).collect()
        };
        let de_fabrica = ConfigBanco::desde_texto("").unwrap().semillas;
        let toml = banco.path().join(NOMBRE_BANCO_TOML);
        assert_eq!(
            pide(),
            [
                ("E01".into(), de_fabrica.clone()),
                ("E02".into(), de_fabrica)
            ]
        );
        std::fs::write(&toml, "semillas = [7, 9]\n").unwrap();
        assert_eq!(
            pide(),
            [("E01".into(), vec![7, 9]), ("E02".into(), vec![7, 9])]
        );
        std::fs::write(&toml, "semillas = \n").unwrap();
        assert_eq!(lo_que_pide(banco.path()), None);
    }

    /// De la tanda se dicen solo las pasadas que se quedaron sin evaluar, cada una con su semilla.
    #[test]
    fn de_su_tanda_se_sabe_lo_que_se_quedo_sin_evaluar() {
        let raiz = tempfile::tempdir().unwrap();
        let tandas = raiz.path().join("resultados");
        let carpeta = tandas.join("t1");
        guardar_tanda(&carpeta, true);
        let registro = raiz.path().join("registro.toml");
        anotar_tanda(&carpeta, &registro).unwrap();
        let mut entrada = modelo::leer(&registro).unwrap().modelo.remove(0);
        let fichero = carpeta.join(NOMBRE_RESULTADOS);
        let mut resultados = leer_con_las_rubricas(&fichero).unwrap();
        for semilla in resultados.encargos.iter_mut().flat_map(|e| &mut e.semillas) {
            semilla.estado = EstadoDeNota::Evaluada;
        }
        let encargo = resultados
            .encargos
            .iter_mut()
            .find(|e| e.semillas.len() == 2);
        let encargo = encargo.unwrap();
        encargo.semillas[1].estado = EstadoDeNota::NoEvaluado;
        let sin_evaluar = (encargo.id.clone(), encargo.semillas[1].semilla);
        assert_ne!(sin_evaluar.1, encargo.semillas[0].semilla);
        guardar(&resultados, &carpeta).unwrap();

        assert_eq!(
            su_tanda(&entrada, &tandas),
            Some(TandaGuardada {
                carpeta,
                sin_evaluar: [sin_evaluar].into(),
            })
        );
        entrada.huella_sha256 = "otra".into();
        assert_eq!(su_tanda(&entrada, &tandas), None);
    }
}
