//! Un modelo partido en varios ficheros se lee como el mismo modelo entero, y un juego que el motor
//! no cargaría se rechaza nombrando el fichero que falla.

use super::tensores::pruebas_apoyo::*;
use super::tensores::LIMITE_NUMERO_TENSORES;
use super::*;
use crate::config::{CapasEnCpu, MotorConfig};
use crate::motor::encaje::{
    cabida_en_el_equipo, encaje_en_tarjeta, ram_calculada, resolver, vram_calculada, EnCpu, Encaje,
};
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::topes::{ExpertosQueNoCaben, PorQueNoCaben, RamParaElModelo};
use crate::unidades::BYTES_POR_MIB;
use std::path::PathBuf;

/// Código de tipo de ggml de los pesos en F32, de cuatro bytes.
const F32: u32 = 0;
const CAPAS_DEL_MODELO: u32 = 4;

fn tensor(nombre: &str, bytes: u64) -> TensorPrueba {
    TensorPrueba {
        nombre: nombre.to_string(),
        dimensiones: vec![bytes / 4],
        tipo: F32,
    }
}

fn pares_del_modelo() -> Vec<(&'static str, ValorPrueba)> {
    vec![
        ("general.architecture", ValorPrueba::Cadena("llama".into())),
        ("general.name", ValorPrueba::Cadena("De prueba".into())),
        ("llama.block_count", ValorPrueba::U32(CAPAS_DEL_MODELO)),
        ("llama.embedding_length", ValorPrueba::U32(512)),
        ("llama.attention.head_count", ValorPrueba::U32(8)),
        ("llama.attention.head_count_kv", ValorPrueba::U32(2)),
        ("llama.context_length", ValorPrueba::U32(32_768)),
    ]
}

/// Once tensores: la entrada, cuatro capas con su atención y sus expertos, y la salida.
fn tensores_del_modelo() -> Vec<TensorPrueba> {
    let mut tensores = vec![tensor("token_embd.weight", 256 * 1024)];
    for capa in 0..CAPAS_DEL_MODELO {
        let nombre = |cola: &str| format!("blk.{capa}.{cola}.weight");
        tensores.push(tensor(&nombre("attn_q"), 64 * 1024));
        tensores.push(tensor(&nombre("ffn_up_exps"), BYTES_POR_MIB));
    }
    tensores.push(tensor("output_norm.weight", 2_048));
    tensores.push(tensor("output.weight", 128 * 1024));
    tensores
}

fn modelo_partido(reparto: &[usize]) -> Vec<ParteDePrueba> {
    partir(&pares_del_modelo(), &tensores_del_modelo(), reparto)
}

fn modelo_entero() -> (tempfile::TempDir, PathBuf) {
    escribir_temporal(&fichero_con_tensores(
        &pares_del_modelo(),
        &tensores_del_modelo(),
        32,
    ))
}

/// Los repartos con que se compara: en dos y en tres partes, con las capas a caballo entre ellas,
/// la primera sin tensores y `output.weight` solo en la última.
const REPARTOS: [&[usize]; 4] = [&[6, 5], &[4, 4, 3], &[0, 6, 5], &[0, 10, 1]];

/// Poco contexto y sin margen: manda el peso, y el modelo entero cabe en unos pocos MiB.
fn config_del_motor() -> MotorConfig {
    let config: crate::config::Config = toml::from_str(
        "[motor]\nmodelo = \"m.gguf\"\ncapas_gpu = \"auto\"\ncontexto = 512\nmargen_vram_mib = 0\n",
    )
    .unwrap();
    config.motor
}

fn gpu(vram: u64) -> Gpu {
    Gpu {
        nombre: "inventada".to_string(),
        vram_total: vram,
        vram_libre: vram,
    }
}

