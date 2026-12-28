//! Con qué fichero se carga cada modelo: el configurado, con el suyo, aunque esté en otra carpeta y en la
//! de los modelos haya otro con el mismo nombre; los demás, con el de la carpeta de modelos.

use std::path::{Path, PathBuf};

use super::motor_del_equipo::MotorDelEquipo;
use super::propuesta::{fichero_en_la_carpeta, tamano_en_la_carpeta, tiene_fichero};
use crate::config::Config;
use crate::error::Resultado;
use crate::motor::carpeta_de_modelos::{self, bytes_del_modelo};
use crate::motor::fichero_de_modelo::{con_extension, nombre_de_modelo};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DondeSeCargan {
    carpeta: PathBuf,
    /// El fichero del configurado, si no falta.
    configurado: Option<PathBuf>,
}

impl DondeSeCargan {
    pub fn de(config: &Config) -> Self {
        Self {
            carpeta: config.resolver(&config.revision.carpeta_de_modelos),
            configurado: config
                .ruta_del_modelo()
                .filter(|_| !config.falta_el_modelo())
                .map(|modelo| modelo.ruta),
        }
    }

    /// El fichero del configurado, si se llama así y no falta.
    pub fn el_configurado(&self, nombre: &str) -> Option<&Path> {
        self.configurado
            .as_deref()
            .filter(|ruta| nombre_de_modelo(ruta).as_deref() == Some(nombre))
    }

    /// El fichero con que se carga el modelo que se llama `nombre`. Si se ha borrado de la carpeta
    /// mientras tanto, el que tendría entero: el error de leerlo lo dirá.
    pub(super) fn el_de(&self, nombre: &str) -> Resultado<PathBuf> {
        if let Some(configurado) = self.el_configurado(nombre) {
            return Ok(configurado.to_path_buf());
        }
        let en_modelos = carpeta_de_modelos::modelos_con_tamano(&self.carpeta)?;
        let fichero =
            fichero_en_la_carpeta(nombre, &en_modelos).map(|(fichero, _)| fichero.clone());
        Ok(self
            .carpeta
            .join(fichero.unwrap_or_else(|| con_extension(nombre))))
    }

    /// Los modelos de la carpeta, cada uno con lo que pesa el fichero con que se carga.
    pub fn modelos_con_tamano(&self) -> Resultado<Vec<(String, u64)>> {
        carpeta_de_modelos::modelos_con_tamano(&self.carpeta)
            .map(|en_modelos| self.con_su_tamano(en_modelos))
    }

    /// `en_modelos`, los modelos de la carpeta, con el tamaño del fichero que se carga si es otro.
    pub fn con_su_tamano(&self, mut en_modelos: Vec<(String, u64)>) -> Vec<(String, u64)> {
        for (fichero, tamano) in &mut en_modelos {
            let configurado = nombre_de_modelo(Path::new(fichero))
                .and_then(|nombre| self.el_configurado(&nombre))
                .and_then(|ruta| bytes_del_modelo(ruta).ok());
            *tamano = configurado.unwrap_or(*tamano);
        }
        en_modelos
    }

    /// `en_modelos`, los modelos de la carpeta, y el configurado si se carga desde otra: tampoco falta.
    pub fn y_el_configurado(&self, en_modelos: Vec<(String, u64)>) -> Vec<(String, u64)> {
        let mut todos = self.con_su_tamano(en_modelos);
        let configurado = self.configurado.as_deref().and_then(|ruta| {
            let nombre = nombre_de_modelo(ruta).filter(|nombre| !tiene_fichero(nombre, &todos))?;
            Some((con_extension(&nombre), bytes_del_modelo(ruta).ok()?))
        });
        todos.extend(configurado);
        todos
    }

    /// Lo que pesa el fichero con que se carga el modelo que se llama `nombre`, si está. `en_modelos`, los
    /// modelos de la carpeta.
    pub fn lo_que_pesa(&self, nombre: &str, en_modelos: &[(String, u64)]) -> Option<u64> {
        self.el_configurado(nombre)
            .and_then(|ruta| bytes_del_modelo(ruta).ok())
            .or_else(|| tamano_en_la_carpeta(nombre, en_modelos))
    }

    /// Si el motor instalado carga el modelo que se llama `nombre`, por la cabecera del fichero con que
    /// se carga. `en_modelos`, los modelos de la carpeta.
    pub fn lo_carga(
        &self,
        motor: &MotorDelEquipo,
        en_modelos: &[(String, u64)],
        nombre: &str,
    ) -> bool {
        match self.el_configurado(nombre) {
            Some(configurado) => motor.carga_el_fichero(configurado),
            None => motor.carga_el_modelo(&self.carpeta, en_modelos, nombre),
        }
    }

