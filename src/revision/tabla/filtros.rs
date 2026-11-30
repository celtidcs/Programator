//! Qué modelos de la lista entran en la tabla y con qué licencia (apartados 4.1 y 4.3).
//!
//! Puro: recibe un modelo ya leído y la configuración, y no toca red, disco ni reloj.

use crate::revision::catalogo::ModeloDeLaLista;
use crate::revision::config::ConfigRevision;

/// Lo que nombra una plantilla de chat que sabe pasar herramientas al modelo: la variable `tools`
/// de las plantillas Jinja que `llama-server --jinja` aplica. Contrastado el 28/11/2026 con los
/// 135 GGUF de las procedencias de fábrica (según la especificación de la 1.4.0).
const PALABRA_DE_HERRAMIENTAS: &str = "tools";
/// La licencia que Hugging Face pone cuando la del modelo no está en su tabla: el nombre propio va
/// en `license_name` (https://huggingface.co/docs/hub/repositories-licenses).
const LICENCIA_PROPIA: &str = "other";
/// La tarea de los modelos que también ven imágenes.
const TAREA_DE_IMAGEN_Y_TEXTO: &str = "image-text-to-text";
/// La tarea de los que también entienden imágenes o sonido, como Gemma 4.
const TAREA_DE_CUALQUIER_ENTRADA: &str = "any-to-any";

/// Cómo sale la licencia de un modelo en la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaseDeLicencia {
    Libre,
    ConCondiciones,
    /// Sin licencia declarada, o con una que no está en ninguna lista.
    SinClasificar,
    Excluida,
}

/// Lo que se avisa de un modelo que hace algo más que texto: Programator solo usa su texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotaDeTarea {
    VeImagenes,
    EntiendeImagenesOSonido,
}

/// Un modelo que entra en la tabla, con lo que hay que decir de él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admitido {
    pub licencia: ClaseDeLicencia,
    /// El nombre de la licencia tal como se compara y se escribe: `license_name` si es `other`.
    pub nombre_de_licencia: Option<String>,
    pub nota: Option<NotaDeTarea>,
}

/// Por qué un modelo de la lista no entra en la tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotivoDeFuera {
    /// Su autor no está en `[revision] procedencias`.
    Procedencia,
    /// Hace falta cuenta, o aceptar condiciones, para bajarlo.
    Cerrado,
    /// Su `pipeline_tag` no está en `[revision] tareas_admitidas`.
    Tarea(String),
    /// Lleva una etiqueta de `[revision] etiquetas_excluidas`.
    Etiqueta(String),
    /// El GGUF no trae plantilla de chat: `llama-server` no podría usar herramientas.
    SinPlantilla,
    /// Su plantilla no nombra `tools`.
    SinHerramientas,
    /// Su licencia está en `[revision] licencias_excluidas`.
    Licencia(String),
}

/// Si un modelo entra en la tabla, en el orden del apartado 4.1: el primer motivo que lo deja
/// fuera es el que se dice.
pub fn admitir(
    modelo: &ModeloDeLaLista,
    config: &ConfigRevision,
) -> Result<Admitido, MotivoDeFuera> {
    if !config
        .procedencias
        .iter()
        .any(|procedencia| procedencia.eq_ignore_ascii_case(&modelo.autor))
    {
        return Err(MotivoDeFuera::Procedencia);
    }
    if !modelo.abierto {
        return Err(MotivoDeFuera::Cerrado);
    }
    if let Some(tarea) = &modelo.tarea {
        if !config.tareas_admitidas.contains(tarea) {
            return Err(MotivoDeFuera::Tarea(tarea.clone()));
        }
    }
    if let Some(etiqueta) = modelo
        .etiquetas
        .iter()
        .find(|etiqueta| config.etiquetas_excluidas.contains(etiqueta))
    {
        return Err(MotivoDeFuera::Etiqueta(etiqueta.clone()));
    }
    let plantilla = modelo
        .plantilla
        .as_deref()
        .ok_or(MotivoDeFuera::SinPlantilla)?;
    if !plantilla.contains(PALABRA_DE_HERRAMIENTAS) {
        return Err(MotivoDeFuera::SinHerramientas);
    }
    let nombre_de_licencia = nombre_de_licencia(modelo);
    let licencia = clase_de_licencia(nombre_de_licencia.as_deref(), config);
    if licencia == ClaseDeLicencia::Excluida {
        return Err(MotivoDeFuera::Licencia(
            nombre_de_licencia.unwrap_or_default(),
        ));
    }
    Ok(Admitido {
        licencia,
        nombre_de_licencia,
        nota: nota_de_tarea(modelo.tarea.as_deref()),
    })
}

