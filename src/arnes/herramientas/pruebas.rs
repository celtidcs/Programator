//! Pruebas unitarias de `Repertorio`: concesión y denegación de verbos del repertorio confinado,
//! verificación en el ámbito, recorte seguro UTF-8, versionado de candidatos y publicación en el buzón.

use super::propuesta::con_salto_final;
use super::*;
use crate::motor::SolicitudHerramienta;

fn repertorio_de_prueba() -> (tempfile::TempDir, Repertorio<'static>) {
    let carpeta_temporal = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(carpeta_temporal.path().join("src")).unwrap();
    std::fs::write(
        carpeta_temporal.path().join("src/main.rs"),
        "fn main() {}\n",
    )
    .unwrap();
    let ambito = Ambito::nuevo(carpeta_temporal.path()).unwrap();
    let canal = crate::protocolo::Canal::nuevo(carpeta_temporal.path(), "Programator").unwrap();
    (
        carpeta_temporal,
        Repertorio::nuevo(ambito, canal, &crate::terminal::TerminalReal),
    )
}

/// La carpeta de las propuestas sale del nombre configurado del agente, no va fija a
/// «programator».
#[test]
fn la_propuesta_va_a_la_carpeta_del_nombre_configurado() {
    assert_eq!(
        carpeta_de_candidatos("Programator"),
        ".gestor/candidatos/programator"
    );
    let carpeta = tempfile::tempdir().unwrap();
    let ambito = Ambito::nuevo(carpeta.path()).unwrap();
    let canal = crate::protocolo::Canal::nuevo(carpeta.path(), "Cobalto").unwrap();
    let mut r = Repertorio::nuevo(ambito, canal, &crate::terminal::TerminalReal);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "a.rs", "contenido": "pub fn a() {}\n"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)), "{decision:?}");
    assert!(carpeta
        .path()
        .join(".gestor/candidatos/cobalto/a.rs")
        .exists());
    assert!(!carpeta
        .path()
        .join(".gestor/candidatos/programator")
        .exists());
}

/// Los verbos que se deniegan siempre dan el motivo de su ficha, que es el único sitio donde está
/// escrito.
#[test]
fn los_verbos_que_se_deniegan_siempre_dan_el_motivo_de_su_ficha() {
    let (_dir, mut r) = repertorio_de_prueba();
    for nombre in ["buscar", "proponer_poda"] {
        let Some(crate::arnes::ficha::Ficha {
            estado: Estado::DenegadaSiempre { motivo },
            ..
        }) = crate::arnes::ficha::buscar(nombre).copied()
        else {
            panic!("«{nombre}» se deniega siempre en su ficha");
        };
        let decision = r.atender(&solicitar(nombre, serde_json::json!({})));
        let Decision::Denegada(dado) = decision else {
            panic!("«{nombre}» no puede concederse: {decision:?}");
        };
        assert_eq!(dado, motivo, "{nombre}");
    }
}

/// `atender` despacha por el `Estado` de la ficha. Ningún verbo que no sea concedible se concede,
/// ni con argumentos válidos, y su denegación lleva el motivo de su ficha: el de un verbo que se
/// deniega siempre, tal cual; el de uno pendiente, dentro de lo que se dice. Recorre todas las
/// fichas, no una lista escrita aquí: un verbo nuevo queda cubierto solo.
#[test]
fn todo_verbo_no_concedible_se_deniega_con_el_motivo_de_su_ficha() {
    // Cada argumento obligatorio lleva un valor de la lista blanca de verificaciones, para que la
    // denegación de `verificar` no se quede en los argumentos y llegue al estado de su ficha.
    const VALOR_QUE_PASA_LA_LISTA_BLANCA: &str = "clippy";
    let (_dir, mut r) = repertorio_de_prueba();
    let mut vistos = 0;
    for ficha in crate::arnes::ficha::todas() {
        let argumentos: serde_json::Map<String, serde_json::Value> = ficha
            .obligatorios
            .iter()
            .map(|a| (a.nombre.to_string(), VALOR_QUE_PASA_LA_LISTA_BLANCA.into()))
            .collect();
        let decision = r.atender(&solicitar(ficha.nombre, argumentos.into()));
        match ficha.estado {
            Estado::Concedible => continue,
            Estado::DenegadaSiempre { motivo } => {
                let Decision::Denegada(dado) = decision else {
                    panic!("«{}» no puede concederse: {decision:?}", ficha.nombre);
                };
                assert_eq!(dado, motivo, "{}", ficha.nombre);
            }
            Estado::Pendiente { motivo, .. } => {
                let Decision::Denegada(dado) = decision else {
                    panic!("«{}» no puede concederse: {decision:?}", ficha.nombre);
                };
                assert!(dado.contains(motivo), "{}: {dado}", ficha.nombre);
            }
        }
        vistos += 1;
    }
    assert!(vistos > 0, "la ficha no tiene ningún verbo no concedible");
}

fn solicitar(nombre: &str, argumentos: serde_json::Value) -> SolicitudHerramienta {
    SolicitudHerramienta {
        nombre: nombre.to_string(),
        argumentos,
    }
}

#[test]
fn concede_la_lectura_de_un_fichero_del_ambito() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "src/main.rs"}),
    ));

    assert!(matches!(decision, Decision::Concedida(ref t) if t.contains("fn main")));
}

#[test]
fn deniega_la_lectura_de_un_fichero_fuera_del_ambito() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "../fuera.txt"}),
    ));

    assert!(matches!(decision, Decision::Denegada(_)));
}

/// Si el modelo repite la misma petición denegada, la respuesta la cuenta una sola vez: no es
/// otra cosa que se le negó, es la misma.
#[test]
fn una_denegacion_repetida_se_cuenta_una_sola_vez() {
    let (_dir, mut r) = repertorio_de_prueba();
    let fuera = || solicitar("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"}));

    r.atender(&fuera());
    r.atender(&fuera());

    assert_eq!(
        r.denegadas_del_encargo().len(),
        1,
        "{:?}",
        r.denegadas_del_encargo()
    );
}

#[test]
fn deniega_una_verificacion_que_no_esta_en_la_lista_blanca() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "verificar",
        serde_json::json!({"cual": "rm -rf /"}),
    ));

    assert!(matches!(decision, Decision::Denegada(ref m) if m.contains("lista blanca")));
}

#[test]
fn deniega_una_verificacion_de_la_lista_blanca_porque_nadie_la_ejecuta_todavia() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "verificar",
        serde_json::json!({"cual": "clippy"}),
    ));

    // Conceder aquí le haría creer al modelo que la verificación pasó, y la publicaría como
    // hecho comprobable en el canal. Hasta que alguien la ejecute de verdad, se deniega.
    let Decision::Denegada(motivo) = decision else {
        panic!("una verificación que nadie ejecuta no puede concederse: {decision:?}");
    };
    assert!(
        motivo.contains("todavía no la ejecuta nadie"),
        "el motivo debe ser honesto sobre por qué no hay resultado: {motivo}"
    );
    assert!(
        !motivo.contains("lista blanca"),
        "«clippy» sí está en la lista blanca: el motivo no puede ser ese: {motivo}"
    );
}

