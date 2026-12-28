//! El registro con que se decide, completado con las tandas de las que salió.
//!
//! Hasta la 1.7.1 el registro no guardaba de qué encargos sale cada nota, y anotaba como entera una
//! tanda cortada. Las dos cosas se pueden saber todavía si la carpeta de la tanda sigue en su
//! banco. También con qué se puntuó cada encargo de código, si solo se guardó que se puntuaron de dos
//! formas. Se mira cada vez que se lee: el fichero del registro no se toca.

use std::path::{Path, PathBuf};

use super::anotar::{codigo_puntuado_con, notas_de_familia};
use super::encargos_evaluados::{
    encargos_evaluados, falta_saber_las_formas, sin_las_formas, EncargoEvaluado,
};
use super::modelo::{leer_tal_cual, EntradaDeModelo, Registro};
use crate::banco::resultados::{leer_con_las_rubricas, ResultadosDeTanda, NOMBRE_RESULTADOS};
use crate::banco::tanda::CARPETA_DE_RESULTADOS;
use crate::config::Config;
use crate::error::Resultado;

/// Lee el registro de la configuración para decidir con él ([`Registro::para_decidir`]), completado
/// con las tandas de su banco.
pub fn leer_para_decidir(config: &Config) -> Resultado<Registro> {
    leer_con_las_tandas(
        &config.resolver(&config.agente.registro_de_modelos),
        &carpeta_de_las_tandas(config),
    )
}

/// Dónde deja sus tandas el banco de la configuración.
pub fn carpeta_de_las_tandas(config: &Config) -> PathBuf {
    config
        .resolver(&config.revision.carpeta_del_banco)
        .join(CARPETA_DE_RESULTADOS)
}

/// Como [`leer_para_decidir`], con las rutas dadas.
pub fn leer_con_las_tandas(ruta_del_registro: &Path, tandas: &Path) -> Resultado<Registro> {
    Ok(para_decidir_con_las_tandas(
        leer_tal_cual(ruta_del_registro)?,
        tandas,
    ))
}

/// El registro con que se decide, a partir del que se leyó tal como está en el fichero.
pub fn para_decidir_con_las_tandas(mut registro: Registro, tandas: &Path) -> Registro {
    // Antes de quitar ninguna nota: se comparan con las de la tanda.
    for entrada in &mut registro.modelo {
        completar(entrada, tandas);
    }
    registro.para_decidir()
}

/// Pone a una entrada que no lo guarda de qué encargos salen sus notas. Si su tanda no está, o no es
/// la misma, sigue sin saberse.
fn completar(entrada: &mut EntradaDeModelo, tandas: &Path) {
    let guardados = entrada.encargos_evaluados.as_deref();
    if guardados.is_some_and(|g| !falta_saber_las_formas(g, entrada.codigo_puntuado_con)) {
        return;
    }
    let Some(tanda) = tanda_de(entrada, tandas) else {
        return;
    };
    if let Some(guardados) = guardados {
        let los_de_la_tanda = encargos_de(&tanda, entrada);
        if sin_las_formas(guardados) == sin_las_formas(&los_de_la_tanda) {
            entrada.encargos_evaluados = Some(los_de_la_tanda);
        }
        return;
    }
    if tanda.incompleta().is_some() {
        entrada.tanda_cortada = true;
    } else if tanda.se_sabe_lo_pedido() {
        entrada.encargos_evaluados = Some(encargos_de(&tanda, entrada));
    }
}

/// Los encargos de la tanda. Si su código ya no está puntuado como cuando se anotó, no se dice con
/// qué: se volvió a comprobar después, y las notas del registro son las de antes.
fn encargos_de(tanda: &ResultadosDeTanda, entrada: &EntradaDeModelo) -> Vec<EncargoEvaluado> {
    let encargos = encargos_evaluados(&tanda.encargos);
    if codigo_puntuado_con(&tanda.encargos) == entrada.codigo_puntuado_con {
        encargos
    } else {
        sin_las_formas(&encargos)
    }
}

/// La tanda con que se anotó la entrada, si sigue en `tandas` y sus notas son las anotadas: la
/// carpeta puede ser de otra con el mismo nombre, o haberse vuelto a comprobar después.
fn tanda_de(entrada: &EntradaDeModelo, tandas: &Path) -> Option<ResultadosDeTanda> {
    la_que_lo_midio(entrada, tandas)
        .filter(|tanda| notas_de_familia(&tanda.encargos) == entrada.familias)
}

