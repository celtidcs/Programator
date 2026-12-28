//! El catálogo de modelos de Hugging Face: buscar repositorios y pedir los ficheros de cada uno.
//!
//! Solo hace HTTP y deserializa; no decide nada. Lo que decide qué fichero sirve está en
//! `candidatos`. Cada respuesta vuelve también en bruto, para guardarla junto a la revisión y poder
//! comprobar después de dónde salió cada fila.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::mensajes;
use crate::error::{Error, Resultado};

/// El prefijo de las etiquetas de Hugging Face que dicen la licencia: `license:apache-2.0`.
const PREFIJO_DE_LICENCIA: &str = "license:";
/// La API identifica a quien pregunta por el `User-Agent`: el mismo nombre con que Programator se
/// presenta a GitHub en el aviso de versión.
pub(super) const AGENTE: &str = crate::aviso_de_version::NOMBRE_DEL_PROGRAMA;

/// Lo que devolvió la API, interpretado, y el texto tal cual llegó.
#[derive(Debug, Clone, PartialEq)]
pub struct Respuesta<T> {
    pub datos: T,
    pub en_bruto: String,
}

/// Un repositorio con sus ficheros y su licencia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetalleDeRepositorio {
    pub id: String,
    pub ultima_modificacion: Option<String>,
    pub descargas: Option<u64>,
    pub licencia: Option<String>,
    pub ficheros: Vec<FicheroDelRepositorio>,
}

/// Un fichero de un repositorio. Los pequeños, como el README, no van por LFS y no traen huella.
/// Es también cada parte de un modelo partido en `modelos.toml` y `candidatos.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheroDelRepositorio {
    pub nombre: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub huella_sha256: Option<String>,
}

/// De dónde salen los repositorios. Hugging Face en producción; uno de mentira en las pruebas.
pub trait CatalogoDeModelos {
    fn detalle(&self, repositorio: &str) -> Resultado<Respuesta<DetalleDeRepositorio>>;
    /// Una página de la lista de modelos: la primera sale de [`url_de_lista`] y las demás, de
    /// [`Pagina::siguiente`].
    fn listar(&self, url: &str) -> Resultado<Pagina>;
    /// Un fichero de texto de un repositorio, como su `generation_config.json`. `None` si el sitio
    /// no lo da: no existe (404), o el repositorio pide cuenta (401 o 403, como los de
    /// `meta-llama`). Sin red, un error.
    fn fichero_de_texto(&self, url: &str) -> Resultado<Option<String>>;
}

/// El catálogo de verdad. Guarda su agente HTTP y lo reutiliza en cada petición: el agente lleva
/// el plazo y la configuración, y sus conexiones se aprovechan.
pub struct HuggingFace {
    api: String,
    agente: ureq::Agent,
}

impl HuggingFace {
    /// El catálogo de la API en `api`, con `tiempo_espera` para toda la petición, como `timeout`
    /// de `ureq` 2.
    pub fn nuevo(api: String, tiempo_espera: Duration) -> Self {
        Self {
            api,
            agente: crate::red::configuracion()
                .timeout_global(Some(tiempo_espera))
                .build()
                .into(),
        }
    }

    fn pedir(&self, url: &str) -> Resultado<String> {
        leer_cuerpo(url, self.llamar(url)?)
    }

    fn llamar(&self, url: &str) -> Resultado<ureq::http::Response<ureq::Body>> {
        self.agente
            .get(url)
            .header("User-Agent", AGENTE)
            .call()
            .map_err(|causa| Error::Revision(mensajes::hugging_face_no_contesto(url, &causa)))
    }
}

fn leer_cuerpo(url: &str, respuesta: ureq::http::Response<ureq::Body>) -> Resultado<String> {
    respuesta
        .into_body()
        .read_to_string()
        .map_err(|causa| Error::Revision(mensajes::respuesta_sin_leer(url, &causa)))
}

/// El valor de una cabecera como texto, si viene y es legible.
fn cabecera(respuesta: &ureq::http::Response<ureq::Body>, nombre: &str) -> Option<String> {
    respuesta
        .headers()
        .get(nombre)
        .and_then(|valor| valor.to_str().ok())
        .map(str::to_string)
}

