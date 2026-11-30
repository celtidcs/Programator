//! La sección `[revision]` de `programator.toml`: qué se busca en Hugging Face y cómo se descarga.
//!
//! Todo tiene su valor por defecto en una función, y está comentado en `programator.ejemplo.toml`.

mod tabla;

use serde::Deserialize;
use std::collections::BTreeMap;
use tabla::texto;
pub use tabla::{Periodo, MODELOS_POR_PROCEDENCIA_MAXIMO};

/// Dos meses: si una revisión se salta un mes, la siguiente no pierde nada.
const MODIFICADOS_EN_LOS_ULTIMOS_DIAS_POR_DEFECTO: u32 = 62;
/// Las cuantizaciones que interesan, en orden de preferencia. `Q4_K_M` es la del modelo en
/// producción; las demás, más fieles y más grandes, por si caben.
const CUANTIZACIONES_POR_DEFECTO: [&str; 4] = ["Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0"];
/// Lo que se reserva de la tarjeta para el contexto y el motor al decidir si un fichero cabe, en
/// MiB. Es una cota: el encaje exacto se hace al pasar el banco.
const RESERVA_MIB_POR_DEFECTO: u64 = 2048;
/// Dónde se guardan las revisiones, relativo a la carpeta del ejecutable.
const CARPETA_POR_DEFECTO: &str = "revisiones";
/// Cuánto se espera a Hugging Face, en segundos: lo mismo que la consulta de actualizaciones.
const TIEMPO_ESPERA_SEGUNDOS_POR_DEFECTO: u64 = 30;
/// La dirección de la API de Hugging Face.
const API_POR_DEFECTO: &str = "https://huggingface.co/api";
/// La web de Hugging Face: el enlace de cada candidato y la descarga de sus ficheros
/// (`<sitio>/<repositorio>/resolve/main/<fichero>`).
const SITIO_POR_DEFECTO: &str = "https://huggingface.co";
/// Dónde están los modelos, relativo a la carpeta del ejecutable: donde la búsqueda mira qué hay
/// ya descargado y donde la descarga deja cada fichero. Es la carpeta del portable.
const CARPETA_DE_MODELOS_POR_DEFECTO: &str = "modelos";
/// Lo que se deja libre en el disco además del fichero que se descarga, en MiB, para que la
/// descarga no llene el disco del todo.
const MARGEN_DISCO_MIB_POR_DEFECTO: u64 = 1024;
/// Cada cuántos MiB descargados se dice el avance. Un modelo de 14 GiB da así unas treinta líneas.
const AVISAR_CADA_MIB_POR_DEFECTO: u64 = 512;
/// Cuántos candidatos se prueban como mucho en una revisión. Cada tanda del banco ocupa la GPU unas
/// dos o tres horas (13/11/2026): tres caben en una tarde.
const CANDIDATOS_POR_REVISION_POR_DEFECTO: usize = 3;
/// La carpeta del banco, relativa a la del ejecutable: la que copia el portable.
const CARPETA_DEL_BANCO_POR_DEFECTO: &str = "banco";

