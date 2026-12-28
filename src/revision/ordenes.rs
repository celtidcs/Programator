//! Las piezas de la revisión con su entorno de verdad, montado desde `programator.toml`: la tarjeta
//! medida, Hugging Face, el disco y el reloj. Las usan las órdenes a mano (`--revision-buscar`,
//! `--revision-proponer`, `--retirar-modelo`, `--descargar-modelo`) y la revisión que se pide por
//! el canal, para que las dos hagan exactamente lo mismo.

use std::path::PathBuf;
use std::time::Duration;

use super::buscar::{self, BusquedaHecha};
use super::candidatos::{cabe_en_la_tarjeta_mib, LaTarjeta};
use super::catalogo::{CatalogoDeModelos, HuggingFace};
use super::descarga::{
    agente_de_descarga, enlazar, espacio_libre, url_del_fichero, Aviso, Fuente, FuenteHttp,
};
use super::donde_se_cargan::DondeSeCargan;
use super::motor_del_equipo::MotorDelEquipo;
use super::proponer::{self, PropuestaHecha};
use super::reponer::AvisoDeReposicion;
use super::retirada::{self, Avisar, Retirada};
use super::tabla::{self, TablaHecha};
use super::traer::{self, Permiso, QuienDescarga, Traido};
use crate::config::Config;
use crate::error::{Error, Resultado};
use crate::ficheros::nombre_de;
use crate::motor::carpeta_de_modelos::{ficheros_del_modelo, modelos_con_tamano};
use crate::motor::fichero_de_modelo::{con_extension, es_gguf};
use crate::motor::hardware::{describir_gpu, Memorias, Ram};
use crate::motor::topes::RamParaElModelo;
use crate::registro::con_sus_tandas::{carpeta_de_las_tandas, leer_para_decidir};
use crate::registro::modelo::Registro;
use crate::unidades::BYTES_POR_MIB;

/// Busca candidatos en Hugging Face y deja la lista en la carpeta del mes. Antes de clasificar,
/// repone los modelos útiles del registro que faltan, y `avisar` cuenta cómo va.
pub fn buscar(
    config: &Config,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Resultado<BusquedaHecha> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let catalogo = HuggingFace::nuevo(
        ajustes.api.clone(),
        Duration::from_secs(ajustes.tiempo_espera_segundos),
    );
    let fuente_de = fuente_de_hugging_face(ajustes);
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let entorno = entorno_de_la_busqueda(config, Memorias::medir(), &catalogo, &fuente_de, &motor);
    buscar::buscar(ajustes, &entorno, avisar)
}

/// Lo que la búsqueda necesita, con las memorias ya medidas. La tabla que rehace cuenta con el
/// mismo [`equipo`] que la de `--modelos`.
fn entorno_de_la_busqueda<'a>(
    config: &Config,
    memorias: Memorias,
    catalogo: &'a dyn CatalogoDeModelos,
    fuente_de: &'a dyn Fn(&str, &str) -> Box<dyn Fuente>,
    motor: &'a MotorDelEquipo,
) -> buscar::Entorno<'a> {
    let ajustes = &config.revision;
    let equipo = equipo(config, memorias.clone());
    buscar::Entorno {
        catalogo,
        tarjeta: memorias.gpu,
        margen_vram_mib: config.motor.margen_vram_mib,
        vram_maxima_mib: config.motor.vram_maxima_mib,
        ram_mib: equipo.tope_de_ram_mib,
        equipo,
        ruta_del_registro: config.resolver(&config.agente.registro_de_modelos),
        carpeta_de_revisiones: config.resolver(&ajustes.carpeta),
        carpeta_de_modelos: config.resolver(&ajustes.carpeta_de_modelos),
        ahora: crate::calendario::ahora(),
        para_reponer: buscar::ParaReponer {
            fuente_de,
            espacio_libre: &espacio_libre,
            margen_disco_mib: ajustes.margen_disco_mib,
            avisar_cada_mib: ajustes.avisar_cada_mib,
            modelo_en_uso: config.nombre_del_modelo(),
            falta_el_modelo_en_uso: config.falta_el_modelo(),
            ficheros_en_uso: ficheros_en_uso(config),
            se_cargan: DondeSeCargan::de(config),
        },
        carpeta_de_las_tandas: carpeta_de_las_tandas(config),
        motor,
    }
}