/// El nombre con que se compara la licencia: el `license_name` de una `other`, o la licencia.
pub fn nombre_de_licencia(modelo: &ModeloDeLaLista) -> Option<String> {
    match modelo.licencia.as_deref() {
        Some(LICENCIA_PROPIA) => modelo.nombre_de_licencia.clone(),
        otra => otra.map(str::to_string),
    }
}

/// En qué lista de `[revision]` está una licencia. Sin nombre, o en ninguna, sin clasificar.
pub fn clase_de_licencia(nombre: Option<&str>, config: &ConfigRevision) -> ClaseDeLicencia {
    let Some(nombre) = nombre else {
        return ClaseDeLicencia::SinClasificar;
    };
    let esta = |lista: &[String]| lista.iter().any(|l| l.eq_ignore_ascii_case(nombre));
    if esta(&config.licencias_excluidas) {
        ClaseDeLicencia::Excluida
    } else if esta(&config.licencias_con_condiciones) {
        ClaseDeLicencia::ConCondiciones
    } else if esta(&config.licencias_libres) {
        ClaseDeLicencia::Libre
    } else {
        ClaseDeLicencia::SinClasificar
    }
}

/// La nota de un modelo que hace algo más que texto, por su `pipeline_tag`.
pub fn nota_de_tarea(tarea: Option<&str>) -> Option<NotaDeTarea> {
    match tarea {
        Some(TAREA_DE_IMAGEN_Y_TEXTO) => Some(NotaDeTarea::VeImagenes),
        Some(TAREA_DE_CUALQUIER_ENTRADA) => Some(NotaDeTarea::EntiendeImagenesOSonido),
        _ => None,
    }
}

#[cfg(test)]
mod pruebas {
    //! Contra las respuestas reales recortadas de `src/revision/pruebas/` (T2 y T3).
    use super::*;
    use crate::revision::catalogo::leer_lista;

    const LISTA_MISTRALAI: &str = include_str!("../pruebas/lista-mistralai.json");
    const LISTA_VARIADA: &str = include_str!("../pruebas/lista-variada.json");

    fn modelo(id: &str) -> ModeloDeLaLista {
        let mut modelos = leer_lista(LISTA_MISTRALAI).unwrap();
        modelos.extend(leer_lista(LISTA_VARIADA).unwrap());
        modelos.into_iter().find(|m| m.id == id).unwrap()
    }

    fn admitir_de_fabrica(id: &str) -> Result<Admitido, MotivoDeFuera> {
        admitir(&modelo(id), &ConfigRevision::default())
    }

    #[test]
    fn t2_un_modelo_bueno_entra_con_su_licencia_libre_y_sin_nota() {
        assert_eq!(
            admitir_de_fabrica("mistralai/Devstral-Small-2507_gguf"),
            Ok(Admitido {
                licencia: ClaseDeLicencia::Libre,
                nombre_de_licencia: Some("apache-2.0".into()),
                nota: None,
            })
        );
    }

    #[test]
    fn t2_sin_pipeline_tag_entra() {
        assert!(admitir_de_fabrica("mistralai/Ministral-3-8B-Instruct-2512-GGUF").is_ok());
    }

    #[test]
    fn t2_un_autor_fuera_de_las_procedencias_no_entra() {
        let config = ConfigRevision {
            procedencias: vec!["Qwen".into()],
            ..ConfigRevision::default()
        };
        assert_eq!(
            admitir(&modelo("mistralai/Devstral-Small-2507_gguf"), &config),
            Err(MotivoDeFuera::Procedencia)
        );
    }

    #[test]
    fn t2_la_procedencia_no_distingue_mayusculas() {
        let config = ConfigRevision {
            procedencias: vec!["qwen".into()],
            ..ConfigRevision::default()
        };
        assert!(admitir(&modelo("Qwen/Qwen3-VL-8B-Instruct-GGUF"), &config).is_ok());
    }

    #[test]
    fn t2_gated_manual_no_entra() {
        assert_eq!(
            admitir_de_fabrica("google/gemma-3-4b-it-qat-q4_0-gguf"),
            Err(MotivoDeFuera::Cerrado)
        );
    }

    #[test]
    fn t2_uno_de_voz_no_entra_por_su_tarea() {
        assert_eq!(
            admitir_de_fabrica("microsoft/VibeVoice-ASR-BitNet"),
            Err(MotivoDeFuera::Tarea("automatic-speech-recognition".into()))
        );
    }

