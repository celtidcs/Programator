//! Los textos del registro técnico: cada evento en una sola función, y la línea entera con su hora,
//! su origen y su gravedad. Ningún texto lleva nada que no esté en el evento, y el evento no lleva
//! nada del usuario (`eventos`).

use super::eventos::{
    Componente, EstadoTecnico, EventoTecnico, FinDeLaSesion, Gravedad, Huella, MotivoDelCorte,
    Origen,
};
use super::fallo::BloqueDeFallo;
use crate::arnes::herramientas::CategoriaDeLaDenegacion;

/// La línea entera: `hora origen gravedad texto`.
pub fn linea(hora: &str, evento: &EventoTecnico) -> String {
    format!(
        "{hora} {} {} {}",
        nombre_del_origen(evento.origen()),
        letra_de_la_gravedad(evento.gravedad()),
        texto_del_evento(evento)
    )
}

/// El texto de un evento.
pub fn texto_del_evento(evento: &EventoTecnico) -> String {
    match evento {
        EventoTecnico::SesionIniciada { version, sistema } => {
            format!("sesión iniciada: Programator {version} en {sistema}")
        }
        EventoTecnico::Ventana {
            contexto,
            paralelo,
            bytes_por_token,
            tope_novedades_porcentaje,
            reserva_para_la_respuesta,
            umbral_aviso_contexto,
        } => format!(
            "ventana: contexto={contexto} paralelo={paralelo} bytes_por_token={bytes_por_token} \
             tope_novedades_porcentaje={tope_novedades_porcentaje} \
             reserva_para_la_respuesta={reserva_para_la_respuesta} \
             umbral_aviso_contexto={umbral_aviso_contexto}"
        ),
        EventoTecnico::Equipo {
            gpu,
            vram_mib,
            ram_mib,
        } => format!(
            "equipo: gpu={} vram_mib={} ram_mib={}",
            gpu.as_ref().map_or(SIN_DATO, |g| g.como_texto()),
            cifra(*vram_mib),
            cifra(*ram_mib)
        ),
        EventoTecnico::MotorArrancado {
            modelo,
            capas_en_tarjeta,
            capas_del_modelo,
            expertos_en_ram,
            ffn_en_ram,
            cache_en_ram,
            patrones_en_ram,
            cache_k,
            cache_v,
        } => format!(
            "motor arrancado: modelo={} capas_en_tarjeta={} capas_del_modelo={} \
             expertos_en_ram={expertos_en_ram} ffn_en_ram={ffn_en_ram} cache_en_ram={} \
             patrones_en_ram={patrones_en_ram} cache_k={} cache_v={}",
            modelo.como_texto(),
            cifra(*capas_en_tarjeta),
            cifra(*capas_del_modelo),
            if *cache_en_ram { "sí" } else { "no" },
            cache_k.as_ref().map_or(SIN_DATO, |tipo| tipo.como_texto()),
            cache_v.as_ref().map_or(SIN_DATO, |tipo| tipo.como_texto())
        ),
        EventoTecnico::MotorListo { tardo } => {
            format!("motor listo en {} ms", tardo.as_millis())
        }
        EventoTecnico::MotorTerminado {
            codigo,
            senal,
            vivo,
        } => format!(
            "motor terminado: codigo={} senal={} vivo_s={}",
            cifra(*codigo),
            cifra(*senal),
            vivo.as_secs()
        ),
        EventoTecnico::Reintento { intento, de } => format!("reintento {intento} de {de}"),
        EventoTecnico::Rechazo {
            estado_http,
            tipo,
            pedidos,
            ventana,
        } => format!(
            "rechazo del motor: http={estado_http} tipo={} pedidos={} ventana={}",
            tipo.nombre(),
            cifra(*pedidos),
            cifra(*ventana)
        ),
        EventoTecnico::Ocupacion {
            tokens,
            contada,
            ventana,
        } => format!(
            "ocupación: tokens={tokens} ({}) ventana={ventana}",
            if *contada { "contados" } else { "estimados" }
        ),
        EventoTecnico::CuentaNoDisponible => {
            "el motor no pudo contar los tokens: se estima por bytes".to_string()
        }
        EventoTecnico::NovedadesRecortadas {
            buzones,
            bytes_omitidos,
        } => format!("novedades recortadas: buzones={buzones} bytes_omitidos={bytes_omitidos}"),
        EventoTecnico::EncargoLlegado { encargo } => {
            format!("encargo llegado: {}", huella(encargo.as_ref()))
        }
        EventoTecnico::EncargoEmpezado { encargo } => {
            format!("encargo empezado: {}", huella(encargo.as_ref()))
        }
        EventoTecnico::EncargoTerminado { encargo, estado } => format!(
            "encargo terminado: {} estado={}",
            huella(encargo.as_ref()),
            nombre_del_estado(*estado)
        ),
        EventoTecnico::EncargoSinEnviar {
            encargo,
            tokens,
            cabe,
        } => format!(
            "encargo sin enviar, no cabe: {} tokens={tokens} cabe={cabe}",
            huella(encargo.as_ref())
        ),
        EventoTecnico::EncargoCortado { encargo, motivo } => format!(
            "encargo cortado por el arnés: {} motivo={}",
            huella(encargo.as_ref()),
            nombre_del_corte(*motivo)
        ),
        EventoTecnico::Herramienta { nombre, denegada } => match denegada {
            None => format!("herramienta {nombre}: concedida"),
            Some(categoria) => format!(
                "herramienta {nombre}: denegada motivo={}",
                nombre_de_la_denegacion(*categoria)
            ),
        },
        EventoTecnico::LineaDelMotor {
            marca,
            nivel,
            componente,
            funcion,
            campos,
            modelo,
        } => {
            let mut partes = vec![
                format!("[{}]", cifra(*marca)),
                nivel.to_string(),
                (*componente).to_string(),
            ];
            if !funcion.is_empty() {
                partes.push((*funcion).to_string());
            }
            partes.extend(campos.iter().map(|(n, v)| format!("{n}={v}")));
            if let Some(modelo) = modelo {
                partes.push(format!("modelo={}", modelo.como_texto()));
            }
            partes.join(" ")
        }
        EventoTecnico::LineasDelMotorOmitidas { cuantas } => {
            format!("líneas de llama-server omitidas por el filtro: {cuantas}")
        }
        EventoTecnico::Fallo(bloque) => bloque_de_fallo(bloque),
        EventoTecnico::Panico {
            ubicacion,
            linea,
            hilo,
        } => format!(
            "PÁNICO en {}:{linea} hilo={}",
            ubicacion.ruta().unwrap_or(FUERA_DEL_CODIGO),
            hilo.as_ref().map_or(SIN_DATO, |h| h.como_texto())
        ),
        EventoTecnico::MotorPuestoAlDia {
            anterior,
            nueva,
            resultado,
        } => format!(
            "motor puesto al día: anterior={} nueva={nueva} resultado={}",
            cifra(*anterior),
            resultado.nombre()
        ),
        EventoTecnico::AislamientoIncompleto { carencia } => format!(
            "aislamiento incompleto: {}; el código del modelo se ejecuta igualmente",
            carencia.nombre()
        ),
        EventoTecnico::RutaDelCodigoSaltada => {
            "ruta del código saltada: no se le pudo dar al código del modelo una de las rutas que \
             lee; la ruta y la causa, en la terminal"
                .to_string()
        }
        EventoTecnico::SesionTerminada { fin } => format!(
            "sesión terminada: {}",
            match fin {
                FinDeLaSesion::Normal => "normal",
                FinDeLaSesion::PorError => "por error",
                FinDeLaSesion::PorCtrlC => "por Ctrl+C",
                FinDeLaSesion::PorSenalDeTerminar => "por una señal de terminar (SIGTERM)",
                FinDeLaSesion::PorCierreDeLaTerminal => "por el cierre de la terminal (SIGHUP)",
                FinDeLaSesion::PorAvisoDeLaConsola => {
                    "por un aviso de la consola (Ctrl+C, Ctrl+Break o su cierre)"
                }
            }
        ),
    }
}

