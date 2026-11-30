//! El recordatorio periódico de la tabla de modelos (apartado 5.1 de la especificación de la
//! 1.4.0): cada `[revision] recordar_la_tabla`, un aviso en la
//! terminal y en el canal de que se puede pedir la tabla y probar un modelo.
//!
//! [`que_toca`] decide sin tocar nada, con la fecha del último recordatorio, el reloj y el periodo.
//! [`guardar`] escribe el estado y [`avisar_en_el_canal`] publica el aviso. Quien lo llama, entre
//! pasadas del ciclo, lee el fichero y cuenta el aviso en la terminal.

use crate::calendario::{self, FechaHora};
use serde::Deserialize;

use std::path::Path;

use super::config::Periodo;
use super::mensajes;
use super::tabla::lista::FORMATO_DE_LA_HECHURA;
use crate::arranque::disponibles::AvisoEnElCanal;
use crate::error::Resultado;
use crate::ficheros;
use crate::protocolo::destinatarios::Identidad;
use crate::protocolo::respuesta::linea_para_varios;
use crate::protocolo::{marca_del_latido, Canal, ResumenLeido};

/// El fichero del estado, en el espacio del agente del proyecto anfitrión (`.gestor/programator/`).
pub const NOMBRE_DEL_ESTADO: &str = "recordatorio-de-la-tabla.toml";
/// Los días de `"semana"`.
const DIAS_DE_LA_SEMANA: i64 = 7;
/// Los meses de `"mes"`: un mes del calendario, del 28 de noviembre al 28 de diciembre.
const MESES_DEL_MES: i64 = 1;

/// Lo que se guarda: cuándo se recordó por última vez, o cuándo arrancó por primera vez la 1.4.0.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EstadoDelRecordatorio {
    pub ultimo: String,
}

/// Lo que toca hacer en esta vuelta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueToca {
    /// Nada: no ha pasado el periodo, o el periodo es `"nunca"`.
    Nada,
    /// Guardar la hora sin avisar: el primer arranque, o un estado que no se entiende o en el
    /// futuro, que se toman como si no hubiera.
    EmpezarAContar,
    /// Avisar y guardar la hora: una vez, aunque hayan pasado varios periodos.
    Avisar,
}

/// Qué toca, con el estado guardado (`None` si no hay) y la hora de ahora.
pub fn que_toca(guardado: Option<&str>, ahora: FechaHora, periodo: Periodo) -> QueToca {
    if periodo == Periodo::Nunca {
        return QueToca::Nada;
    }
    let Some(ultimo) = guardado
        .and_then(leer)
        .and_then(|estado| hora(&estado.ultimo))
    else {
        return QueToca::EmpezarAContar;
    };
    if ultimo > ahora {
        return QueToca::EmpezarAContar;
    }
    match siguiente(ultimo, periodo) {
        Some(cuando) if ahora >= cuando => QueToca::Avisar,
        _ => QueToca::Nada,
    }
}

/// Cuándo toca el recordatorio siguiente al de `ultimo`. `None` con `"nunca"`.
fn siguiente(ultimo: FechaHora, periodo: Periodo) -> Option<FechaHora> {
    match periodo {
        Periodo::Semana => calendario::sumar(ultimo, calendario::dias(DIAS_DE_LA_SEMANA)),
        Periodo::Mes => calendario::sumar_meses(ultimo, MESES_DEL_MES),
        Periodo::Nunca => None,
    }
}

fn hora(texto: &str) -> Option<FechaHora> {
    crate::calendario::leer(texto, FORMATO_DE_LA_HECHURA).ok()
}

fn leer(texto: &str) -> Option<EstadoDelRecordatorio> {
    toml::from_str(texto).ok()
}

/// El texto del estado con la hora de ahora.
pub fn estado_con(ahora: FechaHora) -> String {
    // La hora en este formato solo lleva cifras, guiones, dos puntos y una «T»: va entre comillas
    // tal cual, sin escapar nada.
    format!("ultimo = \"{}\"\n", ahora.strftime(FORMATO_DE_LA_HECHURA))
}

/// Deja el recordatorio en el buzón de `agente`, con una línea `Para` a todas las `identidades`.
/// Sin identidades no publica nada.
pub fn avisar_en_el_canal(
    carpeta: &Path,
    agente: &str,
    identidades: &[Identidad],
    cuerpo: &str,
) -> AvisoEnElCanal {
    let Some(linea) = linea_para_varios(identidades, mensajes::asunto_del_recordatorio()) else {
        return AvisoEnElCanal::SinIdentidades;
    };
    Canal::nuevo(carpeta, agente)
        .and_then(|canal| {
            canal.publicar_dirigido(
                cuerpo,
                &ResumenLeido::default(),
                &marca_del_latido(),
                &linea,
            )
        })
        .map_or_else(
            |fallo| AvisoEnElCanal::NoPublicado(fallo.to_string()),
            |()| AvisoEnElCanal::Publicado,
        )
}

