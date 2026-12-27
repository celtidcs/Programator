//! Lo que cumple la entrega de un encargo de código: cuenta los requisitos de texto y, si hay
//! dónde, monta la carpeta de pruebas junto a la de trabajo y lanza en ella las pruebas ocultas.

use std::path::{Path, PathBuf};

use super::{Pasado, Pruebas};
use crate::banco::comprobacion::{
    montar_carpeta_de_la_referencia, montar_carpeta_de_pruebas, Comprobado, ResultadoDePruebas,
};
use crate::banco::mensajes;
use crate::banco::puntuacion::HechosDeComprobaciones;
use crate::banco::resultados::ResultadoDeSemilla;
use crate::error::Resultado;
use crate::ficheros::{borrar_si_existe, leer};
use crate::terminal::Terminal;

/// Detrás del nombre de la carpeta de un encargo, la de sus pruebas con la entrega colocada.
const SUFIJO_DE_PRUEBAS: &str = "pruebas";
/// Detrás del nombre de la carpeta de un encargo, la de sus pruebas con la entrega de referencia,
/// solo mientras se comprueba.
const SUFIJO_DE_LA_REFERENCIA: &str = "referencia";

/// Lo que cumple una entrega: los requisitos de texto y, si hay dónde, las pruebas ocultas.
pub(super) fn comprobar_la_entrega(
    pasado: &Pasado,
    ruta: &Path,
    pruebas: Option<&mut Pruebas>,
    semilla: &mut ResultadoDeSemilla,
    terminal: &dyn Terminal,
) -> Resultado<HechosDeComprobaciones> {
    let encargo = pasado.encargo;
    let ficha = &encargo.ficha;
    let contenido = leer(ruta)?;
    let cumplidos = ficha
        .texto
        .iter()
        .filter(|r| r.se_cumple_en(&contenido))
        .count();
    let comprobado = match pruebas {
        None => Comprobado::from(ResultadoDePruebas::NoEvaluado(
            mensajes::motivo_pruebas_ocultas_apagadas(),
        )),
        Some(pruebas) => {
            let montada = carpeta_junto_a(&pasado.carpeta, SUFIJO_DE_PRUEBAS);
            let de_la_referencia = carpeta_junto_a(&pasado.carpeta, SUFIJO_DE_LA_REFERENCIA);
            // Solo existen si ya se intentó comprobar esta tanda: se montan de nuevo para que no
            // quede nada del intento anterior. Si no se pueden borrar, esta entrega no se evalúa,
            // y la tanda sigue con las demás.
            match borrar_las_dos(&montada, &de_la_referencia) {
                Err(motivo) => Comprobado::from(ResultadoDePruebas::NoEvaluado(motivo)),
                Ok(()) => {
                    montar_carpeta_de_pruebas(encargo, ruta, &montada)?;
                    let con_referencia =
                        montar_carpeta_de_la_referencia(encargo, &de_la_referencia)?;
                    let referencia = con_referencia.then_some(de_la_referencia.as_path());
                    let comprobado = pruebas(encargo, &montada, referencia);
                    // La copia de la referencia no se queda donde la pueda leer otra entrega.
                    if let Err(fallo) = borrar_si_existe(&de_la_referencia) {
                        terminal.avisar(&mensajes::mensaje_referencia_sin_borrar(
                            &de_la_referencia,
                            &fallo,
                        ));
                    }
                    comprobado
                }
            }
        }
    };
    let resultado = comprobado.resultado;
    if !comprobado.intentos_de_red.is_empty() {
        terminal.avisar(&mensajes::mensaje_intento_de_red(
            &ficha.id,
            pasado.semilla,
            &comprobado.intentos_de_red,
        ));
    }
    semilla.intentos_de_red = comprobado.intentos_de_red;
    match &resultado {
        ResultadoDePruebas::NoEvaluado(motivo) | ResultadoDePruebas::NoCompila(motivo) => {
            semilla.detalle = Some(motivo.clone())
        }
        ResultadoDePruebas::Compila { .. } => {}
    }
    Ok(resultado.hechos((cumplidos, ficha.texto.len()), &ficha.pasan_sin_resolver()))
}

/// Una carpeta junto a la de trabajo de un encargo, con su nombre y `sufijo`.
fn carpeta_junto_a(carpeta_del_encargo: &Path, sufijo: &str) -> PathBuf {
    let nombre = carpeta_del_encargo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    carpeta_del_encargo.with_file_name(format!("{nombre}-{sufijo}"))
}

/// Borra las dos carpetas montadas de un intento anterior; el error es el motivo, ya redactado.
fn borrar_las_dos(montada: &Path, de_la_referencia: &Path) -> Result<(), String> {
    for carpeta in [montada, de_la_referencia] {
        borrar_si_existe(carpeta)
            .map_err(|fallo| mensajes::motivo_pruebas_sin_borrar(carpeta, &fallo))?;
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Las dos carpetas de un intento anterior, la de pruebas y la de la referencia, se borran con
    /// lo que tengan; si no existen, no es un error.
    #[test]
    fn se_borran_las_dos_carpetas_de_un_intento_anterior() {
        let base = tempfile::tempdir().unwrap();
        let trabajo = base.path().join("E07-semilla-42");
        let montada = carpeta_junto_a(&trabajo, SUFIJO_DE_PRUEBAS);
        let de_la_referencia = carpeta_junto_a(&trabajo, SUFIJO_DE_LA_REFERENCIA);
        for carpeta in [&montada, &de_la_referencia] {
            std::fs::create_dir_all(carpeta.join("src")).unwrap();
            std::fs::write(carpeta.join("src").join("cola.lua"), "return {}").unwrap();
        }

        assert_eq!(borrar_las_dos(&montada, &de_la_referencia), Ok(()));

        assert!(!montada.exists());
        assert!(!de_la_referencia.exists());
        assert_eq!(borrar_las_dos(&montada, &de_la_referencia), Ok(()));
    }
}