/// Lo que se escribe donde falta un dato.
const SIN_DATO: &str = "-";

/// Lo que se escribe en vez de una ubicación que no es del código de Programator.
const FUERA_DEL_CODIGO: &str = "fuera del código de Programator";

/// Sangría de las líneas de un bloque de fallo tras la primera.
const SANGRIA_DEL_BLOQUE: &str = "    ";

/// El bloque de fallo: qué falló, el estado del momento y por dónde investigar.
fn bloque_de_fallo(bloque: &BloqueDeFallo) -> String {
    let pista = &bloque.pista;
    let estado = &bloque.estado;
    let cadena = match bloque.tipo_io {
        Some(tipo) => format!("{} <- io::{tipo:?}", pista.variante),
        None => pista.variante.to_string(),
    };
    let intento = estado
        .intento
        .map_or_else(|| SIN_DATO.to_string(), |(n, de)| format!("{n} de {de}"));
    let motor_vivo = match estado.motor_vivo {
        Some(true) => "sí",
        Some(false) => "no",
        None => SIN_DATO,
    };
    let cifras = cifras_de_la_causa(bloque);
    [
        format!(
            "FALLO en {}: {} codigo={}",
            nombre_del_componente(pista.componente),
            pista.variante,
            cifra(bloque.codigo_del_sistema)
        ),
        format!("cadena: {cadena}"),
        format!(
            "estado: encargo={} intento={intento} tokens={} ventana={} motor_vivo={motor_vivo} \
             vram_libre_mib={}",
            huella(estado.encargo.as_ref()),
            cifra(estado.tokens),
            cifra(estado.ventana),
            cifra(estado.vram_libre_mib)
        ),
        format!("causa probable: {}{cifras}", pista.causa),
        format!("qué mirar primero: {}", pista.mirar),
    ]
    .join(&format!("\n{SANGRIA_DEL_BLOQUE}"))
}

