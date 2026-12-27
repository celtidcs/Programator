//! Pruebas de la pasada con el registro de encargos: qué es nuevo y qué no cuando cambia el
//! buzón, un corte a mitad y el paso desde la 1.1.0, cuando aún no había registro de encargos.

use super::pruebas::{carpeta_de_prueba, escribir_buzon, sembrar_registro_no_vacio};
use super::pruebas_motores::{cola, pasar, pasar_sin_unwrap, MotoresDeMentira};
use super::*;
use crate::arnes::espacio::{carpeta_de_los_encargos, ruta_del_registro};
use crate::arnes::registro_de_encargos::disco;
use crate::protocolo::{detectar, RegistroLectura};

/// Cuántos encargos atendió la pasada.
fn atendidos(desenlace: DesenlacePasada) -> usize {
    match desenlace {
        DesenlacePasada::Atendidos(resumen) => resumen.atendidos,
        DesenlacePasada::SinEncargos => 0,
        otro => panic!("se esperaba Atendidos o SinEncargos: {otro:?}"),
    }
}

/// Un canal con la primera pasada ya hecha y un buzón de Codex con `texto`.
fn canal_con(texto: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let (carpeta_temporal, carpeta) = carpeta_de_prueba();
    sembrar_registro_no_vacio(&carpeta);
    escribir_buzon(&carpeta, "codex.md", texto);
    (carpeta_temporal, carpeta)
}

const UNO: &str = "LATIDO: 2026-11-25 10:00:00\n- Nota previa.\n- Para Programator: uno\n";

