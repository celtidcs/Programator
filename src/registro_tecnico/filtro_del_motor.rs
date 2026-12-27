//! Qué pasa al registro de la salida de `llama-server`, y reducido a qué.
//!
//! Una línea pasa solo si su componente y su función están en [`PERMITIDAS`]; de ella se guardan
//! la marca de tiempo del motor, el nivel, el componente, la función, los campos numéricos de
//! [`CAMPOS`], las medidas de [`TIEMPOS`], las cifras de [`CIFRAS_CON_ETIQUETA`] y, de la línea
//! que carga el modelo, el nombre de su fichero. Nunca su texto. Las líneas de depuración (`D`) no
//! pasan nunca, ni una permitida que traiga comillas fuera de la del modelo: es la forma en que
//! llama-server cita un texto. Tampoco pasa una informativa (`I`) que se queda sin ningún dato,
//! ni, en una salida entera ([`FiltroDelMotor`]), una igual a la anterior salvo por la marca de
//! tiempo.
//!
//! El formato es el mismo en `llama-server` b10993, b12977 y b13368: `common/log.cpp` pone la
//! marca de tiempo y la letra del nivel
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/common/log.cpp#L92-L140); `SRV_*` escribe
//! `srv  <función, 12 columnas>: …` y `SLT_*`, `slot <función, 12 columnas>: id N | task N | …`
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server-common.h#L28-L40). Las
//! filas de la tabla salen de las líneas de llama-server b10993 recogidas el 04/12/2026, de las
//! funciones de `server-context.cpp` que informan del motor sin citar la conversación, y de las
//! que b12977 movió o añadió, revisadas el 07/12/2026. El 16/12/2026 se revisaron contra b13368:
//! todas las funciones de la tabla siguen escribiendo lo mismo.

use super::eventos::{EventoTecnico, Identificador};

/// Los componentes y funciones cuyas líneas pasan. Una función de más de 12 letras sale cortada
/// a 12, como la escribe llama-server.
///
/// Las de b12977 que no estaban en b10993 (siguen en b13368, con las líneas que se citan):
/// - `slot select`: qué ranura atiende cada petición (`server_slot_sched::select`,
///   https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server-slot-sched.cpp#L366,
///   #L419 y #L437). En b10993 lo decía `slot get_availabl` (`get_available_slot`), que se queda
///   mientras b10993 siga en `motor/compatibles.toml`: un equipo puede volver a ella con
///   `--motor-anterior`, y su registro tiene que seguir diciendo qué ranura atiende cada petición.
/// - `srv stop`: el aviso de una petición cancelada, `cancel task, id_task = N`
///   (`server_response_reader::stop`,
///   https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server-queue.cpp#L627).
///   Programator cancela cerrando la conexión: la línea dice que el motor se enteró.
/// - `srv alloc`: los avisos y el error de la caché de conversaciones cuando una no cabe, cuando
///   desaloja la más vieja o cuando no puede reservar memoria (`server_prompt_cache::alloc`,
///   https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server-slot-sched.cpp#L105,
///   #L126, #L141 y #L145). Dicen que falta memoria, sin citar nada.
///
/// Las dos que cambiaron de función en b12977, `model loaded` (`srv server_run_i`) y `listening
/// on …` (`srv server_on_li`), no se añaden: son informativas sin ningún dato y no pasarían.
/// Tampoco las que añade b13368 al arrancar (`srv server_prepa` y `srv server_setup`, en
/// https://github.com/ggml-org/llama.cpp/blob/b13368/tools/server/server.cpp#L133, #L149, #L289 y
/// #L292): avisan de opciones que Programator no pasa (`--service-sock`,
/// `--no-chat-input-special`) o de modelos codificador-decodificador.
pub const PERMITIDAS: &[(&str, &str)] = &[
    ("cmn", "common_param"),
    ("cmn", "init"),
    ("srv", "llama_server"),
    ("srv", "load_model"),
    ("srv", "send_error"),
    ("srv", "update_slots"),
    ("srv", "operator()"),
    ("srv", "stop"),
    ("srv", "alloc"),
    ("slot", "select"),
    ("slot", "get_availabl"),
    ("slot", "launch_slot_"),
    ("slot", "print_timing"),
    ("slot", "release"),
    ("slot", "update_slots"),
    ("llama_context", ""),
];