/// Las cifras del momento que acompañan a la causa: las que dio el motor al rechazar, o las de un
/// encargo que no se envió por no caber. Vacío si no hay ninguna.
fn cifras_de_la_causa(bloque: &BloqueDeFallo) -> String {
    let estado = &bloque.estado;
    match (bloque.pedidos, bloque.ventana_del_motor, bloque.cabe) {
        (Some(pedidos), Some(ventana), _) => {
            format!(" (pedía {pedidos} tokens y la ventana es {ventana})")
        }
        (_, _, Some(cabe)) => format!(
            " (ocupaba {} tokens, la ventana es {} y caben {cabe} dejando la reserva)",
            cifra(estado.tokens),
            cifra(estado.ventana)
        ),
        _ => String::new(),
    }
}

/// Cómo se llegó a un fallo: cuántos sucesos anotó el registro antes de él y desde qué hora. Se
/// cuentan sucesos y no líneas, porque un suceso puede ocupar varias (un bloque de fallo anterior,
/// por ejemplo).
pub fn antecedentes(sucesos: u64, desde: Option<&str>) -> String {
    format!(
        "{SANGRIA_DEL_BLOQUE}cómo se llegó: {} de este registro, desde {}",
        sucesos_anteriores(sucesos),
        desde.unwrap_or(SIN_DATO)
    )
}

/// «el suceso anterior» o «los N sucesos anteriores», según cuántos sean.
fn sucesos_anteriores(sucesos: u64) -> String {
    if sucesos == 1 {
        "el suceso anterior".to_string()
    } else {
        format!("los {sucesos} sucesos anteriores")
    }
}

