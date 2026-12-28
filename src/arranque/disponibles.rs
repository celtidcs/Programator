//! Qué modelos hay en la carpeta de modelos, si caben en la tarjeta y qué clases atiende cada uno.
//!
//! Se mira al arrancar. Si ninguno cabe, se avisa y se
//! pide una revisión; nada se descarga sin conformidad.
//!
//! [`reunir`] mira el mundo (la carpeta y la cabecera de cada GGUF, sin cargar nada); el resto es
//! puro.

use crate::arnes::clase_pedida::ClasePedida;
use crate::banco::resultados::FILAS_DE_DESEMPENO;
use crate::config::Config;
use crate::motor::cabida::{Cabida, PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA};
use crate::motor::carpeta_de_modelos::{
    self, como_se_llama, texto_de_incompleto, texto_de_repetido, CarpetaDeModelos, JuegoIncompleto,
    Repetido,
};
use crate::motor::encaje::{cabida_en_el_equipo, CabidaEnElEquipo};
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::mensajes::{con_los_expertos_que_no_caben, SIN_CONTAR_LOS_PATRONES};
use crate::motor::topes::{ExpertosQueNoCaben, RamParaElModelo};
use crate::registro::modelo::Registro;
use crate::revision::donde_se_cargan::DondeSeCargan;
use crate::revision::eleccion::{elegir_modelo, ModeloEnUso};
use crate::revision::motor_del_equipo::MotorDelEquipo;

/// El encargo que busca modelos que quepan (`src/revision/encargo.rs`).
pub(crate) const PEDIDO_DE_BUSQUEDA: &str = "revisión: buscar";
/// Lo que se le pone a la línea `Para` del aviso, tras los dos puntos, si hay modelos y ninguno
/// cabe.
const ASUNTO_NINGUNO_CABE: &str = "ningún modelo cabe en esta tarjeta";
/// Lo mismo si la carpeta de modelos está vacía: decir «ninguno cabe» sin modelos confunde.
const ASUNTO_SIN_MODELOS: &str = "no hay ningún modelo en la carpeta de modelos";
/// Y si solo hay modelos partidos a los que les faltan partes.
const ASUNTO_SOLO_INCOMPLETOS: &str = "no hay ningún modelo completo en la carpeta de modelos";

/// Por qué no cabe ninguno cuando a todos les falta tarjeta.
const POCAS_CAPAS_EN_LA_TARJETA: &str =
    "con cada uno quedarían en la tarjeta menos de tres cuartos de sus capas";
/// Por qué no cabe ninguno cuando a alguno le falta otra cosa, como sitio en el tope de RAM.
const FALTA_TARJETA_O_RAM: &str = "les falta sitio en la tarjeta o en la RAM, o no se sabe si \
                                   caben; la lista de modelos disponibles dice qué pasa con cada \
                                   uno";

/// Qué pasó con el aviso en el canal. No es un booleano porque así un fallo al publicar no se
/// cuenta como si faltara la lista de identidades.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AvisoEnElCanal {
    /// Se dejó en el canal para quien puede pedir la revisión.
    Publicado,
    /// No se pudo escribir; el motivo.
    NoPublicado(String),
    /// No hay a quién avisar: `[revision] identidades_que_ordenan` está vacía.
    SinIdentidades,
}

/// Un modelo de la carpeta de modelos, visto al arrancar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeloDisponible {
    pub fichero: String,
    pub cabida: Cabida,
    /// Qué se hace con los expertos que `"auto"` movería, si no caben en la RAM.
    pub expertos_que_no_caben: Option<ExpertosQueNoCaben>,
    /// Los nombres cortos de las clases que atiende, según el banco.
    pub clases: Vec<String>,
    /// El fichero del configurado, si se llama igual y es otro: con ese nombre se carga él, y es el que
    /// atiende `clases`.
    pub en_su_lugar: Option<String>,
}

/// Lo visto al arrancar: la tarjeta y los modelos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disponibles {
    pub tarjeta: String,
    pub carpeta: String,
    pub modelos: Vec<ModeloDisponible>,
    /// Los partidos que no se pueden usar porque no están todas sus partes.
    pub incompletos: Vec<JuegoIncompleto>,
    /// Los partidos que no se usan porque hay otro modelo con su nombre.
    pub repetidos: Vec<Repetido>,
    /// Si `tensores_en_cpu` tiene patrones: lo que mandan a la RAM no está en las cifras.
    pub con_patrones: bool,
}

impl Disponibles {
    /// Si no hay ningún modelo con el que se pueda trabajar en esta tarjeta.
    pub fn ninguno_cabe(&self) -> bool {
        !self.modelos.iter().any(|modelo| modelo.cabida.cabe())
    }

    /// Si a todos los modelos que no caben les falta tarjeta, y no RAM ni otra cosa.
    fn solo_falta_tarjeta(&self) -> bool {
        self.modelos.iter().all(|modelo| {
            matches!(
                modelo.cabida,
                Cabida::Insuficiente { .. } | Cabida::InsuficienteConExpertos { .. } | Cabida::Nada
            )
        })
    }
}

