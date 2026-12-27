//! La ficha del motor: `motor.toml`, que dejan junto a `llama-server` los guiones de preparación
//! y la puesta al día del motor, con la compilación y la variante que instalaron.
//!
//! Que exista es lo que dice que el motor lo instaló Programator: sin ficha, el motor lo puso la
//! persona a mano y Programator no lo cambia nunca.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::compilacion::{NumeroDeCompilacion, Variante, VersionDeProgramator};

/// El nombre de la ficha, junto al binario del motor. Es el que escriben los guiones de
/// preparación (`$NombreDeLaFichaDelMotor` y `NOMBRE_DE_LA_FICHA_DEL_MOTOR`).
pub const NOMBRE_DE_LA_FICHA: &str = "motor.toml";

/// Lo que dice la ficha: qué compilación y qué variante son y, si la bajó la puesta al día del
/// motor, la versión de Programator con que la lista la da por comprobada (la que adopta una
/// versión que no conoce las demás claves, como la 1.6.0) y las de otras series que la eligieron,
/// sin bajarla otra vez o al bajarla. Invariante: todo lo que trae es válido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FichaDelMotor {
    compilacion: NumeroDeCompilacion,
    variante: Variante,
    programator: Option<String>,
    tambien_elegida_para: Vec<String>,
}

/// La clave de las versiones que volvieron a elegir la descarga. Las versiones que no la conocen,
/// como la 1.6.0, la pasan por alto y siguen adoptando por `programator`.
const CLAVE_DE_LAS_OTRAS_SERIES: &str = "tambien_elegida_para";

#[derive(Debug, Deserialize)]
struct FichaCruda {
    compilacion: String,
    variante: String,
    programator: Option<String>,
    #[serde(default)]
    tambien_elegida_para: Vec<String>,
}

impl FichaDelMotor {
    /// Una ficha nueva, para escribirla.
    pub fn nueva(compilacion: NumeroDeCompilacion, variante: Variante) -> Self {
        Self {
            compilacion,
            variante,
            programator: None,
            tambien_elegida_para: Vec::new(),
        }
    }

    /// La misma ficha, de una compilación elegida para la versión `programator` de Programator
    /// (`MAYOR.MENOR.PARCHE`); sin cambios si `programator` no tiene esa forma.
    pub fn para_programator(mut self, programator: &str) -> Self {
        if VersionDeProgramator::desde_texto(programator).is_some() {
            self.programator = Some(programator.to_string());
        }
        self
    }

    /// La misma ficha, elegida también para la versión `programator`: si ya era de su serie, o si
    /// `programator` no tiene la forma `MAYOR.MENOR.PARCHE`, sin cambios. La versión con que se
    /// bajó se conserva, para que una versión anterior que la lea siga adoptándola.
    pub fn elegida_tambien_para(mut self, programator: &str) -> Self {
        let Some(version) = VersionDeProgramator::desde_texto(programator) else {
            return self;
        };
        if self.programator.is_none() {
            return self.para_programator(programator);
        }
        if !self.elegida_para_la_serie_de(version) {
            self.tambien_elegida_para.push(programator.to_string());
        }
        self
    }

    /// La misma ficha, con `programator` en la clave que leen todas las versiones, también la
    /// 1.6.0, y las que ya tenía detrás, sin repetir serie. Sin cambios si `programator` no tiene
    /// la forma `MAYOR.MENOR.PARCHE`.
    pub fn con_otra_serie_delante(self, programator: &str) -> Self {
        if VersionDeProgramator::desde_texto(programator).is_none() {
            return self;
        }
        let delante = Self::nueva(self.compilacion, self.variante).para_programator(programator);
        self.programator
            .iter()
            .chain(&self.tambien_elegida_para)
            .fold(delante, |ficha, version| {
                ficha.elegida_tambien_para(version)
            })
    }