#[test]
fn cambiar_lf_por_crlf_en_un_buzon_ya_atendido_no_reatiende_nada() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    escribir_buzon(&carpeta, "codex.md", &UNO.replace('\n', "\r\n"));

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Lo de alrededor no cuenta; el texto del encargo sí.
#[test]
fn editar_lo_anterior_no_reatiende_y_editar_el_encargo_lo_hace_nuevo() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    escribir_buzon(
        &carpeta,
        "codex.md",
        &UNO.replace("Nota previa", "Nota corregida a mano"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);

    escribir_buzon(
        &carpeta,
        "codex.md",
        &UNO.replace(": uno", ": uno, corregido"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
}

/// Uso real del 26/11: la segunda respuesta a un encargo retocado dice que lo es. La primera, no.
#[test]
fn la_respuesta_a_un_encargo_retocado_dice_que_es_la_segunda_atencion() {
    let encargo = "LATIDO: 2026-11-25 10:00:00\nPara Programator: FECHAS-1 módulo\n\
                   escribe una línea por requisito\n";
    let (_dir, carpeta) = canal_con(encargo);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    let primera = super::pruebas::buzon_propio(&carpeta);
    assert!(!primera.contains("Segunda atención"), "{primera}");

    escribir_buzon(
        &carpeta,
        "codex.md",
        &encargo.replace("una línea", "una frase"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    let segunda = super::pruebas::buzon_propio(&carpeta);
    assert_eq!(segunda.matches("Segunda atención").count(), 1, "{segunda}");
}

/// En la 1.1.0, lo añadido por encima del final ya leído se perdía.
#[test]
fn una_linea_para_programator_dentro_de_una_intervencion_ya_leida_se_atiende() {
    let antes = "LATIDO: 2026-11-25 10:00:00\n- Para Claude 1: revisa esto.\n\n\
                 LATIDO: 2026-11-25 11:00:00\n- Hecho lo mío.\n";
    let (_dir, carpeta) = canal_con(antes);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);

    let despues = antes.replace(
        "- Para Claude 1: revisa esto.\n",
        "- Para Claude 1: revisa esto.\n- Para Programator: y tú esto otro.\n",
    );
    escribir_buzon(&carpeta, "codex.md", &despues);

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

#[test]
fn dos_encargos_iguales_en_intervenciones_distintas_se_atienden_los_dos() {
    let texto = "LATIDO: 2026-11-25 10:00:00\n- Para Programator: pasa las pruebas\n\n\
                 LATIDO: 2026-11-25 12:00:00\n- Para Programator: pasa las pruebas\n";
    let (_dir, carpeta) = canal_con(texto);
    let mut motores = MotoresDeMentira::default();

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 2);
}

/// El corte se simula con una carpeta en el sitio de la ficha, que no deja guardarla.
#[test]
fn un_corte_al_guardar_una_ficha_no_pierde_ni_duplica_el_encargo() {
    let (_dir, carpeta) = canal_con(UNO);
    let id = detectar("Programator", "codex.md", UNO)[0].id();
    let estorbo = disco::ruta_de_la_ficha(&carpeta_de_los_encargos(&carpeta, "Programator"), &id);
    std::fs::create_dir_all(&estorbo).unwrap();
    std::fs::write(estorbo.join("dentro"), "x").unwrap();
    let mut motores = MotoresDeMentira::default();

    assert!(pasar_sin_unwrap(&carpeta, &mut motores).is_err());

    std::fs::remove_dir_all(&estorbo).unwrap();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
    assert!(cola(&carpeta).is_empty());
}

/// Un canal que viene de la 1.1.0: Programator ya respondió, y `lectura.json` dice que leyó el
/// buzón de Codex tal como está ahora. No hay carpeta de encargos.
fn canal_de_la_1_1(buzon: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let (carpeta_temporal, carpeta) = carpeta_de_prueba();
    escribir_buzon(&carpeta, "codex.md", buzon);
    escribir_buzon(
        &carpeta,
        "programator.md",
        "LATIDO: 2026-11-20 10:00:01\nHecho.\n",
    );
    let mut lectura = RegistroLectura::default();
    lectura.delta("codex.md", buzon);
    lectura
        .guardar(&ruta_del_registro(&carpeta, "Programator"))
        .unwrap();
    (carpeta_temporal, carpeta)
}

const ATENDIDO_POR_LA_1_1: &str = "LATIDO: 2026-11-20 10:00:00\n- Para Programator: uno\n\n\
                                   LATIDO: 2026-11-21 10:00:00\n- Para Programator: dos\n";

#[test]
fn un_canal_de_la_1_1_ya_atendido_no_vuelve_a_atender_nada() {
    let (_dir, carpeta) = canal_de_la_1_1(ATENDIDO_POR_LA_1_1);
    let mut motores = MotoresDeMentira::default();

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
    // Y cuando cambia el buzón, tampoco: lo antiguo quedó como visto.
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{ATENDIDO_POR_LA_1_1}\nLATIDO: 2026-11-25 09:00:00\n- Sin encargos.\n"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Lo escrito después del desplazamiento guardado sí se atiende.
#[test]
fn en_un_canal_de_la_1_1_lo_escrito_despues_de_lo_leido_se_atiende() {
    let (_dir, carpeta) = canal_de_la_1_1(ATENDIDO_POR_LA_1_1);
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{ATENDIDO_POR_LA_1_1}\nLATIDO: 2026-11-25 09:00:00\n- Para Programator: tres\n"),
    );
    let mut motores = MotoresDeMentira::default();

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Lo que ya tiene ficha, esté como esté, no es nuevo; un buzón sin cambios no se mira.
#[test]
fn es_nuevo_solo_lo_que_no_tiene_ficha_en_los_buzones_que_cambiaron() {
    use super::reparto::encargos_nuevos;
    use crate::arnes::registro_de_encargos::{EstadoDelEncargo, RegistroDeEncargos};
    use crate::protocolo::Delta;

    let texto = "LATIDO: 2026-11-25 10:00:00\n- Para Programator: uno\n\n\
                 LATIDO: 2026-11-25 11:00:00\n- Para Programator: dos\n";
    let buzones = vec![
        ("codex.md".to_string(), texto.to_string()),
        ("quieto.md".to_string(), texto.to_string()),
    ];
    let deltas = vec![
        ("codex.md".to_string(), Delta::Completo(texto.to_string())),
        ("quieto.md".to_string(), Delta::Nada),
    ];
    let mut registro = RegistroDeEncargos::default();
    let uno = detectar("Programator", "codex.md", texto).remove(0);
    registro.anotar(&uno, "f", EstadoDelEncargo::Atendido);

    let nuevos = encargos_nuevos("Programator", &buzones, &deltas, &registro);

    let textos: Vec<_> = nuevos
        .iter()
        .map(|e| (e.de.as_str(), e.texto.as_str()))
        .collect();
    assert_eq!(textos, [("codex.md", "- Para Programator: dos")]);
}

/// El agente pasa a su histórico un encargo ya atendido; su ficha sale del registro, y el
/// encargo no se atiende otra vez.
#[test]
fn lo_que_el_agente_poda_de_su_buzon_sale_del_registro() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    let carpeta_encargos = carpeta_de_los_encargos(&carpeta, "Programator");
    assert_eq!(disco::leer(&carpeta_encargos).unwrap().fichas.len(), 1);

    escribir_buzon(
        &carpeta,
        "codex.md",
        "LATIDO: 2026-11-25 12:00:00\n- Lo anterior, al histórico.\n",
    );

    // Con plazo 0, la primera pasada que no lo ve solo lo marca; la siguiente lo olvida.
    assert_eq!(atendidos(pasar_olvidando_en(&carpeta, &mut motores, 0)), 0);
    assert_eq!(disco::leer(&carpeta_encargos).unwrap().fichas.len(), 1);
    assert_eq!(atendidos(pasar_olvidando_en(&carpeta, &mut motores, 0)), 0);
    assert!(disco::leer(&carpeta_encargos).unwrap().fichas.is_empty());
}

/// Una pasada con `[ciclo] olvidar_lo_cerrado_tras_minutos = minutos`.
fn pasar_olvidando_en(
    carpeta: &std::path::Path,
    motores: &mut MotoresDeMentira,
    minutos: u64,
) -> DesenlacePasada {
    pasar_ajustando(carpeta, motores, |ajustes| {
        ajustes.olvidar_lo_cerrado_tras_minutos = minutos;
    })
}

/// Una pasada con los ajustes de las pruebas, cambiados por `cambiar`.
fn pasar_ajustando(
    carpeta: &std::path::Path,
    motores: &mut MotoresDeMentira,
    cambiar: impl FnOnce(&mut Ajustes),
) -> DesenlacePasada {
    let limites = Limites::default();
    let verificacion = Verificacion::default();
    let mut ajustes = Ajustes::con_limites(&limites, &verificacion, &crate::terminal::TerminalReal);
    cambiar(&mut ajustes);
    ejecutar_pasada_con_motores(
        carpeta,
        "Programator",
        &ajustes,
        motores,
        &mut super::revisor::SinRevision,
    )
    .unwrap()
}

// Con el plazo de fábrica, un buzón leído vacío, ausente o cortado una pasada no hace olvidar
// lo ya atendido.

/// Un buzón leído vacío un momento (el agente lo reescribe a medias o se sincroniza) y después
/// entero otra vez: lo ya atendido no se vuelve a atender.
#[test]
fn c1_adv_un_buzon_vacio_un_momento_no_reatiende_lo_ya_atendido() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    escribir_buzon(&carpeta, "codex.md", "");
    let _ = pasar_sin_unwrap(&carpeta, &mut motores);
    escribir_buzon(&carpeta, "codex.md", UNO);

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Un buzón que desaparece un momento del canal y vuelve igual.
#[test]
fn c1_adv_un_buzon_que_falta_un_momento_no_reatiende_lo_ya_atendido() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    std::fs::remove_file(carpeta.join(".gestor/canal/codex.md")).unwrap();
    let _ = pasar_sin_unwrap(&carpeta, &mut motores);
    escribir_buzon(&carpeta, "codex.md", UNO);

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Un buzón leído a medias (cortado dentro de la línea del encargo) y después entero.
#[test]
fn c1_adv_un_buzon_cortado_a_media_linea_no_reatiende_lo_ya_atendido() {
    let (_dir, carpeta) = canal_con(UNO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    escribir_buzon(&carpeta, "codex.md", &UNO[..UNO.len() - 4]);
    let _ = pasar_sin_unwrap(&carpeta, &mut motores);
    escribir_buzon(&carpeta, "codex.md", UNO);

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Pone la fecha de modificación de un buzón `atras` en el pasado.
fn envejecer_buzon(carpeta: &std::path::Path, nombre: &str, atras: std::time::Duration) {
    let fichero = std::fs::OpenOptions::new()
        .write(true)
        .open(carpeta.join(".gestor/canal").join(nombre))
        .unwrap();
    fichero
        .set_modified(std::time::SystemTime::now() - atras)
        .unwrap();
}

/// El plazo para dar un buzón por quieto en estas pruebas: mucho más de lo que tarda una pasada,
/// aunque la máquina vaya lenta, y menos que los 60 s que se envejece el buzón quieto. Con 1,5 s,
/// una pasada lenta en la máquina de Windows de pruebas ya veía quieto el buzón recién escrito.
const QUIETO_TRAS: std::time::Duration = std::time::Duration::from_secs(30);

/// Un buzón leído a medio escribir (cortado dentro de la línea del encargo) no da un encargo
/// cortado: la pasada espera, y cuando el buzón lleva quieto el plazo se atiende uno, el entero.
#[test]
fn un_buzon_a_medio_escribir_espera_y_se_atiende_entero() {
    const ENTERO: &str =
        "LATIDO: 2026-11-25 10:00:00\n- Para Programator: haz la lista entera de pendientes\n";
    let corte = ENTERO.find("lista").unwrap();
    let (_dir, carpeta) = canal_con(&ENTERO[..corte]);
    let mut motores = MotoresDeMentira::default();
    let estable = |ajustes: &mut Ajustes| {
        ajustes.buzon_estable_tras = QUIETO_TRAS;
    };

    assert!(matches!(
        pasar_ajustando(&carpeta, &mut motores, estable),
        DesenlacePasada::BuzonAMedias
    ));
    let carpeta_encargos = carpeta_de_los_encargos(&carpeta, "Programator");
    assert!(disco::leer(&carpeta_encargos).unwrap().fichas.is_empty());

    escribir_buzon(&carpeta, "codex.md", ENTERO);
    envejecer_buzon(&carpeta, "codex.md", std::time::Duration::from_secs(60));

    assert_eq!(
        atendidos(pasar_ajustando(&carpeta, &mut motores, estable)),
        1
    );
    let fichas = disco::leer(&carpeta_encargos).unwrap().fichas;
    assert_eq!(fichas.len(), 1);
    assert!(fichas[0].texto.contains("entera"), "{:?}", fichas[0].texto);
}

/// Solo espera el buzón a medio escribir: el de otro agente, quieto, se atiende en la misma
/// pasada, y el resumen dice que queda uno para la vuelta siguiente: un agente que escribe sin
/// parar no puede dejar a los demás sin atender.
#[test]
fn un_buzon_a_medias_no_frena_a_los_demas() {
    const CODEX: &str = "LATIDO: 2026-11-25 10:00:00\n- Para Programator: lo de Codex entero\n";
    const GEMINI: &str = "LATIDO: 2026-11-25 10:00:00\n- Para Programator: lo de Gemini\n";
    let corte = CODEX.find("entero").unwrap();
    let (_dir, carpeta) = canal_con(&CODEX[..corte]);
    escribir_buzon(&carpeta, "gemini.md", GEMINI);
    envejecer_buzon(&carpeta, "gemini.md", std::time::Duration::from_secs(60));
    let mut motores = MotoresDeMentira::default();
    let estable = |ajustes: &mut Ajustes| {
        ajustes.buzon_estable_tras = QUIETO_TRAS;
    };

    match pasar_ajustando(&carpeta, &mut motores, estable) {
        DesenlacePasada::Atendidos(resumen) => {
            assert_eq!(resumen.atendidos, 1);
            assert_eq!(resumen.buzones_a_medias, 1);
        }
        otro => panic!("se esperaba Atendidos: {otro:?}"),
    }

    escribir_buzon(&carpeta, "codex.md", CODEX);
    envejecer_buzon(&carpeta, "codex.md", std::time::Duration::from_secs(60));
    assert_eq!(
        atendidos(pasar_ajustando(&carpeta, &mut motores, estable)),
        1
    );
    let carpeta_encargos = carpeta_de_los_encargos(&carpeta, "Programator");
    let mut textos: Vec<String> = disco::leer(&carpeta_encargos)
        .unwrap()
        .fichas
        .into_iter()
        .map(|ficha| ficha.texto)
        .collect();
    textos.sort();
    assert_eq!(textos.len(), 2, "{textos:?}");
    assert!(textos[0].contains("Codex entero"), "{textos:?}");
    assert!(textos[1].contains("Gemini"), "{textos:?}");
}

/// Un `preparar:` lo atiende el arnés, sin el modelo. La propuesta se copia con el
/// proyecto, la respuesta lo cuenta en el canal y el proyecto queda como estaba.
#[test]
fn un_preparar_lo_atiende_el_arnes_en_una_copia() {
    use crate::arnes::entregas::{
        huella, EntradaDeEntrega, EstadoDeLaPropuesta, RegistroDeEntregas, VeredictoDeLaEntrega,
        LO_DIO_PROGRAMATOR,
    };
    let (_dir, carpeta) = canal_con("");
    let candidatos = carpeta.join(".gestor/candidatos/programator");
    std::fs::create_dir_all(&candidatos).unwrap();
    std::fs::write(candidatos.join("x-002.py"), "print(2)\n").unwrap();
    std::fs::write(carpeta.join("x.py"), "print(1)\n").unwrap();
    let registro = RegistroDeEntregas {
        entregas: vec![EntradaDeEntrega {
            propuesta: "x-002.py".to_string(),
            encargo: "id".to_string(),
            nombre_del_encargo: "n".to_string(),
            de: "codex.md".to_string(),
            modelo: None,
            fecha: "2026-11-25 10:00".to_string(),
            veredicto: VeredictoDeLaEntrega::Pasa,
            huella: huella("print(2)\n"),
            estado: EstadoDeLaPropuesta::Propuesta,
            estado_lo_dio: LO_DIO_PROGRAMATOR.to_string(),
            destino: None,
            motivo: None,
            archivada: None,
            ya_en_el_proyecto: Vec::new(),
        }],
        ..RegistroDeEntregas::default()
    };
    crate::arnes::entregas::disco::guardar(
        &crate::arnes::espacio::ruta_de_las_entregas(&carpeta, "Programator"),
        &registro,
    )
    .unwrap();
    escribir_buzon(
        &carpeta,
        "codex.md",
        "LATIDO: 2026-11-25 10:00:00\n- Para Programator: preparar: `x-002.py` en `x.py`\n",
    );
    let mut motores = MotoresDeMentira::default();

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    let buzon = std::fs::read_to_string(carpeta.join(".gestor/canal/programator.md")).unwrap();
    assert!(buzon.contains("Preparada «x-002.py» en «x.py»"), "{buzon}");
    assert!(buzon.contains("- print(1)"), "{buzon}");
    assert!(buzon.contains("+ print(2)"), "{buzon}");
    assert_eq!(
        std::fs::read_to_string(carpeta.join("x.py")).unwrap(),
        "print(1)\n"
    );
    assert!(motores.cargas.is_empty(), "el modelo no interviene");
}

/// Cada pasada borra las copias que sobran, aunque no haya encargos. Desde la 1.7.0 sobra una
/// copia con su marca caducada; una carpeta sin marca no es de
/// Programator y se deja. Antes esta prueba esperaba que se borrara la que no tenía marca.
#[test]
fn cada_pasada_borra_las_copias_que_sobran() {
    use crate::arnes::preparacion::caducidad::{marcar, Marca};
    let (_dir, carpeta) = canal_con("");
    let copias = carpeta.join(".gestor/programator/preparacion");
    std::fs::create_dir_all(copias.join("caducada/proyecto")).unwrap();
    marcar(
        &copias.join("caducada"),
        &Marca {
            propuesta: "x.rs".into(),
            creada: "2000-01-01 00:00:00".into(),
        },
    )
    .unwrap();
    std::fs::create_dir_all(copias.join("sin-marca/proyecto")).unwrap();
    let mut motores = MotoresDeMentira::default();

    let _ = pasar_sin_unwrap(&carpeta, &mut motores).unwrap();

    assert!(!copias.join("caducada").exists());
    assert!(copias.join("sin-marca/proyecto").is_dir());
}

/// Un buzón que acaba en un encargo de encabezado, sin línea en blanco detrás.
const BUZON_CON_UN_ENCARGO_DE_ENCABEZADO: &str = "# Bandeja de Claude 2\n\n\
     LATIDO: 2026-12-06 10:00:00\n\n\
     ## Para Programator: N1 faro\n\n\
     Clase: funcion-acotada\n\
     Mira el principio de LEEME.txt y cuenta de qué habla, sin copiarlo. La contraseña del \
     ejercicio es CLAVEUNO.\n\
     No escribas ninguna propuesta.\n";

/// Lo que se añadió debajo de ese buzón, sin el relleno: otro encargo de encabezado.
const LO_ANADIDO_DEBAJO_DEL_ENCABEZADO: &str = "\nLATIDO: 2026-12-06 10:05:00\n\n\
     ## Para Programator: N2 puente\n\n\
     Clase: funcion-acotada\n\
     Di qué color domina en la descripción de abajo. Contraseña CLAVEDOS.\n\
     El puente es rojo, el río es gris y las barandillas también son rojas.\n";

/// Una intervención nueva escrita debajo de un encargo de
/// encabezado ya atendido no lo vuelve a atender. Solo se atiende el nuevo, y ninguna respuesta
/// habla de «Segunda atención».
#[test]
fn una_intervencion_nueva_debajo_de_un_encargo_de_encabezado_no_lo_reatiende() {
    let (_dir, carpeta) = canal_con(BUZON_CON_UN_ENCARGO_DE_ENCABEZADO);
    let mut motores = MotoresDeMentira::default();
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);

    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{BUZON_CON_UN_ENCARGO_DE_ENCABEZADO}{LO_ANADIDO_DEBAJO_DEL_ENCABEZADO}"),
    );

    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    let buzon = super::pruebas::buzon_propio(&carpeta);
    assert!(!buzon.contains("Segunda atención"), "{buzon}");
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0);
}

/// Un encargo de encabezado que una versión anterior a la 1.5.0 anotó con el corte de entonces, con
/// el latido siguiente pegado, no es nuevo para la 1.5.0 aunque ahora se corte antes: su ficha
/// pasa al identificador nuevo. Uno que sí cambió de texto es nuevo y su ficha no se toca.
#[test]
fn un_encargo_de_encabezado_anotado_con_el_corte_anterior_no_es_nuevo() {
    use super::reparto::{encargos_nuevos, migrar_lo_del_corte_anterior};
    use crate::arnes::registro_de_encargos::{EstadoDelEncargo, RegistroDeEncargos};
    use crate::protocolo::Delta;

    let texto = format!("{BUZON_CON_UN_ENCARGO_DE_ENCABEZADO}{LO_ANADIDO_DEBAJO_DEL_ENCABEZADO}");
    let buzones = vec![("codex.md".to_string(), texto.clone())];
    let deltas = vec![("codex.md".to_string(), Delta::Completo(texto.clone()))];
    let u1 = detectar("Programator", "codex.md", &texto).remove(0);
    let con_el_corte_anterior = crate::protocolo::Encargo {
        texto: format!("{}\n\nLATIDO: 2026-12-06 10:05:00", u1.texto),
        ..u1.clone()
    };
    let mut registro = RegistroDeEncargos::default();
    registro.anotar(&con_el_corte_anterior, "f", EstadoDelEncargo::Atendido);

    let anteriores = migrar_lo_del_corte_anterior("Programator", &buzones, &deltas, &mut registro);
    assert_eq!(anteriores, [con_el_corte_anterior.id()]);
    let migrada = &registro.fichas()[0];
    assert_eq!(registro.fichas().len(), 1);
    assert_eq!(
        (migrada.id.clone(), migrada.texto.as_str()),
        (u1.id(), u1.texto.as_str())
    );
    assert_eq!(
        (migrada.estado, migrada.llego_el.as_str()),
        (EstadoDelEncargo::Atendido, "f")
    );
    let nuevos = encargos_nuevos("Programator", &buzones, &deltas, &registro);
    let primeras: Vec<_> = nuevos
        .iter()
        .map(|e| e.texto.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(primeras, ["N2 puente"]);

    let retocado = crate::protocolo::Encargo {
        texto: format!("{}\nY otra cosa.\n\nLATIDO: 2026-12-06 10:05:00", u1.texto),
        ..u1
    };
    let mut registro = RegistroDeEncargos::default();
    registro.anotar(&retocado, "f", EstadoDelEncargo::Atendido);
    let anteriores = migrar_lo_del_corte_anterior("Programator", &buzones, &deltas, &mut registro);
    assert!(anteriores.is_empty());
    assert_eq!(registro.fichas()[0].id, retocado.id());
    let nuevos = encargos_nuevos("Programator", &buzones, &deltas, &registro);
    assert_eq!(nuevos.len(), 2, "{nuevos:?}");
}

/// Un buzón tal como quedó en la 1.4: un encargo de encabezado y, debajo, otra intervención.
const BUZON_DEL_CORTE_ANTERIOR: &str = "LATIDO: 2026-12-04 10:00:00\n\n\
     ## Para Programator: A uno\n\n\
     Haz esto.\n\n\
     LATIDO: 2026-12-04 11:00:00\n\n\
     Otra cosa.\n";

/// Lo que la 1.4 pegaba al encargo de [`BUZON_DEL_CORTE_ANTERIOR`].
const COLA_DEL_CORTE_ANTERIOR: &str = "\n\nLATIDO: 2026-12-04 11:00:00\n\nOtra cosa.";

/// Deja en el disco, como única ficha y atendida, la de `encargo` con el texto `texto_anterior`:
/// la que le daba el corte anterior a la 1.5.0. Devuelve su identificador.
fn sembrar_la_ficha_del_corte_anterior(
    carpeta: &std::path::Path,
    encargo: &crate::protocolo::Encargo,
    texto_anterior: String,
) -> String {
    use crate::arnes::registro_de_encargos::{EstadoDelEncargo, RegistroDeEncargos};
    let anterior = crate::protocolo::Encargo {
        texto: texto_anterior,
        ..encargo.clone()
    };
    let mut registro = RegistroDeEncargos::default();
    registro.anotar(&anterior, "2026-12-04 10:05:00", EstadoDelEncargo::Atendido);
    disco::guardar_las_cambiadas(
        &carpeta_de_los_encargos(carpeta, "Programator"),
        &mut registro,
    )
    .unwrap();
    anterior.id()
}

/// La ficha del corte anterior pasa al identificador nuevo, así
/// que la poda la ve en el buzón y no la olvida aunque el plazo sea cero; en el disco queda solo
/// la ficha con el identificador nuevo, en el estado que tenía.
#[test]
fn la_ficha_del_corte_anterior_pasa_al_identificador_nuevo_y_sobrevive_a_la_poda() {
    use crate::arnes::registro_de_encargos::EstadoDelEncargo;
    let (_dir, carpeta) = canal_con(BUZON_DEL_CORTE_ANTERIOR);
    let actual = detectar("Programator", "codex.md", BUZON_DEL_CORTE_ANTERIOR).remove(0);
    let anterior = sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &actual,
        format!("{}{COLA_DEL_CORTE_ANTERIOR}", actual.texto),
    );
    assert_ne!(anterior, actual.id());
    let mut motores = MotoresDeMentira::default();
    let mut buzon = BUZON_DEL_CORTE_ANTERIOR.to_string();
    let mut por_pasada = Vec::new();
    for vuelta in 0..3 {
        buzon.push_str(&format!(
            "\nLATIDO: 2026-12-06 12:0{vuelta}:00\n\nNota {vuelta}.\n"
        ));
        escribir_buzon(&carpeta, "codex.md", &buzon);
        por_pasada.push(atendidos(pasar_olvidando_en(&carpeta, &mut motores, 0)));
    }
    assert_eq!(por_pasada, [0, 0, 0]);
    let fichas = disco::leer(&carpeta_de_los_encargos(&carpeta, "Programator"))
        .unwrap()
        .fichas;
    let quedan: Vec<_> = fichas
        .iter()
        .map(|ficha| (ficha.id.clone(), ficha.texto.clone(), ficha.estado))
        .collect();
    assert_eq!(
        quedan,
        [(
            actual.id(),
            actual.texto.clone(),
            EstadoDelEncargo::Atendido
        )]
    );
}

/// Una línea `Para Programator` escrita tras un latido debajo de un encargo de encabezado era,
/// antes de la 1.5.0, parte del texto de ese encargo; ahora sale aparte, no tiene ficha y se
/// atiende una vez. Atenderla de más es preferible a darla por vista: si en realidad ya iba dentro
/// del encargo de encima, se responde dos veces a lo mismo, pero si era nueva y se diera por vista,
/// se perdería sin que nadie se enterase. La ficha migrada sigue atendida.
#[test]
fn un_encargo_que_iba_dentro_del_corte_anterior_se_atiende_una_vez() {
    use crate::arnes::registro_de_encargos::EstadoDelEncargo;
    let buzon = "LATIDO: 2026-12-04 10:00:00\n\n## Para Programator: A uno\n\nHaz esto.\n\n\
                 LATIDO: 2026-12-04 11:00:00\n\nPara Programator: B haz aquello.\n";
    let (_dir, carpeta) = canal_con(buzon);
    let encargos = detectar("Programator", "codex.md", buzon);
    assert_eq!(encargos.len(), 2, "{encargos:?}");
    sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &encargos[0],
        format!(
            "{}\n\nLATIDO: 2026-12-04 11:00:00\n\nPara Programator: B haz aquello.",
            encargos[0].texto
        ),
    );
    let mut motores = MotoresDeMentira::default();
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{buzon}\nLATIDO: 2026-12-06 12:00:00\n\nNota.\n"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    let fichas = disco::leer(&carpeta_de_los_encargos(&carpeta, "Programator"))
        .unwrap()
        .fichas;
    let estado_de = |encargo: &crate::protocolo::Encargo| {
        fichas
            .iter()
            .find(|ficha| ficha.id == encargo.id())
            .map(|ficha| ficha.estado)
    };
    assert_eq!(estado_de(&encargos[0]), Some(EstadoDelEncargo::Atendido));
    assert_eq!(estado_de(&encargos[1]), Some(EstadoDelEncargo::Atendido));
    assert_eq!(fichas.len(), 2);
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{buzon}\nLATIDO: 2026-12-06 12:00:00\n\nNota.\n\nLATIDO: 2026-12-06 12:01:00\n"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 0, "solo una vez");
}

/// Un encargo nuevo cuyo texto («sí») cabe a media palabra
/// en lo que el corte anterior pegaba a otro («Así quedó todo.») se atiende.
#[test]
fn un_encargo_nuevo_que_cabe_en_la_cola_del_corte_anterior_se_atiende() {
    let viejo = "LATIDO: 2026-12-04 10:00:00\n\n## Para Programator: A uno\n\nHaz esto.\n\n\
                 LATIDO: 2026-12-04 11:00:00\n\nAsí quedó todo.\n";
    let (_dir, carpeta) = canal_con(viejo);
    let actual = detectar("Programator", "codex.md", viejo).remove(0);
    sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &actual,
        format!(
            "{}\n\nLATIDO: 2026-12-04 11:00:00\n\nAsí quedó todo.",
            actual.texto
        ),
    );
    let mut motores = MotoresDeMentira::default();
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{viejo}\n## Para Programator: sí\n"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
}