/// Escribe o reutiliza la tabla de modelos para este equipo (`--modelos` y `modelos:`).
pub fn modelos(config: &Config) -> Resultado<TablaHecha> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let catalogo = HuggingFace::nuevo(
        ajustes.api.clone(),
        Duration::from_secs(ajustes.tiempo_espera_segundos),
    );
    let registro = leer_para_decidir(config)?;
    let carpeta_de_modelos = config.resolver(&ajustes.carpeta_de_modelos);
    let en_modelos = if carpeta_de_modelos.is_dir() {
        modelos_con_tamano(&carpeta_de_modelos)?
    } else {
        Vec::new()
    };
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let entorno = tabla::Entorno {
        en_modelos,
        ..entorno_de_la_tabla(config, Memorias::medir(), &catalogo, &registro, &motor)
    };
    tabla::pedir(ajustes, &entorno)
}

/// Lo que la tabla necesita, con las memorias ya medidas y sin los modelos de la carpeta.
fn entorno_de_la_tabla<'a>(
    config: &Config,
    memorias: Memorias,
    catalogo: &'a dyn CatalogoDeModelos,
    registro: &'a Registro,
    motor: &'a MotorDelEquipo,
) -> tabla::Entorno<'a> {
    tabla::Entorno {
        catalogo,
        carpeta_de_revisiones: config.resolver(&config.revision.carpeta),
        registro,
        equipo: equipo(config, memorias),
        en_modelos: Vec::new(),
        se_cargan: DondeSeCargan::de(config),
        modelo_en_uso: config.nombre_del_modelo(),
        falta_el_modelo_en_uso: config.falta_el_modelo(),
        ahora: crate::calendario::ahora(),
        motor,
    }
}

/// La RAM que cuenta para elegir modelos, en MiB ([`RamParaElModelo`]).
struct RamEnMib {
    tope: Option<u64>,
    para_los_expertos: Option<u64>,
}

fn ram_en_mib(config: &Config, medida: Option<Ram>) -> RamEnMib {
    let ram = RamParaElModelo::nueva(&config.motor, medida);
    let en_mib = |bytes: u64| bytes / BYTES_POR_MIB;
    RamEnMib {
        tope: ram.tope().map(en_mib),
        para_los_expertos: ram.para_los_expertos().map(en_mib),
    }
}

/// Lo que cuenta de este equipo para la tabla, con las memorias medidas y los topes de `[motor]`.
pub fn equipo(config: &Config, memorias: Memorias) -> tabla::Equipo {
    let ram = ram_en_mib(config, memorias.ram);
    let tarjeta = memorias.gpu;
    let en_la_tarjeta_mib = tarjeta.as_ref().map(|gpu| {
        cabe_en_la_tarjeta_mib(&LaTarjeta {
            vram_mib: gpu.vram_total / BYTES_POR_MIB,
            margen_vram_mib: config.motor.margen_vram_mib,
            vram_maxima_mib: config.motor.vram_maxima_mib,
            reserva_mib: config.revision.reserva_mib,
        })
    });
    tabla::Equipo {
        tarjeta: tarjeta.map(|gpu| gpu.nombre),
        en_la_tarjeta_mib,
        tope_de_ram_mib: ram.tope,
        para_los_expertos_mib: ram.para_los_expertos,
    }
}

/// Escribe la propuesta del mes con el modelo en uso de la configuración.
pub fn proponer(config: &Config) -> Resultado<PropuestaHecha> {
    proponer_con(config, config.nombre_del_modelo())
}

/// Escribe la propuesta del mes con otro modelo en uso: el que `revisión: cerrar` acaba de poner
/// por defecto.
pub fn proponer_con(config: &Config, modelo_en_uso: Option<String>) -> Resultado<PropuestaHecha> {
    proponer_en(config, describir_gpu().map(|gpu| gpu.nombre), modelo_en_uso)
}

