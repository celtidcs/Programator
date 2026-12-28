//! Lo que `--registro-anotar` cuenta por la terminal, compuesto en un solo sitio.

use std::path::Path;

use crate::banco::mensajes::{
    dos_causas_de_que_falten_pasadas, NOMBRE_CAPAS_EN_GPU, NOMBRE_COMPILACION_DEL_MOTOR,
    NOMBRE_REPARTO, NOMBRE_VERSION_DE_PROGRAMATOR,
};
use crate::banco::puntuacion::NOTA_MAXIMA;
use crate::banco::resultados::{decimal, nombre_de_familia};
use crate::error::Error;

use super::anotar::{Anotacion, Cambio, MotivoParaNoAnotar, QueCambia, Valor};
use super::modelo::EntradaDeModelo;
use crate::argumentos::{OPCION_BANCO, OPCION_MODELO, OPCION_REGISTRO_ANOTAR};
use crate::plataforma::NOMBRE_DEL_EJECUTABLE;

pub use crate::unidades::SIN_MEDIR;

/// Una cifra para leer: entera si lo es, y si no con un decimal y coma.
pub fn texto_de_cifra(cifra: Option<f64>) -> String {
    match cifra {
        None => SIN_MEDIR.to_string(),
        Some(valor) if valor.fract() == 0.0 => format!("{valor:.0}"),
        Some(valor) => decimal(valor, 1),
    }
}

pub fn mensaje_anotada(
    anotacion: &Anotacion,
    entrada: &EntradaDeModelo,
    registro: &Path,
) -> String {
    let cabecera = format!(
        "✅ Anotado en «{}»: {} en {}, de la tanda {}.\n   Notas sobre {NOTA_MAXIMA}: oficio {}; criterio {}; \
         uso {}.",
        registro.display(),
        entrada.nombre,
        entrada.tarjeta,
        entrada.tanda,
        texto_de_cifra(entrada.familias.oficio),
        texto_de_cifra(entrada.familias.criterio),
        texto_de_cifra(entrada.familias.uso),
    );
    match anotacion {
        Anotacion::Nueva => cabecera,
        Anotacion::Sustituye(cambios) if cambios.is_empty() => format!(
            "{cabecera}\n   Sustituye a la entrada anterior del mismo modelo y la misma tarjeta, y \
             ninguna cifra cambia."
        ),
        Anotacion::Sustituye(cambios) => format!(
            "{cabecera}\n   Sustituye a la entrada anterior del mismo modelo y la misma tarjeta. \
             Cambia:\n{}",
            cambios.iter().map(linea_de_cambio).collect::<String>()
        ),
    }
}

fn linea_de_cambio(cambio: &Cambio) -> String {
    format!(
        "   - {}: {} → {}\n",
        que_cambia(cambio.que),
        texto_de_valor(&cambio.antes),
        texto_de_valor(&cambio.despues)
    )
}

fn que_cambia(que: QueCambia) -> String {
    match que {
        QueCambia::Tanda => "la tanda".into(),
        QueCambia::CompilacionDelMotor => NOMBRE_COMPILACION_DEL_MOTOR.into(),
        QueCambia::VersionDeProgramator => NOMBRE_VERSION_DE_PROGRAMATOR.into(),
        QueCambia::CapasEnGpu => NOMBRE_CAPAS_EN_GPU.into(),
        QueCambia::Reparto => NOMBRE_REPARTO.into(),
        QueCambia::Contexto => "el contexto".into(),
        QueCambia::Generando => "tokens por segundo generando".into(),
        QueCambia::Leyendo => "tokens por segundo leyendo".into(),
        QueCambia::Familia(familia) => format!("la nota de {}", nombre_de_familia(familia)),
        QueCambia::Clase(fila) => format!("la nota de «{}»", fila.titulo()),
    }
}

fn texto_de_valor(valor: &Valor) -> String {
    match valor {
        Valor::Texto(texto) => texto.clone(),
        Valor::Cifra(cifra) => texto_de_cifra(*cifra),
    }
}

/// El modelo cuya tanda nueva no vale y ya estaba anotado con otra.
pub fn conserva_lo_anotado(tanda_anotada: &str) -> String {
    format!(
        "En el registro el modelo sigue con las notas que ya tenía, las de la tanda \
         «{tanda_anotada}»"
    )
}

