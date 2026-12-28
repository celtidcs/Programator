//! La espera de la respuesta del motor, que se puede cortar a mitad.
//!
//! Un hilo aparte lee la conexión línea a línea y manda cada una por un canal
//! ([`leer_en_otro_hilo`]). Quien espera ([`escuchar`]) no se bloquea en la lectura: espera en el
//! canal con un tope y, en cada vuelta, llegue o no una línea, mira si hay que cortar (cancelaron el
//! encargo o se acabó su tiempo) y si se han pasado los plazos. Así se corta también mientras el
//! motor procesa el contexto, cuando todavía no manda nada. Lo que va antes de la primera línea,
//! mandar la petición y esperar las cabeceras, va también en un hilo aparte ([`en_otro_hilo`]) y se
//! corta igual ([`esperar`]).

use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::flujo::{Paso, Reconstruccion};
use super::{MotivoParaCortar, Vigilancia};

/// Lo que manda el hilo lector.
#[derive(Debug, Clone, PartialEq)]
pub enum Trozo {
    Linea(String),
    /// La conexión se cerró: no hay más.
    Fin,
    /// La lectura falló.
    Fallo(String),
}

/// Los plazos de la espera.
#[derive(Debug, Clone, Copy)]
pub struct Plazos {
    /// Cuánto puede pasar sin que llegue nada (`[motor] tiempo_lectura_segundos`).
    pub silencio: Duration,
    /// Cuánto puede durar la respuesta entera (`[motor] tiempo_total_respuesta_segundos`).
    pub total: Duration,
    /// Cada cuánto se mira si hay que cortar (`[ciclo] mirar_cancelacion_cada_ms`).
    pub mirar_cada: Duration,
}

/// Por qué se dejó de esperar sin una respuesta completa.
#[derive(Debug, Clone, PartialEq)]
pub enum Corte {
    /// Lo pidió quien vigila la respuesta; lleva por qué.
    Pedido(MotivoParaCortar),
    /// Pasó `silencio` sin que llegara nada.
    Silencio,
    /// La respuesta no terminó en `total`.
    Total,
    /// La lectura o la respuesta fallaron; lleva el motivo.
    Fallo(String),
}

/// La espera mínima en el canal, para que un `mirar_cada` de cero no deje un bucle que no duerme.
const ESPERA_MINIMA: Duration = Duration::from_millis(1);

/// Hace `trabajo` en un hilo propio y manda lo que dé por el canal que devuelve. Si ya nadie lo
/// espera, se suelta: una respuesta que llegue tarde cierra su conexión.
pub fn en_otro_hilo<T: Send + 'static>(
    trabajo: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (envio, recepcion) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = envio.send(trabajo());
    });
    recepcion
}

/// Espera lo que mande el hilo de [`en_otro_hilo`], salvo que haya que cortar. No pone plazos: los
/// de la conexión los pone el agente HTTP.
pub fn esperar<T>(llegada: &Receiver<T>, vigilancia: &Vigilancia) -> Result<T, Corte> {
    loop {
        if let Some(motivo) = (vigilancia.cortar)() {
            return Err(Corte::Pedido(motivo));
        }
        match llegada.recv_timeout(vigilancia.mirar_cada.max(ESPERA_MINIMA)) {
            Ok(llegado) => return Ok(llegado),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Corte::Fallo(super::mensajes::lector_perdido()));
            }
        }
    }
}

/// Lee `fuente` en un hilo propio y manda cada línea por el canal que devuelve. El hilo termina
/// al acabarse la fuente, al fallar la lectura o en cuanto nadie escucha el canal.
pub fn leer_en_otro_hilo(fuente: impl Read + Send + 'static) -> Receiver<Trozo> {
    let (envio, recepcion) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lector = BufReader::new(fuente);
        loop {
            let mut linea = Vec::new();
            let trozo = match lector.read_until(b'\n', &mut linea) {
                Ok(0) => Trozo::Fin,
                Ok(_) => Trozo::Linea(String::from_utf8_lossy(&linea).into_owned()),
                Err(causa) => Trozo::Fallo(causa.to_string()),
            };
            let seguir = matches!(trozo, Trozo::Linea(_));
            if envio.send(trozo).is_err() || !seguir {
                break;
            }
        }
    });
    recepcion
}