/// Como [`proponer_con`], con las cifras de esa tarjeta.
pub(super) fn proponer_en(
    config: &Config,
    tarjeta: Option<String>,
    modelo_en_uso: Option<String>,
) -> Resultado<PropuestaHecha> {
    let ruta_del_registro = config.resolver(&config.agente.registro_de_modelos);
    let registro = leer_para_decidir(config)?;
    let entorno = proponer::Entorno {
        registro: &registro,
        ruta_del_registro,
        tarjeta,
        se_cargan: DondeSeCargan::de(config),
        carpeta_de_revisiones: config.resolver(&config.revision.carpeta),
        modelo_en_uso,
        ahora: crate::calendario::ahora(),
        entregas: ruta_de_las_entregas_del_proyecto(config),
        motor: MotorDelEquipo::de_la_configuracion(config),
        carpeta_del_banco: config.resolver(&config.revision.carpeta_del_banco),
        carpeta_de_las_tandas: carpeta_de_las_tandas(config),
    };
    proponer::proponer_y_escribir(&entorno)
}

/// El registro de entregas del proyecto donde trabaja Programator: el de la carpeta de
/// `[carpeta] ruta` o, si no la hay, el de la última carpeta en que se trabajó.
fn ruta_de_las_entregas_del_proyecto(config: &Config) -> Option<std::path::PathBuf> {
    let carpeta = config
        .carpeta
        .ruta
        .as_deref()
        .map(std::path::PathBuf::from)
        .or_else(|| crate::carpeta::recordada(config.carpeta_de_instalacion()))?;
    Some(crate::arnes::espacio::ruta_de_las_entregas(
        &carpeta,
        &config.agente.nombre,
    ))
}

/// Retira un modelo de la carpeta de modelos, que no puede ser el de la configuración.
pub fn retirar(config: &Config, fichero: &str, avisar: Avisar) -> Resultado<Retirada> {
    retirar_con(config, fichero, config.nombre_del_modelo(), None, avisar)
}

/// Retira un modelo, que no puede ser `modelo_en_uso` ni compartir ningún fichero con el de la
/// configuración. Con `huella_medida`, solo si su fichero es el que se midió.
pub fn retirar_con(
    config: &Config,
    fichero: &str,
    modelo_en_uso: Option<String>,
    huella_medida: Option<String>,
    avisar: Avisar,
) -> Resultado<Retirada> {
    let entorno = retirada::Entorno {
        carpeta_de_modelos: config.resolver(&config.revision.carpeta_de_modelos),
        carpeta_de_revisiones: config.resolver(&config.revision.carpeta),
        ruta_del_registro: config.resolver(&config.agente.registro_de_modelos),
        modelo_en_uso,
        ficheros_en_uso: ficheros_en_uso(config),
        huella_medida,
        hoy: crate::calendario::hoy(),
    };
    retirada::retirar(fichero, &entorno, avisar)
}

/// Los ficheros del modelo de la configuración. Si está escrito sin la extensión y no se ha
/// encontrado, también el que la lleva: el sistema puede abrirlo aunque para Programator los nombres
/// sean otros.
fn ficheros_en_uso(config: &Config) -> Vec<PathBuf> {
    let Some(modelo) = config.ruta_del_modelo() else {
        return Vec::new();
    };
    let mut ficheros = ficheros_del_modelo(&modelo.ruta);
    let nombre = nombre_de(&modelo.ruta);
    if !es_gguf(&nombre) {
        ficheros.push(modelo.ruta.with_file_name(con_extension(&nombre)));
    }
    ficheros
}

