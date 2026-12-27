//! El reparto de la ventana de contexto: cuánto pueden ocupar las novedades del canal y cuánto se
//! guarda para la respuesta del modelo. Son dos claves de `[motor]` que la carga sanea aquí, en
//! una función pura, para que un valor imposible no llegue al arnés.
//!
//! Por qué existen: un buzón ajeno grande entraría entero en cada encargo y la petición podría
//! pasar varias veces de la ventana. Sin tope para las novedades y sin sitio guardado para la
//! respuesta, una petición así se envía y el motor la rechaza.

use super::mensajes::{
    aviso_de_bytes_por_token_imposible, aviso_de_reserva_imposible,
    aviso_de_tope_de_novedades_fuera_de_rango,
};
use super::{MotorConfig, BYTES_POR_TOKEN_POR_DEFECTO};

/// La ventana de una conversación con que cuenta el arnés: `contexto` entre `paralelo`, sin
/// redondear. llama-server reparte su contexto entre las conversaciones que atiende a la vez
/// (`--parallel`), pero redondea a 256 hacia arriba el contexto y la parte de cada una
/// (`llama_context`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-context.cpp#L441-L447; igual en
/// b10993 y b12977), como calcula `motor::ventana::ventana_de_cada_conversacion`. Esta cuenta
/// nunca pasa de la ventana del motor y coincide con ella cuando la parte de cada conversación es
/// múltiplo de 256, como con los valores por defecto: lo que el arnés da por cabido, cabe.
///
/// La usan la sesión del arnés, para decidir si lo que se envía cabe; este módulo, para la reserva
/// de la respuesta; la guía del equipo y el registro de la sesión, que la cuentan. Un `paralelo`
/// de cero, que la carga ya corrige a uno, cuenta como uno.
pub fn ventana_por_conversacion(motor: &MotorConfig) -> u32 {
    motor.contexto / motor.paralelo.max(1)
}

/// Parte de la ventana, en porcentaje, que pueden ocupar las novedades del canal. Las normas de la
/// casa ocupan unos ocho mil tokens (comentario de [`super::CONTEXTO_POR_DEFECTO`]) y la respuesta
/// y las herramientas necesitan su sitio: un cuarto deja el resto para ellas y para el encargo.
pub const TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE: u32 = 25;

/// Tokens que se guardan para la respuesta del modelo: una propuesta de un fichero de unos 12 KB,
/// a los 2,8 bytes por token medidos el 04/12/2026 con el Devstral en español.
pub const RESERVA_PARA_LA_RESPUESTA_POR_DEFECTO: u32 = 4096;

/// El porcentaje más bajo que tiene sentido: con cero no entraría ninguna novedad.
pub(super) const PORCENTAJE_MINIMO: u32 = 1;

/// El porcentaje más alto que tiene sentido: la ventana entera.
pub(super) const PORCENTAJE_MAXIMO: u32 = 100;

/// Si la reserva no cabe en la ventana, se guarda esta fracción de ella: un cuarto, como el tope de
/// las novedades, para que la respuesta tenga el mismo sitio que el canal.
const PARTE_DE_LA_VENTANA_PARA_LA_RESPUESTA: u32 = 4;

pub(super) const fn tope_novedades_por_defecto() -> u32 {
    TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE
}

pub(super) const fn reserva_para_la_respuesta_por_defecto() -> u32 {
    RESERVA_PARA_LA_RESPUESTA_POR_DEFECTO
}