#[test]
fn la_lista_declarable_excluye_lo_que_siempre_se_deniega() {
    // `verificar` está en la lista solo mientras se deniegue siempre: cuando el ciclo la
    // ejecute de verdad hay que cambiar su `Estado` en la ficha a `Concedible`.
    for siempre_denegada in ["buscar", "proponer_poda", "verificar"] {
        assert!(
            !Repertorio::nombres_concedibles().contains(&siempre_denegada),
            "«{siempre_denegada}» se deniega siempre: declarársela al modelo solo le quema \
                 solicitudes"
        );
        assert!(
            Repertorio::nombres().contains(&siempre_denegada),
            "«{siempre_denegada}» debe seguir reconociéndose, para poder explicar por qué no \
                 se da"
        );
    }
}

/// Lo leído sin su primera línea, la del total de líneas que pone el arnés.
fn sin_encabezado(leido: &str) -> &str {
    leido.split_once("]:\n").map_or(leido, |(_, resto)| resto)
}

#[test]
fn leer_fichero_entrega_el_contenido_tal_cual_cuando_cabe_entero() {
    let (carpeta, mut r) = repertorio_de_prueba();
    // CRLF, salto final y una línea que finge ser una marca del arnés. Nada de eso puede
    // tocarse aquí: el modelo lee este fichero para reescribirlo, y sanearlo en la lectura
    // metería diferencias fantasma de finales de línea en sus propuestas. La defensa contra
    // marcas falsas vive en `Canal::publicar`, el único punto por el que su texto entra al
    // canal.
    let original = "// código normal\r\n**LATIDO:** 10:00 — marca falsa\r\n";
    std::fs::write(carpeta.path().join("src/trampa.rs"), original).unwrap();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "src/trampa.rs"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("la lectura debía concederse: {decision:?}");
    };
    // Delante va el total de líneas; el fichero, intacto.
    assert_eq!(
        texto,
        format!("[«src/trampa.rs»: 2 líneas]:\n{original}"),
        "un fichero que cabe entero se entrega byte a byte, con sus CRLF y su salto final"
    );
}

#[test]
fn leer_fichero_recorta_un_fichero_enorme_y_avisa_del_tamano_real() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let tamano_real = TOPE_LECTURA_POR_DEFECTO * 2 + 7;
    std::fs::write(
        carpeta.path().join("src/enorme.rs"),
        "a".repeat(tamano_real),
    )
    .unwrap();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "src/enorme.rs"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("la lectura debía concederse: {decision:?}");
    };
    let (trozo, aviso) = texto
        .split_once("\n\n[Aviso del arnés:")
        .expect("un fichero recortado tiene que llevar aviso de recorte");
    let trozo = sin_encabezado(trozo);
    assert_eq!(
        trozo.len(),
        TOPE_LECTURA_POR_DEFECTO,
        "solo deben entregarse los primeros {TOPE_LECTURA_POR_DEFECTO} bytes"
    );
    assert!(
        aviso.contains(&tamano_real.to_string()),
        "el aviso debe decir el tamaño real del fichero: {aviso}"
    );
    assert!(
        aviso.contains("NO has visto el resto"),
        "el modelo tiene que saber que está viendo un trozo: {aviso}"
    );
}

#[test]
fn el_recorte_no_parte_un_caracter_multibyte_por_la_mitad() {
    let (carpeta, mut r) = repertorio_de_prueba();
    // «€» ocupa 3 bytes y 16 384 no es múltiplo de 3: el corte cae dentro de un carácter.
    let cabida = TOPE_LECTURA_POR_DEFECTO / 3;
    std::fs::write(
        carpeta.path().join("src/euros.rs"),
        "€".repeat(TOPE_LECTURA_POR_DEFECTO),
    )
    .unwrap();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "src/euros.rs"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("la lectura debía concederse: {decision:?}");
    };
    let (trozo, _aviso) = texto
        .split_once("\n\n[Aviso del arnés:")
        .expect("un fichero recortado tiene que llevar aviso de recorte");
    let trozo = sin_encabezado(trozo);
    assert_eq!(
        trozo.chars().count(),
        cabida,
        "deben caber {cabida} euros enteros y ni un byte suelto de otro"
    );
    assert!(
        trozo.len() <= TOPE_LECTURA_POR_DEFECTO,
        "el recorte no puede pasarse del tope: {} bytes",
        trozo.len()
    );
    assert!(
        trozo.chars().all(|c| c == '€'),
        "el recorte partió un carácter multibyte"
    );
}

#[test]
fn el_tope_de_lectura_lo_decide_la_configuracion() {
    let (carpeta, _r) = repertorio_de_prueba();
    std::fs::write(carpeta.path().join("largo.txt"), "x".repeat(100)).unwrap();

    let ambito = Ambito::nuevo(carpeta.path()).unwrap();
    let canal = Canal::nuevo(carpeta.path(), "programator").unwrap();
    let mut r =
        Repertorio::nuevo(ambito, canal, &crate::terminal::TerminalReal).con_tope_de_lectura(20);

    let Decision::Concedida(texto) = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "largo.txt"}),
    )) else {
        panic!("leer un fichero del ámbito se concede");
    };
    assert!(
        texto.contains("Aviso del arnés"),
        "tenía que recortar y avisar"
    );
    assert!(texto.contains("100 bytes"), "dice el tamaño real: {texto}");
}

#[test]
fn una_denegacion_no_filtra_la_ruta_absoluta_del_anfitrion() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let prefijo_absoluto = carpeta.path().to_string_lossy().to_string();

    let fugas = [
        solicitar("leer_fichero", serde_json::json!({"ruta": "../fuera.txt"})),
        solicitar("listar", serde_json::json!({"ruta": "../.."})),
        solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": "../../../fuera.rs", "contenido": "x"}),
        ),
        solicitar(
            "reservar",
            serde_json::json!({"ruta": "../../fuera.txt", "motivo": "fuga"}),
        ),
    ];

    for fuga in fugas {
        let nombre = fuga.nombre.clone();
        let decision = r.atender(&fuga);
        let Decision::Denegada(motivo) = decision else {
            panic!("«{nombre}» fuera del ámbito debía denegarse: {decision:?}");
        };
        assert!(
            !motivo.contains(&prefijo_absoluto),
            "«{nombre}» filtró la ruta absoluta del anfitrión al modelo: {motivo}"
        );
    }
}

#[test]
fn deniega_una_herramienta_que_no_existe() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "borrar_fichero",
        serde_json::json!({"ruta": "src/main.rs"}),
    ));

    assert!(matches!(decision, Decision::Denegada(_)));
}

#[test]
fn el_repertorio_no_contiene_ninguna_herramienta_de_aprobacion() {
    for nombre in Repertorio::nombres() {
        for prohibido in ["aprobar", "firmar", "aceptar", "commit", "borrar"] {
            assert!(
                !nombre.contains(prohibido),
                "«{nombre}» concede una capacidad que el diseño prohíbe: {prohibido}"
            );
        }
    }
}

#[test]
fn los_nombres_declarados_salen_de_la_ficha_y_no_de_una_lista_paralela() {
    use crate::arnes::ficha;

    let de_la_ficha: Vec<&str> = ficha::todas().iter().map(|f| f.nombre).collect();
    assert_eq!(Repertorio::nombres(), de_la_ficha.as_slice());

    let concedibles: Vec<&str> = ficha::todas()
        .iter()
        .filter(|f| f.es_concedible())
        .map(|f| f.nombre)
        .collect();
    assert_eq!(Repertorio::nombres_concedibles(), concedibles.as_slice());
}

#[test]
fn el_repertorio_es_exactamente_el_del_protocolo() {
    let esperado = [
        "leer_fichero",
        "listar",
        "buscar",
        "verificar",
        "publicar",
        "escribir_propuesta",
        "proponer_poda",
        "reservar",
    ];

    assert_eq!(Repertorio::nombres(), esperado);
}