/// Con el tope de RAM del usuario y sin él, en un equipo con poca RAM, con mucha y con la RAM sin
/// medir.
fn casos_de_ram(config: &MotorConfig) -> Vec<RamParaElModelo> {
    let mut casos = Vec::new();
    for ram_maxima_mib in [None, Some(1), Some(1024)] {
        let config = MotorConfig {
            ram_maxima_mib,
            reserva_ram_mib: 0,
            ..config.clone()
        };
        for total in [None, Some(BYTES_POR_MIB), Some(1024 * BYTES_POR_MIB)] {
            let ram = total.map(|total| Ram {
                total,
                disponible: total,
            });
            casos.push(RamParaElModelo::nueva(&config, ram));
        }
    }
    casos
}

/// El fichero y la causa del rechazo de un juego.
fn rechazo(partes: &[ParteDePrueba]) -> (String, String) {
    let (_dir, primera) = escribir_partes(partes);
    fichero_y_causa(leer_modelo(&primera).unwrap_err())
}

fn fichero_y_causa(fallo: Error) -> (String, String) {
    match fallo {
        Error::GgufInvalido { ruta, causa, .. } => (
            ruta.file_name().unwrap().to_string_lossy().into_owned(),
            causa,
        ),
        otro => panic!("no es un GGUF inválido: {otro}"),
    }
}

#[test]
fn un_modelo_partido_da_el_mismo_informe_que_entero() {
    let (_dir, entero) = modelo_entero();
    let entero = leer_modelo(&entero).unwrap();
    assert_eq!(entero.pesos.tensores.len(), 11);
    for reparto in REPARTOS {
        let (_dir, primera) = escribir_partes(&modelo_partido(reparto));

        let partido = leer_modelo(&primera).unwrap();

        assert_eq!(partido.metadatos, entero.metadatos, "{reparto:?}");
        assert_eq!(partido.pesos.tensores, entero.pesos.tensores, "{reparto:?}");
        assert_eq!(partido.pesos.por_capa, entero.pesos.por_capa, "{reparto:?}");
        assert_eq!(
            partido.pesos.fuera_de_capa, entero.pesos.fuera_de_capa,
            "{reparto:?}"
        );
        assert_eq!(
            partido.pesos.bytes_de_la_salida(),
            entero.pesos.bytes_de_la_salida(),
            "{reparto:?}"
        );
    }
}

/// Lo que ocupan las cabeceras y los datos de todas las partes es lo que ocupan sus ficheros.
#[test]
fn el_comienzo_y_el_final_de_los_datos_suman_lo_de_todas_las_partes() {
    let (dir, primera) = escribir_partes(&modelo_partido(&[4, 4, 3]));
    let en_disco: u64 = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|fichero| fichero.unwrap().metadata().unwrap().len())
        .sum();
    let pesos = leer_modelo(&primera).unwrap().pesos;
    assert_eq!(pesos.inicio_datos + pesos.fin_datos, en_disco);
}