impl CatalogoDeModelos for HuggingFace {
    fn detalle(&self, repositorio: &str) -> Resultado<Respuesta<DetalleDeRepositorio>> {
        let en_bruto = self.pedir(&url_de_detalle(&self.api, repositorio))?;
        Ok(Respuesta {
            datos: leer_detalle(&en_bruto)?,
            en_bruto,
        })
    }

    fn listar(&self, url: &str) -> Resultado<Pagina> {
        // Sin tomar el código HTTP por error, para leer `RateLimit` también en un 429.
        let respuesta = self
            .agente
            .get(url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("User-Agent", AGENTE)
            .call()
            .map_err(|causa| Error::Revision(mensajes::hugging_face_no_contesto(url, &causa)))?;
        let cuota = cabecera(&respuesta, CABECERA_DE_CUOTA);
        let codigo = respuesta.status().as_u16();
        if codigo == DEMASIADAS_PETICIONES {
            let segundos = cuota.as_deref().and_then(cuota_se_renueva_en);
            return Err(Error::Revision(mensajes::sin_cuota_en_hugging_face(
                segundos,
            )));
        }
        if !respuesta.status().is_success() {
            return Err(Error::Revision(mensajes::hugging_face_no_contesto(
                url, &codigo,
            )));
        }
        let enlace = cabecera(&respuesta, CABECERA_DE_ENLACE);
        let en_bruto = leer_cuerpo(url, respuesta)?;
        Ok(Pagina {
            modelos: leer_lista(&en_bruto)?,
            en_bruto,
            siguiente: enlace.as_deref().and_then(enlace_siguiente),
            cuota_restante: cuota.as_deref().and_then(cuota_restante),
        })
    }

    fn fichero_de_texto(&self, url: &str) -> Resultado<Option<String>> {
        match self.agente.get(url).header("User-Agent", AGENTE).call() {
            Ok(respuesta) => leer_cuerpo(url, respuesta).map(Some),
            Err(ureq::Error::StatusCode(_)) => Ok(None),
            Err(causa) => Err(Error::Revision(mensajes::hugging_face_no_contesto(
                url, &causa,
            ))),
        }
    }
}

/// La cabecera con la página siguiente de la lista: `Link: <…&cursor=…>; rel="next"`.
const CABECERA_DE_ENLACE: &str = "link";
/// La cabecera con lo que queda de cuota: `RateLimit: "api";r=499;t=149`
/// (https://huggingface.co/docs/hub/rate-limits).
const CABECERA_DE_CUOTA: &str = "ratelimit";
/// El código HTTP de quien ha gastado su cuota (https://huggingface.co/docs/hub/rate-limits).
const DEMASIADAS_PETICIONES: u16 = 429;
/// El parámetro de `RateLimit` con los segundos que faltan para que la ventana se renueve.
const PARAMETRO_DE_LA_RENOVACION: &str = "t=";
/// La relación del enlace a la página siguiente.
const RELACION_SIGUIENTE: &str = "rel=\"next\"";
/// El parámetro de `RateLimit` con las peticiones que quedan en la ventana.
const PARAMETRO_DE_LO_QUE_QUEDA: &str = "r=";
/// La aplicación que tiene que poder cargar el modelo, en el filtro `apps` de la API: la de
/// `llama-server`.
const APLICACION: &str = "llama.cpp";
/// Lo que se pide de cada modelo de la lista (`expand[]`); sin ello, la API no lo da.
const CAMPOS_DE_LA_LISTA: [&str; 9] = [
    "gguf",
    "cardData",
    "tags",
    "likes",
    "downloads",
    "pipeline_tag",
    "lastModified",
    "author",
    "gated",
];

/// Una página de la lista de modelos de una procedencia.
#[derive(Debug, Clone, PartialEq)]
pub struct Pagina {
    pub modelos: Vec<ModeloDeLaLista>,
    pub en_bruto: String,
    /// La URL de la página siguiente, si la hay.
    pub siguiente: Option<String>,
    /// Cuántas peticiones quedan en la ventana de la cuota, si la API lo dijo.
    pub cuota_restante: Option<u32>,
}

/// Un modelo de la lista, con lo que la tabla necesita de él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeloDeLaLista {
    pub id: String,
    pub autor: String,
    pub me_gusta: Option<u64>,
    pub descargas: Option<u64>,
    pub ultima_modificacion: Option<String>,
    /// Se baja sin cuenta: `gated` es `false`. `"manual"`, `"auto"` o que falte lo cierran.
    pub abierto: bool,
    pub etiquetas: Vec<String>,
    /// El `pipeline_tag`; muchos GGUF no lo traen.
    pub tarea: Option<String>,
    /// `cardData.license`, o la etiqueta `license:`.
    pub licencia: Option<String>,
    /// `cardData.license_name`: el nombre de una licencia `other`.
    pub nombre_de_licencia: Option<String>,
    pub parametros: Option<u64>,
    pub arquitectura: Option<String>,
    pub contexto: Option<u64>,
    /// La plantilla de chat entera, si el GGUF la lleva.
    pub plantilla: Option<String>,
}