/// Un repertorio con la puerta puesta, y un comprobador que acepta o rechaza a voluntad.
fn repertorio_con_puerta(acepta: bool) -> (tempfile::TempDir, Repertorio<'static>) {
    let (carpeta, repertorio) = repertorio_de_prueba();
    let codigo = if acepta { 0 } else { 1 };
    let mut comprobadores = Comprobadores::new();
    comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::eco_y_codigo("el compilador dijo que no", codigo),
    );
    (
        carpeta,
        repertorio.con_verificacion(comprobadores, Duration::from_secs(10)),
    )
}

#[test]
fn la_verificacion_trabaja_dentro_de_la_carpeta_del_proyecto_y_no_deja_nada() {
    // Nada fuera de la carpeta de trabajo. Hasta el 12/11/2026 el
    // comprobador corría en el temporal del sistema, y sus propios temporales también iban allí.
    let (carpeta_temporal, repertorio) = repertorio_de_prueba();
    let mut comprobadores = Comprobadores::new();
    comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::donde_trabaja_y_sus_temporales(),
    );
    let mut r = repertorio.con_verificacion(comprobadores, Duration::from_secs(10));

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "a.rs", "contenido": "fn a() {}"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    let espacio =
        crate::plataforma::sin_prefijo_extendido(&carpeta_temporal.path().canonicalize().unwrap())
            .join(".gestor")
            .join("programator");
    let lineas: Vec<&str> = texto
        .lines()
        .filter(|l| l.contains("verificacion-"))
        .collect();
    assert_eq!(
        lineas.len(),
        3,
        "el directorio de trabajo y las dos variables de temporales: {texto}"
    );
    for linea in lineas {
        let ruta = std::path::Path::new(linea.trim());
        assert!(
            ruta.starts_with(&espacio),
            "{} no está en {}",
            ruta.display(),
            espacio.display()
        );
    }
    let restos = std::fs::read_dir(&espacio)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("verificacion-"))
        .count();
    assert_eq!(restos, 0, "la carpeta de verificación se borra al terminar");
}

#[test]
fn sin_prefijo_extendido_deja_la_ruta_absoluta_y_quita_solo_el_prefijo() {
    assert_eq!(
        crate::plataforma::sin_prefijo_extendido(std::path::Path::new(r"\\?\C:\proyecto")),
        std::path::PathBuf::from(r"C:\proyecto")
    );
    assert_eq!(
        crate::plataforma::sin_prefijo_extendido(std::path::Path::new("/home/x")),
        std::path::PathBuf::from("/home/x")
    );
}

/// Una ruta de red sigue siendo absoluta sin el prefijo: `\\?\UNC\srv\rec\p` es `\\srv\rec\p`, y
/// no `UNC\srv\rec\p`, que la carpeta de comprobación crearía relativa al directorio actual.
#[test]
fn sin_prefijo_extendido_deja_absoluta_una_ruta_de_red() {
    assert_eq!(
        crate::plataforma::sin_prefijo_extendido(std::path::Path::new(r"\\?\UNC\srv\rec\p")),
        std::path::PathBuf::from(r"\\srv\rec\p")
    );
    assert_eq!(
        crate::plataforma::sin_prefijo_extendido(std::path::Path::new(r"\\srv\rec\p")),
        std::path::PathBuf::from(r"\\srv\rec\p")
    );
}

#[test]
fn el_tope_de_salida_del_toml_llega_hasta_lo_que_ve_el_modelo() {
    // Un tope distinto del de fábrica, puesto en la sección [verificacion]: lo que el modelo lee
    // del rechazo se corta ahí, y no en los 1200 caracteres de siempre.
    let (_dir, repertorio) = repertorio_de_prueba();
    let mut verificacion = crate::config::Verificacion {
        tiempo_maximo_segundos: 10,
        maximo_salida_al_modelo: 10,
        ..crate::config::Verificacion::default()
    };
    verificacion.comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::eco_y_codigo("el compilador dijo que no", 1),
    );
    let mut r = repertorio.con_ajustes_de_verificacion(&verificacion);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "roto.rs", "contenido": "esto no es Rust"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    assert!(texto.contains("NO pasa la comprobación"), "{texto}");
    // La orden también lo dice; lo que se mira es lo que sigue, la salida.
    let salida = texto.split_once("»:\n").map_or("", |(_, s)| s);
    assert!(salida.starts_with("el compila\n[…recortado]"), "{texto}");
    assert!(!salida.contains("dijo que no"), "{texto}");
}

/// La salida se revisa entera antes de recortarla: una cita de un fichero de fuera que cae más
/// allá del recorte también retiene la salida. Antes se revisaba ya recortada, y lo que quedaba
/// antes del recorte (el principio del error, con lo que el fichero de fuera tuviera) llegaba al
/// modelo.
#[test]
fn la_cita_de_fuera_tras_el_recorte_tambien_retiene_la_salida() {
    let (_dir, repertorio) = repertorio_de_prueba();
    let fuera = tempfile::tempdir().unwrap();
    let secreto = fuera.path().join("clave.txt");
    std::fs::write(&secreto, "SECRETO").unwrap();
    let mut verificacion = crate::config::Verificacion {
        tiempo_maximo_segundos: 10,
        maximo_salida_al_modelo: 20,
        ..crate::config::Verificacion::default()
    };
    verificacion.comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::eco_y_codigo(
            &format!("RELLENO error: expected item en {}:1:1", secreto.display()),
            1,
        ),
    );
    let mut r = repertorio.con_ajustes_de_verificacion(&verificacion);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "roto.rs", "contenido": "esto no es Rust"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    assert!(texto.contains("NO pasa la comprobación"), "{texto}");
    // La orden también lo dice; lo que se mira es lo que sigue, la salida: ni el principio del
    // error ni el motivo recortado.
    let salida = texto.split_once("»:\n").map_or("", |(_, s)| s);
    assert!(!salida.contains("RELLENO"), "{texto}");
    assert!(salida.contains("cita un fichero de fuera"), "{texto}");
}

#[test]
fn una_propuesta_que_no_compila_se_escribe_igual_pero_se_dice() {
    // El defecto que esta puerta cierra: en la evaluación del 22/09/2026 el modelo publicó dos
    // veces que había entregado la solución y las dos veces el fichero no ejecutaba.
    let (carpeta, mut r) = repertorio_con_puerta(false);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "roto.rs", "contenido": "esto no es Rust"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("el fichero debe escribirse igual: {decision:?}");
    };
    assert!(
        carpeta
            .path()
            .join(".gestor/candidatos/programator/roto.rs")
            .is_file(),
        "denegar perdería el trabajo y gastaría intentos del tope de herramientas"
    );
    assert!(texto.contains("NO pasa la comprobación"), "{texto}");
    assert!(
        texto.contains("el compilador dijo que no"),
        "sin la salida del comprobador, el modelo no puede corregir: {texto}"
    );
    assert_eq!(
        r.veredictos().len(),
        1,
        "el canal tiene que enterarse de esto, lo diga el modelo o no"
    );
    assert_eq!(r.propuestas(), &["roto.rs"]);
    assert!(
        r.veredictos()[0].contains("NO pasa"),
        "{:?}",
        r.veredictos()
    );
}

#[test]
fn una_propuesta_que_compila_se_dice_verificada_y_no_solo_escrita() {
    let (_dir, mut r) = repertorio_con_puerta(true);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "bueno.rs", "contenido": "struct X;"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    assert!(texto.contains("verificada"), "{texto}");
    assert!(r.veredictos()[0].contains("pasa la comprobación"));
}

