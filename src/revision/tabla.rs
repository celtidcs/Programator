//! La tabla de modelos para este equipo: qué modelos de Hugging Face admiten herramientas, si
//! caben, su licencia y lo que el banco midió de cada uno.
//!
//! Lo que se mide fuera —la tarjeta, la hora, el registro— llega en [`Entorno`], y Hugging Face
//! llega como un [`CatalogoDeModelos`], para que esto se pruebe sin red, GPU ni reloj. Lo que se
//! pide a Hugging Face se guarda en `modelos.toml`; `modelos.md` se compone cada vez con lo de este
//! equipo, para que una tabla guardada salga al día de lo que el banco ha medido desde entonces.

pub mod consulta;
pub mod filas;
pub mod filtros;
pub mod lista;
pub mod medido;
pub mod muestreo;
pub mod redaccion;

use std::path::{Path, PathBuf};

use crate::calendario::FechaHora;

use self::filas::{agrupar, donde_cabe, en_que_destaca, DondeCabe};
use self::filtros::{clase_de_licencia, nota_de_tarea, ClaseDeLicencia, NotaDeTarea};
use self::lista::{
    FicheroGuardado, ListaDeModelos, ModeloGuardado, FORMATO_DE_LA_HECHURA,
    NOMBRE_DE_LA_LISTA_DE_MODELOS,
};
use self::medido::{lo_medido, FicheroDeLaFila, Medido};
use super::buscar::CARPETA_DE_RESPUESTAS;
use super::catalogo::CatalogoDeModelos;
use super::config::ConfigRevision;
use super::mes;
use super::motor_del_equipo::{MotorDelEquipo, Reconocimiento};
use super::propuesta::{el_que_quedaria_por_defecto, Entrada};
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::registro::modelo::Registro;

/// La carpeta de la tabla, dentro de la de revisiones.
pub const CARPETA_DE_LA_TABLA: &str = "modelos";
/// La tabla para leerla.
pub const NOMBRE_DE_LA_TABLA: &str = "modelos.md";

/// Lo que la tabla necesita del mundo.
pub struct Entorno<'a> {
    pub catalogo: &'a dyn CatalogoDeModelos,
    pub carpeta_de_revisiones: PathBuf,
    pub registro: &'a Registro,
    pub equipo: Equipo,
    /// Los GGUF de la carpeta de modelos, con su tamaño en bytes.
    pub en_modelos: Vec<(String, u64)>,
    /// La carpeta de modelos, para leer la cabecera de lo que el banco midió.
    pub carpeta_de_modelos: PathBuf,
    /// El nombre, sin extensión, del modelo de la configuración.
    pub modelo_en_uso: Option<String>,
    pub ahora: FechaHora,
    /// El motor instalado: la tabla dice qué arquitecturas reconoce y no elige lo que no carga.
    pub motor: &'a MotorDelEquipo,
}

/// Lo que cuenta de este equipo para saber dónde cabe cada fichero.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Equipo {
    /// El nombre de la tarjeta medida, para buscar lo que el banco midió en ella.
    pub tarjeta: Option<String>,
    /// Lo que cabe entero en la tarjeta (`candidatos::cabe_en_la_tarjeta_mib`), en MiB.
    pub en_la_tarjeta_mib: Option<u64>,
    /// El tope de RAM que vale en este equipo, en MiB. Sin él, no hay tope.
    pub tope_de_ram_mib: Option<u64>,
}

/// De dónde salió la tabla que se enseña.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeDonde {
    /// Se acaba de pedir a Hugging Face.
    Nueva,
    /// La guardada, que aún no tiene `refrescar_tabla_cada_dias`.
    Guardada,
    /// Tocaba refrescarla, pero Hugging Face no contestó: se queda la guardada.
    AnteriorPorFallo(String),
}

