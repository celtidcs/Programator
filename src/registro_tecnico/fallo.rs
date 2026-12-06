//! El bloque de fallo: qué falló, cómo se llegó y por dónde investigar, y el evento de un pánico.
//!
//! Del error solo se toman su variante, el tipo y el código de un error de E/S y las cifras
//! técnicas de `VentanaDesbordada`: su texto puede llevar rutas o contenido del usuario y no se
//! copia nunca.

use super::eventos::{Huella, Identificador};
use super::pistas::{codigo_del_sistema, pista_de, Pista, PISTA_DEL_ENCARGO_QUE_NO_CABE};
use super::{EventoTecnico, RegistroTecnico};
use crate::error::Error;
use std::sync::Arc;

/// El estado del momento del fallo, con lo que se sepa: cada campo va vacío cuando quien anota
/// no lo conoce.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EstadoDelFallo {
    /// La huella del encargo en curso.
    pub encargo: Option<Huella>,
    /// Intento N de M de la llamada al motor.
    pub intento: Option<(u32, u32)>,
    /// La ocupación de la conversación: la que dio el motor al rechazarla o, si no, la medida
    /// antes de enviarla.
    pub tokens: Option<u32>,
    /// La ventana de una conversación: la que dio el motor o la configurada
    /// (`contexto / paralelo`).
    pub ventana: Option<u32>,
    pub motor_vivo: Option<bool>,
    /// La VRAM libre. Hoy ningún punto de anotación la tiene medida sin coste, y sale vacía.
    pub vram_libre_mib: Option<u64>,
}

impl EstadoDelFallo {
    /// El mismo estado con los tokens y la ventana que dio el motor, si `error` los trae: son más
    /// exactos que la medida de antes de enviar y que la ventana configurada.
    pub fn con_las_cifras_de(self, error: &Error) -> Self {
        match error {
            Error::VentanaDesbordada {
                pedidos, ventana, ..
            } => Self {
                tokens: pedidos.or(self.tokens),
                ventana: ventana.or(self.ventana),
                ..self
            },
            _ => self,
        }
    }
}

/// Lo que el registro guarda de un fallo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BloqueDeFallo {
    pub pista: Pista,
    pub codigo_del_sistema: Option<i32>,
    pub tipo_io: Option<std::io::ErrorKind>,
    /// Los tokens pedidos y la ventana que dio el motor, si los dio.
    pub pedidos: Option<u32>,
    pub ventana_del_motor: Option<u32>,
    /// Lo que cabe en la ventana dejando la reserva para la respuesta, en un encargo que no se
    /// envió por no caber.
    pub cabe: Option<u32>,
    pub estado: EstadoDelFallo,
}

impl BloqueDeFallo {
    /// El bloque de `error` con el estado del momento.
    pub fn de(error: &Error, estado: EstadoDelFallo) -> Self {
        let tipo_io = match error {
            Error::Lectura { causa, .. } | Error::Escritura { causa, .. } => Some(causa.kind()),
            _ => None,
        };
        let (pedidos, ventana_del_motor) = match error {
            Error::VentanaDesbordada {
                pedidos, ventana, ..
            } => (*pedidos, *ventana),
            _ => (None, None),
        };
        Self {
            pista: pista_de(error),
            codigo_del_sistema: codigo_del_sistema(error),
            tipo_io,
            pedidos,
            ventana_del_motor,
            cabe: None,
            estado,
        }
    }

    /// El bloque de un encargo que no se envió al modelo porque su conversación no cabía: no es un
    /// error de Programator, pero el encargo se pierde y el registro tiene que decir cómo y qué
    /// probar. `cabe` es lo que cabe dejando la reserva; `estado`, con los tokens y la ventana.
    pub fn del_encargo_que_no_cabe(cabe: u32, estado: EstadoDelFallo) -> Self {
        Self {
            pista: PISTA_DEL_ENCARGO_QUE_NO_CABE,
            codigo_del_sistema: None,
            tipo_io: None,
            pedidos: None,
            ventana_del_motor: None,
            cabe: Some(cabe),
            estado,
        }
    }
}

/// Dónde del código de Programator pasó algo: la ruta relativa de un fichero de `src/`. Una ruta
/// de fuera (la de una dependencia, que trae la carpeta del usuario) no se guarda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UbicacionDelCodigo(Option<String>);

/// Cómo empieza la ruta de un fichero de Programator en `Location::file`.
const PREFIJOS_DEL_CODIGO: [&str; 2] = ["src/", "src\\"];