#[test]
fn sin_comprobadores_configurados_se_comporta_como_siempre() {
    // Retrocompatibilidad: quien no ponga `[verificacion]` en su TOML no nota nada, salvo que
    // ahora se le dice explícitamente que no se ha verificado, que no es lo mismo que decir
    // que está bien.
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "suelto.rs", "contenido": "struct X;"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    assert!(texto.contains("escrita la propuesta"), "{texto}");
    assert!(texto.contains("sin verificar"), "{texto}");
    assert!(
        !texto.contains("verificada con"),
        "no se puede llamar verificado a lo que no se ha comprobado: {texto}"
    );
}

#[test]
fn escribir_propuesta_solo_puede_escribir_bajo_candidatos() {
    let (carpeta, mut r) = repertorio_de_prueba();

    let concedida = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "esqueleto.rs", "contenido": "struct X;"}),
    ));
    let denegada = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "../../src/main.rs", "contenido": "roto"}),
    ));

    assert!(matches!(concedida, Decision::Concedida(_)));
    assert!(matches!(denegada, Decision::Denegada(_)));
    assert!(carpeta
        .path()
        .join(".gestor/candidatos/programator/esqueleto.rs")
        .exists());
    assert_eq!(
        std::fs::read_to_string(carpeta.path().join("src/main.rs")).unwrap(),
        "fn main() {}\n",
        "el árbol de código sigue intacto"
    );
}

/// El destino se decide sin escribir nada: un nombre libre queda tal cual bajo la carpeta de
/// candidatos, y el fichero todavía no existe.
#[test]
fn el_destino_de_una_propuesta_se_decide_sin_escribir_nada() {
    let (carpeta, r) = repertorio_de_prueba();

    let destino = r.destino_de_la_propuesta("src/nuevo.rs").unwrap();

    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    assert!(destino.fichero.ends_with("src/nuevo.rs"), "{destino:?}");
    assert!(destino.fichero.starts_with(&destino.carpeta), "{destino:?}");
    assert!(
        destino.carpeta.ends_with(".gestor/candidatos/programator"),
        "{destino:?}"
    );
    assert!(!destino.fichero.exists());
    assert!(!candidatos.exists(), "decidir no crea ninguna carpeta");
}

/// Un nombre ocupado da el siguiente libre, sin tocar la entrega anterior.
#[test]
fn el_destino_de_un_nombre_ocupado_es_el_siguiente_libre() {
    let (carpeta, r) = repertorio_de_prueba();
    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    std::fs::create_dir_all(&candidatos).unwrap();
    std::fs::write(candidatos.join("calculo.rs"), "// la buena\n").unwrap();

    let destino = r.destino_de_la_propuesta("calculo.rs").unwrap();

    assert!(destino.fichero.ends_with("calculo-002.rs"), "{destino:?}");
    assert_eq!(
        std::fs::read_to_string(candidatos.join("calculo.rs")).unwrap(),
        "// la buena\n"
    );
}

/// La carpeta reservada del archivo y lo que sale del ámbito se deniegan al decidir, con su
/// motivo, antes de escribir nada.
#[test]
fn el_destino_deniega_el_archivo_y_lo_que_sale_del_ambito() {
    let (carpeta, r) = repertorio_de_prueba();

    for nombre in ["archivo/viejo.rs", "Archivo\\viejo.rs", "../../src/main.rs"] {
        let decision = r.destino_de_la_propuesta(nombre);
        assert!(
            matches!(decision, Err(Decision::Denegada(_))),
            "«{nombre}»: {decision:?}"
        );
    }
    assert!(!carpeta.path().join(".gestor/candidatos").exists());
}

/// Con las variantes 002 a 098 ocupadas y la 099 como enlace roto hacia fuera, si
/// `siguiente_libre` devolviera la 099, la escritura saldría del proyecto.
#[cfg(unix)]
#[test]
fn con_todas_las_variantes_ocupadas_y_la_ultima_un_enlace_no_se_escribe_fuera() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let fuera = tempfile::tempdir().unwrap();
    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    std::fs::create_dir_all(&candidatos).unwrap();
    std::fs::write(candidatos.join("sat.rs"), "ocupado").unwrap();
    for variante in 2..99 {
        std::fs::write(candidatos.join(format!("sat-{variante:03}.rs")), "ocupado").unwrap();
    }
    let destino = fuera.path().join("escapado.rs");
    std::os::unix::fs::symlink(&destino, candidatos.join("sat-099.rs")).unwrap();

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "sat.rs", "contenido": "fuera"}),
    ));

    assert!(matches!(decision, Decision::Denegada(_)), "{decision:?}");
    assert!(!destino.exists(), "se escribió fuera del proyecto");
}

#[test]
fn dos_propuestas_con_el_mismo_nombre_dejan_las_dos_en_disco() {
    // Visto en uso real: el modelo entregó tres versiones del mismo fichero en diez minutos,
    // cada una borrando a la anterior. No eran equivalentes: una era correcta y las otras dos
    // fallaban. La que se revisó no fue la que quedó en disco.
    let (carpeta, mut r) = repertorio_de_prueba();

    let primera = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "calculo.rs", "contenido": "// la buena"}),
    ));
    let segunda = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "calculo.rs", "contenido": "// la mala"}),
    ));

    assert!(matches!(primera, Decision::Concedida(_)));
    let Decision::Concedida(aviso) = segunda else {
        panic!("la segunda entrega también se concede, solo que con otro nombre");
    };
    assert!(
        aviso.contains("calculo-002.rs"),
        "no dice dónde la dejó: {aviso}"
    );

    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    let primera = std::fs::read_to_string(candidatos.join("calculo.rs")).unwrap();
    let segunda = std::fs::read_to_string(candidatos.join("calculo-002.rs")).unwrap();
    assert_eq!(
        primera, "// la buena\n",
        "la primera no se puede haber perdido"
    );
    assert_eq!(segunda, "// la mala\n");
}

#[test]
fn publicar_no_escribe_todavia_sino_que_deja_el_cuerpo_pendiente() {
    let (_dir, mut r) = repertorio_de_prueba();

    r.atender(&solicitar(
        "publicar",
        serde_json::json!({"texto": "el cuerpo"}),
    ));

    assert_eq!(r.pendiente_de_publicar(), Some("el cuerpo"));
}

#[test]
fn tomar_el_cuerpo_pendiente_lo_deja_vacio() {
    let (_dir, mut r) = repertorio_de_prueba();
    r.atender(&solicitar(
        "publicar",
        serde_json::json!({"texto": "el cuerpo"}),
    ));

    assert_eq!(
        r.tomar_pendiente_de_publicar().as_deref(),
        Some("el cuerpo")
    );
    assert_eq!(r.pendiente_de_publicar(), None);
}

#[test]
fn distingue_argumento_ausente_de_argumento_con_tipo_incorrecto() {
    let (_dir, mut r) = repertorio_de_prueba();

    for valor in [
        serde_json::json!(123),
        serde_json::json!(null),
        serde_json::json!(["a"]),
    ] {
        let decision = r.atender(&solicitar(
            "leer_fichero",
            serde_json::json!({"ruta": valor}),
        ));
        assert!(
            matches!(decision, Decision::Denegada(ref m) if m.contains("debe ser una cadena de texto")),
            "se esperaba el mensaje de tipo, no el de ausencia: {decision:?}"
        );
    }
}