/// Una fila de la tabla: un fichero de un repositorio, con lo que se dice de él en este equipo.
#[derive(Debug, Clone, PartialEq)]
pub struct FilaDeLaTabla<'a> {
    pub modelo: &'a ModeloGuardado,
    pub fichero: &'a FicheroGuardado,
    /// `None` sin tarjeta medida, sin tamaño, o si el fichero está partido.
    pub donde: Option<DondeCabe>,
    pub destaca_en: Vec<String>,
    pub licencia: ClaseDeLicencia,
    pub nota: Option<NotaDeTarea>,
    pub medido: Option<Medido>,
    /// Si el motor instalado reconoce su arquitectura, otra compilación comprobada o ninguna;
    /// `None` si no se sabe.
    pub motor: Option<Reconocimiento>,
    /// El modelo que la revisión dejaría por defecto en esta tarjeta. Nunca uno que el motor
    /// instalado no carga.
    pub elegido: bool,
}

/// Lo que se cuenta de la tabla en la terminal y en el canal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resumen {
    pub repositorios: usize,
    pub filas: usize,
    pub enteros: usize,
    pub con_ram: usize,
    /// Los ficheros de la tabla que el banco ha medido en esta tarjeta.
    pub medidos: usize,
    /// El repositorio y el fichero del elegido.
    pub elegido: Option<(String, String)>,
}

/// Lo que dejó pedir la tabla.
#[derive(Debug, Clone, PartialEq)]
pub struct TablaHecha {
    pub ruta: PathBuf,
    pub resumen: Resumen,
    pub de_donde: DeDonde,
    pub hecha_el: String,
    pub sin_pedir: Vec<String>,
    /// La lista de la que sale la tabla, para la revisión mensual.
    pub lista: ListaDeModelos,
}

/// Da la tabla: la guardada si es reciente; si no, la pide a Hugging Face y, si no contesta, se
/// queda con la guardada. Sin tabla guardada y sin respuesta, el error de Hugging Face. Una
/// `modelos.toml` que no se entiende cuenta como si no la hubiera: se aparta al guardar la nueva.
pub fn pedir(config: &ConfigRevision, entorno: &Entorno) -> Resultado<TablaHecha> {
    let carpeta = entorno.carpeta_de_revisiones.join(CARPETA_DE_LA_TABLA);
    let anterior = leer_la_guardada(&carpeta);
    let (lista, de_donde) = match anterior {
        Some(guardada) if es_reciente(&guardada, entorno.ahora, config) => {
            (guardada, DeDonde::Guardada)
        }
        anterior => {
            let hecha_el = entorno.ahora.strftime(FORMATO_DE_LA_HECHURA).to_string();
            match consulta::consultar(entorno.catalogo, config, anterior.as_ref(), hecha_el) {
                Ok(nueva) => {
                    guardar(&carpeta, &nueva, entorno.ahora)?;
                    (nueva.lista, DeDonde::Nueva)
                }
                Err(fallo) => match anterior {
                    Some(guardada) => (guardada, DeDonde::AnteriorPorFallo(texto_del(&fallo))),
                    None => return Err(fallo),
                },
            }
        }
    };
    let grupos = componer_filas(&lista, config, entorno);
    let texto = redaccion::componer(
        &grupos,
        &lista,
        &de_donde,
        &entorno.equipo,
        entorno.motor.instalada(),
        config,
    );
    ficheros::crear_carpeta(&carpeta)?;
    let ruta = carpeta.join(NOMBRE_DE_LA_TABLA);
    ficheros::escribir(&ruta, &texto)?;
    let resumen = resumir(&grupos);
    drop(grupos);
    Ok(TablaHecha {
        ruta,
        resumen,
        de_donde,
        hecha_el: lista.hecha_el.clone(),
        sin_pedir: lista.sin_pedir.clone(),
        lista,
    })
}

/// La causa de un error sin su envoltorio, para decirla en la tabla.
fn texto_del(fallo: &Error) -> String {
    match fallo {
        Error::Revision(causa) => causa.clone(),
        otro => otro.to_string(),
    }
}