/// La sección `[revision]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigRevision {
    /// Filtro de la revisión mensual: solo quedan los repositorios de la tabla cuyo `id` contiene
    /// alguno de estos textos, sin distinguir mayúsculas. Vacía, de fábrica: no filtra.
    #[serde(default)]
    pub busquedas: Vec<String>,
    /// De la 1.2.0, cuando se buscaba por texto. Ya no se usa: se admite para que cargue un TOML
    /// de entonces.
    #[serde(default)]
    pub biblioteca: Option<String>,
    /// Como `biblioteca`: de la 1.2.0, se admite y no se usa.
    #[serde(default)]
    pub resultados_por_busqueda: Option<u32>,
    /// 0 quita el filtro.
    #[serde(default = "modificados_en_los_ultimos_dias_por_defecto")]
    pub modificados_en_los_ultimos_dias: u32,
    /// En orden de preferencia; de cada repositorio se toma un fichero por cuantización.
    #[serde(default = "cuantizaciones_por_defecto")]
    pub cuantizaciones: Vec<String>,
    #[serde(default = "reserva_mib_por_defecto")]
    pub reserva_mib: u64,
    #[serde(default = "carpeta_por_defecto")]
    pub carpeta: String,
    #[serde(default = "tiempo_espera_segundos_por_defecto")]
    pub tiempo_espera_segundos: u64,
    #[serde(default = "api_por_defecto")]
    pub api: String,
    #[serde(default = "sitio_por_defecto")]
    pub sitio: String,
    #[serde(default = "carpeta_de_modelos_por_defecto")]
    pub carpeta_de_modelos: String,
    #[serde(default = "margen_disco_mib_por_defecto")]
    pub margen_disco_mib: u64,
    #[serde(default = "avisar_cada_mib_por_defecto")]
    pub avisar_cada_mib: u64,
    /// Las identidades («Claude 1», como en la cabecera de su buzón) que pueden pedir una revisión
    /// por el canal. Vacía: la revisión por encargo está deshabilitada.
    #[serde(default)]
    pub identidades_que_ordenan: Vec<String>,
    #[serde(default = "candidatos_por_revision_por_defecto")]
    pub candidatos_por_revision: usize,
    #[serde(default = "carpeta_del_banco_por_defecto")]
    pub carpeta_del_banco: String,
    /// Los `author` de Hugging Face cuyos modelos entran en la tabla.
    #[serde(default = "procedencias_por_defecto")]
    pub procedencias: Vec<String>,
    /// Los `pipeline_tag` que entran; un modelo sin él también entra.
    #[serde(default = "tareas_admitidas_por_defecto")]
    pub tareas_admitidas: Vec<String>,
    /// Un modelo con una de estas etiquetas no entra, aunque no lleve `pipeline_tag`.
    #[serde(default = "etiquetas_excluidas_por_defecto")]
    pub etiquetas_excluidas: Vec<String>,
    #[serde(default = "licencias_libres_por_defecto")]
    pub licencias_libres: Vec<String>,
    #[serde(default = "licencias_con_condiciones_por_defecto")]
    pub licencias_con_condiciones: Vec<String>,
    #[serde(default = "licencias_excluidas_por_defecto")]
    pub licencias_excluidas: Vec<String>,
    /// De etiqueta de Hugging Face al texto de la columna «Destaca en».
    #[serde(default = "tabla::destaca_en")]
    pub destaca_en: BTreeMap<String, String>,
    #[serde(default = "modelos_por_procedencia_por_defecto")]
    pub modelos_por_procedencia: u32,
    /// 0: se refresca siempre.
    #[serde(default = "refrescar_tabla_cada_dias_por_defecto")]
    pub refrescar_tabla_cada_dias: u32,
    #[serde(default)]
    pub recordar_la_tabla: Periodo,
}

impl Default for ConfigRevision {
    fn default() -> Self {
        Self {
            busquedas: Vec::new(),
            biblioteca: None,
            resultados_por_busqueda: None,
            modificados_en_los_ultimos_dias: modificados_en_los_ultimos_dias_por_defecto(),
            cuantizaciones: cuantizaciones_por_defecto(),
            reserva_mib: reserva_mib_por_defecto(),
            carpeta: carpeta_por_defecto(),
            tiempo_espera_segundos: tiempo_espera_segundos_por_defecto(),
            api: api_por_defecto(),
            sitio: sitio_por_defecto(),
            carpeta_de_modelos: carpeta_de_modelos_por_defecto(),
            margen_disco_mib: margen_disco_mib_por_defecto(),
            avisar_cada_mib: avisar_cada_mib_por_defecto(),
            identidades_que_ordenan: Vec::new(),
            candidatos_por_revision: candidatos_por_revision_por_defecto(),
            carpeta_del_banco: carpeta_del_banco_por_defecto(),
            procedencias: procedencias_por_defecto(),
            tareas_admitidas: tareas_admitidas_por_defecto(),
            etiquetas_excluidas: etiquetas_excluidas_por_defecto(),
            licencias_libres: licencias_libres_por_defecto(),
            licencias_con_condiciones: licencias_con_condiciones_por_defecto(),
            licencias_excluidas: licencias_excluidas_por_defecto(),
            destaca_en: tabla::destaca_en(),
            modelos_por_procedencia: modelos_por_procedencia_por_defecto(),
            refrescar_tabla_cada_dias: refrescar_tabla_cada_dias_por_defecto(),
            recordar_la_tabla: Periodo::default(),
        }
    }
}

