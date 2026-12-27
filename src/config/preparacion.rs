//! `[preparacion]`: cómo prepara Programator una propuesta en una copia del proyecto, sin tocar el
//! proyecto (encargo `preparar:`).
//!
//! Las órdenes van por extensión, como los comprobadores de `[verificacion]`, y en tres clases:
//! `previas`, sin aislar y solo para bajar dependencias; `formatear`, aislada, cuyo fallo corta lo
//! que sigue; y `aisladas`, que formatean, compilan o prueban sin red. Ninguna pasa por un shell.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::num::NonZeroU64;

/// La subcarpeta del espacio del agente donde se hacen las copias si `[preparacion] carpeta` no
/// dice otra: lo que no se versiona y se puede borrar, junto a lo demás del agente.
pub const CARPETA_EN_EL_ESPACIO_DEL_AGENTE: &str = "preparacion";
/// Medio gigabyte: un proyecto de código con su historia cabe de sobra, y una carpeta de datos o
/// de compilaciones que se coló en git no llena el disco a escondidas.
pub const TOPE_MIB_POR_DEFECTO: u64 = 512;
/// Dos días: lo que tarda de sobra quien encargó en mirar la copia, sin que se acumulen.
pub const DIAS_DE_VIDA_POR_DEFECTO: u64 = 2;
/// Diez minutos por orden: una compilación de Rust desde cero de un proyecto mediano.
pub const TIEMPO_MAXIMO_POR_DEFECTO_SEGUNDOS: u64 = 600;

