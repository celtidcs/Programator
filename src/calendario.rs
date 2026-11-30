//! Fechas y horas del reloj de pared: el único módulo que conoce la biblioteca de calendario.
//!
//! **Por qué existe.** Hasta la 1.4.0 el calendario lo daba `chrono`, y RustSec la declaró sin
//! mantenimiento (RUSTSEC-2026-0543, https://rustsec.org/advisories/RUSTSEC-2026-0543.html), con
//! `jiff` entre las alternativas que recomienda. Con todo el uso detrás de estos nombres, cambiar
//! otra vez de biblioteca solo toca este fichero.
//!
//! Las horas sin zona ([`FechaHora`], [`Dia`]) son la hora local tal como se escribe en el canal y
//! en los ficheros; [`FechaHoraLocal`] lleva además la zona del sistema, para el latido.

pub use jiff::civil::{Date as Dia, DateTime as FechaHora, Time as Hora};
pub use jiff::SignedDuration as Lapso;
pub use jiff::ZonedDateTime as FechaHoraLocal;

/// Por qué no se pudo leer una fecha.
pub type ErrorDeFecha = jiff::Error;

/// Segundos de un minuto y de un día, para pasar plazos de la configuración a un [`Lapso`].
const SEGUNDOS_POR_MINUTO: i64 = 60;
const SEGUNDOS_POR_DIA: i64 = 86_400;

/// Ahora, en la zona del sistema.
pub fn ahora_local() -> FechaHoraLocal {
    FechaHoraLocal::now()
}

/// Ahora, en hora local y sin zona.
pub fn ahora() -> FechaHora {
    ahora_local().datetime()
}

/// El día de hoy, en hora local.
pub fn hoy() -> Dia {
    ahora_local().date()
}

/// Lee una fecha y hora con un formato de `strftime` (`%Y-%m-%d %H:%M:%S`). Tiene que leerse el
/// texto entero.
pub fn leer(texto: &str, formato: &str) -> Result<FechaHora, ErrorDeFecha> {
    FechaHora::strptime(formato, texto)
}

/// Lee un día con un formato de `strftime` (`%Y-%m-%d`).
pub fn leer_dia(texto: &str, formato: &str) -> Result<Dia, ErrorDeFecha> {
    Dia::strptime(formato, texto)
}

/// Lee una hora del día con un formato de `strftime` (`%H:%M:%S`).
pub fn leer_hora(texto: &str, formato: &str) -> Result<Hora, ErrorDeFecha> {
    Hora::strptime(formato, texto)
}

/// `n` segundos.
pub fn segundos(n: i64) -> Lapso {
    Lapso::from_secs(n)
}

/// `n` minutos; si no caben, el lapso más largo (o el más corto, si `n` es negativo).
pub fn minutos(n: i64) -> Lapso {
    por(n, SEGUNDOS_POR_MINUTO)
}

/// `n` días; si no caben, el lapso más largo (o el más corto, si `n` es negativo).
pub fn dias(n: i64) -> Lapso {
    por(n, SEGUNDOS_POR_DIA)
}

fn por(n: i64, segundos_de_cada_uno: i64) -> Lapso {
    match n.checked_mul(segundos_de_cada_uno) {
        Some(total) => Lapso::from_secs(total),
        None if n < 0 => Lapso::MIN,
        None => Lapso::MAX,
    }
}

/// `fecha` más `lapso`; `None` si se sale del calendario.
pub fn sumar(fecha: FechaHora, lapso: Lapso) -> Option<FechaHora> {
    fecha.checked_add(lapso).ok()
}

/// `fecha` más `lapso`, en la zona de `fecha`; `None` si se sale del calendario.
pub fn sumar_en_su_zona(fecha: &FechaHoraLocal, lapso: Lapso) -> Option<FechaHoraLocal> {
    fecha.checked_add(lapso).ok()
}

/// La hora más lejana que el calendario sabe escribir, en la zona de `fecha`: lo que vale una
/// suma que se sale.
pub fn lo_mas_lejano_en_su_zona(fecha: &FechaHoraLocal) -> FechaHoraLocal {
    jiff::Timestamp::MAX.to_zoned_datetime(fecha.time_zone().clone())
}

/// `fecha` más `meses` meses de calendario. Si el día no existe en el mes al que llega, se queda
/// en el último (31 de enero más un mes es 28 o 29 de febrero). `None` si se sale del calendario.
pub fn sumar_meses(fecha: FechaHora, meses: i64) -> Option<FechaHora> {
    let tramo = jiff::Span::new().try_months(meses).ok()?;
    fecha.checked_add(tramo).ok()
}

/// Un día concreto, para las pruebas.
#[cfg(test)]
pub(crate) fn dia(anio: i16, mes: i8, dia: i8) -> Dia {
    jiff::civil::date(anio, mes, dia)
}

/// Una hora local concreta en la zona del sistema, para las pruebas.
#[cfg(test)]
pub(crate) fn en_la_zona_del_sistema(fecha: FechaHora) -> FechaHoraLocal {
    fecha
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .unwrap()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_lee_y_se_escribe_con_los_formatos_del_canal() {
        let fecha = leer("2026-11-25 10:00:05", "%Y-%m-%d %H:%M:%S").unwrap();
        assert_eq!(fecha, dia(2026, 11, 25).at(10, 0, 5, 0));
        assert_eq!(
            fecha.strftime("%Y%m%d-%H%M%S").to_string(),
            "20261125-100005"
        );
        assert_eq!(fecha.strftime("%Y-%m").to_string(), "2026-11");
        assert_eq!(
            leer("2026-11-25 10:00", "%Y-%m-%d %H:%M").unwrap(),
            dia(2026, 11, 25).at(10, 0, 0, 0)
        );
        assert!(leer("2026-11-25 10:00:05 y más", "%Y-%m-%d %H:%M:%S").is_err());
        assert!(leer("no es una fecha", "%Y-%m-%d %H:%M:%S").is_err());
        assert_eq!(
            leer_dia("2026-11-25", "%Y-%m-%d").unwrap(),
            dia(2026, 11, 25)
        );
        assert!(leer_hora("10:00:05", "%H:%M:%S").is_ok());
        assert!(leer_hora("25:00:05", "%H:%M:%S").is_err());
    }

    #[test]
    fn los_lapsos_que_no_caben_se_quedan_en_el_extremo() {
        assert_eq!(minutos(60), segundos(3600));
        assert_eq!(dias(2), segundos(172_800));
        assert_eq!(dias(i64::MAX), Lapso::MAX);
        assert_eq!(minutos(i64::MIN), Lapso::MIN);
    }

    #[test]
    fn sumar_fuera_del_calendario_no_da_fecha() {
        let fecha = dia(2026, 1, 31).at(10, 0, 0, 0);
        assert_eq!(
            sumar(fecha, minutos(60)),
            Some(dia(2026, 1, 31).at(11, 0, 0, 0))
        );
        assert_eq!(sumar(fecha, Lapso::MAX), None);
        assert_eq!(
            sumar_meses(fecha, 1),
            Some(dia(2026, 2, 28).at(10, 0, 0, 0))
        );
        assert_eq!(sumar_meses(fecha, i64::MAX), None);
        let local = en_la_zona_del_sistema(fecha);
        assert_eq!(
            sumar_en_su_zona(&local, segundos(30)).map(|f| f.datetime()),
            Some(dia(2026, 1, 31).at(10, 0, 30, 0))
        );
        assert_eq!(sumar_en_su_zona(&local, Lapso::MAX), None);
    }
}
