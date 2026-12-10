//! Los textos que la carga de `programator.toml` le dice a una persona: avisos de lo que se
//! corrigió al cargar y errores de un fichero que no vale.

use super::claves_retiradas::ClaveRetirada;
use super::ventana::{PORCENTAJE_MAXIMO, PORCENTAJE_MINIMO};
use super::{NOMBRE_DEL_FICHERO_DE_CONFIGURACION, TECHO_DE_SEGUNDOS};
use std::path::Path;

/// El aviso de un tiempo del TOML que pasaba del techo.
pub(super) fn aviso_de_techo(clave: &str, valor: u64) -> String {
    format!(
        "⚠️ «{clave} = {valor}» es más de un día: se usa un día ({TECHO_DE_SEGUNDOS} segundos)."
    )
}

/// El error de un `[actualizaciones] motor` que no se conoce, con los valores que valen. Va dentro
/// del envoltorio de [`crate::error::Error::Configuracion`], que ya pone «configuración inválida:»
/// delante, y del arranque, que pone el punto final: por eso no lleva ni dos puntos ni punto.
pub(super) fn modo_del_motor_desconocido(escrito: &str) -> String {
    format!(
        "«[actualizaciones] motor = \"{escrito}\"» no vale; escribe uno de {}",
        super::motor_al_dia::ModoDelMotor::palabras()
    )
}

/// El aviso de un envoltorio de preparación vacío, que se cambia por el de fábrica.
pub(super) fn aviso_de_envoltorio_vacio() -> String {
    "⚠️ «[preparacion] envoltorio = []» dejaría sin aislar las órdenes de preparar: se usa el \
     envoltorio de fábrica."
        .to_string()
}

/// El aviso de un `[motor] tope_novedades_porcentaje` fuera de su rango, que se cambia por el de
/// fábrica.
pub(super) fn aviso_de_tope_de_novedades_fuera_de_rango(pedido: u32, usado: u32) -> String {
    format!(
        "⚠️ «[motor] tope_novedades_porcentaje = {pedido}» tiene que ir de {PORCENTAJE_MINIMO} a \
         {PORCENTAJE_MAXIMO}: se usa {usado}."
    )
}

/// El aviso de un `[motor] reserva_para_la_respuesta` que no deja sitio en la ventana para nada
/// más, y la reserva que se usa en su lugar.
pub(super) fn aviso_de_reserva_imposible(pedida: u32, ventana: u32, usada: u32) -> String {
    format!(
        "⚠️ «[motor] reserva_para_la_respuesta = {pedida}» no cabe en una ventana de {ventana} \
         tokens: ninguna petición entraría. Se guardan {usada} tokens para la respuesta."
    )
}

/// El aviso de un `[motor] bytes_por_token = 0`, que no deja estimar lo que se envía, y el valor
/// que se usa en su lugar.
pub(super) fn aviso_de_bytes_por_token_imposible(usado: u32) -> String {
    format!(
        "⚠️ «[motor] bytes_por_token = 0» no deja estimar cuánto ocupa lo que se envía al motor \
         cuando este no lo cuenta: se usa {usado}."
    )
}

/// El aviso de una clave retirada que trae el fichero: qué pasa y qué hacer.
pub(super) fn aviso_de_clave_retirada(retirada: &ClaveRetirada) -> String {
    format!(
        "⚠️ {NOMBRE_DEL_FICHERO_DE_CONFIGURACION} trae «[{}] {}», que ya no vale.\n\
         Consecuencia: no se tiene en cuenta. {}\n\
         Qué hacer: {}",
        retirada.seccion, retirada.clave, retirada.porque, retirada.que_hacer
    )
}

/// El error de un `programator.toml` que no se deja interpretar, con la ruta como la escribe el
/// sistema: con `{:?}` saldría entre comillas y, en Windows, con las barras dobladas.
pub(super) fn toml_ininteligible(ruta: &Path, causa: &dyn std::fmt::Display) -> String {
    format!("«{}» no se pudo interpretar: {causa}", ruta.display())
}

/// El error de un fichero sin `[motor] modelo`.
pub(super) fn falta_el_modelo() -> String {
    "falta «modelo» en la sección [motor]: sin fichero GGUF no hay nada que arrancar".to_string()
}