    /// La misma ficha, sin las versiones de la serie MAYOR.MENOR de `version`: si `programator`
    /// era de esa serie, pasa a serlo la primera de las demás que queden. Sin ninguna de esa serie,
    /// sin cambios; si no queda ninguna versión, queda sin versión, como la de los guiones de
    /// preparación, que no se adopta.
    pub fn sin_la_serie_de(mut self, version: VersionDeProgramator) -> Self {
        let de_la_serie = |texto: &String| {
            VersionDeProgramator::desde_texto(texto).is_some_and(|v| v.misma_serie_que(version))
        };
        self.tambien_elegida_para
            .retain(|texto| !de_la_serie(texto));
        if self.programator.as_ref().is_some_and(de_la_serie) {
            self.programator = if self.tambien_elegida_para.is_empty() {
                None
            } else {
                Some(self.tambien_elegida_para.remove(0))
            };
        }
        self
    }

    /// La ficha que dice `texto`; `None` si no es un TOML con las dos claves válidas, o si dice
    /// una versión de Programator que no lo es.
    pub fn leer(texto: &str) -> Option<Self> {
        let cruda: FichaCruda = toml::from_str(texto).ok()?;
        for version in cruda.programator.iter().chain(&cruda.tambien_elegida_para) {
            VersionDeProgramator::desde_texto(version)?;
        }
        Some(Self {
            compilacion: NumeroDeCompilacion::desde_texto(&cruda.compilacion)?,
            variante: Variante::desde_nombre(&cruda.variante)?,
            programator: cruda.programator,
            tambien_elegida_para: cruda.tambien_elegida_para,
        })
    }

    /// El texto de la ficha, con la misma forma que escriben los guiones de preparación.
    pub fn componer(&self) -> String {
        let programator = self
            .programator
            .as_ref()
            .map(|version| format!("programator = \"{version}\"\n"))
            .unwrap_or_default();
        let otras = if self.tambien_elegida_para.is_empty() {
            String::new()
        } else {
            let versiones: Vec<String> = self
                .tambien_elegida_para
                .iter()
                .map(|version| format!("\"{version}\""))
                .collect();
            format!("{CLAVE_DE_LAS_OTRAS_SERIES} = [{}]\n", versiones.join(", "))
        };
        format!(
            "# Lo escribe Programator al instalar el motor en esta carpeta.\n\
             compilacion = \"{}\"\nvariante = \"{}\"\n{programator}{otras}",
            self.compilacion,
            self.variante.nombre()
        )
    }

    /// La versión de Programator de la clave `programator`, si la bajó la puesta al día.
    pub fn programator(&self) -> Option<VersionDeProgramator> {
        self.programator
            .as_deref()
            .and_then(VersionDeProgramator::desde_texto)
    }

    /// Si la bajó o la volvió a elegir la puesta al día para la misma versión MAYOR.MENOR que
    /// `programator`. Una ficha sin versión (la de los guiones de preparación) no es de ninguna.
    pub fn elegida_para_la_serie_de(&self, programator: VersionDeProgramator) -> bool {
        self.series()
            .into_iter()
            .any(|serie| serie.misma_serie_que(programator))
    }

    /// Las versiones de la ficha: la de `programator` y las que la eligieron después, en ese orden.
    pub fn series(&self) -> Vec<VersionDeProgramator> {
        self.programator
            .iter()
            .chain(&self.tambien_elegida_para)
            .filter_map(|version| VersionDeProgramator::desde_texto(version))
            .collect()
    }

    /// La compilación instalada.
    pub fn compilacion(&self) -> NumeroDeCompilacion {
        self.compilacion
    }

    /// La variante instalada.
    pub fn variante(&self) -> Variante {
        self.variante
    }
}

/// Dónde va la ficha del motor que está en `carpeta_del_motor`: en esa misma carpeta.
pub fn ruta_de_la_ficha(carpeta_del_motor: &Path) -> PathBuf {
    carpeta_del_motor.join(NOMBRE_DE_LA_FICHA)
}

/// La ficha que hay junto al motor `binario`; `None` si no hay o no se entiende.
pub fn ficha_junto_a(binario: &Path) -> Option<FichaDelMotor> {
    let carpeta = binario.parent()?;
    let texto = std::fs::read_to_string(ruta_de_la_ficha(carpeta)).ok()?;
    FichaDelMotor::leer(&texto)
}