/// La primera página de la lista de una procedencia: los GGUF que carga `llama.cpp`, los que más
/// gustan primero.
pub fn url_de_lista(api: &str, autor: &str, limite: u32) -> String {
    let campos: String = CAMPOS_DE_LA_LISTA
        .iter()
        .map(|campo| format!("&expand%5B%5D={campo}"))
        .collect();
    format!(
        "{api}/models?author={}&apps={}&sort=likes&limit={limite}{campos}",
        codificar(autor),
        codificar(APLICACION)
    )
}

/// La URL de `rel="next"` de una cabecera `Link`.
pub fn enlace_siguiente(cabecera: &str) -> Option<String> {
    cabecera.split(',').find_map(|enlace| {
        let (url, parametros) = enlace.split_once(';')?;
        parametros
            .split(';')
            .any(|parametro| parametro.trim() == RELACION_SIGUIENTE)
            .then(|| url.trim().trim_start_matches('<').trim_end_matches('>'))
            .filter(|url| !url.is_empty())
            .map(str::to_string)
    })
}

/// Las peticiones que quedan, del parámetro `r=` de una cabecera `RateLimit`.
pub fn cuota_restante(cabecera: &str) -> Option<u32> {
    parametro_de_la_cuota(cabecera, PARAMETRO_DE_LO_QUE_QUEDA)
}

/// Los segundos que faltan para que se renueve la cuota, del parámetro `t=` de `RateLimit`.
pub fn cuota_se_renueva_en(cabecera: &str) -> Option<u64> {
    parametro_de_la_cuota(cabecera, PARAMETRO_DE_LA_RENOVACION)
}

fn parametro_de_la_cuota<T: std::str::FromStr>(cabecera: &str, prefijo: &str) -> Option<T> {
    cabecera
        .split(';')
        .find_map(|parametro| parametro.trim().strip_prefix(prefijo))
        .and_then(|cifra| cifra.trim().parse().ok())
}

/// Los modelos de una página de la lista.
pub fn leer_lista(texto: &str) -> Resultado<Vec<ModeloDeLaLista>> {
    let leidos: Vec<ModeloEnBruto> = serde_json::from_str(texto)
        .map_err(|causa| Error::Revision(mensajes::lista_de_modelos_que_no_se_entiende(&causa)))?;
    Ok(leidos.into_iter().map(ModeloEnBruto::interpretar).collect())
}

/// La licencia de la ficha y, si no la trae, la de las etiquetas `license:`.
fn licencia_de(ficha: Option<LicenciaEnBruto>, etiquetas: &[String]) -> Option<String> {
    ficha.and_then(LicenciaEnBruto::texto).or_else(|| {
        etiquetas
            .iter()
            .find_map(|etiqueta| etiqueta.strip_prefix(PREFIJO_DE_LICENCIA))
            .map(str::to_string)
    })
}

