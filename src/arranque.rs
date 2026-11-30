//! Puesta en marcha: instalar las normas de la casa en la carpeta elegida, detectar novedades
//! y redactar avisos contextuales para el operador.

pub mod disponibles;
mod guia;
mod mensajes;
#[cfg(test)]
mod pruebas;
mod sondeo;
pub mod vigilante;

pub use self::guia::{componer_la_guia, instalar_normas, publicar_guia, DatosDeLaGuia};
pub use self::mensajes::{
    bloque, cadencia_sondeo, mensaje_argumento_falta_valor, mensaje_argumento_no_entendido,
    mensaje_atendiendo_pendientes, mensaje_canal_parcialmente_ilegible, mensaje_carpeta_de_trabajo,
    mensaje_carpeta_inexistente, mensaje_desenlace_atendidos, mensaje_desenlace_buzon_a_medias,
    mensaje_desenlace_motor_cargando, mensaje_desenlace_sin_encargos, mensaje_encargos_en_cola,
    mensaje_fallo_arranque, mensaje_fallo_pasada_ciclo, mensaje_fallo_publicar_guia,
    mensaje_fallo_sondeo_canal, mensaje_guia_para_personas, mensaje_guia_publicada,
    mensaje_instrucciones_instaladas, mensaje_listo_primer_arranque, mensaje_listo_reinicio,
    mensaje_novedades_atendiendo, mensaje_orientacion_modelo_pago, mensaje_publicaciones_fallidas,
    mensaje_se_retoma_lo_aplazado, mensaje_sin_carpeta_elegida, mensaje_version,
    ORIGEN_VENTANA_EMERGENTE, TITULO_DEL_DIALOGO_DE_CARPETA,
};
pub use self::sondeo::{hay_novedades, Sondeo};
