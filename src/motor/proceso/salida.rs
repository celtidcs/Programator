//! La salida de `llama-server`: cada línea sigue saliendo por la terminal, como antes de la 1.5.0,
//! y al registro técnico pasa solo lo que deja el filtro (`registro_tecnico::filtro_del_motor`).
//!
//! Antes de la 1.5.0 el motor heredaba la consola y su salida se perdía al cerrarla. Ahora escribe
//! por dos tuberías que leen dos hilos: si nadie las leyera, el motor se quedaría parado al
//! llenarse una.

use crate::motor::compatibilidad::{self, ModeloMasNuevo};
use crate::motor::comprobacion::{self, CausaDelFallo};
use crate::plataforma::ejecutable_danado::lo_que_falta_en_el_sistema;
use crate::registro_tecnico::filtro_del_motor::FiltroDelMotor;
use crate::registro_tecnico::{EventoTecnico, RegistroTecnico};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Mutex;

/// Lo que el motor dijo que explica por qué se cerró, de cada cosa lo primero que dijo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoQueDijo {
    /// Lo que no reconoció del modelo al cargarlo: un modelo más nuevo que él.
    pub mas_nuevo: Option<ModeloMasNuevo>,
    /// La causa de la lista cerrada que dijo una de sus líneas, como una opción que no acepta.
    pub causa: Option<CausaDelFallo>,
    /// La línea con que el cargador del sistema dijo que el motor pide uno más nuevo.
    pub falta_en_el_sistema: Option<String>,
}

/// [`LoQueDijo`], compartido por los hilos que leen su salida y quien pregunta por qué terminó.
pub type LoQueDijoCompartido = std::sync::Arc<Mutex<LoQueDijo>>;

/// Guarda en `destino` lo que `linea`, de una salida de `programa`, diga del modelo, de la causa o del
/// sistema; de cada cosa se queda con la primera, que es la causa.
pub(super) fn anotar_lo_que_dice(destino: &Mutex<LoQueDijo>, linea: &str, programa: &Path) {
    let falta = compatibilidad::en_la_linea(linea);
    let causa = comprobacion::causa_de_la_linea(linea);
    let del_sistema = lo_que_falta_en_el_sistema(linea, programa);
    if falta.is_none() && causa.is_none() && del_sistema.is_none() {
        return;
    }
    // Un hilo que entró en pánico con el dato tomado no puede dejar de leer el motor.
    let mut guardado = destino
        .lock()
        .unwrap_or_else(|envenenado| envenenado.into_inner());
    if guardado.mas_nuevo.is_none() {
        guardado.mas_nuevo = falta;
    }
    if guardado.causa.is_none() {
        guardado.causa = causa;
    }
    if guardado.falta_en_el_sistema.is_none() {
        guardado.falta_en_el_sistema = del_sistema.map(str::to_string);
    }
}

/// Escribe `linea` en `destino` y deja pasar el error. `println!` y `eprintln!` hacen pánico si
/// la salida de Programator está cerrada (una consola que ya no existe, una tubería que nadie
/// lee): el hilo moriría y dejaría de leer la tubería del motor, que se quedaría parado al
/// llenarla. Perder el eco de una línea no importa; dejar de leer, sí.
pub(super) fn escribir_sin_fallar(destino: &mut impl Write, linea: &str) {
    let _ = writeln!(destino, "{linea}");
}