impl ConfigRevision {
    /// Lo que impide hacer una revisión con esta sección, dicho para quien edita el TOML, o
    /// `None` si se puede.
    pub fn problema(&self) -> Option<String> {
        use super::mensajes::{clave_a_cero, demasiados_por_procedencia, lista_vacia};
        let vacias = [
            (
                "cuantizaciones",
                self.cuantizaciones.is_empty(),
                "no se tomaría ningún fichero",
            ),
            (
                "procedencias",
                self.procedencias.is_empty(),
                "la tabla no tendría de quién sacar modelos",
            ),
            (
                "tareas_admitidas",
                self.tareas_admitidas.is_empty(),
                "solo entrarían los modelos sin tarea declarada",
            ),
            (
                "etiquetas_excluidas",
                self.etiquetas_excluidas.is_empty(),
                "entrarían modelos de voz o de incrustaciones",
            ),
            (
                "licencias_libres",
                self.licencias_libres.is_empty(),
                "ningún modelo saldría como de licencia libre",
            ),
        ];
        if let Some((clave, _, por_que)) = vacias.iter().find(|(_, vacia, _)| *vacia) {
            return Some(lista_vacia(clave, por_que));
        }
        if let Some(problema) = self.licencia_repetida() {
            return Some(problema);
        }
        if self.modelos_por_procedencia > MODELOS_POR_PROCEDENCIA_MAXIMO {
            return Some(demasiados_por_procedencia(self.modelos_por_procedencia));
        }
        let a_cero = [
            (
                "tiempo_espera_segundos",
                self.tiempo_espera_segundos == 0,
                "ninguna consulta tendría tiempo",
            ),
            (
                "avisar_cada_mib",
                self.avisar_cada_mib == 0,
                "tiene que ser al menos 1",
            ),
            (
                "candidatos_por_revision",
                self.candidatos_por_revision == 0,
                "no se probaría ninguno",
            ),
            (
                "modelos_por_procedencia",
                self.modelos_por_procedencia == 0,
                "la tabla saldría vacía",
            ),
        ];
        a_cero
            .iter()
            .find(|(_, es_cero, _)| *es_cero)
            .map(|(clave, _, por_que)| clave_a_cero(clave, por_que))
    }