/// La tanda con que se midió el modelo de la entrada, si sigue en `tandas`, aunque se haya vuelto a
/// comprobar después.
pub fn la_que_lo_midio(entrada: &EntradaDeModelo, tandas: &Path) -> Option<ResultadosDeTanda> {
    // El registro se puede editar: solo vale el nombre de una carpeta, no una ruta.
    let nombre = Path::new(&entrada.tanda);
    if nombre.file_name() != Some(nombre.as_os_str()) {
        return None;
    }
    let tanda = leer_con_las_rubricas(&tandas.join(nombre).join(NOMBRE_RESULTADOS)).ok()?;
    let es_la_suya = tanda.tanda.huella_sha256 == entrada.huella_sha256
        && tanda.tanda.fecha == entrada.medido_el;
    es_la_suya.then_some(tanda)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::banco::resultados::{guardar, EstadoDeNota, PuntuadaCon};
    use crate::registro::anotar_tanda::anotar_tanda;
    use crate::registro::anotar_tanda::pruebas::{escribir_encargos, guardar_tanda};
    use crate::registro::modelo::{escribir, CodigoPuntuadoCon, NotasDeFamilia};

    /// Con cuántos encargos tiene el banco sus dos semillas en las tres pasadas de la tanda
    /// guardada, y con cuántos le faltan.
    pub(crate) const BANCO_DE_UNA_ENTERA: usize = 1;
    pub(crate) const BANCO_DE_UNA_CORTADA: usize = 2;

    /// Un registro de la 1.7.1 y el banco de la tanda con que se anotó.
    pub(crate) struct Antiguo {
        raiz: tempfile::TempDir,
    }

    impl Antiguo {
        pub(crate) fn con_un_banco_de(encargos: usize) -> Self {
            let antiguo = Self {
                raiz: tempfile::tempdir().unwrap(),
            };
            let tanda = antiguo.tanda();
            guardar_tanda(&tanda, true);
            anotar_tanda(&tanda, &antiguo.registro()).unwrap();
            // Así los dejaba la 1.7.1: sin lo pedido en la tanda ni los encargos en el registro.
            let mut resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS)).unwrap();
            resultados.tanda.pasadas_pedidas = None;
            guardar(&resultados, &tanda).unwrap();
            antiguo.cambiar(|entrada| entrada.encargos_evaluados = None);
            escribir_encargos(&antiguo.raiz.path().join("banco"), encargos);
            antiguo
        }

        pub(crate) fn registro(&self) -> PathBuf {
            self.raiz.path().join("registro-de-modelos.toml")
        }

        fn tandas(&self) -> PathBuf {
            self.raiz.path().join("banco").join(CARPETA_DE_RESULTADOS)
        }

        pub(crate) fn tanda(&self) -> PathBuf {
            self.tandas().join("antigua")
        }

        pub(crate) fn cambiar(&self, cambio: impl Fn(&mut EntradaDeModelo)) {
            let mut registro = leer_tal_cual(&self.registro()).unwrap();
            registro.modelo.iter_mut().for_each(cambio);
            escribir(&self.registro(), &registro).unwrap();
        }

        fn leida(&self) -> EntradaDeModelo {
            let registro = leer_con_las_tandas(&self.registro(), &self.tandas()).unwrap();
            registro.modelo[0].clone()
        }
    }

    fn tiene_alguna_nota(entrada: &EntradaDeModelo) -> bool {
        entrada.familias != NotasDeFamilia::default()
            || entrada.clase.iter().any(|c| c.nota.is_some())
    }

    /// Las notas buenas de una versión anterior siguen valiendo mientras su tanda esté en el banco.
    #[test]
    fn a_una_entrada_antigua_se_le_ponen_los_encargos_de_su_tanda() {
        let antiguo = Antiguo::con_un_banco_de(BANCO_DE_UNA_ENTERA);
        let leida = antiguo.leida();
        assert_eq!(leida.encargos_evaluados.map(|e| e.len()), Some(2));
        assert!(!leida.tanda_cortada);
    }

    /// Un registro que solo guardó que el código se puntuó de dos formas lo completa con su tanda, si
    /// es la misma y sigue puntuada igual.
    #[test]
    fn de_un_codigo_puntuado_de_dos_formas_la_tanda_dice_cual_fue_cada_una() {
        let dos_formas = vec![PuntuadaCon::Rubrica, PuntuadaCon::PruebasOcultas];
        for con_encargos in [true, false] {
            for (codigo, se_sabe) in [
                (CodigoPuntuadoCon::Mixto, true),
                (CodigoPuntuadoCon::Rubrica, false),
            ] {
                let antiguo = Antiguo::con_un_banco_de(BANCO_DE_UNA_ENTERA);
                let fichero = antiguo.tanda().join(NOMBRE_RESULTADOS);
                let mut tanda = leer_con_las_rubricas(&fichero).unwrap();
                let del_codigo = tanda.encargos.iter_mut().find(|e| e.semillas.len() == 2);
                for (semilla, forma) in del_codigo.unwrap().semillas.iter_mut().zip(&dos_formas) {
                    semilla.puntuada_con = Some(*forma);
                    semilla.estado = EstadoDeNota::Evaluada;
                    semilla.nota = Some(3.0);
                }
                guardar(&tanda, &antiguo.tanda()).unwrap();
                antiguo.cambiar(|e| {
                    e.familias = notas_de_familia(&tanda.encargos);
                    e.codigo_puntuado_con = Some(codigo);
                    e.encargos_evaluados =
                        con_encargos.then(|| sin_las_formas(&encargos_evaluados(&tanda.encargos)));
                });

                let encargos = antiguo.leida().encargos_evaluados.unwrap();

                let formas = encargos.iter().find_map(|e| e.puntuadas_con.clone());
                assert_eq!(
                    formas,
                    se_sabe.then(|| dos_formas.clone()),
                    "{con_encargos}"
                );
                if con_encargos {
                    // Si los guardados no son los de la tanda, sus formas no son las de ella.
                    antiguo.cambiar(|e| {
                        for encargo in e.encargos_evaluados.iter_mut().flatten() {
                            encargo.semillas.push(99);
                        }
                    });
                    let guardados = leer_tal_cual(&antiguo.registro()).unwrap().modelo.remove(0);
                    let leida = antiguo.leida();
                    assert_eq!(leida.encargos_evaluados, guardados.encargos_evaluados);
                }
            }
        }
    }

    /// Una cortada no decide nada, se nombra, y el fichero sigue teniendo lo que tenía.
    #[test]
    fn las_notas_de_una_tanda_cortada_no_cuentan_y_el_fichero_no_se_toca() {
        let antiguo = Antiguo::con_un_banco_de(BANCO_DE_UNA_CORTADA);
        let antes = std::fs::read(antiguo.registro()).unwrap();

        let leida = antiguo.leida();

        assert!(leida.tanda_cortada);
        assert!(!tiene_alguna_nota(&leida), "{leida:?}");
        assert_eq!(leida.encargos_evaluados, None);
        assert_eq!(std::fs::read(antiguo.registro()).unwrap(), antes);
        let guardada = &leer_tal_cual(&antiguo.registro()).unwrap().modelo[0];
        assert!(tiene_alguna_nota(guardada));
        let mut registro = Registro {
            modelo: vec![leida],
        };
        assert_eq!(registro.anotados_con_una_tanda_cortada().len(), 1);
        registro.modelo[0].retirado_el = Some("2026-12-01".into());
        assert!(registro.anotados_con_una_tanda_cortada().is_empty());
    }

    /// Sin la carpeta, con otra tanda del mismo nombre o con unas notas que ya no son las suyas, no
    /// se sabe de qué encargos salen: las notas siguen, sin ese dato.
    #[test]
    fn si_su_tanda_no_esta_o_no_es_la_misma_no_se_sabe() {
        let cambios: [fn(&mut EntradaDeModelo); 5] = [
            |e| e.tanda = "borrada".into(),
            |e| e.tanda = "../resultados/antigua".into(),
            |e| e.huella_sha256 = "otra".into(),
            |e| e.medido_el = "2026-01-01 00:00".into(),
            |e| e.familias.uso = Some(0.5),
        ];
        for banco in [BANCO_DE_UNA_ENTERA, BANCO_DE_UNA_CORTADA] {
            for (n, cambio) in cambios.into_iter().enumerate() {
                let antiguo = Antiguo::con_un_banco_de(banco);
                antiguo.cambiar(cambio);
                let leida = antiguo.leida();
                assert_eq!(leida.encargos_evaluados, None, "{n}");
                assert!(!leida.tanda_cortada, "{n}");
                assert!(tiene_alguna_nota(&leida), "{n}");
            }
        }
    }
}