/// Los campos numéricos que se guardan, con el nombre que les da llama-server.
pub const CAMPOS: &[&str] = &[
    "id",
    "task",
    "n_tokens",
    "n_ctx",
    "n_ctx_slot",
    "n_slots",
    "n_threads",
    "n_prompt_tokens",
    "n_past",
    "n_decoded",
    "is_child",
    "verbosity",
];

/// Las medidas de tiempo de `print_timing` que se guardan: la etiqueta con que las escribe
/// llama-server y los nombres de sus dos cifras, los milisegundos (sin decimales) y los tokens.
/// Salen de las líneas de b10993 del 06/12/2026:
/// `slot print_timing: id  0 | task 0 | prompt eval time =    8048.95 ms /  6354 tokens (…)`,
/// `…|        eval time =    4610.37 ms /    34 tokens (…)` y
/// `…|       total time =   12659.33 ms /  6388 tokens`. Dicen cuánto tardó el motor en leer la
/// conversación y en responder, y cuántos tokens fueron: lo primero que se mira si va lento.
pub const TIEMPOS: &[(&str, &str, &str)] = &[
    ("prompt eval time", "prompt_eval_ms", "prompt_eval_tokens"),
    ("eval time", "eval_ms", "eval_tokens"),
    ("total time", "total_ms", "total_tokens"),
];

/// Las cifras de `print_timing` cuyo nombre lleva espacios, con el que se guardan: la etiqueta con
/// que las escribe llama-server, `=`, y un número. Sale de la línea de b10993 del 06/12/2026 que
/// cierra cada petición:
/// `slot print_timing: id  0 | task 0 |    graphs reused =          0`. Sin ella, esa línea pasaba
/// solo con `id` y `task`, sin decir nada; dice cuántos grafos de cálculo reutilizó el motor, que
/// pesa en la velocidad.
pub const CIFRAS_CON_ETIQUETA: &[(&str, &str)] = &[("graphs reused", "graphs_reused")];

/// La unidad de la primera cifra de una medida de [`TIEMPOS`].
const UNIDAD_DE_LOS_TIEMPOS: &str = "ms";

/// Lo que separa las dos cifras de una medida de [`TIEMPOS`].
const SEPARADOR_DE_LOS_TIEMPOS: &str = "/";

/// La función de la línea que nombra el fichero del modelo.
const FUNCION_DE_LA_CARGA: &str = "load_model";

/// La extensión del fichero del modelo: lo citado en la línea de la carga solo se toma si la lleva.
const EXTENSION_DEL_MODELO: &str = ".gguf";

/// Las comillas con que llama-server cita un texto.
const COMILLAS: [char; 3] = ['\'', '"', '`'];

/// Los textos fijos de llama-server que llevan comillas sin citar nada, con el componente y la
/// función que los escriben: se quitan del mensaje antes de mirar si cita algo. El único es el de la
/// línea de la verbosidad, la única que `common_params_print_info` (`cmn common_param`) escribe
/// con el nivel informativo: «verbosity = %d (adjust with the \`-lv N\` CLI arg)»
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/common/common.cpp#L427, el mismo texto en
/// b12977 y en b10993, `common.cpp:406`). Sin quitarlo, la línea no pasaba nunca por sus comillas
/// invertidas, y `verbosity` de [`CAMPOS`] no llegaba al registro.
const TEXTOS_FIJOS_CON_COMILLAS: &[(&str, &str, &str)] =
    &[("cmn", "common_param", " (adjust with the `-lv N` CLI arg)")];

/// La letra del nivel informativo: una línea suya que se queda sin ningún dato no pasa, porque no
/// dice nada (`I srv llama_server` sin más, que era «model loaded»). Las de aviso y error sí pasan
/// sin datos: dicen que hubo un aviso o un error.
const NIVEL_INFORMATIVO: char = 'I';

