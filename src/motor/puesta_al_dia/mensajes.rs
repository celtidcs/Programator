//! Los textos que la puesta al día del motor le dice a una persona, cada uno en su función.

use std::path::Path;

use super::lista_remota::RUTA_DE_LA_LISTA;
use super::{PorQueNada, PorQueSoloAvisa, QueHacer};
use crate::argumentos::OPCION_MOTOR_ANTERIOR;
use crate::motor::compilacion::{NumeroDeCompilacion, Variante};
use crate::motor::comprobacion::CausaDelFallo;
use crate::orden_acotada::DesenlaceDeOrden;

/// Dónde ve una persona cada compilación de llama.cpp.
const PAGINA_DE_LAS_COMPILACIONES: &str = "https://github.com/ggml-org/llama.cpp/releases/tag";

fn usa(compilacion: Option<NumeroDeCompilacion>) -> String {
    compilacion.map_or_else(
        || "un motor de compilación desconocida".to_string(),
        |numero| format!("el motor {numero}"),
    )
}

/// La línea que cuenta, al arrancar, qué compilación se usa, si hay otra comprobada y qué se hace
/// con ella; `None` si la puesta al día está desactivada.
pub fn linea_de_la_lista(
    compilacion: Option<NumeroDeCompilacion>,
    que: &QueHacer,
) -> Option<String> {
    let usa = usa(compilacion);
    let texto = match que {
        QueHacer::Nada(PorQueNada::Desactivada) => return None,
        QueHacer::Nada(PorQueNada::AlDia) => format!(
            "🔧 Usas {usa}: no hay ninguna compilación comprobada con Programator más nueva."
        ),
        QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion) => format!(
            "🔧 Usas {usa}: no hay ninguna compilación comprobada con esta versión de \
             Programator para tu motor."
        ),
        QueHacer::Nada(PorQueNada::CompilacionDesconocida) => format!(
            "🔧 Usas {usa}, así que no se puede comparar con las compilaciones comprobadas."
        ),
        QueHacer::Nada(PorQueNada::YaRechazada) => format!(
            "🔧 Usas {usa}. La compilación comprobada más nueva no pasó la comprobación en este \
             equipo y no se vuelve a probar."
        ),
        QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::ModoAvisar,
        } => format!(
            "📦 Usas {usa} y hay una compilación comprobada más nueva, la {nueva} \
             ({PAGINA_DE_LAS_COMPILACIONES}/{nueva}). Con «[actualizaciones] motor = \
             \"automatico\"», Programator la descarga y la pone sola."
        ),
        QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::MotorAMano,
        } => format!(
            "📦 Usas {usa}, puesto a mano, y hay una compilación comprobada más nueva, la {nueva} \
             ({PAGINA_DE_LAS_COMPILACIONES}/{nueva}). Programator no cambia un motor puesto a \
             mano."
        ),
        QueHacer::Descargar { nueva } => format!(
            "📦 Usas {usa} y hay una compilación comprobada más nueva, la {nueva}: se descarga \
             ahora y se usará al próximo arranque, si pasa la comprobación en este equipo."
        ),
        QueHacer::AdoptarAlArrancar { nueva } => format!(
            "📦 Usas {usa}; la {nueva}, comprobada y más nueva, ya está descargada: se usará al \
             próximo arranque, si pasa la comprobación en este equipo."
        ),
    };
    Some(texto)
}

/// No se pudo leer la lista de compilaciones comprobadas.
pub fn lista_no_comprobada(causa: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo saber si hay una compilación del motor más nueva. No afecta al arranque y \
         no hace falta hacer nada. Causa: {causa}"
    )
}

/// El repositorio no tiene la lista de compilaciones comprobadas (GitHub contestó 404), como antes
/// de publicar la primera versión que la trae. No es un fallo, y no se alarma.
pub fn lista_no_publicada() -> String {
    format!(
        "🔧 El repositorio de Programator no tiene la lista de compilaciones comprobadas del motor \
         ({RUTA_DE_LA_LISTA}), así que no hay ninguna compilación nueva que proponer. No hace \
         falta hacer nada."
    )
}

/// Terminó la descarga en segundo plano.
pub fn descarga_terminada(nueva: NumeroDeCompilacion) -> String {
    format!(
        "✅ La compilación {nueva} del motor está descargada: se usará al próximo arranque, si \
         pasa la comprobación en este equipo."
    )
}