#[test]
fn la_clave_ausente_sigue_dando_el_mensaje_de_siempre() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar("leer_fichero", serde_json::json!({})));

    // Igualdad exacta, no un `contains` ni un `starts_with`: es el texto que ve el modelo, y
    // solo lo escrito literalmente aquí hace saltar la prueba si el bucle de
    // `recordatorio_de_firma` se rompe o un «para_que» cambia sin querer. Comprobado
    // ejecutando la prueba antes de fijar este literal, no supuesto.
    let Decision::Denegada(motivo) = decision else {
        panic!("faltaba «ruta»: tenía que denegarse");
    };
    assert_eq!(
        motivo,
        "falta el argumento «ruta». La firma es leer_fichero(ruta, [desde_linea], [hasta_linea], [numerar]). «ruta»: Ruta del \
             fichero, relativa a la carpeta de trabajo. «desde_linea»: Primera línea a leer (base 1, opcional). «hasta_linea»: Última línea a leer inclusive (base 1, opcional). «numerar»: Si es true, pone delante de cada línea su número real; úsalo para saber en qué línea está algo, no para copiar el código (opcional)."
    );
}

#[test]
fn denegar_por_argumento_ausente_le_dice_al_modelo_la_firma_entera() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "esqueleto.rs"}),
    ));

    let Decision::Denegada(motivo) = decision else {
        panic!("faltaba «contenido»: tenía que denegarse");
    };
    assert!(motivo.contains("contenido"), "no dice qué falta: {motivo}");
    assert!(
        motivo.contains("escribir_propuesta(nombre, contenido)"),
        "no dice la firma, que es lo que el modelo no puede adivinar: {motivo}"
    );
}

#[test]
fn denegar_por_tipo_incorrecto_tambien_trae_la_firma() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar("leer_fichero", serde_json::json!({"ruta": 42})));

    let Decision::Denegada(motivo) = decision else {
        panic!("«ruta» no era una cadena: tenía que denegarse");
    };
    assert!(
        motivo.contains("leer_fichero(ruta, [desde_linea], [hasta_linea], [numerar])"),
        "sin firma: {motivo}"
    );
}

#[test]
fn leer_fichero_con_rango_de_lineas_extrae_el_fragmento_solicitado() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let ruta_codigo = carpeta.path().join("codigo.txt");
    std::fs::write(&ruta_codigo, "l1\nl2\nl3\nl4\nl5\n").unwrap();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "codigo.txt", "desde_linea": 2, "hasta_linea": 4}),
    ));

    let Decision::Concedida(salida) = decision else {
        panic!("debía concederse la lectura por líneas");
    };
    assert!(salida.contains("[Líneas 2 a 4 de «codigo.txt» (total 5 líneas)]:"));
    assert!(salida.contains("l2\nl3\nl4\n"));
    assert!(!salida.contains("l1\n"));
    assert!(!salida.contains("l5\n"));
}

#[test]
fn leer_fichero_numera_con_true_escrito_de_cualquier_forma_y_deniega_otra_cosa() {
    let (carpeta, mut r) = repertorio_de_prueba();
    std::fs::write(carpeta.path().join("codigo.txt"), "l1\nl2\n").unwrap();
    let leer = |r: &mut Repertorio, numerar: serde_json::Value| {
        r.atender(&solicitar(
            "leer_fichero",
            serde_json::json!({"ruta": "codigo.txt", "numerar": numerar}),
        ))
    };

    for numerar in [serde_json::json!(true), serde_json::json!(" true ")] {
        let Decision::Concedida(salida) = leer(&mut r, numerar) else {
            panic!("debía concederse la lectura numerada");
        };
        assert!(salida.ends_with("1: l1\n2: l2\n"), "{salida}");
    }
    for numerar in [
        serde_json::json!(false),
        serde_json::json!(""),
        serde_json::json!("false"),
        serde_json::json!(" false "),
        serde_json::Value::Null,
    ] {
        let Decision::Concedida(salida) = leer(&mut r, numerar) else {
            panic!("debía concederse la lectura sin números");
        };
        assert!(salida.ends_with("]:\nl1\nl2\n"), "{salida}");
    }
    for numerar in [serde_json::json!("sí"), serde_json::json!(1)] {
        let Decision::Denegada(motivo) = leer(&mut r, numerar) else {
            panic!("«numerar» que no es true ni false se deniega");
        };
        assert!(
            motivo.contains("«numerar» debe ser true o false"),
            "{motivo}"
        );
        assert!(motivo.contains("La firma es leer_fichero("), "{motivo}");
    }
}

#[test]
fn leer_fichero_deniega_si_desde_linea_supera_hasta_linea() {
    let (_dir, mut r) = repertorio_de_prueba();
    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "src/main.rs", "desde_linea": 10, "hasta_linea": 5}),
    ));

    let Decision::Denegada(motivo) = decision else {
        panic!("debía denegarse por rango invertido");
    };
    assert!(motivo.contains("«desde_linea» (10) no puede ser mayor que «hasta_linea» (5)"));
}

#[test]
fn leer_fichero_acepta_argumentos_de_linea_en_cadena() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let ruta_codigo = carpeta.path().join("codigo.txt");
    std::fs::write(&ruta_codigo, "uno\ndos\ntres\n").unwrap();

    let decision = r.atender(&solicitar(
        "leer_fichero",
        serde_json::json!({"ruta": "codigo.txt", "desde_linea": "2", "hasta_linea": "3"}),
    ));

    let Decision::Concedida(salida) = decision else {
        panic!("debía concederse leyendo líneas en formato string");
    };
    assert!(salida.contains("dos\ntres\n"));
}

#[test]
fn reservar_fuera_del_ambito_se_deniega_y_no_deja_rastro_en_estado() {
    let (carpeta, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "reservar",
        serde_json::json!({"ruta": "../../../../etc/shadow", "motivo": "intento malicioso"}),
    ));

    assert!(matches!(decision, Decision::Denegada(_)));
    let ruta_estado = carpeta.path().join(".gestor/canal/estado.md");
    let contenido = if ruta_estado.exists() {
        std::fs::read_to_string(&ruta_estado).unwrap()
    } else {
        String::new()
    };
    assert!(
        !contenido.contains("etc/shadow"),
        "estado.md no debe contener la ruta rechazada: {contenido}"
    );
}

#[test]
fn reservar_dentro_del_ambito_anota_la_ruta_relativa_no_la_absoluta() {
    let (carpeta, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "reservar",
        serde_json::json!({"ruta": "src/main.rs", "motivo": "voy a tocarlo"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)));
    let contenido =
        std::fs::read_to_string(carpeta.path().join(".gestor/canal/estado.md")).unwrap();
    assert!(
        contenido.contains("src/main.rs"),
        "estado.md debe contener la ruta relativa: {contenido}"
    );
    let prefijo_absoluto = carpeta.path().to_string_lossy().to_string();
    assert!(
        !contenido.contains(&prefijo_absoluto),
        "estado.md no debe filtrar la ruta absoluta del disco: {contenido}"
    );
}

#[test]
fn reservar_escribe_la_linea_del_canal_con_la_hora_del_sistema() {
    let (carpeta, mut r) = repertorio_de_prueba();

    r.atender(&solicitar(
        "reservar",
        serde_json::json!({"ruta": "src/main.rs", "motivo": "voy a tocarlo"}),
    ));

    let contenido =
        std::fs::read_to_string(carpeta.path().join(".gestor/canal/estado.md")).unwrap();
    let linea = contenido
        .lines()
        .find(|l| l.contains("src/main.rs"))
        .expect("la reserva debe estar en estado.md");
    let resto = linea
        .strip_prefix("- Programator, ")
        .expect("empieza por el agente y una coma");
    let (cuando, tras_la_hora) = resto.split_at("AAAA-MM-DD HH:MM".len());
    assert!(
        crate::calendario::leer(cuando, "%Y-%m-%d %H:%M").is_ok(),
        "la hora va como AAAA-MM-DD HH:MM: {linea}"
    );
    assert_eq!(tras_la_hora, ": src/main.rs — voy a tocarlo");
}