fn leer_la_guardada(carpeta: &Path) -> Option<ListaDeModelos> {
    let ruta = carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS);
    let texto = ficheros::leer(&ruta).ok()?;
    lista::leer(&texto).ok()
}

/// Si la tabla guardada tiene menos de `refrescar_tabla_cada_dias`. Con 0, ninguna lo es; una con
/// la hora en el futuro, o que no se entiende, tampoco.
pub fn es_reciente(lista: &ListaDeModelos, ahora: FechaHora, config: &ConfigRevision) -> bool {
    let Ok(hecha) = crate::calendario::leer(&lista.hecha_el, FORMATO_DE_LA_HECHURA) else {
        return false;
    };
    let edad = ahora.duration_since(hecha);
    edad >= crate::calendario::Lapso::ZERO
        && edad < crate::calendario::dias(i64::from(config.refrescar_tabla_cada_dias))
}

/// Aparta la tabla anterior con su hora y deja la nueva con las respuestas de Hugging Face.
fn guardar(carpeta: &Path, nueva: &consulta::Consulta, ahora: FechaHora) -> Resultado<()> {
    ficheros::crear_carpeta(carpeta)?;
    mes::apartar_lo_anterior(
        carpeta,
        NOMBRE_DE_LA_LISTA_DE_MODELOS,
        &[NOMBRE_DE_LA_TABLA, CARPETA_DE_RESPUESTAS],
        ahora,
    )?;
    let respuestas = carpeta.join(CARPETA_DE_RESPUESTAS);
    ficheros::crear_carpeta(&respuestas)?;
    for (nombre, texto) in &nueva.respuestas {
        ficheros::escribir(&respuestas.join(nombre), texto)?;
    }
    ficheros::escribir(
        &carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
        &lista::escribir(&nueva.lista)?,
    )
}

/// Las filas de la tabla, agrupadas por modelo base, con lo que se dice de cada una en este equipo.
pub fn componer_filas<'a>(
    lista: &'a ListaDeModelos,
    config: &ConfigRevision,
    entorno: &Entorno,
) -> Vec<(String, Vec<FilaDeLaTabla<'a>>)> {
    let tarjeta = entorno.equipo.tarjeta.as_deref();
    let lo_carga = |nombre: &str| {
        entorno
            .motor
            .carga_el_modelo(&entorno.carpeta_de_modelos, &entorno.en_modelos, nombre)
    };
    let elegido = tarjeta.and_then(|tarjeta| {
        el_que_quedaria_por_defecto(&Entrada {
            registro: entorno.registro,
            tarjeta,
            en_modelos: &entorno.en_modelos,
            modelo_en_uso: entorno.modelo_en_uso.as_deref(),
            lo_carga: &lo_carga,
        })
    });
    let mut filas = Vec::new();
    for modelo in &lista.modelos {
        let motor = entorno.motor.arquitectura(modelo.arquitectura.as_deref());
        for fichero in &modelo.ficheros {
            let medido = lo_medido(
                entorno.registro,
                tarjeta,
                &FicheroDeLaFila {
                    repositorio: &modelo.repositorio,
                    fichero: &fichero.nombre,
                    huella_sha256: fichero.huella_sha256.as_deref(),
                },
            );
            let es_el_elegido = medido
                .as_ref()
                .is_some_and(|m| elegido.as_deref() == Some(m.nombre.as_str()))
                && lo_carga_su_arquitectura(motor);
            filas.push(FilaDeLaTabla {
                modelo,
                fichero,
                donde: donde(fichero, &entorno.equipo),
                destaca_en: en_que_destaca(&modelo.etiquetas, &config.destaca_en),
                licencia: clase_de_licencia(modelo.licencia.as_deref(), config),
                nota: nota_de_tarea(modelo.tarea.as_deref()),
                medido,
                motor,
                elegido: es_el_elegido,
            });
        }
    }
    agrupar(
        filas,
        |fila| fila.modelo.modelo_base.as_str(),
        |fila| fila.modelo.me_gusta.unwrap_or(0),
    )
}