/// La línea reducida, si pasa.
pub fn filtrar(linea: &str) -> Option<EventoTecnico> {
    let mut partes = linea.trim_end().splitn(3, ' ');
    let marca = marca_en_microsegundos(partes.next()?)?;
    let nivel = nivel(partes.next()?)?;
    let resto = partes.next()?.trim_start();
    let (componente, funcion, mensaje) = componente_y_funcion(resto)?;
    let mensaje = sin_textos_fijos(componente, funcion, mensaje);
    let es_la_carga = funcion == FUNCION_DE_LA_CARGA;
    if !es_la_carga && mensaje.contains(COMILLAS) {
        return None;
    }
    let mut campos = campos(&mensaje);
    campos.extend(tiempos(&mensaje));
    campos.extend(cifras_con_etiqueta(&mensaje));
    let modelo = es_la_carga
        .then(|| entre_comillas(&mensaje))
        .flatten()
        .filter(|citado| citado.ends_with(EXTENSION_DEL_MODELO))
        .map(Identificador::de);
    if nivel == NIVEL_INFORMATIVO && campos.is_empty() && modelo.is_none() {
        return None;
    }
    Some(EventoTecnico::LineaDelMotor {
        marca: Some(marca),
        nivel,
        componente,
        funcion,
        campos,
        modelo,
    })
}

/// El mensaje sin los [`TEXTOS_FIJOS_CON_COMILLAS`] de su componente y su función.
fn sin_textos_fijos(componente: &str, funcion: &str, mensaje: &str) -> String {
    TEXTOS_FIJOS_CON_COMILLAS
        .iter()
        .filter(|(c, f, _)| *c == componente && *f == funcion)
        .fold(mensaje.to_string(), |texto, (_, _, fijo)| {
            texto.replace(fijo, "")
        })
}

/// El filtro de una salida entera de llama-server: [`filtrar`] cada línea y, además, no deja pasar
/// una igual a la última que pasó, salvo por la marca de tiempo. llama-server escribe a veces
/// varias líneas seguidas que, reducidas, son la misma (`W srv llama_server` del aviso del puerto y
/// de su enlace): repetidas no dicen nada más.
#[derive(Debug, Default)]
pub struct FiltroDelMotor {
    /// La última línea que pasó, sin su marca de tiempo.
    ultima: Option<EventoTecnico>,
}

impl FiltroDelMotor {
    /// La línea reducida, si pasa y no repite la anterior.
    pub fn pasar(&mut self, linea: &str) -> Option<EventoTecnico> {
        let evento = filtrar(linea)?;
        let sin_marca = sin_la_marca(&evento);
        if self.ultima.as_ref() == Some(&sin_marca) {
            return None;
        }
        self.ultima = Some(sin_marca);
        Some(evento)
    }
}

/// El evento sin la marca de tiempo del motor, para comparar dos líneas.
fn sin_la_marca(evento: &EventoTecnico) -> EventoTecnico {
    match *evento {
        EventoTecnico::LineaDelMotor {
            nivel,
            componente,
            funcion,
            ref campos,
            ref modelo,
            ..
        } => EventoTecnico::LineaDelMotor {
            marca: None,
            nivel,
            componente,
            funcion,
            campos: campos.clone(),
            modelo: modelo.clone(),
        },
        _ => evento.clone(),
    }
}

/// Las cifras de [`CIFRAS_CON_ETIQUETA`] que trae el mensaje, cada una en su trozo entre `|`:
/// `graphs reused =          0` da `graphs_reused = 0`.
fn cifras_con_etiqueta(mensaje: &str) -> Vec<(&'static str, i64)> {
    mensaje
        .split('|')
        .map(str::trim)
        .filter_map(|trozo| {
            CIFRAS_CON_ETIQUETA.iter().find_map(|(etiqueta, nombre)| {
                let valor = trozo
                    .strip_prefix(etiqueta)?
                    .trim_start()
                    .strip_prefix('=')?;
                Some((*nombre, valor.trim().parse::<i64>().ok()?))
            })
        })
        .collect()
}

/// Las medidas de [`TIEMPOS`] que trae el mensaje, cada una en su trozo entre `|`:
/// `prompt eval time =    8048.95 ms /  6354 tokens (…)` da `prompt_eval_ms = 8048` y
/// `prompt_eval_tokens = 6354`.
fn tiempos(mensaje: &str) -> Vec<(&'static str, i64)> {
    mensaje
        .split('|')
        .map(str::trim)
        .filter_map(|trozo| {
            TIEMPOS.iter().find_map(|(etiqueta, ms, tokens)| {
                let tras = trozo.strip_prefix(etiqueta)?.trim_start();
                let (milisegundos, cuantos) = medida_de_tiempo(tras.strip_prefix('=')?)?;
                Some([(*ms, milisegundos), (*tokens, cuantos)])
            })
        })
        .flatten()
        .collect()
}