pub fn mensaje_no_se_anota(
    motivo: &MotivoParaNoAnotar,
    conserva: Option<&str>,
    tanda: &Path,
) -> String {
    let porque = match motivo {
        MotivoParaNoAnotar::Incompleta(falta) if falta.segun_el_banco => format!(
            "le faltan pasadas. {}. En los dos casos hay que volver a medir el modelo: pasa una \
             tanda nueva",
            dos_causas_de_que_falten_pasadas(*falta)
        ),
        MotivoParaNoAnotar::NoSeSabeSiEstaEntera => "es de antes de la 1.8.0, que no guardaba \
             cuántas pasadas se pedían, y no se han podido contar las de su banco: la tanda no \
             está en la carpeta «resultados» de un banco, o sus encargos no se pueden leer. \
             Devuélvela a su banco o pasa una tanda nueva"
            .to_string(),
        MotivoParaNoAnotar::Incompleta(falta) => format!(
            "está incompleta: se pidieron {} pasadas y hay {}. Sus medias salen de menos encargos \
             que las de los demás modelos y no se pueden comparar. Pasa una tanda nueva",
            falta.pedidas, falta.hechas
        ),
        MotivoParaNoAnotar::QuedanRubricas(cuantas) => format!(
            "quedan {cuantas} rúbricas por puntuar, y sin ellas la nota de su familia saldría de \
             menos encargos. Puntúalas y vuelve a anotarla"
        ),
        MotivoParaNoAnotar::FaltaLaTarjeta => "no guarda en qué tarjeta gráfica se midió, y sin \
             eso las cifras no dicen de qué máquina son. Las tandas anteriores al 12/11/2026 no \
             la guardan: pasa una tanda nueva"
            .to_string(),
        MotivoParaNoAnotar::FaltanLosAjustesDelMotor => "no guarda el contexto ni la caché con \
             que se midió. Las tandas anteriores al 12/11/2026 no los guardan: pasa una tanda \
             nueva"
            .to_string(),
        MotivoParaNoAnotar::MidioUnTrozo(nombre) => format!(
            "midió «{nombre}», que es solo una parte de un modelo partido en varios ficheros, y \
             sus cifras no son las del modelo. Desde la 1.8.0 se mide entero: pasa una tanda nueva"
        ),
    };
    let sigue = conserva
        .map(|anotada| format!(" {}.", conserva_lo_anotado(anotada)))
        .unwrap_or_default();
    format!(
        "🔴 La tanda «{}» no se anota: {porque}.{sigue}",
        tanda.display()
    )
}

pub fn mensaje_registro_ilegible(fallo: &Error) -> String {
    format!(
        "⚠️ No se pudo leer el registro de modelos ({fallo}). Programator arranca igual, pero la \
         guía dirá que el modelo no está medido. El registro lo escribe \
         «{OPCION_REGISTRO_ANOTAR}»: si \
         está roto, bórralo y vuelve a anotar las tandas."
    )
}

/// El aviso del arranque cuando hay modelos con notas de un banco anterior a la 1.4.0, que se
/// leen sin medir. `None` si no hay ninguno.
pub fn mensaje_notas_de_un_banco_anterior(nombres: &[&str]) -> Option<String> {
    if nombres.is_empty() {
        return None;
    }
    let lista = nombres.join(", ");
    Some(format!(
        "⚠️ {lista}: sus notas de «auditar un fichero que crees limpio» y de la familia uso se \
         midieron con un banco anterior a la 1.4.0, que daba la nota máxima a una respuesta sin \
         hallazgos aunque no dijera nada. No cuentan: esa clase la atiende otro modelo o el de por \
         defecto, y la revisión no las compara. Para medirlas otra vez, pásale el banco al modelo \
         («{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO} banco {OPCION_MODELO} <fichero>»), puntúa sus \
         rúbricas y anota la tanda («{NOMBRE_DEL_EJECUTABLE} {OPCION_REGISTRO_ANOTAR} <tanda>»). \
         Las demás notas valen como estaban."
    ))
}

/// El aviso del arranque cuando el registro tiene cifras de un trozo de un modelo partido, medidas
/// antes de la 1.8.0. `None` si no hay ninguna.
pub fn mensaje_medidas_de_un_trozo(nombres: &[&str]) -> Option<String> {
    if nombres.is_empty() {
        return None;
    }
    Some(format!(
        "⚠️ {}: el registro de modelos guarda las cifras de una sola parte de un modelo partido en \
         varios ficheros, medidas con una versión anterior a la 1.8.0. No cuentan. Para medir el \
         modelo entero, pásale el banco («{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO} banco \
         {OPCION_MODELO} <modelo>»).",
        nombres.join(", ")
    ))
}