/// La sección entera.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Preparacion {
    /// Dónde se hacen las copias, relativa a la carpeta de trabajo. Sin ella, en el espacio del
    /// agente: ver [`Preparacion::carpeta_de_las_copias`].
    #[serde(default)]
    pub carpeta: Option<String>,
    /// Lo más que puede ocupar lo que se copia, en MiB. Por encima no se copia nada.
    #[serde(default = "tope_mib_por_defecto")]
    pub tope_mib: u64,
    /// Tras cuántos días se borra una copia de la que nadie dijo nada.
    #[serde(default = "dias_de_vida_por_defecto")]
    pub dias_de_vida: u64,
    /// Lo más que puede durar cada orden.
    #[serde(default = "tiempo_maximo_por_defecto")]
    pub tiempo_maximo_segundos: u64,
    /// Extensión (sin punto) → sus órdenes.
    #[serde(default)]
    pub ordenes: BTreeMap<String, OrdenesDeLaExtension>,
    /// En Linux, lo que se antepone a las órdenes aisladas en lugar del envoltorio de fábrica de
    /// las comprobaciones del banco. Una lista vacía no vale: se avisa y se usa el de fábrica.
    #[serde(default)]
    pub envoltorio: Option<Vec<String>>,
    /// En Linux, lo que se prueba si el envoltorio no funciona, en lugar del de fábrica, el de
    /// bwrap (`[comprobacion_local] envoltorio_de_respaldo`). Vacío, no se prueba ninguno.
    #[serde(default)]
    pub envoltorio_de_respaldo: Option<Vec<String>>,
    /// En Linux, lo que pueden leer las órdenes aisladas en lugar de la lista de fábrica de las
    /// comprobaciones del banco (`[comprobacion_local] lectura_del_codigo`).
    #[serde(default)]
    pub lectura_del_codigo: Option<Vec<String>>,
    /// Lo que pueden leer en cada carpeta que contiene a la copia, en lugar de la lista de fábrica
    /// de las comprobaciones del banco (`[comprobacion_local] ficheros_de_los_antepasados`).
    #[serde(default)]
    pub ficheros_de_los_antepasados: Option<Vec<String>>,
    /// En Linux, lo que pueden escribir además de la copia y su carpeta de cachés, en lugar de la
    /// lista de fábrica (`[comprobacion_local] escritura_del_codigo`).
    #[serde(default)]
    pub escritura_del_codigo: Option<Vec<String>>,
    /// En Linux, las carpetas que las órdenes aisladas ven vacías, en lugar de la lista de fábrica
    /// (`[comprobacion_local] carpetas_tapadas`).
    #[serde(default)]
    pub carpetas_tapadas: Option<Vec<String>>,
    /// Las variables de entorno de quien usa Programator que reciben las órdenes aisladas, en
    /// lugar de la lista de fábrica (`[comprobacion_local] variables_heredadas`). Las demás no les
    /// llegan.
    #[serde(default)]
    pub variables_heredadas: Option<Vec<String>>,
    /// En Linux, cuántos procesos e hilos pueden tener a la vez entre todos, en lugar del tope de
    /// fábrica (`[comprobacion_local] hilos_maximos`). Un `0` no vale: no se podría lanzar nada.
    #[serde(default)]
    pub hilos_maximos: Option<NonZeroU64>,
    /// En Linux, de lo libre de los procesos de tu usuario, el código se queda con
    /// `1 / divisor_de_lo_libre`, en lugar del de fábrica (`[comprobacion_local]
    /// divisor_de_lo_libre`). Un `0` no vale.
    #[serde(default)]
    pub divisor_de_lo_libre: Option<NonZeroU64>,
    /// En Linux, las tareas por debajo de las cuales el código va con un aviso (o, exigiendo el
    /// aislamiento completo, no se lanza), en lugar del mínimo de
    /// fábrica (`[comprobacion_local] tareas_minimas_del_codigo`). Un `0` no vale.
    #[serde(default)]
    pub tareas_minimas_del_codigo: Option<NonZeroU64>,
    /// En Linux, la memoria de todos sus procesos juntos y la de cada uno, en MiB, en lugar del
    /// tope de fábrica (`[comprobacion_local] memoria_maxima_mib`). Un `0` no vale.
    #[serde(default)]
    pub memoria_maxima_mib: Option<NonZeroU64>,
    /// En Linux, el grupo de control con los topes de todos sus procesos juntos, en lugar del de
    /// fábrica (`[comprobacion_local] grupo_de_control`). Vacío, van sin grupo.
    #[serde(default)]
    pub grupo_de_control: Option<Vec<String>>,
    /// En Linux, lo que puede ocupar cada carpeta tapada, en MiB, en lugar del tope de fábrica
    /// (`[comprobacion_local] tamano_de_las_tapadas_mib`). Un `0` no vale.
    #[serde(default)]
    pub tamano_de_las_tapadas_mib: Option<NonZeroU64>,
    /// Lo que pueden ocupar en el disco, en MiB, la carpeta de la preparación, con la copia y sus
    /// cachés, mientras corre una orden: si pasa, la orden se corta. En lugar del tope de fábrica
    /// (`[comprobacion_local] disco_maximo_mib`). Un `0` no vale.
    #[serde(default)]
    pub disco_maximo_mib: Option<NonZeroU64>,
    /// Lo más que se guarda de cada salida de una orden aislada, en MiB, en lugar del tope de
    /// fábrica (`[comprobacion_local] salida_maxima_mib`). Un `0` no vale.
    #[serde(default)]
    pub salida_maxima_mib: Option<NonZeroU64>,
    /// Si falta una capa del aislamiento: con `false`, de fábrica, las órdenes de preparar se
    /// ejecutan con lo que haya y se avisa una vez por sesión; con `true`, no se ejecutan y la
    /// respuesta dice por qué (`[comprobacion_local] exigir_aislamiento_completo`).
    #[serde(default)]
    pub exigir_aislamiento_completo: bool,
    /// En Linux, si el código puede crear sockets UNIX cuando las carpetas de los sockets del
    /// equipo quedan tapadas (`[comprobacion_local] permitir_sockets_unix_con_tapas`); de fábrica,
    /// sí. Sin tapas, nunca.
    #[serde(default = "crate::banco::config::permitir_sockets_unix_con_tapas_por_defecto")]
    pub permitir_sockets_unix_con_tapas: bool,
}