/// Una cifra que puede faltar.
fn cifra<T: std::fmt::Display>(valor: Option<T>) -> String {
    valor.map_or_else(|| SIN_DATO.to_string(), |v| v.to_string())
}

fn huella(encargo: Option<&Huella>) -> &str {
    encargo.map_or(SIN_DATO, Huella::como_texto)
}

fn nombre_del_origen(origen: Origen) -> &'static str {
    match origen {
        Origen::Programator => "programator",
        Origen::LlamaServer => "llama-server",
    }
}

fn letra_de_la_gravedad(gravedad: Gravedad) -> &'static str {
    match gravedad {
        Gravedad::Info => "I",
        Gravedad::Aviso => "W",
        Gravedad::Error => "E",
    }
}

fn nombre_del_corte(motivo: MotivoDelCorte) -> &'static str {
    match motivo {
        MotivoDelCorte::TopeDeHerramientas => "tope_de_herramientas",
        MotivoDelCorte::DenegacionesSeguidas => "denegaciones_seguidas",
        MotivoDelCorte::EtiquetaComoTexto => "etiqueta_como_texto",
        MotivoDelCorte::MotorSinRespuesta => "motor_sin_respuesta",
        MotivoDelCorte::VentanaDesbordada => "ventana_desbordada",
        MotivoDelCorte::FueraDePlazo => "fuera_de_plazo",
    }
}

/// El nombre de la categoría de una denegación. El de un error de E/S lleva su tipo
/// (`std::io::ErrorKind`), que es un nombre fijo de la biblioteca estándar.
fn nombre_de_la_denegacion(categoria: CategoriaDeLaDenegacion) -> String {
    let fijo = match categoria {
        CategoriaDeLaDenegacion::FueraDelRepertorio => "fuera_del_repertorio",
        CategoriaDeLaDenegacion::Prohibida => "prohibida",
        CategoriaDeLaDenegacion::Pendiente => "pendiente",
        CategoriaDeLaDenegacion::ArgumentoNoValido => "argumento_no_valido",
        CategoriaDeLaDenegacion::FueraDeLaCarpeta => "fuera_de_la_carpeta",
        CategoriaDeLaDenegacion::NoEncontrado => "no_encontrado",
        CategoriaDeLaDenegacion::NombreReservado => "nombre_reservado",
        CategoriaDeLaDenegacion::SinNombreLibre => "sin_nombre_libre",
        CategoriaDeLaDenegacion::FueraDeLaListaBlanca => "fuera_de_la_lista_blanca",
        CategoriaDeLaDenegacion::Otra => "otra",
        CategoriaDeLaDenegacion::EntradaSalida(tipo) => return format!("entrada_salida:{tipo:?}"),
    };
    fijo.to_string()
}

fn nombre_del_estado(estado: EstadoTecnico) -> &'static str {
    match estado {
        EstadoTecnico::Pendiente => "pendiente",
        EstadoTecnico::EnCurso => "en_curso",
        EstadoTecnico::Atendido => "atendido",
        EstadoTecnico::Cancelado => "cancelado",
        EstadoTecnico::Cerrado => "cerrado",
        EstadoTecnico::Visto => "visto",
    }
}

/// El nombre de un componente, como sale en el registro y en el bloque de fallo.
pub fn nombre_del_componente(componente: Componente) -> &'static str {
    match componente {
        Componente::Arranque => "arranque",
        Componente::Configuracion => "configuración",
        Componente::Motor => "motor",
        Componente::Canal => "canal",
        Componente::Arnes => "arnés",
        Componente::Herramienta => "herramienta",
        Componente::Verificacion => "verificación",
        Componente::Banco => "banco",
        Componente::Revision => "revisión",
    }
}