/// Cómo se vuelve a medir un modelo y se anota.
pub(crate) fn como_se_vuelve_a_medir() -> String {
    format!(
        "pásale el banco otra vez («{NOMBRE_DEL_EJECUTABLE} {OPCION_BANCO} banco {OPCION_MODELO} \
         <modelo>»), puntúa sus rúbricas y anota la tanda («{NOMBRE_DEL_EJECUTABLE} \
         {OPCION_REGISTRO_ANOTAR} <tanda>»)"
    )
}

/// El aviso del arranque cuando el registro tiene notas de tandas que no se terminaron, anotadas
/// antes de la 1.8.0. `None` si no hay ninguna.
pub fn mensaje_notas_de_tandas_cortadas(nombres: &[&str]) -> Option<String> {
    if nombres.is_empty() {
        return None;
    }
    Some(format!(
        "⚠️ {}: sus notas salen de una tanda con menos pasadas que su banco, porque se cortó, o \
         porque se pasó con una sola semilla y el banco ha crecido desde entonces, y una versión \
         anterior a la 1.8.0 la anotó como entera. No cuentan para elegir modelo ni en la \
         revisión; siguen en el registro, que no se ha tocado. Para que vuelva a contar, {}.",
        nombres.join(", "),
        como_se_vuelve_a_medir()
    ))
}

/// El aviso del arranque cuando no se sabe de qué encargos salen las notas de algún modelo y hay
/// otros con los que compararlo. `None` si no hay ninguno.
pub fn mensaje_sin_saberse_los_encargos(nombres: &[&str]) -> Option<String> {
    if nombres.is_empty() {
        return None;
    }
    Some(format!(
        "⚠️ {}: no se sabe de qué encargos salen sus notas, porque se anotaron con una versión \
         anterior a la 1.8.0 y la carpeta de su tanda ya no está en el banco o ha cambiado. No se \
         comparan con las de otros modelos: no se borra ni se cambia ninguno por ellas, y donde el \
         modelo en uso tiene nota, atiende él. Si guardaste esas carpetas en otro sitio, devuélvelas \
         a «resultados», dentro del banco. Si no, a cada uno {}.",
        nombres.join(", "),
        como_se_vuelve_a_medir()
    ))
}

pub fn mensaje_fallo(fallo: &Error) -> String {
    format!("🔴 No se pudo anotar en el registro de modelos: {fallo}.")
}

/// El fichero del registro de modelos existe pero no se deja interpretar.
pub(crate) fn registro_que_no_se_lee(ruta: &Path, causa: &dyn std::fmt::Display) -> String {
    format!("«{}» no se puede leer: {causa}", ruta.display())
}