/// Lo que necesitan las pruebas de otros módulos para leer una ficha como la lee la 1.6.0.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use serde::Deserialize;

    /// La ficha como la lee la 1.6.0 publicada (2a6e38b, `src/motor/ficha.rs`): la misma
    /// estructura, sin `deny_unknown_fields` y sin la clave de las otras series.
    #[derive(Deserialize)]
    struct FichaDeLa160 {
        compilacion: String,
        variante: String,
        programator: Option<String>,
    }

    /// La compilación, la variante y la versión de Programator que lee la 1.6.0 en `texto`.
    pub(crate) fn como_la_lee_la_160(texto: &str) -> (String, String, Option<String>) {
        let ficha: FichaDeLa160 = toml::from_str(texto).unwrap();
        (ficha.compilacion, ficha.variante, ficha.programator)
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::como_la_lee_la_160;
    use super::*;

    fn numero(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// La ficha que escriben los guiones se lee igual que la que escribe Programator.
    #[test]
    fn la_ficha_de_los_guiones_se_lee() {
        let de_los_guiones = "# Lo escribe el guion de preparacion al instalar el motor en esta \
                              carpeta.\ncompilacion = \"b10993\"\nvariante = \"windows-cuda-12.4-x64\"\n";
        let ficha = FichaDelMotor::leer(de_los_guiones).unwrap();
        assert_eq!(ficha.compilacion(), numero("b10993"));
        assert_eq!(ficha.variante(), Variante::WindowsCuda124X64);
        assert_eq!(ficha.programator(), None);
        assert_eq!(FichaDelMotor::leer(&ficha.componer()), Some(ficha));
    }

    /// La de una descarga dice para qué versión de Programator se eligió, y se lee igual.
    #[test]
    fn la_ficha_de_una_descarga_lleva_la_version_de_programator() {
        let ficha =
            FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64).para_programator("1.6.2");
        assert_eq!(
            ficha.programator(),
            VersionDeProgramator::desde_texto("1.6.0")
        );
        assert!(ficha.componer().contains("programator = \"1.6.2\""));
        assert_eq!(FichaDelMotor::leer(&ficha.componer()), Some(ficha.clone()));
        let sin_version = ficha.clone().para_programator("1.6");
        assert_eq!(sin_version, ficha);
        assert_eq!(
            FichaDelMotor::leer(&format!(
                "{}programator = \"x\"\n",
                FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64).componer()
            )),
            None
        );
    }

    #[test]
    fn una_ficha_con_algo_que_no_vale_no_se_lee() {
        for mala in [
            "compilacion = \"b1\"\n",
            "variante = \"linux-cuda-12.8-x64\"\n",
            "compilacion = \"1\"\nvariante = \"linux-cuda-12.8-x64\"\n",
            "compilacion = \"b1\"\nvariante = \"linux-vulkan\"\n",
            "compilacion = ",
        ] {
            assert_eq!(FichaDelMotor::leer(mala), None, "{mala}");
        }
    }

    /// Volver a elegirla para otra serie conserva la versión con que se bajó y añade la nueva en
    /// una clave que la 1.6.0 pasa por alto: leída como la lee la 1.6.0, sigue diciendo la 1.6.0.
    #[test]
    fn volver_a_elegirla_conserva_la_serie_con_que_se_bajo() {
        let bajada =
            FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64).para_programator("1.6.2");
        let elegida = bajada.clone().elegida_tambien_para("1.7.0");
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        assert_eq!(elegida.programator(), Some(serie("1.6.0")));
        assert!(elegida.elegida_para_la_serie_de(serie("1.6.9")));
        assert!(elegida.elegida_para_la_serie_de(serie("1.7.3")));
        assert!(!elegida.elegida_para_la_serie_de(serie("1.8.0")));
        assert!(!bajada.elegida_para_la_serie_de(serie("1.7.0")));
        let texto = elegida.componer();
        assert!(
            texto.contains("tambien_elegida_para = [\"1.7.0\"]"),
            "{texto}"
        );
        assert_eq!(FichaDelMotor::leer(&texto), Some(elegida.clone()));
        // Otra vez para la misma serie, o para la suya, no cambia nada.
        assert_eq!(elegida.clone().elegida_tambien_para("1.7.5"), elegida);
        assert_eq!(bajada.clone().elegida_tambien_para("1.6.0"), bajada);
        assert_eq!(bajada.clone().elegida_tambien_para("1.7"), bajada);
        // Una sin versión queda elegida para esa versión, como al bajarla.
        let sin_version = FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64);
        assert_eq!(
            sin_version.clone().elegida_tambien_para("1.7.0"),
            sin_version.para_programator("1.7.0")
        );

        // Como la lee la 1.6.0 publicada: la misma estructura, sin la clave nueva.
        assert_eq!(
            como_la_lee_la_160(&texto),
            (
                "b9".to_string(),
                "linux-cuda-12.8-x64".to_string(),
                Some("1.6.2".to_string())
            )
        );
    }

    /// Ponerle otra serie delante la deja en la clave que lee la 1.6.0 y conserva las demás, sin
    /// repetir la que ya estaba.
    #[test]
    fn otra_serie_delante_conserva_las_demas() {
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        let ficha = FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64)
            .para_programator("1.8.0")
            .elegida_tambien_para("1.7.2");
        let con_la_1_6 = ficha.clone().con_otra_serie_delante("1.6.0");
        assert_eq!(
            con_la_1_6.series(),
            [serie("1.6.0"), serie("1.8.0"), serie("1.7.0")]
        );
        assert_eq!(
            como_la_lee_la_160(&con_la_1_6.componer()).2,
            Some("1.6.0".to_string())
        );
        assert_eq!(con_la_1_6.compilacion(), ficha.compilacion());
        assert_eq!(con_la_1_6.variante(), ficha.variante());
        assert_eq!(
            ficha.clone().con_otra_serie_delante("1.7.0").series(),
            [serie("1.7.0"), serie("1.8.0")]
        );
        assert_eq!(ficha.clone().con_otra_serie_delante("1.6"), ficha);
    }

    /// Quitarle una serie: se van todas sus versiones; si era la de `programator`, la sustituye
    /// la primera de las demás; sin otras, queda sin versión; sin esa serie, no cambia.
    #[test]
    fn quitarle_una_serie_deja_las_demas() {
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        let de_tres = FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64)
            .para_programator("1.6.2")
            .elegida_tambien_para("1.7.0")
            .elegida_tambien_para("1.8.1");
        let sin_la_1_7 = de_tres.clone().sin_la_serie_de(serie("1.7.4"));
        assert_eq!(sin_la_1_7.programator(), Some(serie("1.6.0")));
        assert_eq!(sin_la_1_7.series(), [serie("1.6.0"), serie("1.8.0")]);
        let sin_la_1_6 = de_tres.clone().sin_la_serie_de(serie("1.6.0"));
        assert_eq!(sin_la_1_6.programator(), Some(serie("1.7.0")));
        assert_eq!(sin_la_1_6.series(), [serie("1.7.0"), serie("1.8.0")]);
        assert!(sin_la_1_6.componer().contains("programator = \"1.7.0\""));
        assert!(!sin_la_1_6.elegida_para_la_serie_de(serie("1.6.9")));
        assert_eq!(
            FichaDelMotor::leer(&sin_la_1_6.componer()),
            Some(sin_la_1_6)
        );
        assert_eq!(de_tres.clone().sin_la_serie_de(serie("1.9.0")), de_tres);
        let sola = FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64);
        assert_eq!(
            sola.clone()
                .para_programator("1.6.0")
                .sin_la_serie_de(serie("1.6.0")),
            sola
        );
    }

    #[test]
    fn una_version_mal_escrita_en_las_otras_series_invalida_la_ficha() {
        let base = FichaDelMotor::nueva(numero("b9"), Variante::LinuxCuda128X64)
            .para_programator("1.6.0")
            .componer();
        assert_eq!(
            FichaDelMotor::leer(&format!("{base}tambien_elegida_para = [\"1.7\"]\n")),
            None
        );
        assert!(FichaDelMotor::leer(&format!("{base}tambien_elegida_para = []\n")).is_some());
    }

    #[test]
    fn la_ficha_se_busca_junto_al_binario() {
        let carpeta = tempfile::tempdir().unwrap();
        let binario = carpeta.path().join("llama-server");
        assert_eq!(ficha_junto_a(&binario), None);
        let ficha = FichaDelMotor::nueva(numero("b7"), Variante::LinuxCuda128X64);
        // El nombre que escriben los guiones de preparación.
        std::fs::write(carpeta.path().join("motor.toml"), ficha.componer()).unwrap();
        assert_eq!(ficha_junto_a(&binario), Some(ficha));
    }
}