#[test]
fn un_modelo_partido_encaja_igual_que_entero() {
    let (_dir, entero) = modelo_entero();
    let mut config = config_del_motor();
    let mut vistos = Vec::new();
    let mut no_caben = Vec::new();
    for reparto in REPARTOS {
        let (_dir, partido) = escribir_partes(&modelo_partido(reparto));
        // Con `None`, el "auto" de fábrica.
        for expertos in [
            Some(CapasEnCpu::Fijas(0)),
            Some(CapasEnCpu::Fijas(2)),
            Some(CapasEnCpu::Auto),
            None,
        ] {
            config.reparto.expertos_en_cpu = expertos;
            // De donde no cabe nada a donde cabe entero.
            for cuartos in 0..32 {
                let gpu = gpu(cuartos * BYTES_POR_MIB / 4);
                let caso = format!("{reparto:?}, {expertos:?}, {cuartos} cuartos de MiB");
                let encaje = encaje_en_tarjeta(&config, &partido, &gpu);
                assert_eq!(encaje, encaje_en_tarjeta(&config, &entero, &gpu), "{caso}");
                vistos.push(encaje);
                for ram in casos_de_ram(&config) {
                    assert_eq!(
                        resolver(&config, &partido, Some(&gpu), None, ram),
                        resolver(&config, &entero, Some(&gpu), None, ram),
                        "{caso}, {ram:?}"
                    );
                    let cabida = cabida_en_el_equipo(&config, &partido, &gpu, ram);
                    assert_eq!(
                        cabida,
                        cabida_en_el_equipo(&config, &entero, &gpu, ram),
                        "{caso}, {ram:?}"
                    );
                    no_caben.push(cabida.expertos_que_no_caben);
                }
            }
        }
        for capas in 0..=CAPAS_DEL_MODELO + 1 {
            for expertos in 0..=CAPAS_DEL_MODELO {
                let en_cpu = EnCpu { expertos, ffn: 0 };
                let vram = vram_calculada(&config, &partido, capas, en_cpu);
                assert!(vram.is_some());
                assert_eq!(vram, vram_calculada(&config, &entero, capas, en_cpu));
                let ram = ram_calculada(&config, &partido, capas, en_cpu);
                assert!(ram.is_some());
                assert_eq!(ram, ram_calculada(&config, &entero, capas, en_cpu));
            }
        }
    }
    assert!(vistos.contains(&Encaje::NadaEnGpu));
    assert!(vistos.iter().any(|e| matches!(e, Encaje::Parcial { .. })));
    assert!(vistos.iter().any(|e| matches!(e, Encaje::Completo { .. })));
    // Y de las dos decisiones sobre los expertos: a la RAM, o no, y por qué motivo.
    let por_que = |es: fn(&PorQueNoCaben) -> bool| {
        no_caben.iter().flatten().any(|decision| match decision {
            ExpertosQueNoCaben::NoSeMueven(causa) => es(causa),
            ExpertosQueNoCaben::SeMueven(_) => false,
        })
    };
    assert!(no_caben.contains(&None));
    assert!(no_caben
        .iter()
        .any(|d| matches!(d, Some(ExpertosQueNoCaben::SeMueven(_)))));
    assert!(por_que(|e| matches!(e, PorQueNoCaben::RamSinMedir { .. })));
    assert!(por_que(|e| matches!(e, PorQueNoCaben::PasanDelTope { .. })));
    assert!(por_que(|e| matches!(e, PorQueNoCaben::PasanDeLaRam { .. })));
}

/// El motor toma los metadatos de la primera parte y no mira los de las demás.
#[test]
fn los_metadatos_de_las_demas_partes_no_cuentan() {
    let mut partes = modelo_partido(&[6, 5]);
    partes[1].poner("llama.block_count", Some(ValorPrueba::U32(1)));
    partes[1].poner("llama.embedding_length", Some(ValorPrueba::U32(1)));
    let (_dir, primera) = escribir_partes(&partes);
    let (_otro, entero) = modelo_entero();
    assert_eq!(
        leer_modelo(&primera).unwrap().metadatos,
        leer_modelo(&entero).unwrap().metadatos
    );
}

/// `general.alignment` va solo en la primera parte, con los demás metadatos: las otras se escriben
/// con la alineación por defecto, y sus datos empiezan donde diga esa.
#[test]
fn cada_parte_usa_su_propia_alineacion() {
    const ALINEACION_DE_LA_PRIMERA: u32 = 4_096;
    let mut partes = modelo_partido(&[6, 5]);
    partes[0].poner(
        "general.alignment",
        Some(ValorPrueba::U32(ALINEACION_DE_LA_PRIMERA)),
    );
    let (dir, primera) = escribir_partes(&partes);
    let en_disco: u64 = partes
        .iter()
        .map(|parte| dir.path().join(&parte.fichero).metadata().unwrap().len())
        .sum();
    let pesos = leer_modelo(&primera).unwrap().pesos;
    assert_eq!(pesos.inicio_datos + pesos.fin_datos, en_disco);
}