/// Espera la respuesta entera en `lineas`, salvo que `cortar` dé un motivo o se pase un
/// plazo. `cortar` se mira al empezar y luego cada `plazos.mirar_cada`, no con cada línea:
/// en producción mirarla es leer un buzón.
pub fn escuchar(
    lineas: &Receiver<Trozo>,
    mut reconstruccion: Reconstruccion,
    plazos: &Plazos,
    cortar: &dyn Fn() -> Option<MotivoParaCortar>,
) -> Result<Reconstruccion, Corte> {
    let inicio = Instant::now();
    let mut ultima_linea = inicio;
    let mut ultima_mirada: Option<Instant> = None;
    loop {
        let ahora = Instant::now();
        if ultima_mirada.is_none_or(|m| ahora.duration_since(m) >= plazos.mirar_cada) {
            ultima_mirada = Some(ahora);
            if let Some(motivo) = cortar() {
                return Err(Corte::Pedido(motivo));
            }
        }
        let quedan = |plazo: Duration, desde: Instant| plazo.saturating_sub(ahora - desde);
        let total = quedan(plazos.total, inicio);
        let silencio = quedan(plazos.silencio, ultima_linea);
        if total.is_zero() {
            return Err(Corte::Total);
        }
        if silencio.is_zero() {
            return Err(Corte::Silencio);
        }
        let mirada = ultima_mirada.map_or(Duration::ZERO, |m| quedan(plazos.mirar_cada, m));
        let espera = mirada.min(total).min(silencio).max(ESPERA_MINIMA);
        match lineas.recv_timeout(espera) {
            Ok(Trozo::Linea(linea)) => {
                ultima_linea = Instant::now();
                match reconstruccion.anadir_linea(&linea) {
                    Paso::Sigue => {}
                    Paso::Terminada => return Ok(reconstruccion),
                    Paso::Fallida(motivo) => return Err(Corte::Fallo(motivo)),
                }
            }
            Ok(Trozo::Fin) => return Ok(reconstruccion),
            Ok(Trozo::Fallo(motivo)) => return Err(Corte::Fallo(motivo)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Corte::Fallo(super::mensajes::lector_perdido()));
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::flujo::Forma;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, OnceLock};

    const TROZO: &str = r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"a"}}]}"#;
    const FINAL: &str = r#"data: {"choices":[{"finish_reason":"stop","delta":{}}]}"#;

    fn plazos(silencio_ms: u64, total_ms: u64, mirar_ms: u64) -> Plazos {
        Plazos {
            silencio: Duration::from_millis(silencio_ms),
            total: Duration::from_millis(total_ms),
            mirar_cada: Duration::from_millis(mirar_ms),
        }
    }

    /// Cuántos trozos manda como mucho el motor de mentira: con un plazo roto, la prueba falla al
    /// acabarse en vez de quedarse colgada.
    const TROZOS_DEL_MOTOR_LENTO: u32 = 100;

    /// Un motor de mentira: manda `TROZO` cada `cada` hasta que nadie escucha o hasta
    /// `TROZOS_DEL_MOTOR_LENTO`, y entonces cierra con un fallo.
    fn motor_lento(cada: Duration) -> Receiver<Trozo> {
        let (envio, recepcion): (Sender<Trozo>, _) = mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..TROZOS_DEL_MOTOR_LENTO {
                std::thread::sleep(cada);
                if envio.send(Trozo::Linea(TROZO.into())).is_err() {
                    return;
                }
            }
            let _ = envio.send(Trozo::Fallo("el motor de mentira se cansó".into()));
        });
        recepcion
    }

    /// Una cancelación que llega a los `tras` de empezar, y cuándo llegó de verdad. Lo que tarda
    /// en verse se mide desde ese momento y no desde `tras`: con muchas pruebas en paralelo, el
    /// hilo que la pide puede despertar tarde, y eso no es tardanza de `escuchar`.
    fn cancelacion_a_los(
        tras: Duration,
    ) -> (
        impl Fn() -> Option<MotivoParaCortar>,
        Arc<OnceLock<Instant>>,
    ) {
        let pedida = Arc::new(AtomicBool::new(false));
        let cuando = Arc::new(OnceLock::new());
        let marca = pedida.clone();
        let anotar = cuando.clone();
        std::thread::spawn(move || {
            std::thread::sleep(tras);
            let _ = anotar.set(Instant::now());
            marca.store(true, Ordering::SeqCst);
        });
        let cancelada = move || {
            pedida
                .load(Ordering::SeqCst)
                .then(|| MotivoParaCortar::Cancelado("Claude 1".to_string()))
        };
        (cancelada, cuando)
    }

    /// Lo que pasó desde que se pidió la cancelación hasta `fin`.
    fn tardanza_desde(cuando: &OnceLock<Instant>, fin: Instant) -> Duration {
        fin - *cuando.get().unwrap()
    }

    #[test]
    fn c1_una_cancelacion_a_mitad_corta_en_menos_de_una_mirada_y_un_trozo() {
        let trozo = Duration::from_millis(100);
        let mirar = Duration::from_millis(50);
        let (cancelada, pedida_en) = cancelacion_a_los(Duration::from_millis(250));
        let lineas = motor_lento(trozo);

        let corte = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(10_000, 10_000, 50),
            &cancelada,
        )
        .unwrap_err();
        let fin = Instant::now();

        assert_eq!(
            corte,
            Corte::Pedido(MotivoParaCortar::Cancelado("Claude 1".into()))
        );
        let tardanza = tardanza_desde(&pedida_en, fin);
        assert!(tardanza < mirar + trozo, "tardó {tardanza:?} de más");
    }

    #[test]
    fn c5_se_cancela_aunque_el_motor_no_haya_mandado_nada_todavia() {
        let (_envio, lineas) = mpsc::channel::<Trozo>();
        let (cancelada, pedida_en) = cancelacion_a_los(Duration::from_millis(100));

        let corte = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(10_000, 10_000, 50),
            &cancelada,
        )
        .unwrap_err();
        let fin = Instant::now();

        assert_eq!(
            corte,
            Corte::Pedido(MotivoParaCortar::Cancelado("Claude 1".into()))
        );
        let tardanza = tardanza_desde(&pedida_en, fin);
        assert!(
            tardanza < Duration::from_millis(50 + 100),
            "tardó {tardanza:?} de más"
        );
    }

    #[test]
    fn una_cancelacion_previa_corta_antes_de_leer_nada() {
        let (envio, lineas) = mpsc::channel();
        envio.send(Trozo::Linea(FINAL.into())).unwrap();
        let corte = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(10_000, 10_000, 50),
            &|| Some(MotivoParaCortar::Cancelado("quien lo encargó".to_string())),
        )
        .unwrap_err();
        assert_eq!(
            corte,
            Corte::Pedido(MotivoParaCortar::Cancelado("quien lo encargó".into()))
        );
    }

    #[test]
    fn c3_el_silencio_corta_aunque_quede_plazo_total() {
        let (_envio, lineas) = mpsc::channel::<Trozo>();
        let corte = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(100, 10_000, 50),
            &|| None,
        )
        .unwrap_err();
        assert_eq!(corte, Corte::Silencio);
    }

    /// Los trozos llegan cada 20 ms y el silencio permitido es de 500: cada trozo lo renueva, y
    /// solo puede cortar el total, a los 1 000. Si el silencio se contara desde el principio y no
    /// desde el último trozo, cortaría él a los 500.
    ///
    /// **Por qué tanto margen.** Con la suite en paralelo y cargada, los hilos de la prueba pueden
    /// tardar en despertar bastante más de lo que piden: con trozos cada 30 ms y un silencio de
    /// 100, una vez en 150 pasadas de la suite en Linux cortó el silencio y la prueba falló sin que
    /// el código cambiara. Ahora un hilo tendría que quedarse parado casi medio segundo.
    #[test]
    fn c3_el_plazo_total_corta_aunque_lleguen_trozos() {
        let lineas = motor_lento(Duration::from_millis(20));
        let inicio = Instant::now();
        let corte = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(500, 1_000, 50),
            &|| None,
        )
        .unwrap_err();
        assert_eq!(corte, Corte::Total);
        assert!(inicio.elapsed() >= Duration::from_millis(1_000));
    }

    #[test]
    fn c2_sin_cancelacion_llega_la_respuesta_entera() {
        let fuente = format!("{TROZO}\n\n{TROZO}\n\n{FINAL}\n\ndata: [DONE]\n\n");
        let lineas = leer_en_otro_hilo(std::io::Cursor::new(fuente.into_bytes()));
        let reconstruccion = escuchar(
            &lineas,
            Reconstruccion::nueva(Forma::Flujo),
            &plazos(10_000, 10_000, 50),
            &|| None,
        )
        .unwrap();
        let json = reconstruccion.respuesta().unwrap();
        assert_eq!(json["choices"][0]["message"]["content"], "aa");
    }

    #[test]
    fn el_hilo_lector_avisa_del_fin_y_de_los_fallos() {
        struct Rota;
        impl Read for Rota {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("conexión rota"))
            }
        }
        let vacia = leer_en_otro_hilo(std::io::Cursor::new(Vec::new()));
        assert_eq!(vacia.recv().unwrap(), Trozo::Fin);
        let rota = leer_en_otro_hilo(Rota);
        assert!(matches!(rota.recv().unwrap(), Trozo::Fallo(m) if m.contains("rota")));
    }
}