    /// El fichero del configurado, si se llama como `fichero`, de la carpeta de modelos, y es otro: con
    /// ese nombre se carga el configurado, y el de la carpeta no se usa.
    pub fn el_que_se_usa_en_vez_de(&self, fichero: &str) -> Option<&Path> {
        let nombre = nombre_de_modelo(Path::new(fichero))?;
        let ruta_real =
            |ruta: &Path| std::fs::canonicalize(ruta).unwrap_or_else(|_| ruta.to_path_buf());
        self.el_configurado(&nombre)
            .filter(|ruta| ruta_real(ruta) != ruta_real(&self.carpeta.join(fichero)))
    }
}

#[cfg(test)]
impl DondeSeCargan {
    /// Sin modelo configurado.
    pub(super) fn de_la_carpeta(carpeta: PathBuf) -> Self {
        Self {
            carpeta,
            configurado: None,
        }
    }

    pub(super) fn con_el_configurado(self, configurado: PathBuf) -> Self {
        Self {
            configurado: Some(configurado),
            ..self
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::compatibilidad::instalado::pruebas_apoyo::modelo;
    use crate::revision::motor_del_equipo::pruebas_apoyo::motor_b1;

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre.
    #[test]
    fn el_configurado_se_carga_y_pesa_lo_que_el_suyo_si_no_falta() {
        for (el_suyo, pesa, carpeta) in [(Some("uno más grande"), 15, "otra"), (None, 3, "modelos")]
        {
            let raiz = tempfile::tempdir().unwrap();
            for nombre in ["modelos", "otra"] {
                std::fs::create_dir(raiz.path().join(nombre)).unwrap();
            }
            let en = |carpeta: &str| raiz.path().join(carpeta).join("m.gguf");
            std::fs::write(en("modelos"), "uno").unwrap();
            std::fs::write(raiz.path().join("modelos/n.gguf"), "otro").unwrap();
            if let Some(contenido) = el_suyo {
                std::fs::write(en("otra"), contenido).unwrap();
            }
            let toml = raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"otra/m.gguf\"\n").unwrap();
            let se_cargan = DondeSeCargan::de(&Config::cargar(&toml).unwrap());

            let mut hay = se_cargan.modelos_con_tamano().unwrap();
            hay.sort();
            assert_eq!(hay, [("m.gguf".into(), pesa), ("n.gguf".into(), 4)]);
            assert_eq!(se_cargan.el_de("m").unwrap(), en(carpeta));
            let modelos = raiz.path().join("modelos");
            assert_eq!(se_cargan.el_de("n").unwrap(), modelos.join("n.gguf"));
            let en_su_lugar = se_cargan.el_que_se_usa_en_vez_de("m.gguf");
            assert_eq!(en_su_lugar.is_some(), carpeta == "otra");
            assert_eq!(se_cargan.el_que_se_usa_en_vez_de("n.gguf"), None);
            // Con el configurado en la carpeta de modelos, escrito de otra manera, no hay otro.
            let escrito = raiz.path().join("otra/../modelos/m.gguf");
            let el_mismo = se_cargan.con_el_configurado(escrito);
            assert_eq!(el_mismo.el_que_se_usa_en_vez_de("m.gguf"), None);
        }
    }

    /// Del configurado se mira la cabecera del suyo y de los demás la de la carpeta.
    #[test]
    fn el_motor_carga_un_modelo_si_carga_el_fichero_que_se_usa() {
        let (_reconocido, lo_carga) = modelo("qwen4exp", "llama3");
        let (_nuevo, no_lo_carga) = modelo("qwen4exp", "qwen4");
        for (el_configurado, el_de_la_carpeta, esperado) in [
            (&lo_carga, &no_lo_carga, true),
            (&no_lo_carga, &lo_carga, false),
        ] {
            let raiz = tempfile::tempdir().unwrap();
            for nombre in ["m.gguf", "n.gguf"] {
                std::fs::copy(el_de_la_carpeta, raiz.path().join(nombre)).unwrap();
            }
            let suyo = raiz.path().join("otra/m.gguf");
            std::fs::create_dir(raiz.path().join("otra")).unwrap();
            std::fs::copy(el_configurado, &suyo).unwrap();
            let de_la_carpeta = DondeSeCargan::de_la_carpeta(raiz.path().to_path_buf());
            let se_cargan = de_la_carpeta.con_el_configurado(suyo);
            let en_modelos = [("m.gguf".to_string(), 1), ("n.gguf".to_string(), 1)];
            let motor = motor_b1();
            assert_eq!(se_cargan.lo_carga(&motor, &en_modelos, "m"), esperado);
            assert_eq!(se_cargan.lo_carga(&motor, &en_modelos, "n"), !esperado);
        }
    }
}