/// El aviso de la terminal cuando el registro no se puede abrir. Sale una vez y Programator
/// sigue sin registro.
pub fn aviso_sin_registro(fallo: &crate::error::Error) -> String {
    format!(
        "⚠️ No se pudo abrir el registro técnico de la sesión ({fallo}). Programator sigue \
         trabajando, pero esta sesión no dejará «sesion.log»."
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::compilacion::NumeroDeCompilacion;
    use crate::registro_tecnico::eventos::{
        Identificador, ResultadoDeLaPuestaAlDia, TipoDeRechazo,
    };
    use crate::registro_tecnico::fallo::{evento_del_panico, EstadoDelFallo};
    use std::time::Duration;

    /// El número de cada variante de [`EventoTecnico`]. Sin rama comodín: una variante nueva no
    /// compila hasta tener aquí su número, y la prueba de abajo falla hasta que
    /// [`uno_de_cada_evento`] traiga un ejemplo suyo.
    fn numero_de_la_variante(evento: &EventoTecnico) -> usize {
        match evento {
            EventoTecnico::SesionIniciada { .. } => 0,
            EventoTecnico::Ventana { .. } => 1,
            EventoTecnico::Equipo { .. } => 2,
            EventoTecnico::MotorArrancado { .. } => 3,
            EventoTecnico::MotorListo { .. } => 4,
            EventoTecnico::MotorTerminado { .. } => 5,
            EventoTecnico::Reintento { .. } => 6,
            EventoTecnico::Rechazo { .. } => 7,
            EventoTecnico::Ocupacion { .. } => 8,
            EventoTecnico::CuentaNoDisponible => 9,
            EventoTecnico::NovedadesRecortadas { .. } => 10,
            EventoTecnico::EncargoLlegado { .. } => 11,
            EventoTecnico::EncargoEmpezado { .. } => 12,
            EventoTecnico::EncargoTerminado { .. } => 13,
            EventoTecnico::EncargoSinEnviar { .. } => 14,
            EventoTecnico::EncargoCortado { .. } => 15,
            EventoTecnico::Herramienta { .. } => 16,
            EventoTecnico::LineaDelMotor { .. } => 17,
            EventoTecnico::LineasDelMotorOmitidas { .. } => 18,
            EventoTecnico::Fallo(_) => 19,
            EventoTecnico::Panico { .. } => 20,
            EventoTecnico::SesionTerminada { .. } => 21,
            EventoTecnico::MotorPuestoAlDia { .. } => 22,
            EventoTecnico::AislamientoIncompleto { .. } => 23,
            EventoTecnico::RutaDelCodigoSaltada => 24,
        }
    }

    /// Cuántas variantes numera [`numero_de_la_variante`].
    const VARIANTES_DEL_EVENTO: usize = 25;

    fn uno_de_cada_evento() -> Vec<EventoTecnico> {
        let encargo = Huella::de("0123456789abcdef");
        vec![
            EventoTecnico::SesionIniciada {
                version: "1.5.0",
                sistema: "linux",
            },
            EventoTecnico::Ventana {
                contexto: 32_768,
                paralelo: 2,
                bytes_por_token: 2,
                tope_novedades_porcentaje: 25,
                reserva_para_la_respuesta: 4096,
                umbral_aviso_contexto: 70,
            },
            EventoTecnico::Equipo {
                gpu: Some(Identificador::de("GPU")),
                vram_mib: Some(12_288),
                ram_mib: None,
            },
            EventoTecnico::MotorArrancado {
                modelo: Identificador::de("m.gguf"),
                capas_en_tarjeta: Some(40),
                capas_del_modelo: None,
                expertos_en_ram: 5,
                ffn_en_ram: 0,
                cache_en_ram: true,
                patrones_en_ram: 1,
                cache_k: Some(Identificador::de("q4_0")),
                cache_v: None,
            },
            EventoTecnico::MotorListo {
                tardo: Duration::from_millis(5),
            },
            EventoTecnico::MotorTerminado {
                codigo: Some(3),
                senal: None,
                vivo: Duration::from_secs(9),
            },
            EventoTecnico::Reintento { intento: 1, de: 2 },
            EventoTecnico::Rechazo {
                estado_http: 503,
                tipo: TipoDeRechazo::NoDisponible,
                pedidos: None,
                ventana: None,
            },
            EventoTecnico::Ocupacion {
                tokens: 10,
                contada: true,
                ventana: 16_384,
            },
            EventoTecnico::CuentaNoDisponible,
            EventoTecnico::NovedadesRecortadas {
                buzones: 1,
                bytes_omitidos: 100,
            },
            EventoTecnico::EncargoLlegado {
                encargo: encargo.clone(),
            },
            EventoTecnico::EncargoEmpezado {
                encargo: encargo.clone(),
            },
            EventoTecnico::EncargoTerminado {
                encargo: encargo.clone(),
                estado: EstadoTecnico::Cerrado,
            },
            EventoTecnico::EncargoSinEnviar {
                encargo: encargo.clone(),
                tokens: 20_000,
                cabe: 12_288,
            },
            EventoTecnico::EncargoCortado {
                encargo,
                motivo: MotivoDelCorte::FueraDePlazo,
            },
            EventoTecnico::Herramienta {
                nombre: "leer_fichero",
                denegada: Some(CategoriaDeLaDenegacion::NoEncontrado),
            },
            EventoTecnico::LineaDelMotor {
                marca: None,
                nivel: 'I',
                componente: "srv",
                funcion: "load_model",
                campos: Vec::new(),
                modelo: None,
            },
            EventoTecnico::LineasDelMotorOmitidas { cuantas: 4 },
            EventoTecnico::Fallo(Box::new(BloqueDeFallo::de(
                &crate::error::Error::MotorSinRespuesta("x".into()),
                EstadoDelFallo::default(),
            ))),
            evento_del_panico("src/main.rs", 1, None),
            EventoTecnico::SesionTerminada {
                fin: FinDeLaSesion::PorCtrlC,
            },
            EventoTecnico::MotorPuestoAlDia {
                anterior: NumeroDeCompilacion::desde_texto("b10993"),
                nueva: NumeroDeCompilacion::desde_texto("b12977").unwrap(),
                resultado: ResultadoDeLaPuestaAlDia::Rechazada,
            },
            EventoTecnico::AislamientoIncompleto {
                carencia: crate::aislamiento::Carencia::SinLandlock,
            },
            EventoTecnico::RutaDelCodigoSaltada,
        ]
    }

    /// Toda variante de `EventoTecnico` compone una línea con texto.
    #[test]
    fn toda_variante_del_evento_compone_una_linea_no_vacia() {
        let eventos = uno_de_cada_evento();
        let mut numeros: Vec<usize> = eventos.iter().map(numero_de_la_variante).collect();
        numeros.sort_unstable();
        numeros.dedup();
        assert_eq!(
            numeros,
            (0..VARIANTES_DEL_EVENTO).collect::<Vec<_>>(),
            "falta un ejemplo de alguna variante"
        );
        for evento in &eventos {
            let texto = texto_del_evento(evento);
            assert!(!texto.trim().is_empty(), "{evento:?}");
            assert!(linea("-", evento).len() > texto.len(), "{evento:?}");
        }
    }

    #[test]
    fn el_corte_y_el_cierre_por_ctrl_c_se_leen() {
        let texto = texto_del_evento(&EventoTecnico::EncargoCortado {
            encargo: Huella::de("0123456789abcdef"),
            motivo: MotivoDelCorte::TopeDeHerramientas,
        });
        assert_eq!(
            texto,
            "encargo cortado por el arnés: 0123456789abcdef motivo=tope_de_herramientas"
        );
        let texto = texto_del_evento(&EventoTecnico::SesionTerminada {
            fin: FinDeLaSesion::PorCtrlC,
        });
        assert_eq!(texto, "sesión terminada: por Ctrl+C");
        for (fin, esperado) in [
            (
                FinDeLaSesion::PorSenalDeTerminar,
                "sesión terminada: por una señal de terminar (SIGTERM)",
            ),
            (
                FinDeLaSesion::PorCierreDeLaTerminal,
                "sesión terminada: por el cierre de la terminal (SIGHUP)",
            ),
            (
                FinDeLaSesion::PorAvisoDeLaConsola,
                "sesión terminada: por un aviso de la consola (Ctrl+C, Ctrl+Break o su cierre)",
            ),
        ] {
            let texto = texto_del_evento(&EventoTecnico::SesionTerminada { fin });
            assert_eq!(texto, esperado);
        }
        let texto = texto_del_evento(&EventoTecnico::MotorPuestoAlDia {
            anterior: None,
            nueva: NumeroDeCompilacion::desde_texto("b12977").unwrap(),
            resultado: ResultadoDeLaPuestaAlDia::Adoptada,
        });
        assert_eq!(
            texto,
            "motor puesto al día: anterior=- nueva=b12977 resultado=adoptada"
        );
    }

    #[test]
    fn la_linea_lleva_hora_origen_gravedad_y_texto() {
        let linea = linea(
            "2026-12-04 20:00:00",
            &EventoTecnico::Reintento { intento: 1, de: 2 },
        );
        assert_eq!(linea, "2026-12-04 20:00:00 programator W reintento 1 de 2");
    }

    #[test]
    fn el_rechazo_del_04_12_se_lee_con_sus_cifras() {
        let texto = texto_del_evento(&EventoTecnico::Rechazo {
            estado_http: 400,
            tipo: TipoDeRechazo::VentanaDesbordada,
            pedidos: Some(91_725),
            ventana: Some(32_768),
        });
        assert_eq!(
            texto,
            "rechazo del motor: http=400 tipo=exceed_context_size_error pedidos=91725 \
             ventana=32768"
        );
    }

    #[test]
    fn una_linea_del_motor_lleva_sus_campos_numericos() {
        let texto = texto_del_evento(&EventoTecnico::LineaDelMotor {
            marca: Some(109_345_169),
            nivel: 'I',
            componente: "slot",
            funcion: "release",
            campos: vec![("id", 0), ("task", 12)],
            modelo: None,
        });
        assert_eq!(texto, "[109345169] I slot release id=0 task=12");
    }

    #[test]
    fn lo_que_falta_sale_con_un_guion() {
        let texto = texto_del_evento(&EventoTecnico::MotorArrancado {
            modelo: Identificador::de("m.gguf"),
            capas_en_tarjeta: None,
            capas_del_modelo: Some(40),
            expertos_en_ram: 0,
            ffn_en_ram: 0,
            cache_en_ram: false,
            patrones_en_ram: 0,
            cache_k: None,
            cache_v: None,
        });
        assert_eq!(
            texto,
            "motor arrancado: modelo=m.gguf capas_en_tarjeta=- capas_del_modelo=40 \
             expertos_en_ram=0 ffn_en_ram=0 cache_en_ram=no patrones_en_ram=0 cache_k=- cache_v=-"
        );
        let texto = texto_del_evento(&EventoTecnico::MotorListo {
            tardo: Duration::from_millis(1500),
        });
        assert_eq!(texto, "motor listo en 1500 ms");
    }

    /// La ocupación dice si las cifras las contó el motor o se estimaron por bytes.
    #[test]
    fn la_ocupacion_dice_si_los_tokens_son_contados_o_estimados() {
        let contada = texto_del_evento(&EventoTecnico::Ocupacion {
            tokens: 5,
            contada: true,
            ventana: 9,
        });
        assert_eq!(contada, "ocupación: tokens=5 (contados) ventana=9");
        let estimada = texto_del_evento(&EventoTecnico::Ocupacion {
            tokens: 5,
            contada: false,
            ventana: 9,
        });
        assert_eq!(estimada, "ocupación: tokens=5 (estimados) ventana=9");
    }
}