/// Corrige las tres claves si piden algo imposible y devuelve un aviso por cada corrección.
///
/// - `tope_novedades_porcentaje` fuera de [`PORCENTAJE_MINIMO`] a [`PORCENTAJE_MAXIMO`]: se usa el
///   de fábrica.
/// - `reserva_para_la_respuesta` igual o mayor que la ventana de una conversación
///   ([`ventana_por_conversacion`]): ninguna petición cabría; se guarda un cuarto de esa ventana.
/// - `bytes_por_token` a cero: la estimación dividiría entre cero y no comprobaría nada; se usa el
///   de fábrica.
///
/// No toca el disco ni avisa por su cuenta: quien carga la configuración decide qué hace con los
/// avisos.
pub(super) fn sanear(motor: &mut MotorConfig) -> Vec<String> {
    let mut avisos = Vec::new();

    let tope = motor.tope_novedades_porcentaje;
    if !(PORCENTAJE_MINIMO..=PORCENTAJE_MAXIMO).contains(&tope) {
        motor.tope_novedades_porcentaje = TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE;
        avisos.push(aviso_de_tope_de_novedades_fuera_de_rango(
            tope,
            TOPE_NOVEDADES_POR_DEFECTO_PORCENTAJE,
        ));
    }

    let reserva = motor.reserva_para_la_respuesta;
    let ventana = ventana_por_conversacion(motor);
    if reserva >= ventana {
        let corregida = ventana / PARTE_DE_LA_VENTANA_PARA_LA_RESPUESTA;
        motor.reserva_para_la_respuesta = corregida;
        avisos.push(aviso_de_reserva_imposible(reserva, ventana, corregida));
    }

    if motor.bytes_por_token == 0 {
        motor.bytes_por_token = BYTES_POR_TOKEN_POR_DEFECTO;
        avisos.push(aviso_de_bytes_por_token_imposible(
            BYTES_POR_TOKEN_POR_DEFECTO,
        ));
    }

    avisos
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn motor(toml: &str) -> MotorConfig {
        let texto = format!("[motor]\nmodelo = \"m.gguf\"\n{toml}");
        let config: super::super::Config = toml::from_str(&texto).unwrap();
        config.motor
    }

    #[test]
    fn de_fabrica_las_novedades_tienen_un_cuarto_y_la_respuesta_4096() {
        let de_fabrica = motor("");
        assert_eq!(de_fabrica.tope_novedades_porcentaje, 25);
        assert_eq!(de_fabrica.reserva_para_la_respuesta, 4096);
    }

    #[test]
    fn los_valores_razonables_no_se_tocan_ni_avisan() {
        let mut m = motor("tope_novedades_porcentaje = 40\nreserva_para_la_respuesta = 8000\n");
        assert!(sanear(&mut m).is_empty());
        assert_eq!(m.tope_novedades_porcentaje, 40);
        assert_eq!(m.reserva_para_la_respuesta, 8000);
    }

    #[test]
    fn un_tope_de_cero_o_de_mas_de_cien_vuelve_al_de_fabrica_y_avisa() {
        for malo in [0, 101, 500] {
            let mut m = motor(&format!("tope_novedades_porcentaje = {malo}\n"));
            let avisos = sanear(&mut m);
            assert_eq!(m.tope_novedades_porcentaje, 25, "con {malo}");
            assert_eq!(avisos.len(), 1, "con {malo}");
            assert!(
                avisos[0].contains("tope_novedades_porcentaje"),
                "{}",
                avisos[0]
            );
        }
    }

    /// El aviso da el rango que se acepta, el de las constantes.
    #[test]
    fn el_aviso_del_tope_da_el_rango_que_se_acepta() {
        let mut m = motor("tope_novedades_porcentaje = 0\n");
        let avisos = sanear(&mut m);
        assert!(
            avisos[0].contains("tiene que ir de 1 a 100:"),
            "{}",
            avisos[0]
        );
    }

    #[test]
    fn los_extremos_validos_del_tope_se_aceptan() {
        for bueno in [1, 100] {
            let mut m = motor(&format!("tope_novedades_porcentaje = {bueno}\n"));
            assert!(sanear(&mut m).is_empty(), "con {bueno}");
            assert_eq!(m.tope_novedades_porcentaje, bueno);
        }
    }

    #[test]
    fn una_reserva_que_no_deja_sitio_se_queda_en_un_cuarto_de_la_ventana_y_avisa() {
        let mut m = motor("contexto = 16384\nreserva_para_la_respuesta = 16384\n");
        let avisos = sanear(&mut m);
        assert_eq!(m.reserva_para_la_respuesta, 4096);
        assert_eq!(avisos.len(), 1);
        assert!(
            avisos[0].contains("reserva_para_la_respuesta"),
            "{}",
            avisos[0]
        );
        assert!(avisos[0].contains("16384"), "{}", avisos[0]);
    }

    /// Con conversaciones en paralelo, a cada una le toca su parte de la ventana.
    #[test]
    fn la_ventana_de_una_conversacion_es_el_contexto_entre_las_paralelas() {
        assert_eq!(
            ventana_por_conversacion(&motor("contexto = 32768\n")),
            32_768
        );
        assert_eq!(
            ventana_por_conversacion(&motor("contexto = 32768\nparalelo = 4\n")),
            8192
        );
        assert_eq!(
            ventana_por_conversacion(&motor("contexto = 32768\nparalelo = 0\n")),
            32_768
        );
    }

    /// La reserva se mide contra la ventana de una conversación, no contra el contexto entero.
    #[test]
    fn una_reserva_que_no_cabe_en_una_conversacion_se_corrige() {
        let mut m = motor("contexto = 16384\nparalelo = 4\nreserva_para_la_respuesta = 4096\n");
        let avisos = sanear(&mut m);
        assert_eq!(m.reserva_para_la_respuesta, 1024);
        assert_eq!(avisos.len(), 1);
        assert!(avisos[0].contains("4096"), "{}", avisos[0]);
    }

    /// Un `bytes_por_token` de cero vuelve al de fábrica, con su aviso.
    #[test]
    fn cero_bytes_por_token_vuelve_al_de_fabrica_y_avisa() {
        let mut m = motor("bytes_por_token = 0\n");
        let avisos = sanear(&mut m);
        assert_eq!(m.bytes_por_token, BYTES_POR_TOKEN_POR_DEFECTO);
        assert_eq!(avisos.len(), 1);
        assert!(avisos[0].contains("bytes_por_token"), "{}", avisos[0]);
        let mut bueno = motor("bytes_por_token = 3\n");
        assert!(sanear(&mut bueno).is_empty());
        assert_eq!(bueno.bytes_por_token, 3);
    }

    #[test]
    fn una_reserva_justo_por_debajo_de_la_ventana_se_acepta() {
        let mut m = motor("contexto = 8192\nreserva_para_la_respuesta = 8191\n");
        assert!(sanear(&mut m).is_empty());
        assert_eq!(m.reserva_para_la_respuesta, 8191);
    }
}