    #[test]
    fn t2_imagen_y_texto_entra_con_su_nota() {
        assert_eq!(
            admitir_de_fabrica("Qwen/Qwen3-VL-8B-Instruct-GGUF").map(|a| a.nota),
            Ok(Some(NotaDeTarea::VeImagenes))
        );
    }

    #[test]
    fn t2_cualquier_entrada_entra_con_su_nota() {
        assert_eq!(
            admitir_de_fabrica("google/gemma-4-E4B-it-qat-q4_0-gguf").map(|a| a.nota),
            Ok(Some(NotaDeTarea::EntiendeImagenesOSonido))
        );
    }

    #[test]
    fn t2_incrustaciones_sin_tarea_y_con_tools_no_entra_por_su_etiqueta() {
        assert_eq!(
            admitir_de_fabrica("Qwen/Qwen3-Embedding-0.6B-GGUF"),
            Err(MotivoDeFuera::Etiqueta("feature-extraction".into()))
        );
    }

    #[test]
    fn t2_sin_plantilla_no_entra() {
        assert_eq!(
            admitir_de_fabrica("mistralai/Magistral-Small-2509-GGUF"),
            Err(MotivoDeFuera::SinPlantilla)
        );
    }

    #[test]
    fn t2_una_plantilla_que_no_nombra_tools_no_entra() {
        assert_eq!(
            admitir_de_fabrica("mistralai/Devstral-Small-2505_gguf"),
            Err(MotivoDeFuera::SinHerramientas)
        );
    }

    #[test]
    fn t2_el_primer_motivo_es_el_que_se_dice() {
        let mut cerrado_y_sin_plantilla = modelo("mistralai/Magistral-Small-2509-GGUF");
        cerrado_y_sin_plantilla.abierto = false;
        assert_eq!(
            admitir(&cerrado_y_sin_plantilla, &ConfigRevision::default()),
            Err(MotivoDeFuera::Cerrado)
        );
    }

    #[test]
    fn t3_una_licencia_excluida_deja_fuera_al_modelo_con_su_nombre() {
        let mut devstral = modelo("mistralai/Devstral-Small-2507_gguf");
        devstral.licencia = Some("other".into());
        devstral.nombre_de_licencia = Some("mrl".into());
        assert_eq!(
            admitir(&devstral, &ConfigRevision::default()),
            Err(MotivoDeFuera::Licencia("mrl".into()))
        );
    }

    #[test]
    fn t3_una_licencia_con_condiciones_entra_como_tal() {
        assert_eq!(
            admitir_de_fabrica("bartowski/Meta-Llama-3.1-8B-Instruct-GGUF").map(|a| a.licencia),
            Ok(ClaseDeLicencia::ConCondiciones)
        );
    }

    #[test]
    fn t3_una_other_sin_clasificar_entra_con_su_nombre_propio() {
        assert_eq!(
            admitir_de_fabrica("Qwen/Qwen2.5-Coder-3B-Instruct-GGUF"),
            Ok(Admitido {
                licencia: ClaseDeLicencia::SinClasificar,
                nombre_de_licencia: Some("qwen-research".into()),
                nota: None,
            })
        );
    }

    #[test]
    fn t3_sin_licencia_o_other_sin_nombre_queda_sin_clasificar() {
        let config = ConfigRevision::default();
        assert_eq!(
            clase_de_licencia(None, &config),
            ClaseDeLicencia::SinClasificar
        );
        let mut sin_nombre = modelo("mistralai/Devstral-Small-2507_gguf");
        sin_nombre.licencia = Some("other".into());
        sin_nombre.nombre_de_licencia = None;
        assert_eq!(nombre_de_licencia(&sin_nombre), None);
        assert_eq!(
            admitir(&sin_nombre, &config).map(|a| a.licencia),
            Ok(ClaseDeLicencia::SinClasificar)
        );
    }

    #[test]
    fn t3_lo_que_el_usuario_clasifica_en_el_toml_manda() {
        let config = ConfigRevision {
            licencias_libres: vec!["qwen-research".into()],
            ..ConfigRevision::default()
        };
        assert_eq!(
            clase_de_licencia(Some("qwen-research"), &config),
            ClaseDeLicencia::Libre
        );
        assert_eq!(
            clase_de_licencia(Some("apache-2.0"), &config),
            ClaseDeLicencia::SinClasificar
        );
    }

    #[test]
    fn t3_la_licencia_no_distingue_mayusculas() {
        assert_eq!(
            clase_de_licencia(Some("Apache-2.0"), &ConfigRevision::default()),
            ClaseDeLicencia::Libre
        );
    }
}