/// Lee `lector`, una salida de `programa`, hasta que se cierra: pasa cada línea a `eco` y al registro lo
/// que deja el filtro, y guarda en `dicho` lo que el motor diga no reconocer del modelo o la causa de la lista que
/// diga. Al terminar anota cuántas líneas no pasaron y las devuelve.
pub(super) fn escuchar(
    mut lector: impl BufRead,
    eco: &mut dyn FnMut(&str),
    registro: &dyn RegistroTecnico,
    dicho: &Mutex<LoQueDijo>,
    programa: &Path,
) -> u64 {
    let mut omitidas = 0;
    let mut filtro = FiltroDelMotor::default();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match lector.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let linea = String::from_utf8_lossy(&bytes);
        let linea = linea.trim_end_matches(['\r', '\n']);
        eco(linea);
        anotar_lo_que_dice(dicho, linea, programa);
        match filtro.pasar(linea) {
            Some(evento) => registro.anotar(evento),
            None => omitidas += 1,
        }
    }
    registro.anotar(EventoTecnico::LineasDelMotorOmitidas { cuantas: omitidas });
    omitidas
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro_tecnico::RegistroDeMentira;

    /// Mil líneas salen todas por la terminal, en orden, y al registro solo las permitidas.
    #[test]
    fn todas_las_lineas_salen_por_la_terminal_y_solo_las_permitidas_al_registro() {
        let mut entrada = String::new();
        for n in 0..1_000 {
            if n % 2 == 0 {
                entrada.push_str(&format!(
                    "0.00.000.{n:03} I slot print_timing: id  0 | task {n} | n_tokens = 5\n"
                ));
            } else {
                entrada.push_str(&format!("texto del modelo CENTINELA-MODELO {n}\r\n"));
            }
        }
        let registro = RegistroDeMentira::default();
        let mut vistas = Vec::new();

        let omitidas = escuchar(
            std::io::Cursor::new(entrada.into_bytes()),
            &mut |linea| vistas.push(linea.to_string()),
            &registro,
            &Mutex::default(),
            Path::new("llama-server"),
        );

        assert_eq!(vistas.len(), 1_000);
        assert_eq!(vistas[1], "texto del modelo CENTINELA-MODELO 1");
        assert_eq!(omitidas, 500);
        let lineas = registro.lineas();
        assert_eq!(lineas.len(), 501, "500 permitidas y la cuenta de omitidas");
        assert!(lineas.iter().all(|l| !l.contains("CENTINELA")));
        assert!(
            lineas[500].contains("omitidas por el filtro: 500"),
            "{}",
            lineas[500]
        );
    }

    /// Las líneas que el motor repite seguidas, como el aviso del puerto de b10993, salen
    /// todas por la terminal pero al registro solo la primera; las demás cuentan como omitidas.
    #[test]
    fn las_lineas_repetidas_del_motor_van_una_vez_al_registro() {
        let aviso = "W srv  llama_server: NOTICE: server default port will be changed";
        let entrada = format!(
            "1.22.218.693 {aviso}\n1.22.218.694 {aviso}\n1.22.218.695 {aviso}\n\
             1.22.218.696 I slot release: id 0 | task 3\n"
        );
        let registro = RegistroDeMentira::default();
        let mut vistas = 0;

        let omitidas = escuchar(
            std::io::Cursor::new(entrada.into_bytes()),
            &mut |_| vistas += 1,
            &registro,
            &Mutex::default(),
            Path::new("llama-server"),
        );

        assert_eq!((vistas, omitidas), (4, 2));
        assert_eq!(registro.lineas().len(), 3, "{:?}", registro.lineas());
    }

    /// Una salida que no admite escritura.
    struct SalidaCerrada;

    impl Write for SalidaCerrada {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }
    }

    /// Con la salida de Programator cerrada, el eco falla sin pánico y se siguen leyendo todas
    /// las líneas del motor.
    #[test]
    fn con_la_salida_cerrada_se_sigue_leyendo_el_motor() {
        let registro = RegistroDeMentira::default();
        let mut cerrada = SalidaCerrada;

        let omitidas = escuchar(
            std::io::Cursor::new(b"uno\ndos\ntres\n".to_vec()),
            &mut |linea| escribir_sin_fallar(&mut cerrada, linea),
            &registro,
            &Mutex::default(),
            Path::new("llama-server"),
        );

        assert_eq!(omitidas, 3);
        let mut escrito = Vec::new();
        escribir_sin_fallar(&mut escrito, "eco");
        assert_eq!(escrito, b"eco\n");
    }

    #[test]
    fn una_linea_que_no_es_utf8_no_corta_la_lectura() {
        let registro = RegistroDeMentira::default();
        let mut vistas = Vec::new();
        escuchar(
            std::io::Cursor::new(b"a\xff\nb\n".to_vec()),
            &mut |linea| vistas.push(linea.to_string()),
            &registro,
            &Mutex::default(),
            Path::new("llama-server"),
        );
        assert_eq!(vistas.len(), 2);
        assert_eq!(vistas[1], "b");
    }

    /// La línea con que el motor dice que no conoce el pre-tokenizador deja su nombre, y no se
    /// pierde con lo que escribe después.
    #[test]
    fn la_linea_del_modelo_mas_nuevo_se_guarda() {
        let registro = RegistroDeMentira::default();
        let dicho = Mutex::<LoQueDijo>::default();
        escuchar(
            std::io::Cursor::new(
                b"0.00.100.000 I srv  load_model: loading model\n\
                  0.00.544.106 E llama_model_load: error loading model: error loading model \
                  vocabulary: unknown pre-tokenizer type: 'qwen4'\n\
                  0.00.544.200 E llama_model_load: error loading model: unknown model \
                  architecture: 'otra'\n\
                  0.00.600.000 E srv  load_model: failed to load model\n"
                    .to_vec(),
            ),
            &mut |_| {},
            &registro,
            &dicho,
            Path::new("llama-server"),
        );
        let dicho = dicho.lock().unwrap().clone();
        assert_eq!(
            dicho.mas_nuevo,
            Some(ModeloMasNuevo {
                que: compatibilidad::Desconocido::PreTokenizador,
                nombre: "qwen4".into()
            })
        );
        assert_eq!(dicho.causa, Some(CausaDelFallo::PreTokenizadorDesconocido));
    }

    /// Una opción que el motor no acepta queda como la causa de que se cerrara.
    #[test]
    fn la_opcion_rechazada_queda_como_causa() {
        let registro = RegistroDeMentira::default();
        let dicho = Mutex::<LoQueDijo>::default();
        escuchar(
            std::io::Cursor::new(
                b"error: invalid argument: --n-cpu-ffn\nusage: llama-server ...\n".to_vec(),
            ),
            &mut |_| {},
            &registro,
            &dicho,
            Path::new("llama-server"),
        );
        assert_eq!(
            *dicho.lock().unwrap(),
            LoQueDijo {
                mas_nuevo: None,
                causa: Some(CausaDelFallo::OpcionRechazada),
                falta_en_el_sistema: None,
            }
        );
    }

    /// La línea del cargador del sistema se guarda entera: es la que dice qué biblioteca falta.
    #[test]
    fn lo_que_el_cargador_echa_en_falta_se_guarda() {
        let linea = "llama-server: /lib/libc.so.6: version `GLIBC_2.38' not found (required by \
                     llama-server)";
        let registro = RegistroDeMentira::default();
        let dicho = Mutex::<LoQueDijo>::default();
        escuchar(
            std::io::Cursor::new(format!("{linea}\notra\n").into_bytes()),
            &mut |_| {},
            &registro,
            &dicho,
            Path::new("llama-server"),
        );
        assert_eq!(
            dicho.lock().unwrap().falta_en_el_sistema.as_deref(),
            Some(linea)
        );
    }

    #[test]
    fn sin_esa_linea_no_se_guarda_nada() {
        let registro = RegistroDeMentira::default();
        let dicho = Mutex::<LoQueDijo>::default();
        escuchar(
            std::io::Cursor::new(b"uno\nE srv  load_model: failed to load model\n".to_vec()),
            &mut |_| {},
            &registro,
            &dicho,
            Path::new("llama-server"),
        );
        assert_eq!(*dicho.lock().unwrap(), LoQueDijo::default());
    }
}