/// Un modelo de la lista tal como lo da la API.
#[derive(Deserialize)]
struct ModeloEnBruto {
    id: String,
    #[serde(rename = "author", default)]
    autor: Option<String>,
    #[serde(rename = "likes", default)]
    me_gusta: Option<u64>,
    #[serde(rename = "downloads", default)]
    descargas: Option<u64>,
    #[serde(rename = "lastModified", default)]
    ultima_modificacion: Option<String>,
    /// `false`, o el texto de cómo se concede el acceso.
    #[serde(rename = "gated", default)]
    acceso: Option<serde_json::Value>,
    #[serde(rename = "tags", default)]
    etiquetas: Vec<String>,
    #[serde(rename = "pipeline_tag", default)]
    tarea: Option<String>,
    #[serde(rename = "cardData", default)]
    ficha: Option<FichaDeLaLista>,
    #[serde(rename = "gguf", default)]
    gguf: Option<GgufEnBruto>,
}

#[derive(Deserialize)]
struct FichaDeLaLista {
    #[serde(rename = "license", default)]
    licencia: Option<LicenciaEnBruto>,
    #[serde(rename = "license_name", default)]
    nombre_de_licencia: Option<String>,
}

#[derive(Deserialize)]
struct GgufEnBruto {
    #[serde(rename = "total", default)]
    parametros: Option<u64>,
    #[serde(rename = "architecture", default)]
    arquitectura: Option<String>,
    #[serde(rename = "context_length", default)]
    contexto: Option<u64>,
    #[serde(rename = "chat_template", default)]
    plantilla: Option<String>,
}

impl ModeloEnBruto {
    fn interpretar(self) -> ModeloDeLaLista {
        let (licencia, nombre_de_licencia) = match self.ficha {
            Some(ficha) => (ficha.licencia, ficha.nombre_de_licencia),
            None => (None, None),
        };
        let gguf = self.gguf;
        let autor = self.autor.unwrap_or_else(|| autor_del_id(&self.id));
        ModeloDeLaLista {
            licencia: licencia_de(licencia, &self.etiquetas),
            nombre_de_licencia,
            abierto: self.acceso == Some(serde_json::Value::Bool(false)),
            autor,
            id: self.id,
            me_gusta: self.me_gusta,
            descargas: self.descargas,
            ultima_modificacion: self.ultima_modificacion,
            etiquetas: self.etiquetas,
            tarea: self.tarea,
            parametros: gguf.as_ref().and_then(|g| g.parametros),
            arquitectura: gguf.as_ref().and_then(|g| g.arquitectura.clone()),
            contexto: gguf.as_ref().and_then(|g| g.contexto),
            plantilla: gguf.and_then(|g| g.plantilla),
        }
    }
}

/// El autor es lo que va antes de la barra del repositorio.
fn autor_del_id(id: &str) -> String {
    id.split_once('/')
        .map_or(id, |(autor, _)| autor)
        .to_string()
}

/// La consulta del detalle de un repositorio, con el tamaño y la huella de cada fichero
/// (`blobs=true`). El `/` entre autor y nombre va tal cual: es parte de la ruta.
pub fn url_de_detalle(api: &str, repositorio: &str) -> String {
    format!(
        "{api}/models/{}?blobs=true",
        ruta_del_repositorio(repositorio)
    )
}

/// Un repositorio para ir en una URL: cada parte codificada y el `/` entre autor y nombre tal
/// cual.
pub(crate) fn ruta_del_repositorio(repositorio: &str) -> String {
    repositorio
        .split('/')
        .map(codificar)
        .collect::<Vec<_>>()
        .join("/")
}

/// Un texto para ir en una URL: todo lo que no sea letra, cifra o `-_.~` va como `%XX`.
fn codificar(texto: &str) -> String {
    texto
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            otro => format!("%{otro:02X}"),
        })
        .collect()
}