/// El motor no lee el relleno que precede a unos datos que no hay.
#[test]
fn la_primera_parte_sin_tensores_puede_acabar_sin_relleno() {
    let partes = modelo_partido(&[0, 11]);
    let (_dir, primera) = escribir_partes(&partes);
    let sin_relleno = cabecera_valida(&partes[0].pares);
    assert_ne!(
        sin_relleno.len() % 32,
        0,
        "la prueba necesita que falte relleno"
    );
    std::fs::write(&primera, sin_relleno).unwrap();
    assert_eq!(leer_modelo(&primera).unwrap().pesos.tensores.len(), 11);
}

#[test]
fn si_falta_una_parte_se_dice_cual() {
    let mut partes = modelo_partido(&[4, 4, 3]);
    partes.remove(1);
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00002-of-00003.gguf".to_string(),
            mensajes::falta_la_parte(2, 3)
        )
    );
}

/// Con la segunda y la tercera cambiadas de nombre, la que está en el sitio de la segunda lo dice.
#[test]
fn dos_partes_cambiadas_de_sitio_se_rechazan() {
    let mut partes = modelo_partido(&[4, 4, 3]);
    let segunda = partes[1].fichero.clone();
    partes[1].fichero = std::mem::replace(&mut partes[2].fichero, segunda);
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00002-of-00003.gguf".to_string(),
            mensajes::otro_numero_de_parte(3, 2)
        )
    );
}

#[test]
fn una_primera_parte_que_por_dentro_es_otra_se_rechaza() {
    let mut partes = modelo_partido(&[6, 5]);
    partes[0].poner("split.no", Some(ValorPrueba::U16(1)));
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00001-of-00002.gguf".to_string(),
            mensajes::otro_numero_de_parte(2, 1)
        )
    );
}

#[test]
fn una_parte_con_otro_total_por_dentro_se_rechaza() {
    for numero in [0, 1] {
        let mut partes = modelo_partido(&[6, 5]);
        partes[numero].poner("split.count", Some(ValorPrueba::U16(3)));
        assert_eq!(
            rechazo(&partes),
            (
                partes[numero].fichero.clone(),
                mensajes::otro_total_de_partes(3, 2)
            )
        );
    }
}

/// El motor no carga el modelo en ninguno de los dos casos, y el texto dice cuál es.
#[test]
fn una_parte_sin_sus_claves_o_con_otro_tipo_se_rechaza() {
    for (clave, otro_tipo) in [
        ("split.no", ValorPrueba::U32(0)),
        ("split.count", ValorPrueba::U32(2)),
        ("split.tensors.count", ValorPrueba::U32(11)),
    ] {
        for (valor, causa) in [
            (None, mensajes::sin_clave_de_division(clave)),
            (Some(otro_tipo), mensajes::clave_con_otro_tipo(clave)),
        ] {
            let mut partes = modelo_partido(&[6, 5]);
            partes[0].poner(clave, valor);
            assert_eq!(
                rechazo(&partes),
                ("modelo-00001-of-00002.gguf".to_string(), causa)
            );
        }
    }
    let mut partes = modelo_partido(&[6, 5]);
    partes[1].poner("split.no", None);
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00002-of-00002.gguf".to_string(),
            mensajes::sin_clave_de_division("split.no")
        )
    );
}

/// Sin nombre de parte, `split.count` es lo único que dice que el modelo está partido: con otro tipo
/// no se puede tomar por ausente y leer la primera parte como si fuera el modelo entero.
#[test]
fn un_fichero_sin_nombre_de_parte_con_split_count_de_otro_tipo_se_rechaza() {
    for reparto in [&[6, 5][..], &[11]] {
        let mut partes = modelo_partido(reparto);
        partes[0].fichero = "modelo.gguf".to_string();
        let total = u32::try_from(reparto.len()).unwrap();
        partes[0].poner("split.count", Some(ValorPrueba::U32(total)));
        assert_eq!(
            rechazo(&partes),
            (
                "modelo.gguf".to_string(),
                mensajes::clave_con_otro_tipo("split.count")
            )
        );
    }
}

