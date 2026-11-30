//! Lo que `--registro-anotar` cuenta por la terminal, compuesto en un solo sitio.

use std::path::Path;

use crate::banco::mensajes::{
    NOMBRE_CAPAS_EN_GPU, NOMBRE_COMPILACION_DEL_MOTOR, NOMBRE_VERSION_DE_PROGRAMATOR,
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

pub fn mensaje_no_se_anota(motivo: &MotivoParaNoAnotar, tanda: &Path) -> String {
    let porque = match motivo {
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
    };
    format!("🔴 La tanda «{}» no se anota: {porque}.", tanda.display())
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
        ] {
            let texto = mensaje_no_se_anota(&motivo, tanda);

            assert!(texto.contains("2026-11-11"), "{texto}");
            assert!(texto.contains(remedio), "{texto}");
        }
    }
}