/// Descarga un candidato de la lista del mes, o lo encuentra ya descargado. Si el motor de
/// `[motor] binario` no lo carga, decide `quien`: se pregunta a una persona, sin terminal se
/// niega y la revisión autónoma no lo baja.
pub fn descargar(
    config: &Config,
    repositorio: &str,
    fichero: &str,
    quien: QuienDescarga,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    exigir_la_revision_bien_configurada(config)?;
    let ajustes = &config.revision;
    let fuente_de = fuente_de_hugging_face(ajustes);
    let entorno = traer::Entorno {
        carpeta_de_revisiones: config.resolver(&ajustes.carpeta),
        carpeta_de_modelos: config.resolver(&ajustes.carpeta_de_modelos),
        margen_disco_mib: ajustes.margen_disco_mib,
        avisar_cada_mib: ajustes.avisar_cada_mib,
        fuente_de: &fuente_de,
        espacio_libre: &espacio_libre,
        enlazar: &enlazar,
        ficheros_en_uso: ficheros_en_uso(config),
        ficha: &crate::ficheros::ficha,
        tomar_el_turno: &traer::tomar_el_turno,
    };
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let permiso = Permiso {
        motor: &motor,
        quien,
    };
    traer::traer(repositorio, fichero, &entorno, &permiso, avisar)
}

/// De dónde se descarga cada fichero de Hugging Face: el sitio y el tiempo de espera de
/// `[revision]`, con un solo agente HTTP para todas las descargas.
fn fuente_de_hugging_face(
    ajustes: &crate::revision::config::ConfigRevision,
) -> impl Fn(&str, &str) -> Box<dyn Fuente> + '_ {
    let agente = agente_de_descarga(Duration::from_secs(ajustes.tiempo_espera_segundos));
    move |repositorio: &str, fichero: &str| -> Box<dyn Fuente> {
        Box::new(FuenteHttp::nueva(
            url_del_fichero(&ajustes.sitio, repositorio, fichero),
            agente.clone(),
        ))
    }
}