/// Falló la descarga en segundo plano: se reintenta la vez siguiente.
pub fn descarga_fallida(nueva: NumeroDeCompilacion, fallo: &dyn std::fmt::Display) -> String {
    format!(
        "⚠️ No se pudo descargar la compilación {nueva} del motor; se reintentará al próximo \
         arranque y el motor de ahora sigue igual. Causa: {fallo}"
    )
}

/// Antes de la comprobación de la compilación descargada, que tarda lo que tarde en cargar el
/// modelo.
pub fn comprobando(nueva: NumeroDeCompilacion) -> String {
    format!(
        "🔧 Comprobando la compilación {nueva} del motor con tu tarjeta y tu modelo antes de \
         usarla; tarda lo que tarde en cargar el modelo."
    )
}

/// La compilación nueva pasó la comprobación y es el motor desde ahora.
pub fn adoptada(anterior: NumeroDeCompilacion, nueva: NumeroDeCompilacion) -> String {
    format!(
        "✅ El motor pasa de la {anterior} a la {nueva}, que ha pasado la comprobación en este \
         equipo. Para volver a la {anterior}: «programator {OPCION_MOTOR_ANTERIOR}»."
    )
}

/// Por qué no pasó la comprobación, entre paréntesis: el nombre de la causa y, si es que no
/// arrancó, cuántas veces seguidas, que es lo que la hace del motor y no del equipo.
fn por_que_no_paso(causa: CausaDelFallo) -> String {
    match causa {
        CausaDelFallo::NoArranca => format!(
            "{}, {} comprobaciones seguidas",
            causa.nombre(),
            super::VECES_SIN_ARRANCAR_PARA_RECHAZAR
        ),
        _ => causa.nombre().to_string(),
    }
}

/// La compilación nueva no pasó la comprobación: sigue la anterior.
pub fn rechazada(
    anterior: NumeroDeCompilacion,
    nueva: NumeroDeCompilacion,
    causa: CausaDelFallo,
    enlace: Option<&str>,
) -> String {
    let linea = format!(
        "⚠️ La compilación {nueva} del motor no pasó la comprobación en este equipo ({}): sigues \
         con la {anterior} y la {nueva} no se vuelve a probar.",
        por_que_no_paso(causa)
    );
    match enlace {
        Some(enlace) => format!(
            "{linea}\n{}",
            crate::motor::mensajes::enlace_del_aviso_al_autor(enlace)
        ),
        None => linea,
    }
}

/// No se pudo comprobar la compilación descargada (otro motor en el puerto, por ejemplo): se deja
/// para el próximo arranque.
pub fn sin_comprobar(nueva: NumeroDeCompilacion) -> String {
    format!(
        "⚠️ No se pudo comprobar la compilación {nueva} del motor en este arranque: se intentará \
         en el próximo y, mientras, sigue el motor de ahora."
    )
}

/// La adopción no pudo mover los ficheros del motor: sigue el de antes.
pub fn adopcion_fallida(fallo: &dyn std::fmt::Display) -> String {
    format!("⚠️ No se pudo poner al día el motor y sigue el de antes. Causa: {fallo}")
}

/// `--motor-anterior` volvió a la compilación anterior.
pub fn vuelta_atras(de: NumeroDeCompilacion, a: NumeroDeCompilacion) -> String {
    format!(
        "✅ El motor vuelve de la {de} a la {a}. La {de} no se volverá a descargar ni a usar sola; \
         para permitirlo, bórrala de «motor-rechazadas.toml», en la carpeta del motor."
    )
}

/// `--motor-anterior` no pudo volver: el motor sigue como estaba.
pub fn vuelta_fallida(fallo: &dyn std::fmt::Display) -> String {
    format!("no se ha podido volver al motor anterior y el de ahora sigue igual: {fallo}")
}

/// `--motor-anterior` sin compilación anterior guardada.
pub fn sin_motor_anterior(carpeta: &Path) -> String {
    format!(
        "no hay ninguna compilación anterior del motor guardada en «{}»",
        carpeta.display()
    )
}