/// Mira la carpeta de modelos con la tarjeta y la RAM medidas. `None` sin tarjeta medida: sin
/// ella no se sabe qué cabe.
pub fn reunir(
    config: &Config,
    gpu: Option<&Gpu>,
    ram: Option<Ram>,
    registro: &Registro,
) -> Option<Disponibles> {
    let gpu = gpu?;
    let carpeta = config.resolver(&config.revision.carpeta_de_modelos);
    let CarpetaDeModelos {
        modelos: en_modelos,
        incompletos,
        repetidos,
    } = carpeta_de_modelos::leer(&carpeta).unwrap_or_default();
    let se_cargan = DondeSeCargan::de(config);
    let en_modelos = se_cargan.con_su_tamano(en_modelos);
    // El mismo criterio que la elección y la carga: lo que se ofrece es lo que se podría cargar.
    let ram = RamParaElModelo::nueva(&config.motor, ram);
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let lo_carga = |nombre: &str| se_cargan.lo_carga(&motor, &en_modelos, nombre);
    let en_uso = config.nombre_del_modelo();
    let falta = config.falta_el_modelo();
    let modelos = en_modelos
        .iter()
        .filter(|(fichero, _)| es_modelo(fichero))
        .map(|(fichero, _)| {
            let CabidaEnElEquipo {
                cabida,
                expertos_que_no_caben,
            } = cabida_en_el_equipo(&config.motor, &carpeta.join(fichero), gpu, ram);
            ModeloDisponible {
                fichero: fichero.clone(),
                cabida,
                expertos_que_no_caben,
                clases: clases_que_atiende(
                    registro,
                    fichero,
                    &gpu.nombre,
                    &en_modelos,
                    en_uso
                        .as_deref()
                        .map(|nombre| ModeloEnUso { nombre, falta }),
                    &lo_carga,
                ),
                en_su_lugar: se_cargan
                    .el_que_se_usa_en_vez_de(fichero)
                    .map(|ruta| ruta.display().to_string()),
            }
        })
        .collect();
    Some(Disponibles {
        tarjeta: gpu.nombre.clone(),
        carpeta: carpeta.display().to_string(),
        modelos,
        incompletos,
        repetidos,
        con_patrones: !config.motor.reparto.tensores_en_cpu.is_empty(),
    })
}

/// Si el fichero es un modelo, por su extensión, sin distinguir mayúsculas.
fn es_modelo(fichero: &str) -> bool {
    crate::motor::fichero_de_modelo::es_gguf(fichero)
}

/// Las clases cuyo modelo elegido, igual que en el ciclo, es este fichero. `lo_carga`: si el
/// motor instalado carga cada modelo, por su nombre sin extensión.
fn clases_que_atiende(
    registro: &Registro,
    fichero: &str,
    tarjeta: &str,
    en_modelos: &[(String, u64)],
    en_uso: Option<ModeloEnUso>,
    lo_carga: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let nombre = crate::motor::partes::nombre_del_modelo(fichero).unwrap_or(fichero);
    FILAS_DE_DESEMPENO
        .into_iter()
        .filter(|fila| {
            elegir_modelo(
                registro,
                &ClasePedida::Valida(*fila),
                Some(tarjeta),
                en_modelos,
                en_uso,
                lo_carga,
            )
            .modelo
            .as_deref()
                == Some(nombre)
        })
        .map(|fila| fila.nombre_corto().to_string())
        .collect()
}

/// La lista que se imprime al arrancar y va a la guía.
pub fn componer(disponibles: &Disponibles) -> String {
    let mut texto = format!(
        "Modelos disponibles en {} para {}, contando la tarjeta entera libre (la línea Encaje del \
         arranque cuenta la memoria libre de ahora):\n",
        disponibles.carpeta, disponibles.tarjeta
    );
    if disponibles.modelos.is_empty() {
        texto.push_str(if disponibles.incompletos.is_empty() {
            "- ninguno: la carpeta no tiene modelos\n"
        } else {
            "- ninguno completo\n"
        });
    }
    for modelo in &disponibles.modelos {
        texto.push_str(&format!(
            "- {}: {}{}\n",
            como_se_llama(&modelo.fichero),
            con_los_expertos_que_no_caben(
                &texto_de_cabida(&modelo.cabida),
                modelo.expertos_que_no_caben
            ),
            texto_de_quien_atiende(modelo)
        ));
    }
    for juego in &disponibles.incompletos {
        texto.push_str(&format!("- No se usa: {}\n", texto_de_incompleto(juego)));
    }
    for repetido in &disponibles.repetidos {
        texto.push_str(&format!("- Aviso: {}\n", texto_de_repetido(repetido)));
    }
    if disponibles.con_patrones {
        texto.push_str(&format!(
            "- Aviso: las cifras de la RAM son {SIN_CONTAR_LOS_PATRONES}\n"
        ));
    }
    texto
}

