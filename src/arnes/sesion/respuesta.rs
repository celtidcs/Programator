//! La única salida de la sesión al canal: publica una respuesta en el buzón propio, dirigida a
//! quien escribió el encargo (decisión 6 de `sesion`: el desenlace sale únicamente por
//! `Canal::publicar`).

use super::publicacion;
use crate::error::Resultado;
use crate::protocolo::{Canal, Encargo, ResumenLeido};
use crate::terminal::Terminal;

/// Publica `cuerpo` como respuesta a `encargo`, dirigida a quien lo escribió. Si su buzón no dice
/// quién es, se publica igual, con lo que le falta para que la próxima le avise, y se dice en la
/// terminal. `recibido_a` es la marca de cuando la pasada leyó el canal, para el acuse.
pub(super) fn responder(
    canal: &Canal,
    cuerpo: &str,
    leido: &ResumenLeido,
    encargo: &Encargo,
    recibido_a: &str,
    terminal: &dyn Terminal,
) -> Resultado<()> {
    let cabecera = cabecera_o_aviso(canal, encargo, terminal);
    if cabecera.is_some() {
        return canal.publicar_respuesta(
            cuerpo,
            leido,
            &marca_de_tiempo(),
            cabecera.as_ref(),
            recibido_a,
        );
    }
    terminal.avisar(&publicacion::mensaje_sin_identidad(&encargo.de));
    let con_aviso = publicacion::con_aviso_sin_identidad(cuerpo, &encargo.de);
    canal.publicar_respuesta(&con_aviso, leido, &marca_de_tiempo(), None, recibido_a)
}

/// La cabecera del buzón de quien escribió `encargo`. Si existe y no se deja leer, se dice en la
/// terminal y se sigue como con un buzón sin cabecera.
pub(super) fn cabecera_o_aviso(
    canal: &Canal,
    encargo: &Encargo,
    terminal: &dyn Terminal,
) -> Option<crate::protocolo::respuesta::Cabecera> {
    canal.cabecera_de(encargo).unwrap_or_else(|fallo| {
        terminal.avisar(&publicacion::mensaje_buzon_de_origen_sin_leer(
            &encargo.de,
            &fallo,
        ));
        None
    })
}

/// La hora del latido con que se publica en el buzón, con segundos (formato del canal).
fn marca_de_tiempo() -> String {
    crate::protocolo::marca_del_latido()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::protocolo::encargo::Forma;
    use crate::terminal::TerminalDeMentira;

    /// Un buzón de origen que existe y no se deja leer se dice en la terminal (antes se callaba) y
    /// se sigue sin cabecera; uno que no existe se calla.
    #[test]
    fn un_buzon_de_origen_ilegible_se_dice_en_la_terminal() {
        let carpeta = tempfile::tempdir().unwrap();
        let canal = Canal::nuevo(carpeta.path(), "Programator").unwrap();
        std::fs::write(canal.ruta_del_fichero("roto.md"), [0xff, 0xfe, 0x00]).unwrap();
        let encargo = |de: &str| Encargo {
            de: de.to_string(),
            texto: "Para Programator: algo".to_string(),
            forma: Forma::Linea,
            latido: None,
        };
        let terminal = TerminalDeMentira::default();

        assert!(cabecera_o_aviso(&canal, &encargo("roto.md"), &terminal).is_none());
        assert!(cabecera_o_aviso(&canal, &encargo("no-existe.md"), &terminal).is_none());

        let avisos = terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("«roto.md»"), "{avisos:?}");
    }
}