#[test]
fn un_total_de_tensores_negativo_se_explica_por_su_valor() {
    let mut partes = modelo_partido(&[6, 5]);
    partes[0].poner("split.tensors.count", Some(ValorPrueba::I32(-1)));
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00001-of-00002.gguf".to_string(),
            mensajes::clave_negativa("split.tensors.count")
        )
    );
}

#[test]
fn con_uno_solo_los_textos_van_en_singular() {
    assert!(mensajes::otro_total_de_partes(1, 2).contains("tiene 1 parte ("));
    assert!(mensajes::otro_total_de_partes(3, 2).contains("tiene 3 partes ("));
    assert!(mensajes::otro_total_de_tensores(1, 11).contains("tiene 1 tensor ("));
    assert!(mensajes::otro_total_de_tensores(0, 11).contains("tiene 0 tensores ("));
    let capa_de_mas = |capas| mensajes::capa_de_mas("blk.9.x", 9, Some(capas), 100);
    assert!(capa_de_mas(1).contains("solo declara 1 capa ("));
    assert!(capa_de_mas(2).contains("solo declara 2 capas ("));
}

/// Deja `ruta` de forma que está y no se puede abrir, mientras viva lo que devuelve.
#[cfg(unix)]
fn impedir_que_se_abra(ruta: &Path) -> Option<File> {
    std::fs::remove_file(ruta).unwrap();
    // Un enlace a sí mismo: también falla para un administrador, al que no le paran los permisos.
    std::os::unix::fs::symlink(ruta, ruta).unwrap();
    None
}

#[cfg(windows)]
fn impedir_que_se_abra(ruta: &Path) -> Option<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const SIN_COMPARTIR: u32 = 0;
    let abierto = File::options()
        .read(true)
        .share_mode(SIN_COMPARTIR)
        .open(ruta);
    Some(abierto.unwrap())
}

#[test]
fn una_parte_que_esta_y_no_se_puede_abrir_no_se_da_por_ausente() {
    let partes = modelo_partido(&[6, 5]);
    let (dir, primera) = escribir_partes(&partes);
    let segunda = dir.path().join(&partes[1].fichero);
    let _impedida = impedir_que_se_abra(&segunda);
    match leer_modelo(&primera).unwrap_err() {
        Error::Lectura { ruta, causa } => {
            assert_eq!(ruta, segunda);
            assert_ne!(causa.kind(), ErrorKind::NotFound);
        }
        otro => panic!("no es un fallo de lectura: {otro}"),
    }
}

#[test]
fn una_carpeta_en_el_sitio_de_una_parte_o_del_modelo_se_rechaza() {
    let partes = modelo_partido(&[6, 5]);
    for parte in &partes {
        let (dir, primera) = escribir_partes(&partes);
        let ruta = dir.path().join(&parte.fichero);
        std::fs::remove_file(&ruta).unwrap();
        std::fs::create_dir(&ruta).unwrap();
        assert_eq!(
            fichero_y_causa(leer_modelo(&primera).unwrap_err()),
            (parte.fichero.clone(), mensajes::no_es_un_fichero_normal())
        );
    }
}

/// Abrir una tubería con nombre sin nadie que escriba en ella no vuelve nunca.
#[cfg(unix)]
#[test]
fn una_tuberia_en_el_sitio_de_una_parte_o_del_modelo_no_deja_la_lectura_esperando() {
    const PLAZO: std::time::Duration = std::time::Duration::from_secs(10);
    let partes = modelo_partido(&[6, 5]);
    for parte in &partes {
        let (dir, primera) = escribir_partes(&partes);
        let ruta = dir.path().join(&parte.fichero);
        std::fs::remove_file(&ruta).unwrap();
        nix::unistd::mkfifo(&ruta, nix::sys::stat::Mode::S_IRWXU).unwrap();
        let (envio, recibo) = std::sync::mpsc::channel();
        // En otro hilo, para que la prueba falle en vez de colgarse.
        std::thread::spawn(move || {
            let _ = envio.send(leer_modelo(&primera));
        });
        let leido = recibo.recv_timeout(PLAZO).expect("la lectura espera");
        assert_eq!(
            fichero_y_causa(leido.unwrap_err()),
            (parte.fichero.clone(), mensajes::no_es_un_fichero_normal())
        );
    }
}