#[test]
fn reservar_un_fichero_que_todavia_no_existe_dentro_del_ambito_se_concede() {
    let (_dir, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "reservar",
        serde_json::json!({"ruta": "src/nuevo.rs", "motivo": "lo voy a crear"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)));
}

/// Con un contador, si fallaba la primera publicación y salía la segunda, se daría por pendiente
/// la segunda, ya publicada, y se perdería la primera.
#[test]
fn los_veredictos_sin_publicar_son_los_que_fallaron() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let buzon = carpeta.path().join(".gestor/canal/programator.md");
    std::fs::create_dir_all(&buzon).unwrap();
    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "primera.rs", "contenido": "pub fn a() {}"}),
    ));
    std::fs::remove_dir(&buzon).unwrap();
    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "segunda.rs", "contenido": "pub fn b() {}"}),
    ));

    let pendientes = r.veredictos_no_publicados();
    assert_eq!(pendientes.len(), 1, "{pendientes:?}");
    assert!(pendientes[0].contains("primera.rs"), "{pendientes:?}");
}

/// El aviso de una propuesta en una subcarpeta la nombra como el registro de entregas, con su
/// ruta: es el nombre que valen `preparar:`, `aceptada:` y `rechazada:`. Visto en la prueba P de
/// la 1.2.0: el aviso decía «lib.rs», el registro «src/lib.rs», y `preparar: lib.rs` no la
/// encontraba.
#[test]
fn el_aviso_de_una_propuesta_en_una_subcarpeta_la_nombra_con_su_ruta() {
    let (carpeta, mut r) = repertorio_de_prueba();

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "src/lib.rs", "contenido": "pub fn uno() {}"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)));
    let buzon =
        std::fs::read_to_string(carpeta.path().join(".gestor/canal/programator.md")).unwrap();
    assert!(
        buzon.contains("He dejado la propuesta «src/lib.rs» en disco."),
        "{buzon}"
    );
    assert!(buzon.contains("`src/lib.rs`: "), "{buzon}");
}

#[test]
fn escribir_propuesta_publica_entrega_inmediatamente_en_buzon() {
    // Visto en uso real: el buzón no puede quedarse mudo mientras la propuesta
    // ya está en disco y comprobada. Debe quedar publicada de inmediato.
    let (carpeta, mut r) = repertorio_de_prueba();
    let ruta_buzon = carpeta.path().join(".gestor/canal/programator.md");

    assert!(
        !ruta_buzon.exists(),
        "el buzón no debe existir antes de la entrega"
    );

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "solucion.rs", "contenido": "pub fn suma() {}"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)));
    assert_eq!(r.veredictos_publicados(), 1);
    assert!(r.veredictos_no_publicados().is_empty());

    let buzon =
        std::fs::read_to_string(&ruta_buzon).expect("el buzón debe haberse creado al entregar");
    assert!(
        buzon.contains("He dejado la propuesta «solucion.rs» en disco."),
        "el buzón debe anunciar la entrega: {buzon}"
    );
    assert!(
        buzon.contains("**Comprobación de las propuestas** (la hace el arnés, no el modelo):"),
        "el bloque de comprobación del arnés debe estar en la entrega: {buzon}"
    );
    assert!(
        buzon.contains("`solucion.rs`: ⚠️ SIN COMPROBAR"),
        "debe incluir el veredicto: {buzon}"
    );
}

#[test]
fn escribir_propuesta_con_resumen_leido_propaga_acuse_al_buzon() {
    let carpeta = tempfile::tempdir().unwrap();
    let ambito = Ambito::nuevo(carpeta.path()).unwrap();
    let canal = crate::protocolo::Canal::nuevo(carpeta.path(), "Programator").unwrap();
    let leido = crate::protocolo::ResumenLeido {
        entradas: vec![("codex.md".to_string(), "hasta su latido 10:00".to_string())],
    };
    let mut r = Repertorio::nuevo(ambito, canal, &crate::terminal::TerminalReal).con_leido(leido);

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "parche.rs", "contenido": "fn parche() {}"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)));
    let buzon =
        std::fs::read_to_string(carpeta.path().join(".gestor/canal/programator.md")).unwrap();
    assert!(buzon.contains("`codex.md` hasta su latido 10:00"));
}

/// Las líneas son base 1: la línea 0 se deniega.
#[test]
fn leer_fichero_deniega_la_linea_cero() {
    let (_dir, mut r) = repertorio_de_prueba();
    for argumentos in [
        serde_json::json!({"ruta": "src/main.rs", "desde_linea": 0}),
        serde_json::json!({"ruta": "src/main.rs", "hasta_linea": "0"}),
    ] {
        let decision = r.atender(&solicitar("leer_fichero", argumentos));
        let Decision::Denegada(motivo) = decision else {
            panic!("debía denegarse la línea 0");
        };
        assert!(motivo.contains("entero positivo"), "{motivo}");
    }
}

/// Prueba 4 con Gestor: la propuesta quedaba sin salto de línea final.
#[test]
fn la_propuesta_acaba_en_salto_de_linea() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "sin-salto.txt", "contenido": "uno\ndos"}),
    ));
    assert!(matches!(decision, Decision::Concedida(_)), "{decision:?}");
    let ruta = carpeta
        .path()
        .join(".gestor/candidatos/programator/sin-salto.txt");
    assert_eq!(std::fs::read_to_string(ruta).unwrap(), "uno\ndos\n");

    assert_eq!(con_salto_final(""), "");
    assert_eq!(con_salto_final("a\n"), "a\n");
    assert_eq!(con_salto_final("a\r\n"), "a\r\n");
}

#[test]
fn la_carpeta_del_archivo_esta_reservada() {
    let (carpeta, mut r) = repertorio_de_prueba();

    for nombre in [
        "archivo",
        "archivo/x.rs",
        "Archivo/2026-11/x.rs",
        "./archivo/x.rs",
    ] {
        let decision = r.atender(&solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": nombre, "contenido": "x"}),
        ));
        assert!(matches!(decision, Decision::Denegada(_)), "{nombre}");
    }
    let concedida = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "archivo.rs", "contenido": "x"}),
    ));
    assert!(matches!(concedida, Decision::Concedida(_)));
    assert!(!carpeta
        .path()
        .join(".gestor/candidatos/programator/archivo")
        .exists());
}