/// Las dos cifras de `   8048.95 ms /  6354 tokens …`: los milisegundos, sin decimales, y los
/// tokens.
fn medida_de_tiempo(texto: &str) -> Option<(i64, i64)> {
    let mut piezas = texto.split_whitespace();
    let milisegundos = piezas.next()?.split('.').next()?.parse().ok()?;
    if piezas.next()? != UNIDAD_DE_LOS_TIEMPOS || piezas.next()? != SEPARADOR_DE_LOS_TIEMPOS {
        return None;
    }
    let tokens = piezas.next()?.parse().ok()?;
    Some((milisegundos, tokens))
}

/// La marca de tiempo de llama-server (`M.SS.mmm.uuu`, minutos, segundos, milésimas y
/// millonésimas desde que arrancó) en microsegundos.
fn marca_en_microsegundos(texto: &str) -> Option<u64> {
    const FACTORES: [u64; 4] = [60_000_000, 1_000_000, 1_000, 1];
    let grupos: Vec<&str> = texto.split('.').collect();
    if grupos.len() != FACTORES.len() {
        return None;
    }
    grupos
        .iter()
        .zip(FACTORES)
        .try_fold(0u64, |total, (grupo, factor)| {
            Some(total + grupo.parse::<u64>().ok()? * factor)
        })
}

/// La letra del nivel; la de depuración no pasa.
fn nivel(texto: &str) -> Option<char> {
    match texto {
        "I" => Some('I'),
        "W" => Some('W'),
        "E" => Some('E'),
        _ => None,
    }
}

/// El componente y la función de la tabla, y lo que va tras los dos puntos.
fn componente_y_funcion(resto: &str) -> Option<(&'static str, &'static str, &str)> {
    let (cabeza, mensaje) = resto.split_once(':')?;
    let mut palabras = cabeza.split_whitespace();
    let componente = palabras.next()?;
    let funcion = palabras.next().unwrap_or_default();
    if palabras.next().is_some() {
        return None;
    }
    PERMITIDAS
        .iter()
        .find(|(c, f)| *c == componente && *f == funcion)
        .map(|(c, f)| (*c, *f, mensaje))
}

/// Los campos numéricos de [`CAMPOS`] que trae el mensaje: `nombre = N` o `nombre N`.
fn campos(mensaje: &str) -> Vec<(&'static str, i64)> {
    let fichas: Vec<&str> = mensaje
        .split(|c: char| c.is_whitespace() || matches!(c, '|' | ',' | '='))
        .filter(|f| !f.is_empty())
        .collect();
    fichas
        .windows(2)
        .filter_map(|par| {
            let nombre = CAMPOS.iter().find(|c| **c == par[0])?;
            Some((*nombre, par[1].parse::<i64>().ok()?))
        })
        .collect()
}