#[test]
fn un_tensor_repetido_se_rechaza_en_la_parte_que_lo_repite() {
    let mut partes = modelo_partido(&[4, 4, 3]);
    partes[2].tensores[0].nombre = "token_embd.weight".to_string();
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00003-of-00003.gguf".to_string(),
            mensajes::tensor_repetido("token_embd.weight")
        )
    );
}

#[test]
fn si_no_estan_todos_los_tensores_que_declara_la_primera_se_rechaza() {
    for declarados in [10, 12] {
        let mut partes = modelo_partido(&[6, 5]);
        partes[0].poner("split.tensors.count", Some(ValorPrueba::I32(declarados)));
        assert_eq!(
            rechazo(&partes),
            (
                "modelo-00001-of-00002.gguf".to_string(),
                mensajes::otro_total_de_tensores(declarados as u64, 11)
            )
        );
    }
}

/// Falta un byte del último tensor de cada parte.
#[test]
fn unos_datos_cortados_se_rechazan_en_la_parte_a_la_que_le_faltan() {
    for cortada in 0..3 {
        let partes = modelo_partido(&[4, 4, 3]);
        let (dir, primera) = escribir_partes(&partes);
        let ruta = dir.path().join(&partes[cortada].fichero);
        let bytes = std::fs::read(&ruta).unwrap();
        std::fs::write(&ruta, &bytes[..bytes.len() - 1]).unwrap();

        let (fichero, causa) = fichero_y_causa(leer_modelo(&primera).unwrap_err());

        assert_eq!(fichero, partes[cortada].fichero);
        let entero = bytes.len() as u64;
        assert_eq!(causa, mensajes::datos_cortados(entero - 1, entero));
    }
}

/// El motor solo carga el juego desde la primera, y leer otra sola daría un modelo más pequeño de
/// lo que es.
#[test]
fn otra_parte_que_no_es_la_primera_se_rechaza_y_dice_cual_es() {
    let partes = modelo_partido(&[6, 5]);
    let (dir, primera) = escribir_partes(&partes);
    assert!(leer_modelo(&primera).is_ok());
    let segunda = dir.path().join(&partes[1].fichero);
    assert_eq!(
        fichero_y_causa(leer_modelo(&segunda).unwrap_err()),
        (
            partes[1].fichero.clone(),
            mensajes::no_es_la_primera_parte(2, 2, "modelo-00001-of-00002.gguf")
        )
    );
}

/// Con otro nombre, el motor no sabe componer el de las demás partes.
#[test]
fn una_primera_parte_con_un_nombre_que_el_motor_no_entiende_se_rechaza() {
    for nombre in ["modelo.gguf", "modelo-00001-of-00002.GGUF"] {
        let mut partes = modelo_partido(&[6, 5]);
        partes[0].fichero = nombre.to_string();
        assert_eq!(
            rechazo(&partes),
            (nombre.to_string(), mensajes::partido_sin_nombre_de_parte(2))
        );
    }
}