fn texto_de_cabida(cabida: &Cabida) -> String {
    match cabida {
        Cabida::Entero => "cabe entero".to_string(),
        Cabida::EnParte { en_tarjeta, total } if en_tarjeta >= total => {
            format!("caben sus {total} capas en la tarjeta; los embeddings y la salida, en la CPU")
        }
        Cabida::EnParte { en_tarjeta, total } => {
            format!("cabe en parte, {en_tarjeta} de {total} capas en la tarjeta")
        }
        Cabida::Insuficiente { en_tarjeta, total } => format!(
            "no cabe: solo {en_tarjeta} de {total} capas en la tarjeta, y hacen falta {} para \
             que no sea demasiado lento",
            PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(*total)
        ),
        Cabida::Nada => "no cabe: ni una capa en la tarjeta".to_string(),
        Cabida::NoSeSabe(motivo) => format!("no se sabe si cabe: {motivo}"),
        Cabida::ConLaRam {
            en_tarjeta,
            en_ram_mib,
        } => format!(
            "cabe con la RAM: {en_tarjeta} capas en la tarjeta y {en_ram_mib} MiB en la RAM"
        ),
        Cabida::NoCabeEnLaRam {
            necesita_mib,
            tope_mib,
        } => format!(
            "no cabe: necesita {necesita_mib} MiB de RAM y el tope de ram_maxima_mib es {tope_mib}"
        ),
        Cabida::ConExpertosEnLaRam {
            en_tarjeta,
            total,
            expertos,
            en_ram_mib,
        } => crate::motor::mensajes::cabe_con_expertos_en_la_ram(
            *en_tarjeta,
            *total,
            *expertos,
            *en_ram_mib,
        ),
        Cabida::InsuficienteConExpertos {
            en_tarjeta,
            total,
            expertos,
        } => format!(
            "no cabe: aun con {} en la RAM, solo {en_tarjeta} de {total} capas en la tarjeta, y \
             hacen falta {} para que no sea demasiado lento",
            crate::motor::mensajes::expertos_de_las_primeras(*expertos),
            PROPORCION_MINIMA_DE_CAPAS_EN_TARJETA.minimo_de(*total)
        ),
        Cabida::NecesitaCapasFijas { arquitectura } => format!(
            "no se usa: {}",
            crate::motor::mensajes::necesita_capas_fijas(arquitectura)
        ),
    }
}

/// Las clases que atiende o, si con su nombre se carga otro fichero, cuál es ese y qué atiende.
fn texto_de_quien_atiende(modelo: &ModeloDisponible) -> String {
    let clases = texto_de_clases(&modelo.clases);
    match &modelo.en_su_lugar {
        Some(ruta) => format!(
            "; no se usa, porque con ese nombre se carga el modelo configurado, «{ruta}»{clases}"
        ),
        None => clases,
    }
}

fn texto_de_clases(clases: &[String]) -> String {
    if clases.is_empty() {
        String::new()
    } else {
        format!("; atiende {}", clases.join(", "))
    }
}

/// Lo que falta cuando ningún modelo se puede usar: con partidos incompletos, decir que no hay
/// ninguno confundiría a quien los ve en la carpeta.
fn que_no_hay(disponibles: &Disponibles) -> &'static str {
    if disponibles.incompletos.is_empty() {
        "No hay ningún modelo"
    } else {
        "No hay ningún modelo completo"
    }
}

/// El aviso en la terminal cuando no hay con qué trabajar.
/// `que_hacer` es `revision::mensajes::que_hacer_sin_modelos`, que sabe dónde se hace la revisión.
pub fn aviso_en_la_terminal(
    disponibles: &Disponibles,
    que_hacer: &str,
    canal: &AvisoEnElCanal,
) -> String {
    let que_pasa = if disponibles.modelos.is_empty() {
        format!("⚠️ {} en {}.", que_no_hay(disponibles), disponibles.carpeta)
    } else {
        let por_que = if disponibles.solo_falta_tarjeta() {
            POCAS_CAPAS_EN_LA_TARJETA
        } else {
            FALTA_TARJETA_O_RAM
        };
        format!(
            "⚠️ Ningún modelo de {} cabe en {}: {por_que}.",
            disponibles.carpeta, disponibles.tarjeta
        )
    };
    format!(
        "{que_pasa}

{que_hacer}

{}",
        texto_del_canal(canal)
    )
}

fn texto_del_canal(canal: &AvisoEnElCanal) -> String {
    match canal {
        AvisoEnElCanal::Publicado => {
            "Se ha avisado en el canal a quien puede pedir la revisión.".to_string()
        }
        AvisoEnElCanal::NoPublicado(fallo) => {
            format!("No se pudo avisar en el canal: {fallo}.")
        }
        AvisoEnElCanal::SinIdentidades => {
            "No se avisa en el canal: falta «[revision] identidades_que_ordenan».".to_string()
        }
    }
}