/// Lo que va entre las primeras comillas simples.
fn entre_comillas(mensaje: &str) -> Option<&str> {
    let (_, tras) = mensaje.split_once('\'')?;
    tras.split_once('\'').map(|(dentro, _)| dentro)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn linea_del_motor(
        evento: Option<EventoTecnico>,
    ) -> (char, &'static str, &'static str, Vec<(&'static str, i64)>) {
        match evento {
            Some(EventoTecnico::LineaDelMotor {
                nivel,
                componente,
                funcion,
                campos,
                ..
            }) => (nivel, componente, funcion, campos),
            otro => panic!("se esperaba una línea del motor: {otro:?}"),
        }
    }

    /// Las líneas reales del 04/12 pasan con sus campos numéricos.
    #[test]
    fn las_lineas_reales_pasan_con_sus_cifras() {
        let (nivel, componente, funcion, campos) = linea_del_motor(filtrar(
            "6.03.698.723 I slot print_timing: id  0 | task 0 | prompt processing, n_tokens =   \
             2048, progress = 0.59, t =   5.75 s / 356.37 tokens per second",
        ));
        assert_eq!((nivel, componente, funcion), ('I', "slot", "print_timing"));
        assert_eq!(campos, vec![("id", 0), ("task", 0), ("n_tokens", 2048)]);

        let (_, _, funcion, campos) = linea_del_motor(filtrar(
            "1.49.174.782 I srv    load_model: initializing, n_slots = 1, n_ctx_slot = 32768, \
             kv_unified = 'false'",
        ));
        assert_eq!(funcion, "load_model");
        assert_eq!(campos, vec![("n_slots", 1), ("n_ctx_slot", 32768)]);
        let Some(EventoTecnico::LineaDelMotor { modelo, .. }) = filtrar(
            "1.49.174.782 I srv    load_model: initializing, n_slots = 1, kv_unified = 'false'",
        ) else {
            panic!("la línea pasa");
        };
        assert_eq!(modelo, None, "lo citado que no es un .gguf no es el modelo");

        let (_, componente, funcion, _) = linea_del_motor(filtrar(
            "1.20.941.030 W llama_context: setting new yarn_attn_factor = 1.0000 (mscale == 1.0, \
             mscale_all_dim = 1.0)",
        ));
        assert_eq!((componente, funcion), ("llama_context", ""));
    }

    /// De la ruta del modelo solo queda el nombre del fichero.
    #[test]
    fn la_ruta_del_modelo_se_reduce_al_nombre_del_fichero() {
        let evento = filtrar(
            r"0.01.669.486 I srv    load_model: loading model 'D:\proyectos\CENTINELA-RUTA\portable\modelos/devstral-small-2-24b-Q4_K_M.gguf'",
        );
        let Some(EventoTecnico::LineaDelMotor { modelo, .. }) = &evento else {
            panic!("{evento:?}");
        };
        assert_eq!(
            modelo.as_ref().map(Identificador::como_texto),
            Some("devstral-small-2-24b-Q4_K_M.gguf")
        );
        let texto = crate::registro_tecnico::mensajes::texto_del_evento(&evento.unwrap());
        assert!(!texto.contains("CENTINELA"), "{texto}");
    }

    /// Lo que cita un texto, la depuración y lo que no está en la tabla no pasan.
    #[test]
    fn lo_que_no_esta_permitido_no_pasa() {
        for linea in [
            "5.57.922.602 D slot launch_slot_: id  0 | task 0 | launching slot : {\"prompt\": \"CENTINELA-ENCARGO-7f3a\"}",
            "5.57.922.602 I slot launch_slot_: id  0 | task 0 | \"CENTINELA-ENCARGO-7f3a\"",
            "5.57.922.602 I srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 200",
            "5.57.922.602 I srv  params_from_: CENTINELA-ENCARGO-7f3a",
            // Con nivel de aviso, que pasaría aunque no traiga ningún dato.
            "5.57.922.602 W srv  params_from_: CENTINELA-ENCARGO-7f3a",
            "5.57.922.602 W srv  log_server_r: CENTINELA-ENCARGO-7f3a",
            "texto suelto sin formato",
            "",
        ] {
            assert_eq!(filtrar(linea), None, "pasó: {linea}");
        }
    }

    /// Una línea de depuración no pasa aunque su componente y su función estén permitidos y
    /// no cite nada; la misma línea con nivel `I` sí pasa.
    #[test]
    fn la_depuracion_no_pasa_aunque_este_permitida_y_sin_comillas() {
        assert_eq!(filtrar("1.00.000.000 D slot release: id 0 | task 3"), None);
        assert!(filtrar("1.00.000.000 I slot release: id 0 | task 3").is_some());
    }

    /// Las tres líneas de tiempos de `print_timing` de
    /// b10993 (06/12/2026) pasan con sus milisegundos y sus tokens.
    #[test]
    fn los_tiempos_de_print_timing_pasan_con_sus_cifras() {
        let casos = [
            (
                "2.00.006.499 I slot print_timing: id  0 | task 0 | prompt eval time =    8048.95 \
                 ms /  6354 tokens (    1.27 ms per token,   789.42 tokens per second)",
                ("prompt_eval_ms", 8048, "prompt_eval_tokens", 6354),
            ),
            (
                "2.00.006.504 I slot print_timing: id  0 | task 0 |        eval time =    4610.37 \
                 ms /    34 tokens (  139.71 ms per token,     7.16 tokens per second)",
                ("eval_ms", 4610, "eval_tokens", 34),
            ),
            (
                "2.00.006.505 I slot print_timing: id  0 | task 0 |       total time =   12659.33 \
                 ms /  6388 tokens",
                ("total_ms", 12659, "total_tokens", 6388),
            ),
        ];
        for (linea, (ms, milisegundos, tokens, cuantos)) in casos {
            let (_, _, funcion, campos) = linea_del_motor(filtrar(linea));
            assert_eq!(funcion, "print_timing");
            assert_eq!(
                campos,
                vec![
                    ("id", 0),
                    ("task", 0),
                    (ms, milisegundos),
                    (tokens, cuantos)
                ],
                "{linea}"
            );
        }
    }

    /// La línea real que cierra cada petición en b10993
    /// pasa con su cifra de grafos reutilizados, no solo con `id` y `task`.
    #[test]
    fn la_linea_de_los_grafos_reutilizados_pasa_con_su_cifra() {
        let (_, _, funcion, campos) = linea_del_motor(filtrar(
            "2.02.851.485 I slot print_timing: id  0 | task 0 |    graphs reused =          0",
        ));
        assert_eq!(funcion, "print_timing");
        assert_eq!(campos, vec![("id", 0), ("task", 0), ("graphs_reused", 0)]);
        let (_, _, _, campos) = linea_del_motor(filtrar(
            "2.02.851.485 I slot print_timing: id  0 | task 39 |    graphs reused =         12",
        ));
        assert_eq!(campos, vec![("id", 0), ("task", 39), ("graphs_reused", 12)]);
        // Lo que no es un número, o nada, no da la cifra.
        for linea in [
            "2.02.851.485 I slot print_timing: id  0 | task 7 |    graphs reused = abc",
            "2.02.851.485 I slot print_timing: id  0 | task 7 |    graphs reused =",
        ] {
            let (_, _, _, campos) = linea_del_motor(filtrar(linea));
            assert_eq!(campos, vec![("id", 0), ("task", 7)], "{linea}");
        }
    }

    /// Una línea informativa que se queda sin ningún dato no pasa; una de aviso, sí.
    #[test]
    fn una_linea_informativa_sin_datos_no_pasa_y_una_de_aviso_si() {
        assert_eq!(
            filtrar("1.22.218.529 I srv  llama_server: model loaded"),
            None
        );
        assert!(filtrar(
            "1.22.218.693 W srv  llama_server: NOTICE: server default port will be changed"
        )
        .is_some());
        assert!(filtrar(
            "0.04.993.451 I srv    load_model: loading model 'C:\\x\\modelo-Q4_K_M.gguf'"
        )
        .is_some());
    }

    /// En una salida entera, una línea igual a la anterior salvo por la marca no pasa; si entre
    /// medias pasó otra distinta, sí.
    #[test]
    fn una_linea_igual_a_la_anterior_no_pasa_dos_veces_seguidas() {
        let mut filtro = FiltroDelMotor::default();
        let pasan: Vec<bool> = [
            "1.22.218.693 W srv  llama_server: NOTICE: server default port will be changed",
            "1.22.218.694 W srv  llama_server:         ref: https://github.com/",
            "1.22.218.695 I slot release: id 0 | task 3",
            "1.22.218.696 W srv  llama_server: otra vez",
        ]
        .iter()
        .map(|linea| filtro.pasar(linea).is_some())
        .collect();
        assert_eq!(pasan, [true, false, true, true]);
        // Dos cargas seguidas de modelos distintos no son la misma línea.
        let pasan: Vec<bool> = [
            "0.04.993.451 I srv    load_model: loading model 'C:\\x\\uno-Q4_K_M.gguf'",
            "0.04.993.452 I srv    load_model: loading model 'C:\\x\\otro-Q4_K_M.gguf'",
        ]
        .iter()
        .map(|linea| filtro.pasar(linea).is_some())
        .collect();
        assert_eq!(pasan, [true, true]);
    }

    /// Las tres líneas con que b12977 dice qué ranura atiende cada petición
    /// (`server_slot_sched::select`,
    /// https://github.com/ggml-org/llama.cpp/blob/b12977/tools/server/server-slot-sched.cpp#L366,
    /// #L419 y #L437) pasan con su ranura y su tarea, y la del menos usado, con sus tokens. Las dos
    /// primeras son las que escribió b12977 (CPU, Linux) el 07/12/2026 con dos ranuras; la tercera
    /// sigue el formato de #L366, que no salió porque nadie pidió una ranura concreta.
    /// La misma elección en b10993 salía de `get_available_slot`
    /// (https://github.com/ggml-org/llama.cpp/blob/b10993/tools/server/server-context.cpp#L1630),
    /// que sigue en la lista de compilaciones comprobadas, y también pasa.
    #[test]
    fn la_eleccion_de_ranura_pasa_con_sus_cifras() {
        let casos = [
            (
                "0.01.012.957 I slot       select: id  0 | task -1 | selected slot by LRU, \
                 n_tokens = 0, t_last = -1",
                "select",
                vec![("id", 0), ("task", -1), ("n_tokens", 0)],
            ),
            (
                "0.01.182.831 I slot       select: id  0 | task -1 | selected slot by LCP \
                 similarity, f_sim_best = 1.000 (> 0.100 thold), f_keep = 0.632",
                "select",
                vec![("id", 0), ("task", -1)],
            ),
            (
                "0.07.209.044 I slot       select: id  0 | task -1 | selected slot by id (0)",
                "select",
                vec![("id", 0), ("task", -1)],
            ),
            (
                "0.05.093.517 I slot get_availabl: id  1 | task -1 | selected slot by LRU, \
                 t_last = -1",
                "get_availabl",
                vec![("id", 1), ("task", -1)],
            ),
        ];
        for (linea, funcion_esperada, campos_esperados) in casos {
            let (nivel, componente, funcion, campos) = linea_del_motor(filtrar(linea));
            assert_eq!(
                (nivel, componente, funcion),
                ('I', "slot", funcion_esperada),
                "{linea}"
            );
            assert_eq!(campos, campos_esperados, "{linea}");
        }
    }

    /// Los avisos de b12977 de una petición cancelada (`server_response_reader::stop`,
    /// https://github.com/ggml-org/llama.cpp/blob/b12977/tools/server/server-queue.cpp#L628) y del
    /// desalojo de la caché de conversaciones (`server_prompt_cache::alloc`,
    /// https://github.com/ggml-org/llama.cpp/blob/b12977/tools/server/server-slot-sched.cpp#L105,
    /// #L126 y #L145) pasan aunque no traigan ningún campo. La línea informativa sin datos de otra
    /// función `stop` (`server_connect::stop`, `stopping llama-connect...`, en
    /// https://github.com/ggml-org/llama.cpp/blob/b12977/tools/server/server-connect.cpp#L258) no.
    #[test]
    fn los_avisos_de_cancelacion_y_de_la_cache_pasan() {
        for (linea, funcion_esperada) in [
            (
                "1.02.003.004 W srv          stop: cancel task, id_task = 7",
                "stop",
            ),
            (
                "1.02.003.004 W srv         alloc:  - prompt state size 812.000 MiB exceeds \
                 cache size limit 512.000 MiB, skipping",
                "alloc",
            ),
            (
                "1.02.003.004 W srv         alloc:  - making room for prompt cache entry, \
                 removing oldest entry (size = 96.000 MiB)",
                "alloc",
            ),
            (
                "1.02.003.004 W srv         alloc:  - cache size limit reduced to 1024.000 MiB",
                "alloc",
            ),
        ] {
            let (nivel, componente, funcion, campos) = linea_del_motor(filtrar(linea));
            assert_eq!(
                (nivel, componente, funcion),
                ('W', "srv", funcion_esperada),
                "{linea}"
            );
            assert_eq!(campos, Vec::new(), "{linea}");
        }
        assert_eq!(
            filtrar("1.02.003.004 I srv          stop: stopping llama-connect..."),
            None
        );
    }

    /// Las líneas que escribió llama-server b13368, la compilación de fábrica, el 16/12/2026
    /// (paquete de Linux para CPU, Qwen3-0.6B, dos ranuras): arranque, dos peticiones, una
    /// cancelada y una que no cabe. Pasan las de la tabla con sus cifras, y no pasan las
    /// informativas sin datos, las de funciones que no están en la tabla ni la que cita un texto.
    #[test]
    fn las_lineas_reales_de_b13368_pasan_con_sus_cifras() {
        let pasan = [
            (
                "0.00.004.520 I cmn  common_param: common_params_print_info: verbosity = 3 \
                 (adjust with the `-lv N` CLI arg)",
                ('I', "cmn", "common_param"),
                vec![("verbosity", 3)],
            ),
            (
                "0.00.380.282 I cmn          init: llama threadpool init, n_threads = 4",
                ('I', "cmn", "init"),
                vec![("n_threads", 4)],
            ),
            (
                "0.00.459.801 I srv    load_model: initializing, n_slots = 2, n_ctx_slot = 2048, \
                 kv_unified = 'false'",
                ('I', "srv", "load_model"),
                vec![("n_slots", 2), ("n_ctx_slot", 2048)],
            ),
            (
                "0.01.015.923 I slot       select: id  0 | task -1 | selected slot by LRU, \
                 n_tokens = 0, t_last = -1",
                ('I', "slot", "select"),
                vec![("id", 0), ("task", -1), ("n_tokens", 0)],
            ),
            (
                "0.01.015.966 I slot launch_slot_: id  0 | task 0 | processing task, \
                 is_child = 0",
                ('I', "slot", "launch_slot_"),
                vec![("id", 0), ("task", 0), ("is_child", 0)],
            ),
            (
                "0.01.195.126 I slot print_timing: id  0 | task 0 | prompt eval time =      \
                 58.56 ms /    15 tokens (    3.90 ms per token,   256.15 tokens per second)",
                ('I', "slot", "print_timing"),
                vec![
                    ("id", 0),
                    ("task", 0),
                    ("prompt_eval_ms", 58),
                    ("prompt_eval_tokens", 15),
                ],
            ),
            (
                "0.01.195.148 I slot print_timing: id  0 | task 0 |    graphs reused =          7",
                ('I', "slot", "print_timing"),
                vec![("id", 0), ("task", 0), ("graphs_reused", 7)],
            ),
            (
                "0.03.352.684 W srv          stop: cancel task, id_task = 18",
                ('W', "srv", "stop"),
                Vec::new(),
            ),
            (
                "0.06.372.207 E srv    send_error: task id = 136, error: request (12009 tokens) \
                 exceeds the available context size (2048 tokens), try increasing it",
                ('E', "srv", "send_error"),
                vec![("id", 136)],
            ),
            (
                "0.06.372.228 I slot      release: id  1 | task 136 | stop processing: \
                 n_tokens = 0, truncated = 0",
                ('I', "slot", "release"),
                vec![("id", 1), ("task", 136), ("n_tokens", 0)],
            ),
        ];
        for (linea, cabeza, campos_esperados) in pasan {
            let (nivel, componente, funcion, campos) = linea_del_motor(filtrar(linea));
            assert_eq!((nivel, componente, funcion), cabeza, "{linea}");
            assert_eq!(campos, campos_esperados, "{linea}");
        }
        let Some(EventoTecnico::LineaDelMotor { modelo, .. }) = filtrar(
            "0.00.029.691 I srv    load_model: loading model \
             '/home/u/modelos/Qwen3-0.6B-Q8_0.gguf'",
        ) else {
            panic!("la carga del modelo pasa");
        };
        assert_eq!(
            modelo.as_ref().map(Identificador::como_texto),
            Some("Qwen3-0.6B-Q8_0.gguf")
        );
        for linea in [
            "0.00.000.584 I srv  llama_server: initializing ...",
            "0.00.462.830 I srv  server_run_i: model loaded",
            "0.00.462.954 I srv  server_on_li: listening on http://127.0.0.1:8399",
            "0.01.199.801 W slot   operator(): id  0 | task 9 | need to evaluate at least 1 \
             token for each active slot (n_past = 15, task.n_tokens() = 15)",
            "0.06.373.557 I srv    operator(): operator(): cleaning up before exit...",
        ] {
            assert_eq!(filtrar(linea), None, "pasó: {linea}");
        }
    }

    /// El texto fijo con comillas de la línea de la verbosidad solo se pasa por alto en esa
    /// función y entero: otra comilla en la misma línea, o el mismo texto en otra función, siguen
    /// sin pasar.
    #[test]
    fn el_texto_fijo_con_comillas_no_abre_paso_a_otras_comillas() {
        for linea in [
            "0.00.004.520 I cmn  common_param: common_params_print_info: verbosity = 3 (adjust \
             with the `-lv N` CLI arg) 'CENTINELA-ENCARGO-7f3a'",
            "0.00.004.520 I cmn  common_param: verbosity = 3 (adjust with the `-lv M` CLI arg)",
            "0.00.004.520 I cmn          init: n_threads = 4 (adjust with the `-lv N` CLI arg)",
        ] {
            assert_eq!(filtrar(linea), None, "pasó: {linea}");
        }
    }

    #[test]
    fn la_marca_del_motor_se_lee_en_microsegundos() {
        assert_eq!(marca_en_microsegundos("1.49.345.169"), Some(109_345_169));
        assert_eq!(marca_en_microsegundos("1.49"), None);
    }
}