/// Si, por lo que dice el catálogo de su arquitectura, el motor instalado puede cargar la fila. Lo
/// que no se sabe no se da por desconocido.
fn lo_carga_su_arquitectura(motor: Option<Reconocimiento>) -> bool {
    matches!(motor, None | Some(Reconocimiento::ElInstalado))
}

/// Cuántos ficheros de la tabla caben enteros en la tarjeta de `equipo`, para el recordatorio.
pub fn cuantos_caben_enteros(lista: &ListaDeModelos, equipo: &Equipo) -> usize {
    lista
        .modelos
        .iter()
        .flat_map(|modelo| &modelo.ficheros)
        .filter(|fichero| donde(fichero, equipo) == Some(DondeCabe::EnteroEnLaTarjeta))
        .count()
}

/// La tabla guardada en `carpeta_de_revisiones`, si la hay y se entiende.
pub fn la_guardada(carpeta_de_revisiones: &Path) -> Option<ListaDeModelos> {
    leer_la_guardada(&carpeta_de_revisiones.join(CARPETA_DE_LA_TABLA))
}

fn donde(fichero: &FicheroGuardado, equipo: &Equipo) -> Option<DondeCabe> {
    if fichero.partes.is_some() {
        return None;
    }
    Some(donde_cabe(
        fichero.tamano?,
        equipo.en_la_tarjeta_mib?,
        equipo.tope_de_ram_mib,
    ))
}