impl UbicacionDelCodigo {
    pub fn de(fichero: &str) -> Self {
        let es_del_codigo = PREFIJOS_DEL_CODIGO.iter().any(|p| fichero.starts_with(p))
            && fichero
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '\\' | '_' | '.'));
        Self(es_del_codigo.then(|| fichero.replace('\\', "/")))
    }

    /// La ruta, si es del código de Programator.
    pub fn ruta(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

/// El evento de un pánico: fichero, línea y hilo. El mensaje del pánico no se toma: puede llevar
/// datos del usuario.
pub fn evento_del_panico(fichero: &str, linea: u32, hilo: Option<&str>) -> EventoTecnico {
    EventoTecnico::Panico {
        ubicacion: UbicacionDelCodigo::de(fichero),
        linea,
        hilo: hilo.map(Identificador::de),
    }
}

/// Instala el gancho de pánico que anota en `registro` dónde pasó, antes del gancho que hubiera
/// (el que lo cuenta en la terminal).
pub fn instalar_gancho_de_panico(registro: Arc<dyn RegistroTecnico>) {
    let anterior = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |informacion| {
        if let Some(lugar) = informacion.location() {
            registro.anotar(evento_del_panico(
                lugar.file(),
                lugar.line(),
                std::thread::current().name(),
            ));
        }
        anterior(informacion);
    }));
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro_tecnico::mensajes::texto_del_evento;

    fn el_del_04_12() -> BloqueDeFallo {
        BloqueDeFallo::de(
            &Error::VentanaDesbordada {
                pedidos: Some(91_725),
                ventana: Some(32_768),
                motivo: "CENTINELA-ENCARGO-7f3a".into(),
            },
            EstadoDelFallo {
                encargo: Huella::de("0123456789abcdef"),
                intento: Some((1, 3)),
                tokens: Some(91_725),
                ventana: Some(32_768),
                motor_vivo: Some(true),
                vram_libre_mib: None,
            },
        )
    }

    /// El caso del 04/12 da componente, cadena, cuenta y ventana, y una pista con las claves.
    #[test]
    fn el_bloque_del_04_12_dice_que_paso_como_y_por_donde_seguir() {
        let texto = texto_del_evento(&EventoTecnico::Fallo(Box::new(el_del_04_12())));
        for esperado in [
            "FALLO en motor: VentanaDesbordada",
            "encargo=0123456789abcdef",
            "intento=1 de 3",
            "tokens=91725",
            "ventana=32768",
            "pedía 91725 tokens y la ventana es 32768",
            "tope_novedades_porcentaje",
        ] {
            assert!(texto.contains(esperado), "falta «{esperado}»: {texto}");
        }
        assert!(!texto.contains("CENTINELA"), "{texto}");
    }

    /// Las cifras que da el motor al rechazar sustituyen a las medidas; sin ellas, quedan las
    /// medidas.
    #[test]
    fn las_cifras_del_motor_pasan_por_delante_de_las_medidas() {
        let medido = EstadoDelFallo {
            tokens: Some(30_000),
            ventana: Some(16_384),
            ..EstadoDelFallo::default()
        };
        let rechazo = Error::VentanaDesbordada {
            pedidos: Some(91_725),
            ventana: Some(32_768),
            motivo: String::new(),
        };
        let del_motor = medido.clone().con_las_cifras_de(&rechazo);
        assert_eq!(
            (del_motor.tokens, del_motor.ventana),
            (Some(91_725), Some(32_768))
        );
        let sin_cifras = Error::VentanaDesbordada {
            pedidos: None,
            ventana: None,
            motivo: String::new(),
        };
        assert_eq!(medido.clone().con_las_cifras_de(&sin_cifras), medido);
        let otro = Error::MotorSinRespuesta("x".into());
        assert_eq!(medido.clone().con_las_cifras_de(&otro), medido);
    }

    /// De un error de E/S quedan la variante, el tipo y el código; la ruta, no.
    #[test]
    fn un_error_de_e_s_deja_variante_y_codigo_sin_la_ruta() {
        let bloque = BloqueDeFallo::de(
            &Error::Escritura {
                ruta: "C:/CENTINELA-RUTA/CENTINELA-FICHERO.py".into(),
                causa: std::io::Error::from_raw_os_error(32),
            },
            EstadoDelFallo::default(),
        );
        let texto = texto_del_evento(&EventoTecnico::Fallo(Box::new(bloque)));
        assert!(texto.contains("Escritura"), "{texto}");
        assert!(texto.contains("codigo=32"), "{texto}");
        assert!(!texto.contains("CENTINELA"), "{texto}");
    }

    /// Un pánico deja fichero y línea del código, sin su mensaje, que ni siquiera se recibe.
    #[test]
    fn un_panico_deja_fichero_y_linea_del_codigo() {
        let lugar = std::panic::Location::caller();
        let texto = texto_del_evento(&evento_del_panico(lugar.file(), lugar.line(), Some("main")));
        assert!(texto.contains("src/registro_tecnico/fallo.rs"), "{texto}");
        assert!(texto.contains(&format!(":{}", lugar.line())), "{texto}");
        assert!(texto.contains("hilo=main"), "{texto}");
    }

    #[test]
    fn una_ubicacion_de_fuera_del_codigo_no_se_guarda() {
        let fuera =
            UbicacionDelCodigo::de(r"C:\Users\x\CENTINELA-RUTA\.cargo\registry\src\x\lib.rs");
        assert_eq!(fuera.ruta(), None);
        let texto = texto_del_evento(&evento_del_panico(
            r"C:\Users\x\CENTINELA-RUTA\.cargo\registry\src\x\lib.rs",
            7,
            None,
        ));
        assert!(!texto.contains("CENTINELA"), "{texto}");
        assert_eq!(
            UbicacionDelCodigo::de(r"src\motor\llama.rs").ruta(),
            Some("src/motor/llama.rs")
        );
    }

    /// Cada guarda vale sola: una ruta con caracteres válidos que no empieza por `src/` no se
    /// guarda.
    #[test]
    fn una_ruta_de_caracteres_validos_fuera_de_src_no_se_guarda() {
        for fuera in [
            "/home/CENTINELA/proyecto/lib.rs",
            r"lib\CENTINELA.rs",
            "x.rs",
        ] {
            assert_eq!(UbicacionDelCodigo::de(fuera).ruta(), None, "{fuera}");
        }
    }

    /// Cada guarda vale sola: una ruta que empieza por `src/` pero trae un carácter que no es de
    /// un nombre de fichero del código no se guarda.
    #[test]
    fn una_ruta_de_src_con_caracteres_prohibidos_no_se_guarda() {
        for prohibida in [
            "src/CENTINELA RUTA/lib.rs",
            "src/C:/lib.rs",
            "src/CENTINELA-RUTA.rs",
            r"src\«cita».rs",
        ] {
            assert_eq!(
                UbicacionDelCodigo::de(prohibida).ruta(),
                None,
                "{prohibida}"
            );
        }
    }
}