fn exigir_la_revision_bien_configurada(config: &Config) -> Resultado<()> {
    match config.revision.problema() {
        Some(problema) => Err(Error::Configuracion(problema)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::hardware::Gpu;

    /// La revisión mensual rehace la tabla: si contara con otro equipo, la de `--modelos` diría una
    /// cosa y la suya otra.
    #[test]
    fn la_busqueda_cuenta_con_el_mismo_equipo_que_la_tabla() {
        let raiz = tempfile::tempdir().unwrap();
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        std::fs::write(raiz.path().join("m.gguf"), "uno").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let memorias = Memorias {
            gpu: Some(Gpu {
                nombre: "inventada".into(),
                vram_total: 8 * 1024 * BYTES_POR_MIB,
                vram_libre: 1024 * BYTES_POR_MIB,
            }),
            ram: Some(Ram {
                total: 16 * 1024 * BYTES_POR_MIB,
                disponible: 1024 * BYTES_POR_MIB,
            }),
        };
        let sin_llamar = HuggingFace::nuevo(String::new(), Duration::from_secs(1));
        let motor = MotorDelEquipo::del_binario(None);
        let sin_fuente = |_: &str, _: &str| -> Box<dyn Fuente> { panic!("no se descarga nada") };
        let busqueda =
            entorno_de_la_busqueda(&config, memorias.clone(), &sin_llamar, &sin_fuente, &motor);
        assert_eq!(busqueda.tarjeta, memorias.gpu);
        assert_eq!(busqueda.equipo, equipo(&config, memorias.clone()));
        assert_eq!(busqueda.equipo.para_los_expertos_mib, Some(12_288));
        // Las dos saben con qué fichero se carga el configurado.
        let registro = Registro::default();
        let tabla = entorno_de_la_tabla(&config, memorias, &sin_llamar, &registro, &motor);
        assert_eq!(tabla.se_cargan, busqueda.para_reponer.se_cargan);
        let suyo = tabla.se_cargan.el_configurado("m");
        assert_eq!(suyo, Some(raiz.path().join("m.gguf").as_path()));
    }

    /// Quien tenía el modelo en la subcarpeta de una versión anterior lo sigue teniendo después de
    /// volver a pedirlo. No llega a pedir nada a la red.
    #[test]
    fn descargar_deja_donde_esta_el_modelo_de_la_configuracion() {
        use crate::revision::tabla::lista::pruebas::{fichero as guardado, modelo};
        use crate::revision::tabla::lista::{
            escribir, ListaDeModelos, NOMBRE_DE_LA_LISTA_DE_MODELOS,
        };
        let raiz = tempfile::tempdir().unwrap();
        let antiguo = raiz.path().join("modelos").join("Q4").join("e.gguf");
        std::fs::create_dir_all(antiguo.parent().unwrap()).unwrap();
        std::fs::write(&antiguo, "entero").unwrap();
        let huella = crate::ficheros::huella_sha256(&antiguo).unwrap();
        let tabla = ListaDeModelos {
            hecha_el: "2026-12-27T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![guardado("Q4/e.gguf", Some(&huella), Some(6))],
            )],
        };
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"modelos/Q4/e.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let carpeta = config
            .resolver(&config.revision.carpeta)
            .join(crate::revision::tabla::CARPETA_DE_LA_TABLA);
        std::fs::create_dir_all(&carpeta).unwrap();
        std::fs::write(
            carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
            escribir(&tabla).unwrap(),
        )
        .unwrap();
        let traido = descargar(
            &config,
            "a/b",
            "Q4/e.gguf",
            QuienDescarga::Nadie,
            &mut |_| {},
        );
        assert_eq!(
            traido.unwrap(),
            Traido::YaEstaba(config.resolver("modelos/Q4/e.gguf"))
        );
        assert!(config.ruta_del_modelo().unwrap().ruta.is_file());

        // La revisión mensual, que repone por su lado, también sabe cuál es.
        let sin_llamar = HuggingFace::nuevo(String::new(), Duration::from_secs(1));
        let motor = MotorDelEquipo::del_binario(None);
        let sin_fuente = |_: &str, _: &str| -> Box<dyn Fuente> { panic!("no se descarga nada") };
        let memorias = Memorias {
            gpu: None,
            ram: None,
        };
        let busqueda = entorno_de_la_busqueda(&config, memorias, &sin_llamar, &sin_fuente, &motor);
        let en_uso = busqueda.para_reponer.ficheros_en_uso;
        let ficha = |ruta| crate::ficheros::ficha(ruta).unwrap();
        assert_eq!(en_uso.len(), 1);
        assert_eq!(ficha(&en_uso[0]), ficha(&antiguo));
    }

    /// El modelo de la configuración está fuera de la carpeta de modelos, y su segunda parte es, con
    /// otro nombre, un fichero de la carpeta.
    #[test]
    fn retirar_protege_cada_fichero_del_modelo_de_la_configuracion() {
        let raiz = tempfile::tempdir().unwrap();
        let [modelos, otra] = ["modelos", "otra"].map(|n| raiz.path().join(n));
        for carpeta in [&modelos, &otra] {
            std::fs::create_dir(carpeta).unwrap();
        }
        let en_uso = |n: u32| otra.join(format!("uso-0000{n}-of-00002.gguf"));
        std::fs::write(en_uso(1), "la primera").unwrap();
        std::fs::write(en_uso(2), "la segunda").unwrap();
        std::fs::hard_link(en_uso(2), modelos.join("b.gguf")).unwrap();
        std::fs::write(modelos.join("c.gguf"), "otro").unwrap();
        let ruta = raiz.path().join("programator.toml");
        std::fs::write(
            &ruta,
            "[motor]\nmodelo = \"otra/uso\"\n[revision]\ncarpeta_de_modelos = \"modelos\"\n",
        )
        .unwrap();
        let config = Config::cargar(&ruta).unwrap();
        assert_eq!(ficheros_en_uso(&config), [en_uso(1), en_uso(2)]);
        // Con un enlace duro, el modelo conserva la suya.
        for fichero in ["b.gguf", "c.gguf"] {
            assert_eq!(
                retirar(&config, fichero, &mut |_, _| {}).unwrap().borrados,
                [fichero]
            );
        }
        assert_eq!(std::fs::read_to_string(en_uso(2)).unwrap(), "la segunda");
        // Con uno simbólico, se quedaría sin ella.
        #[cfg(unix)]
        {
            std::fs::rename(en_uso(2), modelos.join("b.gguf")).unwrap();
            std::os::unix::fs::symlink(modelos.join("b.gguf"), en_uso(2)).unwrap();
            let fallo = retirar(&config, "b.gguf", &mut |_, _| {})
                .unwrap_err()
                .to_string();
            assert!(fallo.contains("«uso-00002-of-00002.gguf»"), "{fallo}");
            assert!(modelos.join("b.gguf").exists());
        }
    }

    /// El sistema puede abrir el modelo con un nombre que para Programator es otro: escrito sin la
    /// extensión, se protege también el fichero que la lleva.
    #[test]
    fn el_modelo_que_no_se_encuentra_sin_la_extension_se_protege_tambien_con_ella() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = raiz.path().join("programator.toml");
        std::fs::write(&ruta, "[motor]\nmodelo = \"modelos/no-esta\"\n").unwrap();
        let nombres: Vec<String> = ficheros_en_uso(&Config::cargar(&ruta).unwrap())
            .iter()
            .map(|fichero| nombre_de(fichero))
            .collect();
        assert_eq!(nombres, ["no-esta", "no-esta.gguf"]);
    }

    /// Windows abre el mismo fichero aunque cambie una mayúscula que no es ASCII.
    #[cfg(windows)]
    #[test]
    fn retirar_protege_el_modelo_escrito_con_otras_mayusculas() {
        for (escrito, fichero) in [
            ("ÑANDÚ.gguf", "ñandú.gguf"),
            ("ÑANDÚ", "ñandú.gguf"),
            ("ᾈ.gguf", "ᾀ.gguf"),
            ("ᾈ", "ᾀ.gguf"),
        ] {
            let raiz = tempfile::tempdir().unwrap();
            let modelos = raiz.path().join("modelos");
            std::fs::create_dir(&modelos).unwrap();
            std::fs::write(modelos.join(fichero), "en uso").unwrap();
            let ruta = raiz.path().join("programator.toml");
            std::fs::write(
                &ruta,
                format!(
                    "[motor]\nmodelo = \"modelos/{escrito}\"\n[revision]\ncarpeta_de_modelos = \"modelos\"\n"
                ),
            )
            .unwrap();
            let config = Config::cargar(&ruta).unwrap();
            let fallo = retirar(&config, fichero, &mut |_, _| {})
                .unwrap_err()
                .to_string();
            assert!(fallo.contains("programator.toml"), "{escrito}: {fallo}");
            assert!(modelos.join(fichero).exists(), "{escrito}");
        }
    }

    /// La tabla cuenta con la RAM medida para los modelos de expertos si los reparte `"auto"`; con
    /// un número escrito, no.
    #[test]
    fn la_tabla_cuenta_con_la_ram_medida_para_los_expertos() {
        let memorias = || Memorias {
            gpu: Some(Gpu {
                nombre: "inventada".into(),
                vram_total: 8 * 1024 * BYTES_POR_MIB,
                vram_libre: 1024 * BYTES_POR_MIB,
            }),
            ram: Some(Ram {
                total: 16 * 1024 * BYTES_POR_MIB,
                disponible: 1024 * BYTES_POR_MIB,
            }),
        };
        let equipo_con = |motor: &str, memorias: Memorias| {
            let config: Config = toml::from_str(&format!("[motor]\n{motor}\n")).unwrap();
            equipo(&config, memorias)
        };
        let de_fabrica = equipo_con("", memorias());
        assert_eq!(de_fabrica.tarjeta.as_deref(), Some("inventada"));
        assert!(de_fabrica.en_la_tarjeta_mib.is_some());
        // Los 16 GiB menos los 4 de la reserva.
        assert_eq!(de_fabrica.para_los_expertos_mib, Some(12_288));
        assert_eq!(de_fabrica.tope_de_ram_mib, None);
        let con_numero = equipo_con("expertos_en_cpu = 4", memorias());
        assert_eq!(con_numero.para_los_expertos_mib, None);
        let con_tope = equipo_con("ram_maxima_mib = 2048", memorias());
        assert_eq!(con_tope.tope_de_ram_mib, Some(2048));
        let sin_medir = Memorias {
            ram: None,
            ..memorias()
        };
        assert_eq!(equipo_con("", sin_medir).para_los_expertos_mib, None);
    }
}