/// El detalle de un repositorio. La licencia sale de la ficha del modelo (`cardData.license`) y,
/// si no la trae, de sus etiquetas `license:`.
pub fn leer_detalle(texto: &str) -> Resultado<DetalleDeRepositorio> {
    let leido: DetalleEnBruto = serde_json::from_str(texto)
        .map_err(|causa| Error::Revision(mensajes::detalle_que_no_se_entiende(&causa)))?;
    let licencia = licencia_de(
        leido.ficha.and_then(|ficha| ficha.licencia),
        &leido.etiquetas,
    );
    Ok(DetalleDeRepositorio {
        id: leido.id,
        ultima_modificacion: leido.ultima_modificacion,
        descargas: leido.descargas,
        licencia,
        // Un nombre que no es una ruta relativa válida (`..`, absoluta, un tramo que Windows lee
        // de otra forma) no se ofrece: con él se compone la ruta de la descarga en la carpeta de
        // los modelos.
        ficheros: leido
            .ficheros
            .into_iter()
            .filter(|fichero| {
                crate::plataforma::nombres::comprobar_ruta_relativa(&fichero.nombre).is_ok()
            })
            .map(|fichero| FicheroDelRepositorio {
                nombre: fichero.nombre,
                tamano: fichero
                    .almacen_lfs
                    .as_ref()
                    .map(|lfs| lfs.tamano)
                    .or(fichero.tamano),
                huella_sha256: fichero.almacen_lfs.map(|lfs| lfs.huella_sha256),
            })
            .collect(),
    })
}

/// La respuesta del detalle tal como la da la API. Los nombres de la API van en `rename`; los
/// campos, en español como el resto del código.
#[derive(Deserialize)]
struct DetalleEnBruto {
    id: String,
    #[serde(rename = "lastModified", default)]
    ultima_modificacion: Option<String>,
    #[serde(rename = "downloads", default)]
    descargas: Option<u64>,
    #[serde(rename = "tags", default)]
    etiquetas: Vec<String>,
    #[serde(rename = "cardData", default)]
    ficha: Option<FichaEnBruto>,
    #[serde(rename = "siblings", default)]
    ficheros: Vec<FicheroEnBruto>,
}

#[derive(Deserialize)]
struct FichaEnBruto {
    #[serde(rename = "license", default)]
    licencia: Option<LicenciaEnBruto>,
}

/// La ficha del modelo la escribe su autor, y la licencia llega como texto o como lista
/// (`["apache-2.0"]`, en `eaddario/Devstral-Small-2505-pruned-GGUF` el 12/11/2026).
#[derive(Deserialize)]
#[serde(untagged)]
enum LicenciaEnBruto {
    Una(String),
    Varias(Vec<String>),
}

impl LicenciaEnBruto {
    /// Varias se juntan con comas; una lista vacía es que no hay licencia.
    fn texto(self) -> Option<String> {
        match self {
            Self::Una(licencia) => Some(licencia),
            Self::Varias(licencias) if licencias.is_empty() => None,
            Self::Varias(licencias) => Some(licencias.join(", ")),
        }
    }
}

#[derive(Deserialize)]
struct FicheroEnBruto {
    #[serde(rename = "rfilename")]
    nombre: String,
    #[serde(rename = "size", default)]
    tamano: Option<u64>,
    /// Lo que dice Git LFS del fichero, si lo guarda ahí: su tamaño real y su huella.
    #[serde(rename = "lfs", default)]
    almacen_lfs: Option<LfsEnBruto>,
}

#[derive(Deserialize)]
struct LfsEnBruto {
    #[serde(rename = "sha256")]
    huella_sha256: String,
    #[serde(rename = "size")]
    tamano: u64,
}

#[cfg(test)]
mod pruebas {
    //! Contra respuestas reales de la API, pedidas el 12/11/2026 y recortadas a unos pocos
    //! ficheros (`src/revision/pruebas/`).
    use super::*;

    #[test]
    fn el_agente_de_hugging_face_tiene_un_plazo_total_y_va_sin_proxy() {
        let catalogo = HuggingFace::nuevo(
            "https://huggingface.co/api".to_string(),
            Duration::from_secs(13),
        );
        let configuracion = catalogo.agente.config().clone();
        assert_eq!(
            configuracion.timeouts().global,
            Some(Duration::from_secs(13))
        );
        assert!(configuracion.proxy().is_none());
    }