/// `--motor-anterior` con un motor que no instaló Programator.
pub fn motor_puesto_a_mano() -> String {
    "el motor configurado no lo instaló Programator (no está en la carpeta «herramientas» con su \
     ficha «motor.toml»): Programator no lo cambia; cámbialo a mano"
        .to_string()
}

/// La lista no trae paquetes de la variante de este motor.
pub fn sin_paquetes(numero: NumeroDeCompilacion, variante: Variante) -> String {
    format!(
        "la compilación {numero} no trae paquetes para la variante {}",
        variante.nombre()
    )
}

/// Un paquete no se pudo bajar o su huella no cuadra.
pub fn paquete_sin_bajar(nombre: &str, fallo: &dyn std::fmt::Display) -> String {
    format!("no se pudo bajar «{nombre}»: {fallo}")
}

/// Lo desempaquetado no trae el motor donde se espera.
pub fn sin_motor_en_el_paquete(carpeta: &Path) -> String {
    format!(
        "los paquetes se desempaquetaron en «{}», pero no traen llama-server",
        carpeta.display()
    )
}

/// `tar` no pudo desempaquetar un paquete.
pub fn sin_desempaquetar(paquete: &Path, desenlace: &DesenlaceDeOrden) -> String {
    let causa = match desenlace {
        DesenlaceDeOrden::Terminada { errores, .. } => errores.trim().to_string(),
        DesenlaceDeOrden::Agotada => "tardó demasiado".to_string(),
        DesenlaceDeOrden::Cortada(motivo)
        | DesenlaceDeOrden::NoSeLanzo(motivo)
        | DesenlaceDeOrden::NoSePudoEsperar(motivo)
        | DesenlaceDeOrden::SalidaIlegible(motivo) => motivo.clone(),
    };
    format!(
        "no se pudo desempaquetar «{}» con tar: {causa}",
        paquete.display()
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// Cada decisión, salvo la desactivada, cuenta en una línea qué se usa y qué hay.
    #[test]
    fn cada_decision_se_cuenta_en_una_linea() {
        let usa = Some(b("b100"));
        assert_eq!(
            linea_de_la_lista(usa, &QueHacer::Nada(PorQueNada::Desactivada)),
            None
        );
        for que in [
            QueHacer::Nada(PorQueNada::AlDia),
            QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion),
            QueHacer::Nada(PorQueNada::YaRechazada),
            QueHacer::Avisar {
                nueva: b("b200"),
                por: PorQueSoloAvisa::ModoAvisar,
            },
            QueHacer::Avisar {
                nueva: b("b200"),
                por: PorQueSoloAvisa::MotorAMano,
            },
            QueHacer::Descargar { nueva: b("b200") },
            QueHacer::AdoptarAlArrancar { nueva: b("b200") },
        ] {
            let linea = linea_de_la_lista(usa, &que).unwrap();
            assert!(linea.contains("b100"), "{linea}");
            assert!(!linea.contains('\n'), "{linea}");
            if !matches!(que, QueHacer::Nada(_)) {
                assert!(linea.contains("b200"), "{linea}");
            }
        }
        let desconocida =
            linea_de_la_lista(None, &QueHacer::Nada(PorQueNada::CompilacionDesconocida)).unwrap();
        assert!(desconocida.contains("desconocida"), "{desconocida}");
    }

    #[test]
    fn la_adopcion_dice_como_volver_atras() {
        let texto = adoptada(b("b100"), b("b200"));
        assert!(texto.contains("--motor-anterior"), "{texto}");
        let texto = rechazada(b("b100"), b("b200"), CausaDelFallo::OpcionRechazada, None);
        assert!(texto.contains("OpcionRechazada"), "{texto}");
        assert!(texto.contains("sigues con la b100"), "{texto}");
        let con_enlace = rechazada(
            b("b100"),
            b("b200"),
            CausaDelFallo::OpcionRechazada,
            Some("https://github.com/a/b/issues/new?title=x"),
        );
        assert!(con_enlace.starts_with(&texto), "{con_enlace}");
        assert!(
            con_enlace.contains("https://github.com/a/b/issues/new?title=x"),
            "{con_enlace}"
        );
        let sin_arrancar = rechazada(b("b100"), b("b200"), CausaDelFallo::NoArranca, None);
        assert!(
            sin_arrancar.contains("(NoArranca, 3 comprobaciones seguidas)"),
            "{sin_arrancar}"
        );
    }
}