/// Las órdenes con que se prepara un fichero de una extensión. `{fichero}` se sustituye por la ruta
/// de la propuesta dentro de la copia.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdenesDeLaExtension {
    /// Sin aislar, antes que nada, y solo para bajar dependencias: nunca código del proyecto.
    #[serde(default)]
    pub previas: Vec<Vec<String>>,
    /// Si las previas solo descargan y no ejecutan nada de lo que leen, como `cargo fetch`. Sin
    /// esto, cuando la propuesta es un fichero que esas herramientas leen por su cuenta (un
    /// `package.json`, un `build.rs`...), las previas no se lanzan: correrían sin aislar lo que
    /// escribió el modelo, como los guiones de `npm install`.
    #[serde(default)]
    pub previas_sin_ejecutar_codigo: bool,
    /// Aislada; si falla, no se sigue, porque lo demás probaría un fichero sin formatear.
    #[serde(default)]
    pub formatear: Vec<String>,
    /// Aisladas y sin red; una que falla se cuenta y las demás siguen.
    #[serde(default)]
    pub aisladas: Vec<Vec<String>>,
}

fn tope_mib_por_defecto() -> u64 {
    TOPE_MIB_POR_DEFECTO
}
fn dias_de_vida_por_defecto() -> u64 {
    DIAS_DE_VIDA_POR_DEFECTO
}
fn tiempo_maximo_por_defecto() -> u64 {
    TIEMPO_MAXIMO_POR_DEFECTO_SEGUNDOS
}

impl Default for Preparacion {
    fn default() -> Self {
        Self {
            carpeta: None,
            tope_mib: tope_mib_por_defecto(),
            dias_de_vida: dias_de_vida_por_defecto(),
            tiempo_maximo_segundos: tiempo_maximo_por_defecto(),
            ordenes: BTreeMap::new(),
            envoltorio: None,
            envoltorio_de_respaldo: None,
            lectura_del_codigo: None,
            ficheros_de_los_antepasados: None,
            escritura_del_codigo: None,
            carpetas_tapadas: None,
            variables_heredadas: None,
            hilos_maximos: None,
            divisor_de_lo_libre: None,
            tareas_minimas_del_codigo: None,
            memoria_maxima_mib: None,
            grupo_de_control: None,
            tamano_de_las_tapadas_mib: None,
            disco_maximo_mib: None,
            salida_maxima_mib: None,
            exigir_aislamiento_completo: false,
            permitir_sockets_unix_con_tapas:
                crate::banco::config::PERMITIR_SOCKETS_UNIX_CON_TAPAS_POR_DEFECTO,
        }
    }
}

impl Preparacion {
    /// Dónde se hacen las copias del agente `agente`, relativa a la carpeta de trabajo: la de
    /// `carpeta` si se escribió, y si no `.gestor/<agente>/preparacion`, en su espacio. Con el
    /// nombre de fábrica es `.gestor/programator/preparacion`.
    pub fn carpeta_de_las_copias(&self, agente: &str) -> String {
        self.carpeta.clone().unwrap_or_else(|| {
            crate::protocolo::carpetas::en_el_espacio_del_agente(
                agente,
                CARPETA_EN_EL_ESPACIO_DEL_AGENTE,
            )
        })
    }