fn resumir(grupos: &[(String, Vec<FilaDeLaTabla>)]) -> Resumen {
    let filas: Vec<&FilaDeLaTabla> = grupos.iter().flat_map(|(_, filas)| filas).collect();
    let mut repositorios: Vec<&str> = filas
        .iter()
        .map(|f| f.modelo.repositorio.as_str())
        .collect();
    repositorios.sort_unstable();
    repositorios.dedup();
    Resumen {
        repositorios: repositorios.len(),
        filas: filas.len(),
        enteros: filas
            .iter()
            .filter(|f| f.donde == Some(DondeCabe::EnteroEnLaTarjeta))
            .count(),
        con_ram: filas
            .iter()
            .filter(|f| {
                matches!(
                    f.donde,
                    Some(DondeCabe::ConRam { .. } | DondeCabe::EnParteSinTope { .. })
                )
            })
            .count(),
        medidos: filas.iter().filter(|f| f.medido.is_some()).count(),
        elegido: filas
            .iter()
            .find(|f| f.elegido)
            .map(|f| (f.modelo.repositorio.clone(), f.fichero.nombre.clone())),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::compatibilidad::instalado::pruebas_apoyo::modelo as gguf_de_juguete;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::NotasDeFamilia;
    use crate::revision::catalogo::{leer_lista, url_de_lista, Pagina};
    use crate::revision::motor_del_equipo::pruebas_apoyo::{motor_b1, numero};
    use crate::revision::pruebas_comunes::{CatalogoFalso, GIB, TARJETA};
    use crate::revision::tabla::lista::pruebas::{fichero, modelo};

    const API: &str = "https://huggingface.co/api";
    const LISTA_MISTRALAI: &str = include_str!("pruebas/lista-mistralai.json");

    fn las_28_20() -> FechaHora {
        crate::calendario::leer("2026-11-28T20:00:00", FORMATO_DE_LA_HECHURA).unwrap()
    }

    fn config() -> ConfigRevision {
        ConfigRevision {
            procedencias: vec!["mistralai".into()],
            ..ConfigRevision::default()
        }
    }

    fn con_mistralai() -> CatalogoFalso {
        let mut catalogo = CatalogoFalso::default();
        catalogo.paginas.insert(
            url_de_lista(API, "mistralai", 15),
            Pagina {
                modelos: leer_lista(LISTA_MISTRALAI).unwrap(),
                en_bruto: LISTA_MISTRALAI.into(),
                siguiente: None,
                cuota_restante: Some(499),
            },
        );
        catalogo
    }

    fn entorno<'a>(
        catalogo: &'a CatalogoFalso,
        carpeta: &Path,
        registro: &'a Registro,
        ahora: FechaHora,
    ) -> Entorno<'a> {
        Entorno {
            catalogo,
            carpeta_de_revisiones: carpeta.to_path_buf(),
            registro,
            equipo: Equipo {
                tarjeta: Some(TARJETA.into()),
                en_la_tarjeta_mib: Some(16 * 1024),
                tope_de_ram_mib: Some(8 * 1024),
            },
            en_modelos: Vec::new(),
            carpeta_de_modelos: carpeta.join("modelos"),
            modelo_en_uso: None,
            ahora,
            // Sin motor que preguntar; una prueba que lo necesite pone el suyo. Se suelta para
            // toda la prueba: es pequeño y la prueba termina enseguida.
            motor: Box::leak(Box::new(MotorDelEquipo::del_binario(None))),
        }
    }

    fn guardada(carpeta: &Path, hecha_el: &str) {
        let lista = ListaDeModelos {
            hecha_el: hecha_el.into(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "guardado/Modelo-GGUF",
                vec![fichero("Modelo-Q4_K_M.gguf", Some("ab"), Some(5 * GIB))],
            )],
        };
        let tabla = carpeta.join(CARPETA_DE_LA_TABLA);
        ficheros::crear_carpeta(&tabla).unwrap();
        ficheros::escribir(
            &tabla.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
            &lista::escribir(&lista).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn t9_sin_tabla_guardada_se_pide_y_se_guarda_con_sus_respuestas() {
        let carpeta = tempfile::tempdir().unwrap();
        let catalogo = con_mistralai();
        let registro = Registro::default();
        let hecha = pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, las_28_20()),
        )
        .unwrap();
        assert_eq!(hecha.de_donde, DeDonde::Nueva);
        assert_eq!(hecha.hecha_el, "2026-11-28T20:00:00");
        let tabla = carpeta.path().join(CARPETA_DE_LA_TABLA);
        assert!(tabla.join(NOMBRE_DE_LA_TABLA).is_file());
        assert!(tabla.join(NOMBRE_DE_LA_LISTA_DE_MODELOS).is_file());
        assert!(tabla
            .join(CARPETA_DE_RESPUESTAS)
            .join("lista-mistralai-1.json")
            .is_file());
        assert_eq!(hecha.resumen.repositorios, 2);
    }

    #[test]
    fn t9_una_tabla_de_menos_dias_se_reutiliza_sin_preguntar_nada() {
        let carpeta = tempfile::tempdir().unwrap();
        guardada(carpeta.path(), "2026-11-22T21:00:00");
        let catalogo = con_mistralai();
        let registro = Registro::default();
        let hecha = pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, las_28_20()),
        )
        .unwrap();
        assert_eq!(hecha.de_donde, DeDonde::Guardada);
        assert!(catalogo.pedidos.borrow().is_empty());
        assert_eq!(hecha.resumen.repositorios, 1);
        assert!(carpeta
            .path()
            .join(CARPETA_DE_LA_TABLA)
            .join(NOMBRE_DE_LA_TABLA)
            .is_file());
    }

    #[test]
    fn t9_una_mas_vieja_se_refresca_y_la_anterior_se_aparta_entera() {
        let carpeta = tempfile::tempdir().unwrap();
        let catalogo = con_mistralai();
        let registro = Registro::default();
        let hace_una_semana =
            crate::calendario::leer("2026-11-21T19:00:00", FORMATO_DE_LA_HECHURA).unwrap();
        pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, hace_una_semana),
        )
        .unwrap();
        let hecha = pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, las_28_20()),
        )
        .unwrap();
        assert_eq!(hecha.de_donde, DeDonde::Nueva);
        let tabla = carpeta.path().join(CARPETA_DE_LA_TABLA);
        let nombres: Vec<String> = std::fs::read_dir(&tabla)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        // La lista, la tabla y las respuestas de antes, con la hora en el nombre.
        assert_eq!(
            nombres.iter().filter(|n| n.contains("200000")).count(),
            3,
            "{nombres:?}"
        );
    }

    #[test]
    fn t9_sin_red_se_queda_la_anterior_y_lo_dice() {
        let carpeta = tempfile::tempdir().unwrap();
        guardada(carpeta.path(), "2026-11-01T20:00:00");
        let catalogo = CatalogoFalso::default();
        let registro = Registro::default();
        let hecha = pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, las_28_20()),
        )
        .unwrap();
        assert!(
            matches!(&hecha.de_donde, DeDonde::AnteriorPorFallo(causa) if causa.contains("sin red")),
            "{:?}",
            hecha.de_donde
        );
        assert_eq!(hecha.hecha_el, "2026-11-01T20:00:00");
    }

    #[test]
    fn t9_sin_red_y_sin_tabla_es_un_error() {
        let carpeta = tempfile::tempdir().unwrap();
        let catalogo = CatalogoFalso::default();
        let registro = Registro::default();
        assert!(pedir(
            &config(),
            &entorno(&catalogo, carpeta.path(), &registro, las_28_20())
        )
        .is_err());
    }

    #[test]
    fn t9_con_cero_dias_siempre_se_refresca_y_en_el_futuro_tambien() {
        let lista = |hecha_el: &str| ListaDeModelos {
            hecha_el: hecha_el.into(),
            ..ListaDeModelos::default()
        };
        let cero = ConfigRevision {
            refrescar_tabla_cada_dias: 0,
            ..ConfigRevision::default()
        };
        assert!(!es_reciente(
            &lista("2026-11-28T20:00:00"),
            las_28_20(),
            &cero
        ));
        let siete = ConfigRevision::default();
        assert!(es_reciente(
            &lista("2026-11-21T20:00:01"),
            las_28_20(),
            &siete
        ));
        assert!(!es_reciente(
            &lista("2026-11-21T20:00:00"),
            las_28_20(),
            &siete
        ));
        assert!(!es_reciente(
            &lista("2026-11-29T20:00:00"),
            las_28_20(),
            &siete
        ));
        assert!(!es_reciente(&lista("ayer"), las_28_20(), &siete));
    }

    #[test]
    fn t5_t7_cada_fila_dice_donde_cabe_y_el_medido_sale_elegido() {
        let mut medido = entrada_de_ejemplo();
        medido.nombre = "Modelo-Q4_K_M".into();
        medido.tarjeta = TARJETA.into();
        medido.huella_sha256 = "ab".into();
        medido.familias = NotasDeFamilia {
            oficio: Some(4.0),
            criterio: Some(4.0),
            uso: Some(4.0),
        };
        let registro = Registro {
            modelo: vec![medido],
        };
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/Modelo-GGUF",
                vec![
                    fichero("Modelo-Q4_K_M.gguf", Some("ab"), Some(5 * GIB)),
                    fichero("Modelo-Q8_0.gguf", Some("cd"), Some(20 * GIB)),
                    fichero("Modelo-F32.gguf", Some("ef"), Some(40 * GIB)),
                ],
            )],
        };
        let catalogo = CatalogoFalso::default();
        let carpeta = tempfile::tempdir().unwrap();
        let mut entorno = entorno(&catalogo, carpeta.path(), &registro, las_28_20());
        entorno.en_modelos = vec![("Modelo-Q4_K_M.gguf".into(), 5 * GIB)];
        let grupos = componer_filas(&lista, &ConfigRevision::default(), &entorno);
        let filas = &grupos[0].1;
        assert_eq!(filas[0].donde, Some(DondeCabe::EnteroEnLaTarjeta));
        assert_eq!(filas[1].donde, Some(DondeCabe::ConRam { en_ram_mib: 4096 }));
        assert_eq!(
            filas[2].donde,
            Some(DondeCabe::NoCabe {
                falta_mib: 40 * 1024 - 16 * 1024 - 8 * 1024
            })
        );
        assert!(filas[0].elegido && filas[0].medido.is_some());
        assert!(!filas[1].elegido && filas[1].medido.is_none());
        let resumen = resumir(&grupos);
        assert_eq!((resumen.enteros, resumen.con_ram), (1, 1));
        assert_eq!(resumen.medidos, 1);
        assert_eq!(
            resumen.elegido,
            Some(("a/Modelo-GGUF".into(), "Modelo-Q4_K_M.gguf".into()))
        );
    }

    #[test]
    fn t13_el_recordatorio_cuenta_los_que_caben_enteros_y_no_los_partidos() {
        let mut partido = fichero("p-00001-of-00002.gguf", None, Some(GIB));
        partido.partes = Some(2);
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![
                    fichero("b-Q4_K_M.gguf", Some("ab"), Some(5 * GIB)),
                    fichero("b-Q8_0.gguf", Some("cd"), Some(20 * GIB)),
                    partido,
                ],
            )],
        };
        let equipo = Equipo {
            tarjeta: Some(TARJETA.into()),
            en_la_tarjeta_mib: Some(16 * 1024),
            tope_de_ram_mib: None,
        };
        assert_eq!(cuantos_caben_enteros(&lista, &equipo), 1);
        assert_eq!(cuantos_caben_enteros(&lista, &Equipo::default()), 0);
    }

    #[test]
    fn t13_la_tabla_guardada_se_lee_si_la_hay() {
        let carpeta = tempfile::tempdir().unwrap();
        assert_eq!(la_guardada(carpeta.path()), None);
        guardada(carpeta.path(), "2026-11-22T21:00:00");
        assert_eq!(
            la_guardada(carpeta.path()).map(|l| l.hecha_el),
            Some("2026-11-22T21:00:00".into())
        );
    }

    #[test]
    fn t7_sin_tarjeta_no_hay_donde_ni_medido_ni_elegido() {
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo(
                "a/b",
                vec![fichero("b-Q4_K_M.gguf", Some("ab"), Some(GIB))],
            )],
        };
        let catalogo = CatalogoFalso::default();
        let carpeta = tempfile::tempdir().unwrap();
        let registro = Registro::default();
        let mut entorno = entorno(&catalogo, carpeta.path(), &registro, las_28_20());
        entorno.equipo = Equipo::default();
        let grupos = componer_filas(&lista, &ConfigRevision::default(), &entorno);
        let fila = &grupos[0].1[0];
        assert_eq!((fila.donde, fila.elegido), (None, false));
        assert_eq!(fila.medido, None);
    }

    /// Un modelo medido en esta tarjeta, con buenas notas, para que la revisión lo eligiera.
    fn medido_aqui(nombre: &str, huella: &str) -> Registro {
        let mut medido = entrada_de_ejemplo();
        medido.nombre = nombre.into();
        medido.tarjeta = TARJETA.into();
        medido.huella_sha256 = huella.into();
        medido.familias = NotasDeFamilia {
            oficio: Some(4.0),
            criterio: Some(4.0),
            uso: Some(4.0),
        };
        Registro {
            modelo: vec![medido],
        }
    }

    /// Un repositorio con un fichero y la arquitectura que da Hugging Face.
    fn de_arquitectura(repositorio: &str, arquitectura: &str, nombre: &str) -> ModeloGuardado {
        let mut guardado = modelo(
            repositorio,
            vec![fichero(nombre, Some(&format!("h-{nombre}")), Some(GIB))],
        );
        guardado.arquitectura = Some(arquitectura.into());
        guardado
    }

    /// Cada fila dice si su arquitectura la reconoce el motor instalado, otra compilación
    /// comprobada o ninguna; y lo medido que el motor instalado no carga no sale elegido.
    #[test]
    fn cada_fila_dice_quien_reconoce_su_arquitectura_y_no_elige_lo_que_no_carga() {
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![
                de_arquitectura("a/Nuevo", "gemma9", "Nuevo-Q4_K_M.gguf"),
                de_arquitectura("b/Viejo", "llama", "Viejo-Q4_K_M.gguf"),
                de_arquitectura("c/Raro", "qwen5", "Raro-Q4_K_M.gguf"),
            ],
        };
        let registro = medido_aqui("Nuevo-Q4_K_M", "h-Nuevo-Q4_K_M.gguf");
        let catalogo = CatalogoFalso::default();
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_b1();
        let mut entorno = entorno(&catalogo, carpeta.path(), &registro, las_28_20());
        entorno.motor = &motor;
        entorno.en_modelos = vec![("Nuevo-Q4_K_M.gguf".into(), GIB)];
        let grupos = componer_filas(&lista, &ConfigRevision::default(), &entorno);
        let filas: Vec<&FilaDeLaTabla> = grupos.iter().flat_map(|(_, f)| f).collect();
        let de = |nombre: &str| {
            filas
                .iter()
                .find(|f| f.fichero.nombre == nombre)
                .copied()
                .unwrap()
        };
        assert_eq!(
            de("Nuevo-Q4_K_M.gguf").motor,
            Some(Reconocimiento::OtraCompilacion(numero("b2")))
        );
        assert_eq!(
            de("Viejo-Q4_K_M.gguf").motor,
            Some(Reconocimiento::ElInstalado)
        );
        assert_eq!(de("Raro-Q4_K_M.gguf").motor, Some(Reconocimiento::Ninguna));
        assert!(de("Nuevo-Q4_K_M.gguf").medido.is_some());
        assert!(
            !de("Nuevo-Q4_K_M.gguf").elegido,
            "el motor instalado no carga su arquitectura"
        );
    }

    /// Lo medido cuyo fichero, en la carpeta de modelos, el motor instalado no carga (por su
    /// pre-tokenizador) no sale elegido, aunque el catálogo dé una arquitectura que reconoce.
    #[test]
    fn lo_medido_cuyo_fichero_no_carga_el_motor_no_sale_elegido() {
        let lista = ListaDeModelos {
            hecha_el: String::new(),
            sin_pedir: Vec::new(),
            modelos: vec![de_arquitectura("b/Viejo", "llama", "Viejo-Q4_K_M.gguf")],
        };
        let registro = medido_aqui("Viejo-Q4_K_M", "h-Viejo-Q4_K_M.gguf");
        let catalogo = CatalogoFalso::default();
        let carpeta = tempfile::tempdir().unwrap();
        let modelos = carpeta.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        let (_d, juguete) = gguf_de_juguete("llama", "qwen4");
        std::fs::copy(&juguete, modelos.join("Viejo-Q4_K_M.gguf")).unwrap();
        let motor = motor_b1();
        let mut entorno = entorno(&catalogo, carpeta.path(), &registro, las_28_20());
        entorno.en_modelos = vec![("Viejo-Q4_K_M.gguf".into(), GIB)];
        let sin_motor = componer_filas(&lista, &ConfigRevision::default(), &entorno);
        assert!(
            sin_motor[0].1[0].elegido,
            "sin motor que mirar, sale elegido"
        );
        entorno.motor = &motor;
        let con_motor = componer_filas(&lista, &ConfigRevision::default(), &entorno);
        assert_eq!(con_motor[0].1[0].motor, Some(Reconocimiento::ElInstalado));
        assert!(!con_motor[0].1[0].elegido, "su pre-tokenizador no lo carga");
    }
}