    /// Una licencia escrita en dos de las tres listas: no se sabría cómo presentarla.
    fn licencia_repetida(&self) -> Option<String> {
        let listas = [
            ("licencias_libres", &self.licencias_libres),
            ("licencias_con_condiciones", &self.licencias_con_condiciones),
            ("licencias_excluidas", &self.licencias_excluidas),
        ];
        for (i, (clave, lista)) in listas.iter().enumerate() {
            for (otra_clave, otra) in &listas[i + 1..] {
                // Sin mirar mayúsculas, igual que al clasificar la licencia de un modelo.
                let repetida = lista
                    .iter()
                    .find(|l| otra.iter().any(|o| o.eq_ignore_ascii_case(l)));
                if let Some(licencia) = repetida {
                    return Some(super::mensajes::licencia_en_dos_listas(
                        licencia, clave, otra_clave,
                    ));
                }
            }
        }
        None
    }
}
fn modificados_en_los_ultimos_dias_por_defecto() -> u32 {
    MODIFICADOS_EN_LOS_ULTIMOS_DIAS_POR_DEFECTO
}
fn cuantizaciones_por_defecto() -> Vec<String> {
    texto(&CUANTIZACIONES_POR_DEFECTO)
}
fn reserva_mib_por_defecto() -> u64 {
    RESERVA_MIB_POR_DEFECTO
}
fn carpeta_por_defecto() -> String {
    CARPETA_POR_DEFECTO.to_string()
}
fn tiempo_espera_segundos_por_defecto() -> u64 {
    TIEMPO_ESPERA_SEGUNDOS_POR_DEFECTO
}
fn api_por_defecto() -> String {
    API_POR_DEFECTO.to_string()
}
fn sitio_por_defecto() -> String {
    SITIO_POR_DEFECTO.to_string()
}
fn carpeta_de_modelos_por_defecto() -> String {
    CARPETA_DE_MODELOS_POR_DEFECTO.to_string()
}
fn margen_disco_mib_por_defecto() -> u64 {
    MARGEN_DISCO_MIB_POR_DEFECTO
}
fn avisar_cada_mib_por_defecto() -> u64 {
    AVISAR_CADA_MIB_POR_DEFECTO
}
fn candidatos_por_revision_por_defecto() -> usize {
    CANDIDATOS_POR_REVISION_POR_DEFECTO
}
fn carpeta_del_banco_por_defecto() -> String {
    CARPETA_DEL_BANCO_POR_DEFECTO.to_string()
}
fn procedencias_por_defecto() -> Vec<String> {
    texto(&tabla::PROCEDENCIAS)
}
fn tareas_admitidas_por_defecto() -> Vec<String> {
    texto(&tabla::TAREAS_ADMITIDAS)
}
fn etiquetas_excluidas_por_defecto() -> Vec<String> {
    texto(&tabla::ETIQUETAS_EXCLUIDAS)
}
fn licencias_libres_por_defecto() -> Vec<String> {
    texto(&tabla::LICENCIAS_LIBRES)
}
fn licencias_con_condiciones_por_defecto() -> Vec<String> {
    texto(&tabla::LICENCIAS_CON_CONDICIONES)
}
fn licencias_excluidas_por_defecto() -> Vec<String> {
    texto(&tabla::LICENCIAS_EXCLUIDAS)
}
fn modelos_por_procedencia_por_defecto() -> u32 {
    tabla::MODELOS_POR_PROCEDENCIA
}
fn refrescar_tabla_cada_dias_por_defecto() -> u32 {
    tabla::REFRESCAR_TABLA_CADA_DIAS
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leer(texto: &str) -> ConfigRevision {
        toml::from_str(texto).unwrap()
    }

    #[test]
    fn sin_nada_escrito_valen_los_valores_por_defecto() {
        let config = leer("");
        assert_eq!(config, ConfigRevision::default());
        assert_eq!(config.cuantizaciones[0], "Q4_K_M");
        assert_eq!(config.modificados_en_los_ultimos_dias, 62);
        assert_eq!(config.margen_disco_mib, 1024);
        assert_eq!(config.avisar_cada_mib, 512);
        assert!(config.identidades_que_ordenan.is_empty());
        assert_eq!(config.candidatos_por_revision, 3);
        assert_eq!(config.carpeta_del_banco, "banco");
        assert_eq!(config.problema(), None);
    }

    #[test]
    fn lo_escrito_manda_sobre_el_valor_por_defecto() {
        let config = leer("busquedas = [\"qwen GGUF\"]\nreserva_mib = 1024\n");
        assert_eq!(config.busquedas, ["qwen GGUF"]);
        assert_eq!(config.reserva_mib, 1024);
        assert_eq!(config.api, "https://huggingface.co/api");
    }

    #[test]
    fn cada_valor_imposible_se_rechaza_diciendo_cual() {
        let casos = [
            ("cuantizaciones = []", "cuantizaciones"),
            ("tiempo_espera_segundos = 0", "tiempo_espera_segundos"),
            ("avisar_cada_mib = 0", "avisar_cada_mib"),
            ("candidatos_por_revision = 0", "candidatos_por_revision"),
            ("procedencias = []", "procedencias"),
            ("tareas_admitidas = []", "tareas_admitidas"),
            ("etiquetas_excluidas = []", "etiquetas_excluidas"),
            ("licencias_libres = []", "licencias_libres"),
            ("modelos_por_procedencia = 0", "modelos_por_procedencia"),
            ("modelos_por_procedencia = 101", "modelos_por_procedencia"),
        ];
        for (escrito, clave) in casos {
            let problema = leer(escrito).problema();
            assert!(
                problema.as_deref().is_some_and(|p| p.contains(clave)),
                "{escrito}: {problema:?}"
            );
        }
    }

    #[test]
    fn quien_ordena_se_lee_como_se_escribe() {
        let config = leer("identidades_que_ordenan = [\"Claude 1\"]\n");
        assert_eq!(config.identidades_que_ordenan, ["Claude 1"]);
    }

    #[test]
    fn cero_dias_quita_el_filtro_y_no_es_un_problema() {
        assert_eq!(leer("modificados_en_los_ultimos_dias = 0").problema(), None);
    }

    #[test]
    fn la_tabla_trae_de_fabrica_lo_de_la_especificacion() {
        let config = ConfigRevision::default();
        assert_eq!(config.procedencias.len(), 14);
        assert!(config
            .procedencias
            .iter()
            .any(|p| p == "lmstudio-community"));
        assert!(config.tareas_admitidas.iter().any(|t| t == "any-to-any"));
        assert!(config
            .etiquetas_excluidas
            .iter()
            .any(|e| e == "feature-extraction"));
        assert!(config.licencias_libres.iter().any(|l| l == "apache-2.0"));
        assert!(config
            .licencias_con_condiciones
            .iter()
            .any(|l| l == "gemma"));
        assert!(config.licencias_excluidas.iter().any(|l| l == "mrl"));
        assert_eq!(
            config.destaca_en.get("coder").map(String::as_str),
            Some("código")
        );
        assert_eq!(config.modelos_por_procedencia, 15);
        assert_eq!(config.refrescar_tabla_cada_dias, 7);
        assert_eq!(config.recordar_la_tabla, Periodo::Mes);
    }

    #[test]
    fn las_listas_de_licencias_de_fabrica_no_se_pisan() {
        assert_eq!(ConfigRevision::default().licencia_repetida(), None);
    }

    #[test]
    fn una_licencia_en_dos_listas_no_se_acepta_y_se_dicen_las_dos() {
        let problema = leer("licencias_excluidas = [\"gemma\"]")
            .problema()
            .unwrap_or_default();
        assert!(problema.contains("gemma"), "{problema}");
        assert!(problema.contains("licencias_con_condiciones"), "{problema}");
        assert!(problema.contains("licencias_excluidas"), "{problema}");
    }

    #[test]
    fn una_licencia_libre_repetida_en_excluidas_tambien_se_rechaza() {
        let problema = leer("licencias_excluidas = [\"mit\"]")
            .problema()
            .unwrap_or_default();
        assert!(problema.contains("licencias_libres"), "{problema}");
    }

    /// Auditoría de la 1.4.0: «MIT» y «mit» son la misma licencia al clasificar.
    #[test]
    fn una_licencia_repetida_con_otras_mayusculas_tambien_se_rechaza() {
        let problema = leer("licencias_excluidas = [\"MIT\"]")
            .problema()
            .unwrap_or_default();
        assert!(problema.contains("licencias_libres"), "{problema}");
    }

    #[test]
    fn las_listas_de_condiciones_y_excluidas_pueden_ir_vacias() {
        let config = leer("licencias_con_condiciones = []\nlicencias_excluidas = []\n");
        assert_eq!(config.problema(), None);
    }

    #[test]
    fn cien_por_procedencia_es_el_tope_y_se_admite() {
        assert_eq!(leer("modelos_por_procedencia = 100").problema(), None);
    }

    #[test]
    fn el_recordatorio_se_lee_en_minusculas_y_rechaza_lo_demas() {
        assert_eq!(
            leer("recordar_la_tabla = \"semana\"").recordar_la_tabla,
            Periodo::Semana
        );
        assert_eq!(
            leer("recordar_la_tabla = \"nunca\"").recordar_la_tabla,
            Periodo::Nunca
        );
        assert!(toml::from_str::<ConfigRevision>("recordar_la_tabla = \"año\"").is_err());
    }

    #[test]
    fn la_tabla_de_destaca_en_escrita_sustituye_a_la_de_fabrica() {
        let config = leer("[destaca_en]\nrust = \"Rust\"\n");
        assert_eq!(config.destaca_en.len(), 1);
        assert_eq!(
            config.destaca_en.get("rust").map(String::as_str),
            Some("Rust")
        );
    }

    #[test]
    fn una_seccion_de_la_1_3_0_se_carga_con_la_tabla_de_fabrica() {
        let config = leer(concat!(
            "busquedas = [\"coder GGUF\"]\n",
            "biblioteca = \"gguf\"\n",
            "resultados_por_busqueda = 50\n",
            "cuantizaciones = [\"Q4_K_M\"]\n",
            "reserva_mib = 2048\n",
            "identidades_que_ordenan = [\"Claude 1\"]\n",
            "candidatos_por_revision = 3\n",
        ));
        assert_eq!(config.procedencias, ConfigRevision::default().procedencias);
        assert_eq!(config.busquedas, ["coder GGUF"]);
        assert_eq!(config.problema(), None);
    }

    #[test]
    fn t11_de_fabrica_las_busquedas_no_filtran_y_vacias_valen() {
        assert!(ConfigRevision::default().busquedas.is_empty());
        assert_eq!(leer("busquedas = []").problema(), None);
    }

    #[test]
    fn una_clave_desconocida_es_un_error() {
        assert!(toml::from_str::<ConfigRevision>("busqueda = [\"x\"]").is_err());
    }
}