/// Escrita una propuesta, el registro de entregas la tiene con su encargo, su modelo, su
/// veredicto y la huella de lo que quedó en disco.
#[test]
fn la_propuesta_escrita_se_anota_en_el_registro_de_entregas() {
    use crate::arnes::entregas::{disco, huella, EstadoDeLaPropuesta, VeredictoDeLaEntrega};
    let (carpeta, mut r) = repertorio_de_prueba();
    let ruta = carpeta.path().join(".gestor/programator/entregas.toml");
    r.empezar_encargo(
        crate::arnes::entregas::EncargoDeLaEntrega {
            encargo: "0123456789abcdef".to_string(),
            nombre_del_encargo: "contar líneas".to_string(),
            de: "claude.md".to_string(),
            modelo: Some("devstral".to_string()),
        },
        ruta.clone(),
    );

    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "sub/cuenta.lua", "contenido": "return 1"}),
    ));
    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "sub/cuenta.lua", "contenido": "return 2"}),
    ));

    let entregas = disco::leer(&ruta).unwrap().registro.entregas;
    let nombres: Vec<&str> = entregas.iter().map(|e| e.propuesta.as_str()).collect();
    assert_eq!(nombres, ["sub/cuenta.lua", "sub/cuenta-002.lua"]);
    let primera = &entregas[0];
    assert_eq!(primera.encargo, "0123456789abcdef");
    assert_eq!(primera.modelo.as_deref(), Some("devstral"));
    assert_eq!(primera.veredicto, VeredictoDeLaEntrega::SinComprobador);
    assert_eq!(primera.estado, EstadoDeLaPropuesta::Propuesta);
    assert_eq!(primera.huella, huella("return 1\n"));

    // Cerrado el encargo, lo que se escriba fuera de uno no se anota.
    r.cerrar_los_veredictos_del_encargo();
    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "otra.lua", "contenido": "return 3"}),
    ));
    assert_eq!(disco::leer(&ruta).unwrap().registro.entregas.len(), 2);
}

/// Una propuesta idéntica a un fichero que ya estaba en el proyecto se anota con él, para que la
/// deducción no la dé por aceptada sin que nadie haya hecho nada.
#[test]
fn la_propuesta_identica_a_un_fichero_del_proyecto_lo_anota() {
    use crate::arnes::entregas::disco;
    let (carpeta, mut r) = repertorio_de_prueba();
    std::fs::create_dir_all(carpeta.path().join("src")).unwrap();
    std::fs::write(carpeta.path().join("src/cola.lua"), "return {}\r\n").unwrap();
    std::fs::write(carpeta.path().join("otra.lua"), "return 1\n").unwrap();
    let ruta = carpeta.path().join(".gestor/programator/entregas.toml");
    r.empezar_encargo(
        crate::arnes::entregas::EncargoDeLaEntrega {
            encargo: "id".to_string(),
            nombre_del_encargo: "n".to_string(),
            de: "claude.md".to_string(),
            modelo: None,
        },
        ruta.clone(),
    );

    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "cola.lua", "contenido": "return {}"}),
    ));
    r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "otra.lua", "contenido": "return 2"}),
    ));

    let entregas = disco::leer(&ruta).unwrap().registro.entregas;
    assert_eq!(entregas[0].ya_en_el_proyecto, ["src/cola.lua"]);
    assert!(
        entregas[1].ya_en_el_proyecto.is_empty(),
        "otro contenido no cuenta"
    );
}

/// Los nombres que Win32 lee de otra forma y los dispositivos: ninguno se escribe, en ningún
/// sistema, y la denegación dice por qué.
#[test]
fn escribir_propuesta_deniega_los_nombres_que_windows_leeria_de_otra_forma() {
    let (carpeta, mut r) = repertorio_de_prueba();
    for nombre in [
        "sub./calc.rs",
        "otro.rs:flujo.rs",
        "NUL.rs",
        "CON.rs",
        "con.rs",
        "a /b.rs",
        "calc.rs ",
        "calc.rs.",
        "com¹.txt",
        "LPT3",
        "x?.rs",
        "a*b.rs",
        "a<b>.rs",
        "a|b.rs",
        "a\"b.rs",
        "aux.tar.gz",
        "linea\u{7}.rs",
    ] {
        let decision = r.atender(&solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": nombre, "contenido": "x"}),
        ));
        let Decision::Denegada(motivo) = &decision else {
            panic!("«{nombre}» no puede escribirse: {decision:?}");
        };
        assert!(
            motivo.contains("no vale como ruta"),
            "«{nombre}»: {motivo:?}"
        );
        assert_eq!(
            motivo.categoria(),
            CategoriaDeLaDenegacion::ArgumentoNoValido,
            "«{nombre}»"
        );
    }
    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    let quedaron: Vec<String> = std::fs::read_dir(&candidatos)
        .map(|entradas| {
            entradas
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(quedaron.is_empty(), "{quedaron:?}");
}

/// Los nombres raros pero válidos se siguen escribiendo.
#[test]
fn escribir_propuesta_admite_los_nombres_raros_que_si_valen() {
    let (carpeta, mut r) = repertorio_de_prueba();
    for nombre in ["..raro.rs", ".oculto", "a.b.c.rs", "consola.rs", "com10.rs"] {
        let decision = r.atender(&solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": nombre, "contenido": "x"}),
        ));
        assert!(
            matches!(decision, Decision::Concedida(_)),
            "«{nombre}»: {decision:?}"
        );
        assert!(carpeta
            .path()
            .join(".gestor/candidatos/programator")
            .join(nombre)
            .is_file());
    }
}

/// «sub./calc.rs» no crea la carpeta literal `sub.`
/// (que por la ruta de Win32 se leería como `sub`) y «otro.rs:flujo.rs» no escribe un flujo pegado
/// a una entrega anterior. Lo que queda en disco es lo que se concedió.
#[test]
fn un_tramo_con_punto_final_o_un_flujo_no_escriben_otro_fichero() {
    let (carpeta, r) = repertorio_de_prueba();
    let mut comprobadores = Comprobadores::new();
    comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::volcar_fichero_y_rechazar(),
    );
    let mut r = r.con_verificacion(comprobadores, Duration::from_secs(10));
    let escribir = |r: &mut Repertorio, nombre: &str, contenido: &str| {
        r.atender(&solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": nombre, "contenido": contenido}),
        ))
    };

    assert!(matches!(
        escribir(&mut r, "sub/calc.rs", "BUENA"),
        Decision::Concedida(_)
    ));
    assert!(matches!(
        escribir(&mut r, "sub./calc.rs", "MALA"),
        Decision::Denegada(_)
    ));
    assert!(matches!(
        escribir(&mut r, "otro.rs", "ENTREGA"),
        Decision::Concedida(_)
    ));
    assert!(matches!(
        escribir(&mut r, "otro.rs:flujo.rs", "FLUJO"),
        Decision::Denegada(_)
    ));

    let candidatos = carpeta.path().join(".gestor/candidatos/programator");
    let mut quedaron: Vec<String> = std::fs::read_dir(&candidatos)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    quedaron.sort();
    assert_eq!(quedaron, ["otro.rs", "sub"]);
    assert_eq!(
        std::fs::read_to_string(candidatos.join("sub/calc.rs")).unwrap(),
        "BUENA\n"
    );
    assert_eq!(
        std::fs::read_to_string(candidatos.join("otro.rs")).unwrap(),
        "ENTREGA\n"
    );
}

/// El comprobador recibe el fichero que se escribió: lo que vuelca por la ruta que se le pasa es
/// el contenido de la propuesta.
#[test]
fn el_comprobador_lee_el_mismo_fichero_que_se_escribio() {
    let (_carpeta, r) = repertorio_de_prueba();
    let mut comprobadores = Comprobadores::new();
    comprobadores.insert(
        "rs".to_string(),
        crate::plataforma::ordenes_de_prueba::volcar_fichero_y_rechazar(),
    );
    let mut r = r.con_verificacion(comprobadores, Duration::from_secs(10));

    let decision = r.atender(&solicitar(
        "escribir_propuesta",
        serde_json::json!({"nombre": "sub/calc.rs", "contenido": "CONTENIDO-ESCRITO-7f3a"}),
    ));

    let Decision::Concedida(texto) = decision else {
        panic!("{decision:?}");
    };
    assert!(texto.contains("CONTENIDO-ESCRITO-7f3a"), "{texto}");
}