/// El mismo texto de lo que iba dentro de la ficha antigua,
/// pedido otra vez en una intervención nueva en la pasada de la migración, se atiende; y también
/// el de la intervención antigua, que ya no va dentro de ningún encargo.
#[test]
fn el_mismo_texto_pedido_en_una_intervencion_nueva_se_atiende() {
    let buzon = "LATIDO: 2026-12-04 10:00:00\n\n## Para Programator: A uno\n\nHaz esto.\n\n\
                 LATIDO: 2026-12-04 11:00:00\n\nPara Programator: B haz aquello.\n";
    let (_dir, carpeta) = canal_con(buzon);
    let a = detectar("Programator", "codex.md", buzon).remove(0);
    sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &a,
        format!(
            "{}\n\nLATIDO: 2026-12-04 11:00:00\n\nPara Programator: B haz aquello.",
            a.texto
        ),
    );
    let mut motores = MotoresDeMentira::default();
    escribir_buzon(
        &carpeta,
        "codex.md",
        &format!("{buzon}\nLATIDO: 2026-12-06 12:00:00\n\nPara Programator: B haz aquello.\n"),
    );
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 2);
}

/// Lo que no iba dentro de lo que el corte anterior pegaba sí es nuevo: un encargo de otra
/// intervención posterior, aunque la ficha se migre en la misma pasada.
#[test]
fn un_encargo_fuera_del_corte_anterior_se_atiende_aunque_se_migre_la_ficha() {
    let (_dir, carpeta) = canal_con(BUZON_DEL_CORTE_ANTERIOR);
    let actual = detectar("Programator", "codex.md", BUZON_DEL_CORTE_ANTERIOR).remove(0);
    sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &actual,
        format!("{}{COLA_DEL_CORTE_ANTERIOR}", actual.texto),
    );
    let mut motores = MotoresDeMentira::default();
    let buzon = format!(
        "{BUZON_DEL_CORTE_ANTERIOR}\nLATIDO: 2026-12-06 12:00:00\n\nPara Programator: C otra.\n"
    );
    escribir_buzon(&carpeta, "codex.md", &buzon);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
}

/// Un encargo de encabezado cuyo texto sí cambió antes del corte, o el mismo texto en otra
/// intervención, es nuevo aunque haya ficha del corte anterior.
#[test]
fn lo_que_cambio_respecto_al_corte_anterior_se_atiende() {
    let (_dir, carpeta) = canal_con(BUZON_DEL_CORTE_ANTERIOR);
    let actual = detectar("Programator", "codex.md", BUZON_DEL_CORTE_ANTERIOR).remove(0);
    sembrar_la_ficha_del_corte_anterior(
        &carpeta,
        &actual,
        format!("{}{COLA_DEL_CORTE_ANTERIOR}", actual.texto),
    );
    let mut motores = MotoresDeMentira::default();
    let cambiado = BUZON_DEL_CORTE_ANTERIOR.replace("Haz esto.", "Haz esto y aquello.");
    escribir_buzon(&carpeta, "codex.md", &cambiado);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
    let otro_latido = BUZON_DEL_CORTE_ANTERIOR.replace("10:00:00", "10:30:00");
    escribir_buzon(&carpeta, "codex.md", &otro_latido);
    assert_eq!(atendidos(pasar(&carpeta, &mut motores)), 1);
}