    const CON_LICENCIA: &str = include_str!("pruebas/detalle-con-licencia.json");
    const SIN_LICENCIA: &str = include_str!("pruebas/detalle-sin-licencia.json");
    const PARTIDO: &str = include_str!("pruebas/detalle-partido.json");

    /// Un `rfilename` que no es una ruta relativa válida no se ofrece: con él se compone la ruta
    /// de la descarga.
    #[test]
    fn un_rfilename_que_no_vale_como_ruta_no_se_ofrece() {
        let texto = r#"{"id": "a/b", "siblings": [
            {"rfilename": "bueno-Q4_K_M.gguf", "size": 1},
            {"rfilename": "Q4_K_M/parte-00001-of-00002.gguf", "size": 1},
            {"rfilename": "../../fuera-Q4_K_M.gguf", "size": 1},
            {"rfilename": "/etc/fuera-Q4_K_M.gguf", "size": 1},
            {"rfilename": "C:\\fuera-Q4_K_M.gguf", "size": 1},
            {"rfilename": "NUL.gguf", "size": 1},
            {"rfilename": "a.gguf:flujo", "size": 1}
        ]}"#;
        let detalle = leer_detalle(texto).unwrap();
        let nombres: Vec<&str> = detalle.ficheros.iter().map(|f| f.nombre.as_str()).collect();
        assert_eq!(
            nombres,
            ["bueno-Q4_K_M.gguf", "Q4_K_M/parte-00001-of-00002.gguf"]
        );
    }

    #[test]
    fn el_detalle_da_la_licencia_y_cada_fichero_con_tamano_y_huella() {
        let detalle = leer_detalle(CON_LICENCIA).unwrap();
        assert_eq!(detalle.licencia.as_deref(), Some("apache-2.0"));
        assert_eq!(detalle.descargas, Some(31173));
        let q4 = detalle
            .ficheros
            .iter()
            .find(|f| f.nombre.ends_with("Q4_K_M.gguf"))
            .unwrap();
        assert!(q4.tamano.is_some_and(|t| t > 1 << 30), "{q4:?}");
        assert_eq!(q4.huella_sha256.as_ref().map(String::len), Some(64));
    }

    #[test]
    fn un_fichero_sin_lfs_no_tiene_huella_pero_si_tamano() {
        let detalle = leer_detalle(CON_LICENCIA).unwrap();
        let atributos = detalle
            .ficheros
            .iter()
            .find(|f| f.nombre == ".gitattributes")
            .unwrap();
        assert_eq!(atributos.huella_sha256, None);
        assert!(atributos.tamano.is_some());
    }

    #[test]
    fn un_repositorio_sin_licencia_lo_dice_con_none() {
        let detalle = leer_detalle(SIN_LICENCIA).unwrap();
        assert_eq!(detalle.licencia, None);
        assert!(!detalle.ficheros.is_empty());
    }

    #[test]
    fn los_ficheros_partidos_llegan_como_ficheros_sueltos() {
        let detalle = leer_detalle(PARTIDO).unwrap();
        let partes = detalle
            .ficheros
            .iter()
            .filter(|f| f.nombre.contains("-of-"))
            .count();
        assert!(partes >= 2, "{:?}", detalle.ficheros);
    }

    #[test]
    fn la_licencia_sale_de_las_etiquetas_si_la_ficha_no_la_trae() {
        let texto = r#"{"id":"a/b","tags":["gguf","license:mit"],"siblings":[]}"#;
        assert_eq!(
            leer_detalle(texto).unwrap().licencia.as_deref(),
            Some("mit")
        );
    }

    #[test]
    fn la_licencia_de_la_ficha_puede_venir_como_lista() {
        let una = r#"{"id":"a/b","cardData":{"license":["apache-2.0"]},"siblings":[]}"#;
        assert_eq!(
            leer_detalle(una).unwrap().licencia.as_deref(),
            Some("apache-2.0")
        );
        let dos = r#"{"id":"a/b","cardData":{"license":["mit","other"]},"siblings":[]}"#;
        assert_eq!(
            leer_detalle(dos).unwrap().licencia.as_deref(),
            Some("mit, other")
        );
        let vacia = r#"{"id":"a/b","cardData":{"license":[]},"tags":["license:mit"]}"#;
        assert_eq!(
            leer_detalle(vacia).unwrap().licencia.as_deref(),
            Some("mit")
        );
    }

    #[test]
    fn una_respuesta_que_no_se_entiende_es_un_error_y_no_un_panico() {
        assert!(leer_detalle("{}").is_err());
    }

    /// Respuestas reales de la lista, pedidas el 28/11/2026 con la URL de [`url_de_lista`] y
    /// recortadas: la plantilla de chat se reduce a un trozo que conserva si nombra `tools`.
    const LISTA_MISTRALAI: &str = include_str!("pruebas/lista-mistralai.json");
    const LISTA_VARIADA: &str = include_str!("pruebas/lista-variada.json");

    fn de_la_lista<'a>(modelos: &'a [ModeloDeLaLista], id: &str) -> &'a ModeloDeLaLista {
        modelos.iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn t1_la_url_de_la_lista_pide_los_gguf_de_llama_cpp_de_un_autor_por_likes() {
        assert_eq!(
            url_de_lista("https://huggingface.co/api", "lmstudio-community", 15),
            "https://huggingface.co/api/models?author=lmstudio-community&apps=llama.cpp\
             &sort=likes&limit=15&expand%5B%5D=gguf&expand%5B%5D=cardData&expand%5B%5D=tags\
             &expand%5B%5D=likes&expand%5B%5D=downloads&expand%5B%5D=pipeline_tag\
             &expand%5B%5D=lastModified&expand%5B%5D=author&expand%5B%5D=gated"
        );
    }

    #[test]
    fn t1_de_la_lista_se_leen_todos_los_campos_de_un_modelo_real() {
        let modelos = leer_lista(LISTA_MISTRALAI).unwrap();
        assert_eq!(modelos.len(), 4);
        assert_eq!(
            *de_la_lista(&modelos, "mistralai/Devstral-Small-2507_gguf"),
            ModeloDeLaLista {
                id: "mistralai/Devstral-Small-2507_gguf".into(),
                autor: "mistralai".into(),
                me_gusta: Some(67),
                descargas: Some(5089),
                ultima_modificacion: Some("2025-07-23T12:30:18.000Z".into()),
                abierto: true,
                etiquetas: de_la_lista(&modelos, "mistralai/Devstral-Small-2507_gguf")
                    .etiquetas
                    .clone(),
                tarea: Some("text-generation".into()),
                licencia: Some("apache-2.0".into()),
                nombre_de_licencia: None,
                parametros: Some(23_572_403_200),
                arquitectura: Some("llama".into()),
                contexto: Some(131_072),
                plantilla: Some(
                    "{%- if tools %}{{- tools | tojson }}{%- endif %}{{- messages }}".into()
                ),
            }
        );
        let devstral = de_la_lista(&modelos, "mistralai/Devstral-Small-2507_gguf");
        assert!(
            devstral.etiquetas.iter().any(|e| e == "gguf"),
            "{devstral:?}"
        );
    }

    #[test]
    fn t1_sin_pipeline_tag_ni_plantilla_se_lee_como_none() {
        let modelos = leer_lista(LISTA_MISTRALAI).unwrap();
        let ministral = de_la_lista(&modelos, "mistralai/Ministral-3-8B-Instruct-2512-GGUF");
        assert_eq!(ministral.tarea, None);
        let magistral = de_la_lista(&modelos, "mistralai/Magistral-Small-2509-GGUF");
        assert_eq!(magistral.plantilla, None);
        assert_eq!(magistral.contexto, Some(40_960));
    }

    #[test]
    fn t1_gated_manual_cierra_el_modelo_y_false_lo_abre() {
        let modelos = leer_lista(LISTA_VARIADA).unwrap();
        assert!(!de_la_lista(&modelos, "google/gemma-3-4b-it-qat-q4_0-gguf").abierto);
        assert!(de_la_lista(&modelos, "google/gemma-4-E4B-it-qat-q4_0-gguf").abierto);
    }

    #[test]
    fn t1_gated_que_falta_o_es_auto_tambien_cierra() {
        let sin = r#"[{"id":"a/b"}]"#;
        assert!(!leer_lista(sin).unwrap()[0].abierto);
        let auto = r#"[{"id":"a/b","gated":"auto"}]"#;
        assert!(!leer_lista(auto).unwrap()[0].abierto);
        let verdad = r#"[{"id":"a/b","gated":true}]"#;
        assert!(!leer_lista(verdad).unwrap()[0].abierto);
    }

    #[test]
    fn t1_una_licencia_other_trae_su_nombre() {
        let modelos = leer_lista(LISTA_VARIADA).unwrap();
        let qwen = de_la_lista(&modelos, "Qwen/Qwen2.5-Coder-3B-Instruct-GGUF");
        assert_eq!(qwen.licencia.as_deref(), Some("other"));
        assert_eq!(qwen.nombre_de_licencia.as_deref(), Some("qwen-research"));
    }

    #[test]
    fn t1_la_licencia_de_la_lista_sale_de_las_etiquetas_sin_ficha() {
        let texto = r#"[{"id":"a/b","tags":["gguf","license:mit"]}]"#;
        assert_eq!(
            leer_lista(texto).unwrap()[0].licencia.as_deref(),
            Some("mit")
        );
    }

    #[test]
    fn t1_el_autor_que_da_la_api_manda_y_si_falta_sale_del_id() {
        let con = r#"[{"id":"a/b","author":"otro"}]"#;
        assert_eq!(leer_lista(con).unwrap()[0].autor, "otro");
        let sin = r#"[{"id":"Qwen/Qwen3-8B-GGUF"}]"#;
        assert_eq!(leer_lista(sin).unwrap()[0].autor, "Qwen");
    }

    #[test]
    fn t1_una_lista_que_no_se_entiende_es_un_error() {
        assert!(leer_lista("<html>").is_err());
        assert!(leer_lista(r#"{"error":"x"}"#).is_err());
    }

    #[test]
    fn t1_la_pagina_siguiente_sale_del_link_real() {
        let cabecera = "<https://huggingface.co/api/models?apps=llama.cpp&sort=likes&limit=3\
                        &cursor=eyIkb3IiOlt7>; rel=\"next\"";
        assert_eq!(
            enlace_siguiente(cabecera).as_deref(),
            Some("https://huggingface.co/api/models?apps=llama.cpp&sort=likes&limit=3&cursor=eyIkb3IiOlt7")
        );
    }

    #[test]
    fn t1_sin_rel_next_no_hay_pagina_siguiente() {
        assert_eq!(enlace_siguiente("<https://x/y>; rel=\"prev\""), None);
        assert_eq!(enlace_siguiente(""), None);
        assert_eq!(enlace_siguiente("<>; rel=\"next\""), None);
        assert_eq!(
            enlace_siguiente("<https://x/a>; rel=\"prev\", <https://x/b>; rel=\"next\"").as_deref(),
            Some("https://x/b")
        );
    }

    #[test]
    fn t9_la_renovacion_de_la_cuota_sale_del_parametro_t() {
        assert_eq!(cuota_se_renueva_en("\"api\";r=0;t=149"), Some(149));
        assert_eq!(cuota_se_renueva_en("\"api\";r=0"), None);
    }

    #[test]
    fn t1_la_cuota_que_queda_sale_del_parametro_r() {
        assert_eq!(cuota_restante("\"api\";r=499;t=149"), Some(499));
        assert_eq!(cuota_restante("\"api\";t=149;r=0"), Some(0));
        assert_eq!(cuota_restante("\"api\";t=149"), None);
        assert_eq!(cuota_restante("\"api\";r=muchas"), None);
    }

    #[test]
    fn la_url_del_detalle_conserva_la_barra_del_repositorio() {
        assert_eq!(
            url_de_detalle("https://huggingface.co/api", "Qwen/Qwen2.5 Coder"),
            "https://huggingface.co/api/models/Qwen/Qwen2.5%20Coder?blobs=true"
        );
    }
}