/// El asunto de la línea `Para` del aviso en el canal.
pub fn asunto_del_aviso(disponibles: &Disponibles) -> &'static str {
    if disponibles.modelos.is_empty() {
        if disponibles.incompletos.is_empty() {
            ASUNTO_SIN_MODELOS
        } else {
            ASUNTO_SOLO_INCOMPLETOS
        }
    } else {
        ASUNTO_NINGUNO_CABE
    }
}

/// El cuerpo del aviso en el canal cuando no hay con qué trabajar.
pub fn cuerpo_del_aviso(disponibles: &Disponibles, que_hacer: &str) -> String {
    let que_pasa = if disponibles.modelos.is_empty() {
        format!(
            "{} en la carpeta de modelos, así que Programator no puede atender ningún encargo.",
            que_no_hay(disponibles)
        )
    } else {
        let por_que = if disponibles.solo_falta_tarjeta() {
            format!("{POCAS_CAPAS_EN_LA_TARJETA}, y así un encargo es demasiado lento")
        } else {
            FALTA_TARJETA_O_RAM.to_string()
        };
        format!(
            "Ningún modelo de la carpeta de modelos cabe en {}: {por_que}.",
            disponibles.tarjeta
        )
    };
    format!("{que_pasa} {que_hacer}\n\n{}", componer(disponibles))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Lo que compone `revision::mensajes::que_hacer_sin_modelos`, que se prueba allí.
    const QUE_HACER: &str = "Pide «revisión: buscar».";

    fn modelo(fichero: &str, cabida: Cabida, clases: &[&str]) -> ModeloDisponible {
        ModeloDisponible {
            fichero: fichero.to_string(),
            cabida,
            expertos_que_no_caben: None,
            clases: clases.iter().map(|c| c.to_string()).collect(),
            en_su_lugar: None,
        }
    }

    fn disponibles(modelos: Vec<ModeloDisponible>) -> Disponibles {
        Disponibles {
            tarjeta: "RTX de prueba".to_string(),
            carpeta: "modelos".to_string(),
            modelos,
            incompletos: Vec::new(),
            repetidos: Vec::new(),
            con_patrones: false,
        }
    }

    /// La lista dice que los expertos se mueven aunque no quepan, con las cifras, como la carga.
    #[test]
    fn la_lista_dice_que_los_expertos_se_mueven_sin_caber() {
        use crate::motor::topes::PorQueNoCaben;
        let mut de_expertos = modelo("e.gguf", Cabida::Entero, &[]);
        de_expertos.expertos_que_no_caben =
            Some(ExpertosQueNoCaben::SeMueven(PorQueNoCaben::PasanDeLaRam {
                necesita_mib: 700,
                maximo_mib: 500,
            }));
        let lista = componer(&disponibles(vec![de_expertos]));
        for dice in [
            "; los expertos se mueven a la RAM",
            "700 MiB",
            "puede dar 500",
        ] {
            assert!(lista.contains(dice), "falta «{dice}»: {lista}");
        }
    }

    /// Lo que se ve al arrancar con esos ficheros, vacíos, en la carpeta de modelos.
    fn con_los_ficheros(ficheros: &[&str]) -> Disponibles {
        let carpeta = tempfile::tempdir().unwrap();
        for fichero in ficheros {
            std::fs::write(carpeta.path().join(fichero), "").unwrap();
        }
        let mut config = toml::from_str::<Config>("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        config.revision.carpeta_de_modelos = carpeta.path().display().to_string();
        let gpu = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 1,
            vram_libre: 1,
        };
        reunir(&config, Some(&gpu), None, &Registro::default()).unwrap()
    }

    #[test]
    fn un_partido_sale_una_vez_con_el_nombre_del_modelo() {
        let vistos = con_los_ficheros(&["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"]);
        assert_eq!(vistos.modelos.len(), 1);
        assert_eq!(vistos.modelos[0].fichero, "p-00001-of-00002.gguf");
        let lista = componer(&vistos);
        assert!(lista.contains("- p (partido en 2 ficheros): "), "{lista}");
        assert_eq!(lista.lines().count(), 2, "{lista}");
    }

    #[test]
    fn la_lista_avisa_de_dos_modelos_con_el_mismo_nombre() {
        let vistos = con_los_ficheros(&["p-00001-of-00001.gguf", "p.gguf"]);
        let lista = componer(&vistos);
        assert!(lista.contains("- p.gguf: "), "{lista}");
        assert!(
            lista.contains("- Aviso: «p» está más de una vez: se usa «p.gguf»"),
            "{lista}"
        );
    }

    /// Con un partido a medias, la carpeta no está vacía: se dice qué le falta.
    #[test]
    fn con_solo_un_partido_incompleto_no_se_dice_que_la_carpeta_no_tiene_modelos() {
        let vistos = con_los_ficheros(&["p-00001-of-00002.gguf"]);
        assert!(vistos.ninguno_cabe());
        assert_eq!(asunto_del_aviso(&vistos), ASUNTO_SOLO_INCOMPLETOS);
        let cuerpo = cuerpo_del_aviso(&vistos, QUE_HACER);
        let terminal = aviso_en_la_terminal(&vistos, QUE_HACER, &AvisoEnElCanal::Publicado);
        for texto in [&cuerpo, &terminal] {
            assert!(
                texto.contains("No hay ningún modelo completo en"),
                "{texto}"
            );
        }
        assert!(cuerpo.contains("falta la parte 2 de 2"), "{cuerpo}");
        assert!(!cuerpo.contains("no tiene modelos"), "{cuerpo}");
    }

    /// La lista usa el tope de RAM, como la elección y la carga.
    /// El modelo de juguete deja algo más de 2 MiB en la RAM con dos capas y la salida en 2,75 MiB
    /// de tarjeta.
    #[test]
    fn a4_a5_la_lista_de_disponibles_aplica_el_tope_de_ram() {
        let (dir, _ruta) = crate::motor::gguf::pruebas_apoyo::gguf_de_juguete();
        let gib = 1024 * 1024 * 1024;
        let ram = Some(Ram {
            total: 64 * gib,
            disponible: 32 * gib,
        });
        let tarjeta = Gpu {
            nombre: "inventada".to_string(),
            vram_total: 11 * 256 * 1024,
            vram_libre: 11 * 256 * 1024,
        };
        let cabida_con = |ram_maxima_mib: Option<u64>| {
            let mut config = toml::from_str::<Config>("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
            // Como `config` de las pruebas de `motor::encaje`, para las mismas cuentas.
            config.motor.contexto = 512;
            config.motor.cache_kv = "q8_0".to_string();
            config.motor.paralelo = 1;
            config.motor.margen_vram_mib = 0;
            config.revision.carpeta_de_modelos = dir.path().display().to_string();
            config.motor.ram_maxima_mib = ram_maxima_mib;
            let disponibles = reunir(&config, Some(&tarjeta), ram, &Registro::default()).unwrap();
            assert_eq!(disponibles.modelos.len(), 1, "{disponibles:?}");
            disponibles.modelos[0].cabida.clone()
        };
        assert!(
            matches!(cabida_con(None), Cabida::Insuficiente { .. }),
            "sin tope, la regla de los tres cuartos"
        );
        assert!(matches!(
            cabida_con(Some(3)),
            Cabida::ConLaRam { en_tarjeta: 2, .. }
        ));
        assert!(matches!(
            cabida_con(Some(2)),
            Cabida::NoCabeEnLaRam { tope_mib: 2, .. }
        ));
    }

    /// Qué va a la tarjeta y qué a la RAM, y por qué no, con las cifras del encaje.
    #[test]
    fn de_un_modelo_de_expertos_la_lista_dice_que_va_a_cada_memoria() {
        let con_expertos = Cabida::ConExpertosEnLaRam {
            en_tarjeta: 48,
            total: 48,
            expertos: 12,
            en_ram_mib: 9000,
        };
        assert!(con_expertos.cabe());
        assert_eq!(
            texto_de_cabida(&con_expertos),
            "cabe con la RAM: 48 de sus 48 capas en la tarjeta y, en la RAM, los expertos de las \
             12 primeras capas (9000 MiB en total)"
        );
        let pocas = Cabida::InsuficienteConExpertos {
            en_tarjeta: 20,
            total: 48,
            expertos: 48,
        };
        assert!(!pocas.cabe());
        let texto = texto_de_cabida(&pocas);
        assert!(texto.starts_with("no cabe"), "{texto}");
        assert!(texto.contains("solo 20 de 48 capas"), "{texto}");
    }

    /// Un modelo que se carga con capas enteras porque sus expertos no caben en la RAM lo dice.
    #[test]
    fn la_lista_dice_por_que_no_se_mueven_los_expertos() {
        use crate::motor::encaje::pruebas_de_expertos::{gguf_de_expertos, ram, tarjeta};
        let (dir, _ruta) = gguf_de_expertos();
        let lista = |ram_del_equipo| {
            let mut config = toml::from_str::<Config>("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
            config.motor = crate::motor::encaje::pruebas_de_expertos::config_con_expertos(
                crate::config::CapasEnCpu::Auto,
            );
            config.revision.carpeta_de_modelos = dir.path().display().to_string();
            let gpu = tarjeta(8 * 1024 * 1024);
            componer(&reunir(&config, Some(&gpu), ram_del_equipo, &Registro::default()).unwrap())
        };
        let sin_ram = lista(ram(6));
        assert!(
            sin_ram.contains(
                "cabe en parte, 6 de 8 capas en la tarjeta; no se mueven expertos a la RAM porque"
            ),
            "{sin_ram}"
        );
        let con_ram = lista(ram(64));
        assert!(con_ram.contains("cabe con la RAM: 8 de sus 8"), "{con_ram}");
        assert!(!con_ram.contains("no se mueven"), "{con_ram}");
    }

    /// Con patrones en `tensores_en_cpu`, la lista avisa de que sus cifras de RAM no los cuentan.
    #[test]
    fn la_lista_dice_si_las_cifras_de_la_ram_no_cuentan_los_patrones() {
        let lista = |motor: &str| {
            let mut config: Config = toml::from_str(&format!("[motor]\n{motor}\n")).unwrap();
            let carpeta = tempfile::tempdir().unwrap();
            config.revision.carpeta_de_modelos = carpeta.path().display().to_string();
            let gpu = Gpu {
                nombre: "inventada".to_string(),
                vram_total: 1,
                vram_libre: 1,
            };
            componer(&reunir(&config, Some(&gpu), None, &Registro::default()).unwrap())
        };
        assert!(!lista("").contains("tensores_en_cpu"));
        let con_patrones = lista("tensores_en_cpu = [\"attn_q\"]");
        assert!(
            con_patrones
                .contains("sin contar lo que manden a ella los patrones de tensores_en_cpu"),
            "{con_patrones}"
        );
    }

    /// Si lo que falta es RAM, el aviso no habla de los tres cuartos de las capas.
    #[test]
    fn si_a_alguno_le_falta_ram_el_aviso_no_culpa_solo_a_la_tarjeta() {
        let sin_ram = Cabida::NoCabeEnLaRam {
            necesita_mib: 30_000,
            tope_mib: 12_288,
        };
        let faltan = disponibles(vec![
            modelo("a.gguf", Cabida::Nada, &[]),
            modelo("b.gguf", sin_ram, &[]),
        ]);
        let solo_tarjeta = disponibles(vec![modelo("a.gguf", Cabida::Nada, &[])]);
        let terminal =
            |d: &Disponibles| aviso_en_la_terminal(d, QUE_HACER, &AvisoEnElCanal::Publicado);
        for texto in [terminal(&faltan), cuerpo_del_aviso(&faltan, QUE_HACER)] {
            assert!(!texto.contains("tres cuartos"), "{texto}");
            assert!(texto.contains("la RAM"), "{texto}");
        }
        for texto in [
            terminal(&solo_tarjeta),
            cuerpo_del_aviso(&solo_tarjeta, QUE_HACER),
        ] {
            assert!(texto.contains("tres cuartos"), "{texto}");
        }
    }

    #[test]
    fn ninguno_cabe_solo_si_no_hay_uno_que_quepa() {
        let entero = modelo("a.gguf", Cabida::Entero, &[]);
        let en_parte = modelo(
            "b.gguf",
            Cabida::EnParte {
                en_tarjeta: 30,
                total: 40,
            },
            &[],
        );
        let corto = modelo(
            "c.gguf",
            Cabida::Insuficiente {
                en_tarjeta: 29,
                total: 40,
            },
            &[],
        );
        let nada = modelo("d.gguf", Cabida::Nada, &[]);

        assert!(!disponibles(vec![entero, corto.clone()]).ninguno_cabe());
        assert!(!disponibles(vec![en_parte]).ninguno_cabe());
        assert!(disponibles(vec![corto, nada]).ninguno_cabe());
        assert!(disponibles(Vec::new()).ninguno_cabe());
    }

    #[test]
    fn la_lista_dice_de_cada_uno_si_cabe_y_que_clases_atiende() {
        let texto = componer(&disponibles(vec![
            modelo("a.gguf", Cabida::Entero, &["formas", "validaciones"]),
            modelo(
                "b.gguf",
                Cabida::EnParte {
                    en_tarjeta: 35,
                    total: 40,
                },
                &[],
            ),
            modelo(
                "c.gguf",
                Cabida::Insuficiente {
                    en_tarjeta: 20,
                    total: 40,
                },
                &[],
            ),
            modelo("d.gguf", Cabida::NoSeSabe("sin cabecera".to_string()), &[]),
        ]));

        // Con una tarjeta real, la lista decía 39 de 40 y el encaje 33 de 40, sin explicar que la
        // lista cuenta la tarjeta entera libre.
        assert!(texto.starts_with(
            "Modelos disponibles en modelos para RTX de prueba, contando la tarjeta entera libre (la \
             línea Encaje del arranque cuenta la memoria libre de ahora):\n"
        ));
        assert!(texto.contains("- a.gguf: cabe entero; atiende formas, validaciones\n"));
        assert!(texto.contains("- b.gguf: cabe en parte, 35 de 40 capas en la tarjeta\n"));
        assert!(texto.contains("solo 20 de 40 capas en la tarjeta, y hacen falta 30"));
        assert!(texto.contains("- d.gguf: no se sabe si cabe: sin cabecera\n"));
        assert!(componer(&disponibles(Vec::new())).contains("ninguno: la carpeta no tiene modelos"));
    }

    /// Con todas sus capas en la tarjeta no sale «cabe en parte, 40 de 40 capas».
    #[test]
    fn con_todas_sus_capas_en_la_tarjeta_no_dice_que_cabe_en_parte() {
        let texto = texto_de_cabida(&Cabida::EnParte {
            en_tarjeta: 40,
            total: 40,
        });
        assert!(!texto.contains("en parte"), "{texto}");
        assert!(texto.contains("sus 40 capas"), "{texto}");
    }

    #[test]
    fn el_aviso_pide_la_revision_y_no_despierta_a_nadie_por_su_cuenta() {
        let ninguno = disponibles(vec![modelo("c.gguf", Cabida::Nada, &[])]);

        let cuerpo = cuerpo_del_aviso(&ninguno, QUE_HACER);
        assert!(cuerpo.contains("«revisión: buscar»"));
        assert!(crate::protocolo::destinatarios::destinatarios(&cuerpo).is_empty());
        assert!(cuerpo.contains("Ningún modelo de la carpeta de modelos cabe"));
        assert_eq!(asunto_del_aviso(&ninguno), ASUNTO_NINGUNO_CABE);
        assert!(
            aviso_en_la_terminal(&ninguno, QUE_HACER, &AvisoEnElCanal::Publicado)
                .contains("Se ha avisado en el canal")
        );
        assert!(
            aviso_en_la_terminal(&ninguno, QUE_HACER, &AvisoEnElCanal::SinIdentidades)
                .contains("identidades_que_ordenan")
        );
    }

    /// Con la carpeta vacía no se dice «ningún modelo cabe».
    #[test]
    fn sin_modelos_el_aviso_dice_que_no_hay_y_no_que_no_caben() {
        let vacia = disponibles(Vec::new());

        let terminal = aviso_en_la_terminal(&vacia, QUE_HACER, &AvisoEnElCanal::Publicado);
        assert!(
            terminal.contains("No hay ningún modelo en modelos"),
            "{terminal}"
        );
        assert!(!terminal.contains("cabe en"), "{terminal}");
        let cuerpo = cuerpo_del_aviso(&vacia, QUE_HACER);
        assert!(cuerpo.starts_with("No hay ningún modelo"), "{cuerpo}");
        assert!(!cuerpo.contains("Ningún modelo"), "{cuerpo}");
        assert_eq!(asunto_del_aviso(&vacia), ASUNTO_SIN_MODELOS);
    }

    /// Un solo párrafo largo costaba leerlo. Qué pasa, qué hacer y qué se ha hecho en el canal
    /// van en párrafos separados por una línea en blanco.
    #[test]
    fn el_aviso_de_la_terminal_va_en_parrafos() {
        let vacia = disponibles(Vec::new());

        let terminal = aviso_en_la_terminal(&vacia, QUE_HACER, &AvisoEnElCanal::SinIdentidades);

        let parrafos: Vec<&str> = terminal.split("\n\n").collect();
        assert_eq!(parrafos.len(), 3, "{terminal}");
        assert!(
            parrafos[0].starts_with("⚠️ No hay ningún modelo"),
            "{terminal}"
        );
        assert_eq!(parrafos[1], QUE_HACER);
        assert!(
            parrafos[2].starts_with("No se avisa en el canal"),
            "{terminal}"
        );
    }

    /// Un fallo al publicar no es lo mismo que no tener a quién avisar.
    #[test]
    fn un_fallo_al_publicar_se_dice_como_fallo_y_no_como_falta_de_identidades() {
        let ninguno = disponibles(vec![modelo("c.gguf", Cabida::Nada, &[])]);

        let fallo = aviso_en_la_terminal(
            &ninguno,
            QUE_HACER,
            &AvisoEnElCanal::NoPublicado("disco lleno".to_string()),
        );
        assert!(
            fallo.contains("No se pudo avisar en el canal: disco lleno."),
            "{fallo}"
        );
        assert!(!fallo.contains("identidades_que_ordenan"), "{fallo}");
    }

    #[test]
    fn cada_modelo_atiende_las_clases_en_que_lo_elige_el_ciclo() {
        use crate::banco::resultados::FilaDeDesempeno;
        use crate::registro::modelo::pruebas::entrada_de_ejemplo;
        use crate::registro::modelo::{CodigoPuntuadoCon, EntradaDeModelo, NotaDeClase};
        const TARJETA: &str = "RTX de prueba";
        let modelo = |nombre: &str, nota: f64, en_diagnostico: f64| -> EntradaDeModelo {
            let mut e = entrada_de_ejemplo();
            e.nombre = nombre.into();
            e.tarjeta = TARJETA.into();
            e.retirado_el = None;
            e.codigo_puntuado_con = Some(CodigoPuntuadoCon::PruebasOcultas);
            e.clase = FILAS_DE_DESEMPENO
                .iter()
                .map(|&clase| NotaDeClase {
                    clase,
                    nota: Some(if clase == FilaDeDesempeno::Diagnostico {
                        en_diagnostico
                    } else {
                        nota
                    }),
                    inventados: 0,
                    tokens_por_segundo: Some(10.0),
                })
                .collect();
            e
        };
        let registro = Registro {
            modelo: vec![modelo("a", 4.0, 1.0), modelo("b", 1.0, 4.5)],
        };
        let en_modelos = vec![("a.gguf".to_string(), 1), ("b.gguf".to_string(), 1)];

        let todo = &crate::revision::propuesta::lo_carga_todo;
        let de_b = clases_que_atiende(&registro, "b.gguf", TARJETA, &en_modelos, None, todo);
        let de_a = clases_que_atiende(&registro, "a.gguf", TARJETA, &en_modelos, None, todo);

        assert_eq!(de_b, ["diagnostico"]);
        assert_eq!(de_a.len(), FILAS_DE_DESEMPENO.len() - 1, "{de_a:?}");
        assert!(!de_a.contains(&"diagnostico".to_string()));
        assert!(
            clases_que_atiende(&registro, "a.gguf", "otra", &en_modelos, None, todo).is_empty()
        );
        // Si el motor instalado no carga «b», «a» atiende también su clase.
        let sin_b = |nombre: &str| nombre != "b";
        let de_a_sin_b =
            clases_que_atiende(&registro, "a.gguf", TARJETA, &en_modelos, None, &sin_b);
        assert_eq!(de_a_sin_b.len(), FILAS_DE_DESEMPENO.len(), "{de_a_sin_b:?}");
    }

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre, medido después
    /// y peor que «n». La lista no le da a este las clases que gana el configurado: dice cuál se usa. Si
    /// el del configurado falta, cuenta el de la carpeta, y gana «n».
    #[test]
    fn las_clases_del_configurado_no_se_le_dan_a_otro_con_su_nombre() {
        use crate::registro::modelo::pruebas::entrada_de_ejemplo;
        use crate::registro::modelo::Origen;
        let raiz = tempfile::tempdir().unwrap();
        for (carpeta, contenido) in [("modelos", "uno"), ("otra", "uno más grande")] {
            std::fs::create_dir(raiz.path().join(carpeta)).unwrap();
            std::fs::write(raiz.path().join(carpeta).join("m.gguf"), contenido).unwrap();
        }
        std::fs::write(raiz.path().join("modelos/n.gguf"), "otro").unwrap();
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"otra/m.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let medida = |nombre: &str, dia: u8, nota: f64, tamano: u64| {
            let mut e = entrada_de_ejemplo();
            e.nombre = nombre.into();
            e.medido_el = format!("2026-12-0{dia} 10:00");
            for clase in &mut e.clase {
                clase.nota = Some(nota);
            }
            for familia in [
                &mut e.familias.oficio,
                &mut e.familias.criterio,
                &mut e.familias.uso,
            ] {
                *familia = Some(nota);
            }
            e.origen = Some(Origen {
                repositorio: "r".into(),
                fichero: format!("{nombre}.gguf"),
                tamano: Some(tamano),
                partes: None,
            });
            e
        };
        let registro = Registro {
            modelo: vec![
                medida("m", 1, 4.0, 15),
                medida("m", 2, 1.0, 3),
                medida("n", 2, 2.0, 4),
            ],
        };
        let tarjeta = Gpu {
            nombre: entrada_de_ejemplo().tarjeta,
            vram_total: 1,
            vram_libre: 1,
        };
        for falta in [false, true] {
            if falta {
                std::fs::remove_file(raiz.path().join("otra/m.gguf")).unwrap();
            }
            let disponibles = reunir(&config, Some(&tarjeta), None, &registro).unwrap();
            let texto = componer(&disponibles);
            let linea_de = |cual: &str| {
                let de_ese = |linea: &&str| linea.starts_with(&format!("- {cual}.gguf"));
                texto.lines().find(de_ese).unwrap_or_default()
            };
            let el_que_se_usa = "se carga el modelo configurado, «";
            assert_eq!(linea_de("m").contains(el_que_se_usa), !falta, "{texto}");
            assert_eq!(linea_de("m").contains("»; atiende "), !falta, "{texto}");
            assert_eq!(linea_de("m").contains("; atiende "), !falta, "{texto}");
            assert_eq!(linea_de("n").contains("; atiende "), falta, "{texto}");
            assert!(!linea_de("n").contains(el_que_se_usa), "{texto}");
        }
    }

    #[test]
    fn solo_los_gguf_son_modelos() {
        assert!(es_modelo("a.gguf"));
        assert!(es_modelo("A.GGUF"));
        assert!(!es_modelo("a.gguf.part"));
        assert!(!es_modelo("probados.toml"));
    }
}
