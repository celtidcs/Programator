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
/// motor, la versión de Programator para la que la eligió. Invariante: todo lo que trae es
/// válido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FichaDelMotor {
    compilacion: NumeroDeCompilacion,
    variante: Variante,
    programator: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FichaCruda {
    compilacion: String,
    variante: String,
    programator: Option<String>,
}

impl FichaDelMotor {
    /// Una ficha nueva, para escribirla.
    pub fn nueva(compilacion: NumeroDeCompilacion, variante: Variante) -> Self {
        Self {
            compilacion,
            variante,
            programator: None,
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

    /// La ficha que dice `texto`; `None` si no es un TOML con las dos claves válidas, o si dice
    /// una versión de Programator que no lo es.
    pub fn leer(texto: &str) -> Option<Self> {
        let cruda: FichaCruda = toml::from_str(texto).ok()?;
        if let Some(programator) = &cruda.programator {
            VersionDeProgramator::desde_texto(programator)?;
        }
        Some(Self {
            compilacion: NumeroDeCompilacion::desde_texto(&cruda.compilacion)?,
            variante: Variante::desde_nombre(&cruda.variante)?,
            programator: cruda.programator,
        })
    }

    /// El texto de la ficha, con la misma forma que escriben los guiones de preparación.
    pub fn componer(&self) -> String {
        let programator = self
            .programator
            .as_ref()
            .map(|version| format!("programator = \"{version}\"\n"))
            .unwrap_or_default();
        format!(
            "# Lo escribe Programator al instalar el motor en esta carpeta.\n\
             compilacion = \"{}\"\nvariante = \"{}\"\n{programator}",
            self.compilacion,
            self.variante.nombre()
        )
    }

    /// La versión de Programator para la que se eligió, si la bajó la puesta al día.
    pub fn programator(&self) -> Option<VersionDeProgramator> {
        self.programator
            .as_deref()
            .and_then(VersionDeProgramator::desde_texto)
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

#[cfg(test)]
mod pruebas {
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