/// `llama-gguf-split --merge` deja `split.count` a cero, y un modelo de una sola parte lo tiene a
/// uno: para el motor los dos son enteros, se llamen como se llamen.
#[test]
fn con_una_sola_parte_o_ninguna_el_modelo_es_entero() {
    for (partes, nombre) in [
        (Some(0), "modelo.gguf"),
        (Some(1), "modelo.gguf"),
        (Some(1), "modelo-00001-of-00001.gguf"),
        (None, "modelo-00001-of-00001.gguf"),
    ] {
        let mut solo = modelo_partido(&[11]);
        solo[0].fichero = nombre.to_string();
        solo[0].poner("split.count", partes.map(ValorPrueba::U16));
        let (_dir, ruta) = escribir_partes(&solo);
        assert_eq!(
            leer_modelo(&ruta).unwrap().pesos.tensores.len(),
            11,
            "{nombre}, {partes:?}"
        );
    }
}

/// Las capas las declara solo la primera parte: su tope vale para los tensores de las demás.
#[test]
fn el_tope_de_capas_de_la_primera_vale_para_las_demas() {
    let mut partes = modelo_partido(&[6, 5]);
    partes[1].tensores[0].nombre = "blk.4.attn_q.weight".to_string();
    let (fichero, causa) = rechazo(&partes);
    assert_eq!(fichero, "modelo-00002-of-00002.gguf");
    assert_eq!(
        causa,
        mensajes::capa_de_mas("blk.4.attn_q.weight", 4, Some(4), LIMITE_NUMERO_TENSORES)
    );
}

/// El rechazo de un juego con un tensor en la primera parte y `declarados` en la cabecera de la
/// segunda, cuya tabla no está.
fn rechazo_con_tensores_en_la_segunda(declarados: u64) -> (String, String) {
    let partes = modelo_partido(&[1, 10]);
    let (dir, primera) = escribir_partes(&partes);
    let mut bytes = cabecera_valida(&partes[1].pares);
    // El número de tensores va detrás del número mágico y de la versión.
    bytes[8..16].copy_from_slice(&declarados.to_le_bytes());
    std::fs::write(dir.path().join(&partes[1].fichero), bytes).unwrap();
    fichero_y_causa(leer_modelo(&primera).unwrap_err())
}

/// La segunda parte no pasa sola del tope de tensores; con los de la primera, sí. El error sale
/// antes de leer su tabla.
#[test]
fn el_tope_de_tensores_vale_para_todas_las_partes_juntas() {
    assert_eq!(
        rechazo_con_tensores_en_la_segunda(LIMITE_NUMERO_TENSORES),
        (
            "modelo-00002-of-00002.gguf".to_string(),
            mensajes::demasiados_tensores_entre_las_partes(
                LIMITE_NUMERO_TENSORES + 1,
                LIMITE_NUMERO_TENSORES
            )
        )
    );
}

/// Con los justos no salta el tope: se pasa a leer la tabla, y lo que falla es que no está.
#[test]
fn los_tensores_justos_del_tope_se_admiten() {
    let (fichero, causa) = rechazo_con_tensores_en_la_segunda(LIMITE_NUMERO_TENSORES - 1);
    assert_eq!(fichero, "modelo-00002-of-00002.gguf");
    assert!(causa.starts_with("fichero truncado"), "{causa}");
}

/// Cabeceras de algo más de 30 MiB: dos caben en el tope de 64 MiB y tres no.
#[test]
fn el_tope_de_bytes_de_cabecera_vale_para_todas_las_partes_juntas() {
    let de_30_mib = || ValorPrueba::ListaDeCadenas(vec!["x".repeat(1024 * 1024); 30]);
    let mut partes = modelo_partido(&[4, 4, 3]);
    partes[0].poner("relleno.lista", Some(de_30_mib()));
    partes[1].poner("relleno.lista", Some(de_30_mib()));
    let (_dir, primera) = escribir_partes(&partes);
    assert!(leer_modelo(&primera).is_ok(), "dos caben");

    partes[2].poner("relleno.lista", Some(de_30_mib()));
    assert_eq!(
        rechazo(&partes),
        (
            "modelo-00003-of-00003.gguf".to_string(),
            mensajes::cabecera_demasiado_grande(LIMITE_BYTES_METADATOS)
        )
    );
}