/// El registro de modelos no se pudo pasar a TOML.
pub(crate) fn registro_sin_componer(causa: &dyn std::fmt::Display) -> String {
    format!("no se pudo componer el registro: {causa}")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::ficha::Familia;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;

    #[test]
    fn los_avisos_de_lo_que_no_se_compara_nombran_los_modelos_y_dicen_como_arreglarlo() {
        for aviso in [
            mensaje_notas_de_tandas_cortadas,
            mensaje_sin_saberse_los_encargos,
        ] {
            assert_eq!(aviso(&[]), None);
            let texto = aviso(&["a", "b"]).unwrap_or_default();
            for esperado in ["a, b:", OPCION_BANCO, OPCION_MODELO, OPCION_REGISTRO_ANOTAR] {
                assert!(texto.contains(esperado), "{esperado}: {texto}");
            }
        }
    }

    #[test]
    fn el_aviso_de_las_medidas_de_un_trozo_las_nombra_y_sin_ninguna_no_hay() {
        assert_eq!(mensaje_medidas_de_un_trozo(&[]), None);
        let texto = mensaje_medidas_de_un_trozo(&["a-00001-of-00002", "b"]).unwrap_or_default();
        assert!(texto.contains("a-00001-of-00002, b"), "{texto}");
        assert!(texto.contains(OPCION_BANCO), "{texto}");
    }

    #[test]
    fn el_aviso_de_un_banco_anterior_nombra_los_modelos_y_como_medirlos_otra_vez() {
        assert_eq!(mensaje_notas_de_un_banco_anterior(&[]), None);
        let texto = mensaje_notas_de_un_banco_anterior(&["a", "b"]).unwrap_or_default();
        assert!(texto.starts_with("⚠️ a, b: "), "{texto}");
        assert!(texto.contains("anterior a la 1.4.0"), "{texto}");
        assert!(
            texto.contains("--banco banco --modelo <fichero>"),
            "{texto}"
        );
        assert!(texto.contains("--registro-anotar <tanda>"), "{texto}");
    }

    #[test]
    fn una_entrada_nueva_dice_donde_que_modelo_y_sus_notas() {
        let texto = mensaje_anotada(
            &Anotacion::Nueva,
            &entrada_de_ejemplo(),
            Path::new("registro-de-modelos.toml"),
        );

        assert!(texto.contains("registro-de-modelos.toml"), "{texto}");
        assert!(texto.contains("devstral-small-2-24b-Q4_K_M"), "{texto}");
        assert!(
            texto.contains("NVIDIA GeForce RTX 4070 Ti SUPER"),
            "{texto}"
        );
        assert!(
            texto.contains("oficio 1,8; criterio 2,1; uso 2,8"),
            "{texto}"
        );
        assert!(!texto.contains("Sustituye"), "{texto}");
    }

    #[test]
    fn una_sustitucion_dice_cada_cifra_que_cambia() {
        let anotacion = Anotacion::Sustituye(vec![
            Cambio {
                que: QueCambia::Familia(Familia::Uso),
                antes: Valor::Cifra(Some(2.8)),
                despues: Valor::Cifra(Some(3.0)),
            },
            Cambio {
                que: QueCambia::Contexto,
                antes: Valor::Cifra(Some(16384.0)),
                despues: Valor::Cifra(None),
            },
        ]);

        let texto = mensaje_anotada(&anotacion, &entrada_de_ejemplo(), Path::new("r.toml"));

        assert!(texto.contains("la nota de uso: 2,8 → 3"), "{texto}");
        assert!(texto.contains("el contexto: 16384 → sin medir"), "{texto}");
    }

    #[test]
    fn una_sustitucion_sin_cambios_lo_dice() {
        let texto = mensaje_anotada(
            &Anotacion::Sustituye(Vec::new()),
            &entrada_de_ejemplo(),
            Path::new("r.toml"),
        );

        assert!(texto.contains("ninguna cifra cambia"), "{texto}");
    }

    #[test]
    fn cada_motivo_para_no_anotar_dice_que_hacer() {
        let tanda = Path::new("resultados/2026-11-11");
        for (motivo, remedio) in [
            (MotivoParaNoAnotar::QuedanRubricas(3), "Puntúalas"),
            (MotivoParaNoAnotar::FaltaLaTarjeta, "pasa una tanda nueva"),
            (
                MotivoParaNoAnotar::FaltanLosAjustesDelMotor,
                "pasa una tanda nueva",
            ),
            (
                MotivoParaNoAnotar::MidioUnTrozo("m-00001-of-00002".into()),
                "pasa una tanda nueva",
            ),
            (
                MotivoParaNoAnotar::Incompleta(crate::banco::resultados::TandaIncompleta {
                    hechas: 4,
                    pedidas: 6,
                    segun_el_banco: false,
                }),
                "Pasa una tanda nueva",
            ),
            (
                MotivoParaNoAnotar::Incompleta(crate::banco::resultados::TandaIncompleta {
                    hechas: 4,
                    pedidas: 6,
                    segun_el_banco: true,
                }),
                "O la tanda se cortó, o el banco tiene más encargos que entonces. En los dos casos \
                 hay que volver a medir",
            ),
            (
                MotivoParaNoAnotar::NoSeSabeSiEstaEntera,
                "o pasa una tanda nueva",
            ),
        ] {
            let texto = mensaje_no_se_anota(&motivo, None, tanda);
            assert!(!texto.contains("sigue con las notas"), "{texto}");
            let anotado = mensaje_no_se_anota(&motivo, Some("la-de-antes"), tanda);
            assert!(anotado.contains("sigue con las notas"), "{anotado}");
            assert!(anotado.contains("«la-de-antes»"), "{anotado}");

            assert!(texto.contains("2026-11-11"), "{texto}");
            assert!(texto.contains(remedio), "{texto}");
        }
    }
}