/// Guarda el estado en `ruta`, creando su carpeta.
pub fn guardar(ruta: &Path, estado: &str) -> Resultado<()> {
    if let Some(carpeta) = ruta.parent() {
        ficheros::crear_carpeta(carpeta)?;
    }
    ficheros::escribir(ruta, estado)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn el(dia: &str) -> FechaHora {
        crate::calendario::leer(&format!("{dia}T10:00:00"), FORMATO_DE_LA_HECHURA).unwrap()
    }

    fn guardado(dia: &str) -> String {
        estado_con(el(dia))
    }

    #[test]
    fn t13_el_primer_arranque_no_avisa_y_empieza_a_contar() {
        assert_eq!(
            que_toca(None, el("2026-11-28"), Periodo::Semana),
            QueToca::EmpezarAContar
        );
    }

    #[test]
    fn t13_con_semana_avisa_a_los_siete_dias_y_no_antes() {
        let antes = guardado("2026-11-21");
        let ahora = el("2026-11-28");
        assert_eq!(
            que_toca(Some(&antes), ahora, Periodo::Semana),
            QueToca::Avisar
        );
        let ayer = ahora - calendario::segundos(1);
        assert_eq!(que_toca(Some(&antes), ayer, Periodo::Semana), QueToca::Nada);
    }

    #[test]
    fn t13_con_mes_avisa_el_mismo_dia_del_mes_siguiente() {
        let antes = guardado("2026-10-28");
        assert_eq!(
            que_toca(Some(&antes), el("2026-11-28"), Periodo::Mes),
            QueToca::Avisar
        );
        assert_eq!(
            que_toca(Some(&antes), el("2026-11-27"), Periodo::Mes),
            QueToca::Nada
        );
    }

    #[test]
    fn t13_no_repite_en_el_mismo_periodo_aunque_se_reinicie() {
        // Tras avisar se guarda la hora: un arranque nuevo en el mismo periodo lee esa hora.
        let recien_avisado = guardado("2026-11-28");
        assert_eq!(
            que_toca(Some(&recien_avisado), el("2026-12-03"), Periodo::Semana),
            QueToca::Nada
        );
    }

    #[test]
    fn t13_tras_tres_periodos_parado_avisa_una_vez() {
        let antes = guardado("2026-11-07");
        let ahora = el("2026-11-28");
        assert_eq!(
            que_toca(Some(&antes), ahora, Periodo::Semana),
            QueToca::Avisar
        );
        assert_eq!(
            que_toca(Some(&estado_con(ahora)), ahora, Periodo::Semana),
            QueToca::Nada
        );
    }

    #[test]
    fn t13_con_nunca_no_avisa_ni_guarda() {
        assert_eq!(
            que_toca(None, el("2026-11-28"), Periodo::Nunca),
            QueToca::Nada
        );
        let antes = guardado("2025-01-01");
        assert_eq!(
            que_toca(Some(&antes), el("2026-11-28"), Periodo::Nunca),
            QueToca::Nada
        );
    }

    #[test]
    fn t13_el_aviso_deja_una_linea_para_con_cada_identidad_que_ordena() {
        let carpeta = tempfile::tempdir().unwrap();
        let identidades: Vec<Identidad> = ["Claude 1", "Gemini 1"]
            .iter()
            .filter_map(|i| Identidad::leer(i))
            .collect();
        let aviso = avisar_en_el_canal(
            carpeta.path(),
            "Programator",
            &identidades,
            "el recordatorio",
        );
        assert_eq!(aviso, AvisoEnElCanal::Publicado);
        let canal = Canal::nuevo(carpeta.path(), "Programator").unwrap();
        let buzon = std::fs::read_to_string(canal.ruta_buzon("Programator")).unwrap();
        assert!(
            buzon.contains("Para Claude 1 y Gemini 1: recordatorio de la tabla de modelos"),
            "{buzon}"
        );
        assert!(buzon.contains("el recordatorio"), "{buzon}");
    }

    #[test]
    fn t13_sin_identidades_no_se_publica_nada() {
        let carpeta = tempfile::tempdir().unwrap();
        assert_eq!(
            avisar_en_el_canal(carpeta.path(), "Programator", &[], "x"),
            AvisoEnElCanal::SinIdentidades
        );
        assert!(!carpeta.path().join(".gestor").exists());
    }

    #[test]
    fn t13_el_estado_se_guarda_creando_su_carpeta_y_se_vuelve_a_leer() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("a").join(NOMBRE_DEL_ESTADO);
        let ahora = el("2026-11-28");
        guardar(&ruta, &estado_con(ahora)).unwrap();
        let leido = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(
            que_toca(Some(&leido), ahora, Periodo::Semana),
            QueToca::Nada
        );
    }

    #[test]
    fn t13_un_estado_ilegible_o_en_el_futuro_empieza_a_contar() {
        let ahora = el("2026-11-28");
        for estado in [
            "",
            "ultimo = 3",
            "ultimo = \"ayer\"",
            &guardado("2026-12-28"),
        ] {
            assert_eq!(
                que_toca(Some(estado), ahora, Periodo::Semana),
                QueToca::EmpezarAContar,
                "{estado}"
            );
        }
    }
}