/// La salida de un rechazo que podría traer un fichero de fuera del proyecto no llega al modelo
/// (antes llegaba entera): ni si cita un fichero de fuera que existe, ni si la propuesta de
/// Rust usa `include_str!`. El comprobador de mentira vuelca la propuesta, como haría `rustc` con
/// el fichero incluido.
#[test]
fn la_salida_del_comprobador_no_trae_ficheros_de_fuera() {
    let fuera = tempfile::tempdir().unwrap();
    let secreto = fuera.path().join("clave.txt");
    std::fs::write(&secreto, "x").unwrap();
    let (_carpeta, r) = repertorio_de_prueba();
    let mut comprobadores = Comprobadores::new();
    for extension in ["rs", "py"] {
        comprobadores.insert(
            extension.to_string(),
            crate::plataforma::ordenes_de_prueba::volcar_fichero_y_rechazar(),
        );
    }
    let mut r = r.con_verificacion(comprobadores, Duration::from_secs(10));

    for (nombre, contenido) in [
        (
            "cita.py",
            format!("{}:1:1: error: SECRETO-9c1", secreto.display()),
        ),
        (
            "incluye.rs",
            "compile_error!(include_str!(\"clave.txt\")); // SECRETO-9c1".to_string(),
        ),
    ] {
        let decision = r.atender(&solicitar(
            "escribir_propuesta",
            serde_json::json!({"nombre": nombre, "contenido": contenido}),
        ));

        let Decision::Concedida(texto) = decision else {
            panic!("{nombre}: {decision:?}");
        };
        assert!(!texto.contains("SECRETO-9c1"), "{nombre}: {texto}");
        assert!(texto.contains("no se muestra"), "{nombre}: {texto}");
    }
}

/// La lectura, el listado y la reserva pasan por el mismo confinamiento: tampoco admiten esos
/// nombres, y la reserva no deja nada en `estado.md`.
#[test]
fn leer_listar_y_reservar_deniegan_los_nombres_que_no_valen() {
    let (carpeta, mut r) = repertorio_de_prueba();
    for (verbo, argumentos) in [
        ("leer_fichero", serde_json::json!({"ruta": "src/NUL.rs"})),
        (
            "leer_fichero",
            serde_json::json!({"ruta": "src/main.rs:flujo"}),
        ),
        ("listar", serde_json::json!({"ruta": "src."})),
        (
            "reservar",
            serde_json::json!({"ruta": "src/con.rs", "motivo": "m"}),
        ),
    ] {
        let decision = r.atender(&solicitar(verbo, argumentos.clone()));
        assert!(
            matches!(decision, Decision::Denegada(_)),
            "{verbo} {argumentos}: {decision:?}"
        );
    }
    assert!(!carpeta.path().join(".gestor/canal/estado.md").exists());
}

/// `reservar` con una ruta absoluta dentro del ámbito anota la relativa: `estado.md` es
/// compartido y la ruta de esta máquina no pinta nada en él.
#[test]
fn reservar_con_una_ruta_absoluta_del_ambito_anota_la_relativa() {
    let (carpeta, mut r) = repertorio_de_prueba();
    let absoluta = carpeta
        .path()
        .canonicalize()
        .unwrap()
        .join("src")
        .join("main.rs");

    let decision = r.atender(&solicitar(
        "reservar",
        serde_json::json!({"ruta": absoluta.to_string_lossy(), "motivo": "voy a tocarlo"}),
    ));

    assert!(matches!(decision, Decision::Concedida(_)), "{decision:?}");
    let estado = std::fs::read_to_string(carpeta.path().join(".gestor/canal/estado.md")).unwrap();
    let linea = estado
        .lines()
        .find(|l| l.contains("voy a tocarlo"))
        .unwrap();
    assert!(linea.contains(": src/main.rs — "), "{linea}");
    let raiz = crate::plataforma::sin_prefijo_extendido(&carpeta.path().canonicalize().unwrap());
    assert!(!estado.contains(&*raiz.to_string_lossy()), "{estado}");
}

/// `leer_fichero` lee por trozos y da exactamente lo mismo que la lectura con el fichero entero en
/// memoria, en una batería de contenidos (vacío, CRLF, multibyte, sin salto final, muchas líneas),
/// rangos, numeración y topes, incluidos los que cortan a mitad de un carácter.
#[test]
fn la_lectura_por_trozos_da_lo_mismo_que_la_lectura_entera() {
    use super::lectura::{leer_para_el_modelo, preparar_lectura, Numeracion};
    let muchas: String = (1..=120).map(|n| format!("línea {n} €\n")).collect();
    let contenidos = [
        "",
        "a",
        "uno\ndos\n",
        "uno\r\ndos",
        "€€€\n€\n\n€€",
        "\n\n\n",
        "ñandú\r\n\r\nfin",
        muchas.as_str(),
    ];
    let rangos = [
        None,
        Some(1),
        Some(2),
        Some(3),
        Some(9),
        Some(11),
        Some(200),
    ];
    let mut casos = 0;
    for contenido in contenidos {
        for desde in rangos {
            for hasta in rangos {
                for numeracion in [Numeracion::SinNumeros, Numeracion::ConNumeros] {
                    for tope in (0..=30).chain([100, 5000]) {
                        let esperado =
                            preparar_lectura("f.rs", contenido, tope, desde, hasta, numeracion);
                        let leido = leer_para_el_modelo(
                            contenido.as_bytes(),
                            "f.rs",
                            tope,
                            desde,
                            hasta,
                            numeracion,
                        )
                        .unwrap();
                        assert_eq!(
                            leido, esperado,
                            "{contenido:?} {desde:?} {hasta:?} {numeracion:?} {tope}"
                        );
                        casos += 1;
                    }
                }
            }
        }
    }
    assert_eq!(casos, 8 * 7 * 7 * 2 * 33);
}

/// No se guarda en memoria más que el tope del rango y un carácter, por grande que sea el
/// fichero, y lo que no es UTF-8 se rechaza como con la lectura entera.
#[test]
fn la_lectura_por_trozos_no_guarda_mas_que_el_tope() {
    use super::lectura::{leer_para_el_modelo, medir, Numeracion};
    let grande = "0123456789abcdef\n".repeat(200_000);
    let medida = medir(grande.as_bytes(), Some(10), None, 100).unwrap();
    assert!(medida.retenido.len() <= 104, "{}", medida.retenido.len());
    assert_eq!(medida.total_lineas, 200_000);
    assert_eq!(medida.bytes_del_rango, 17 * (200_000 - 9));

    let fallo = leer_para_el_modelo(
        &b"bien\n\xff\xfe"[..],
        "f.rs",
        100,
        None,
        None,
        Numeracion::SinNumeros,
    )
    .unwrap_err();
    assert_eq!(fallo.kind(), std::io::ErrorKind::InvalidData);
    // Llega al modelo: en español, no el «stream did not contain valid UTF-8» de la biblioteca.
    assert_eq!(fallo.to_string(), "el fichero no es texto en UTF-8");
    let cortado = leer_para_el_modelo(
        &"bien\n€".as_bytes()[..7],
        "f.rs",
        100,
        None,
        None,
        Numeracion::SinNumeros,
    )
    .unwrap_err();
    assert_eq!(cortado.kind(), std::io::ErrorKind::InvalidData);
}