    /// Las órdenes para una extensión, sin distinguir mayúsculas.
    pub fn ordenes_de(&self, extension: &str) -> Option<&OrdenesDeLaExtension> {
        self.ordenes
            .iter()
            .find(|(clave, _)| clave.eq_ignore_ascii_case(extension))
            .map(|(_, ordenes)| ordenes)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sin_seccion_vale_lo_de_fabrica_y_no_hay_ordenes() {
        let preparacion: Preparacion = toml::from_str("").unwrap();
        assert_eq!(preparacion, Preparacion::default());
        assert_eq!(preparacion.carpeta, None);
        assert_eq!(
            preparacion.carpeta_de_las_copias("Programator"),
            ".gestor/programator/preparacion"
        );
        assert_eq!(preparacion.tope_mib, 512);
        assert_eq!(preparacion.dias_de_vida, 2);
        assert!(preparacion.ordenes_de("rs").is_none());
        assert!(!preparacion.exigir_aislamiento_completo);
    }

    #[test]
    fn exigir_el_aislamiento_completo_se_lee() {
        let preparacion: Preparacion =
            toml::from_str("exigir_aislamiento_completo = true").unwrap();
        assert!(preparacion.exigir_aislamiento_completo);
    }

    #[test]
    fn permitir_los_sockets_unix_con_tapas_se_lee_y_de_fabrica_si() {
        assert!(Preparacion::default().permitir_sockets_unix_con_tapas);
        let sin_clave: Preparacion = toml::from_str("").unwrap();
        assert!(sin_clave.permitir_sockets_unix_con_tapas);
        let preparacion: Preparacion =
            toml::from_str("permitir_sockets_unix_con_tapas = false").unwrap();
        assert!(!preparacion.permitir_sockets_unix_con_tapas);
    }

    /// Los topes de Linux de las órdenes aisladas se leen, y un `0` no se admite.
    #[test]
    fn los_topes_de_las_ordenes_aisladas_se_leen_y_no_pueden_ser_cero() {
        let preparacion: Preparacion = toml::from_str(
            "hilos_maximos = 64\nmemoria_maxima_mib = 1024\ngrupo_de_control = []\n\
             tamano_de_las_tapadas_mib = 32\nvariables_heredadas = [\"PATH\"]\n\
             divisor_de_lo_libre = 3\ntareas_minimas_del_codigo = 10\ndisco_maximo_mib = 100\n\
             salida_maxima_mib = 2",
        )
        .unwrap();
        assert_eq!(preparacion.hilos_maximos, NonZeroU64::new(64));
        assert_eq!(preparacion.memoria_maxima_mib, NonZeroU64::new(1024));
        assert_eq!(preparacion.grupo_de_control, Some(Vec::new()));
        assert_eq!(preparacion.tamano_de_las_tapadas_mib, NonZeroU64::new(32));
        assert_eq!(preparacion.divisor_de_lo_libre, NonZeroU64::new(3));
        assert_eq!(preparacion.tareas_minimas_del_codigo, NonZeroU64::new(10));
        assert_eq!(preparacion.disco_maximo_mib, NonZeroU64::new(100));
        assert_eq!(preparacion.salida_maxima_mib, NonZeroU64::new(2));
        assert_eq!(
            preparacion.variables_heredadas,
            Some(vec!["PATH".to_string()])
        );
        for clave in [
            "hilos_maximos",
            "memoria_maxima_mib",
            "tamano_de_las_tapadas_mib",
            "divisor_de_lo_libre",
            "tareas_minimas_del_codigo",
            "disco_maximo_mib",
            "salida_maxima_mib",
        ] {
            assert!(
                toml::from_str::<Preparacion>(&format!("{clave} = 0")).is_err(),
                "{clave}"
            );
        }
    }

    /// Sin `carpeta`, las copias van al espacio del agente que se llame como diga
    /// `[agente] nombre`; con ella, adonde diga, se llame como se llame el agente.
    #[test]
    fn la_carpeta_de_las_copias_sigue_al_agente_salvo_que_se_escriba() {
        let de_fabrica = Preparacion::default();
        assert_eq!(
            de_fabrica.carpeta_de_las_copias("Ayudante"),
            ".gestor/ayudante/preparacion"
        );

        let escrita: Preparacion = toml::from_str("carpeta = \"copias/aqui\"").unwrap();
        assert_eq!(escrita.carpeta_de_las_copias("Ayudante"), "copias/aqui");
        assert_eq!(escrita.carpeta_de_las_copias("Programator"), "copias/aqui");
    }

    #[test]
    fn las_ordenes_se_leen_por_extension_y_clase() {
        let preparacion: Preparacion = toml::from_str(
            r#"
[ordenes.rs]
previas = [["cargo", "fetch"]]
formatear = ["cargo", "fmt"]
aisladas = [["cargo", "build", "--offline"], ["cargo", "test", "--offline"]]
"#,
        )
        .unwrap();

        let rs = preparacion.ordenes_de("RS").unwrap();
        assert_eq!(rs.previas, [["cargo", "fetch"]]);
        assert_eq!(rs.formatear, ["cargo", "fmt"]);
        assert_eq!(rs.aisladas.len(), 2);
    }

    /// Una clase mal escrita (`aislada`) no se puede quedar en nada sin decirlo.
    #[test]
    fn una_clase_desconocida_se_rechaza() {
        let error =
            toml::from_str::<Preparacion>("[ordenes.rs]\naislada = [[\"cargo\", \"test\"]]\n")
                .unwrap_err();
        assert!(error.to_string().contains("aislada"), "{error}");
    }
}
