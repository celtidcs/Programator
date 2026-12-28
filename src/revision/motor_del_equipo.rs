//! Qué carga el motor instalado en este equipo: la tabla de modelos lo dice de cada arquitectura,
//! la elección no da por bueno un modelo que no carga, la búsqueda no propone probarlo y la
//! descarga avisa antes de bajarlo.
//!
//! Lo que decide está en `motor::compatibilidad`, que es puro. Aquí se pregunta su compilación al
//! motor una sola vez y solo cuando hace falta, porque `--version` lo arranca, y la cabecera de
//! cada fichero de la carpeta de modelos se lee una sola vez. Lo que no se sabe (sin motor
//! configurado, un motor que no dice su compilación o una compilación que la lista no trae) no se
//! da por desconocido: no se inventa que el motor no carga algo.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::motor::compatibilidad::{frente_a, la_que_lo_reconoce, ModeloMasNuevo};
use crate::motor::compilacion::{lista_incluida, ListaDeCompatibles, NumeroDeCompilacion};
use crate::motor::gguf::{self, MetadatosModelo};
use crate::motor::mensajes::modelo_mas_nuevo_que_el_motor;
use crate::motor::partes::nombre_del_modelo;
use crate::motor::version_del_motor::compilacion_instalada;

/// Lo que se sabe del motor ante la arquitectura de un modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconocimiento {
    /// El motor instalado la reconoce.
    ElInstalado,
    /// El instalado no; sí esta compilación comprobada con Programator, la más nueva que la trae.
    OtraCompilacion(NumeroDeCompilacion),
    /// Ninguna compilación comprobada con Programator la reconoce todavía.
    Ninguna,
}

/// Lo que el motor instalado no carga de un modelo, con el aviso que lo explica: qué no reconoce,
/// de qué compilación es el motor y cuál la reconoce, si alguna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoLoCarga {
    pub falta: ModeloMasNuevo,
    pub aviso: String,
}

/// La compilación del motor instalado y la lista que dice qué reconoce cada una. Solo existe si
/// la lista trae esa compilación.
#[derive(Debug, Clone)]
struct Sabido {
    lista: ListaDeCompatibles,
    instalada: NumeroDeCompilacion,
}

/// El motor instalado de este equipo, para saber qué modelos carga.
///
/// Invariante: la compilación se pregunta como mucho una vez, y cada fichero se mira como mucho
/// una vez; lo que no se sabe cuenta como que sí lo carga.
pub struct MotorDelEquipo {
    binario: Option<PathBuf>,
    sabido: OnceCell<Option<Sabido>>,
    /// Si carga cada fichero ya mirado, por su ruta.
    ficheros: RefCell<BTreeMap<PathBuf, bool>>,
}

impl MotorDelEquipo {
    /// El motor del ejecutable `binario`, que no se pregunta hasta que haga falta. Sin ejecutable
    /// no se sabe nada de él.
    pub fn del_binario(binario: Option<PathBuf>) -> Self {
        Self {
            binario,
            sabido: OnceCell::new(),
            ficheros: RefCell::new(BTreeMap::new()),
        }
    }

    /// El motor de `[motor] binario`.
    pub fn de_la_configuracion(config: &Config) -> Self {
        Self::del_binario(config.ruta_del_motor().map(|motor| motor.ruta))
    }

    /// Un motor cuya compilación ya se sabe, sin preguntar a ningún ejecutable. Si la lista no
    /// trae `instalada`, no se sabe qué reconoce.
    pub fn ya_sabido(lista: ListaDeCompatibles, instalada: NumeroDeCompilacion) -> Self {
        let sabido = lista
            .compilacion(instalada)
            .is_some()
            .then_some(Sabido { lista, instalada });
        Self {
            binario: None,
            sabido: OnceCell::from(sabido),
            ficheros: RefCell::new(BTreeMap::new()),
        }
    }

    /// Lo sabido, preguntando al motor la primera vez.
    fn sabido(&self) -> Option<&Sabido> {
        self.sabido
            .get_or_init(|| {
                let binario = self.binario.as_deref()?;
                // La lista primero: sin ella no hace falta arrancar el motor para nada.
                let lista = lista_incluida()?;
                let instalada = compilacion_instalada(binario)?;
                lista.compilacion(instalada)?;
                Some(Sabido { lista, instalada })
            })
            .as_ref()
    }

    /// La compilación del motor instalado, si se sabe y la lista la trae.
    pub fn instalada(&self) -> Option<NumeroDeCompilacion> {
        self.sabido().map(|sabido| sabido.instalada)
    }

    /// Lo que el motor instalado no carga de un modelo con esa arquitectura y ese pre-tokenizador;
    /// `None` si lo carga o si no se sabe.
    pub fn lo_que_no_carga(
        &self,
        arquitectura: Option<&str>,
        pre_tokenizador: Option<&str>,
    ) -> Option<NoLoCarga> {
        let sabido = self.sabido()?;
        let compilacion = sabido.lista.compilacion(sabido.instalada)?;
        let falta = frente_a(compilacion, arquitectura, pre_tokenizador)?;
        let aviso = modelo_mas_nuevo_que_el_motor(
            Some(sabido.instalada),
            &falta,
            la_que_lo_reconoce(&sabido.lista, &falta),
        );
        Some(NoLoCarga { falta, aviso })
    }

    /// Lo que no carga de un modelo con esta cabecera.
    pub fn lo_que_no_carga_de(&self, cabecera: &MetadatosModelo) -> Option<NoLoCarga> {
        self.lo_que_no_carga(
            cabecera.arquitectura.as_deref(),
            cabecera.pre_tokenizador.as_deref(),
        )
    }

    /// Si el motor instalado reconoce `arquitectura`, otra compilación comprobada o ninguna;
    /// `None` si no se sabe la arquitectura o el motor.
    pub fn arquitectura(&self, arquitectura: Option<&str>) -> Option<Reconocimiento> {
        let arquitectura = arquitectura?;
        let sabido = self.sabido()?;
        let Some(no_la_carga) = self.lo_que_no_carga(Some(arquitectura), None) else {
            return Some(Reconocimiento::ElInstalado);
        };
        Some(
            la_que_lo_reconoce(&sabido.lista, &no_la_carga.falta)
                .map_or(Reconocimiento::Ninguna, Reconocimiento::OtraCompilacion),
        )
    }

    /// Si el motor instalado carga el fichero `ruta`, por su cabecera. Una cabecera que no se lee
    /// no se da por desconocida: ya lo dirá el motor al cargarla.
    pub fn carga_el_fichero(&self, ruta: &Path) -> bool {
        if self.sabido().is_none() {
            return true;
        }
        if let Some(&carga) = self.ficheros.borrow().get(ruta) {
            return carga;
        }
        let carga = match gguf::leer_metadatos(ruta) {
            Ok(cabecera) => self.lo_que_no_carga_de(&cabecera).is_none(),
            Err(_) => true,
        };
        self.ficheros.borrow_mut().insert(ruta.to_path_buf(), carga);
        carga
    }

    /// Si el motor instalado carga el modelo que se llama `nombre` (sin extensión), de la carpeta
    /// de modelos `carpeta`, cuyos ficheros son `en_modelos`. Sin fichero no hay nada que mirar. No sabe
    /// cuál es el configurado: se pregunta por [`super::donde_se_cargan::DondeSeCargan::lo_carga`].
    pub(super) fn carga_el_modelo(
        &self,
        carpeta: &Path,
        en_modelos: &[(String, u64)],
        nombre: &str,
    ) -> bool {
        en_modelos
            .iter()
            .find(|(fichero, _)| nombre_del_modelo(fichero) == Some(nombre))
            .is_none_or(|(fichero, _)| self.carga_el_fichero(&carpeta.join(fichero)))
    }
}

/// Una lista de dos compilaciones para las pruebas de la revisión. La b1 reconoce las
/// arquitecturas `llama` y `qwen4exp` y el pre-tokenizador `llama3`; la b2, además, la
/// arquitectura `gemma9` y el pre-tokenizador `qwen4`. Ninguna reconoce `qwen5`.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use super::MotorDelEquipo;
    use crate::motor::compilacion::{ListaDeCompatibles, NumeroDeCompilacion};

    pub(crate) fn lista_de_dos() -> ListaDeCompatibles {
        let entrada = |version: &str, arquitecturas: &str, pre: &str| {
            format!(
                "[[compilacion]]\nversion = \"{version}\"\nfecha = \"2026-09-16\"\n\
                 programator = \"1.6.0\"\narquitecturas = [{arquitecturas}]\n\
                 pre_tokenizadores = [{pre}]\n\n[[compilacion.paquete]]\n\
                 variante = \"windows-cuda-12.4-x64\"\nnombre = \"m-{version}.zip\"\n\
                 sha256 = \"{}\"\nbytes = 1\n\n",
                "a".repeat(64)
            )
        };
        let texto = format!(
            "fabrica = \"b1\"\n\n{}{}",
            entrada("b1", "\"llama\", \"qwen4exp\"", "\"llama3\""),
            entrada(
                "b2",
                "\"llama\", \"qwen4exp\", \"gemma9\"",
                "\"llama3\", \"qwen4\""
            ),
        );
        ListaDeCompatibles::leer(&texto).unwrap()
    }

    pub(crate) fn numero(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// El motor de la b1, con la lista de dos.
    pub(crate) fn motor_b1() -> MotorDelEquipo {
        MotorDelEquipo::ya_sabido(lista_de_dos(), numero("b1"))
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::{lista_de_dos, motor_b1, numero};
    use super::*;
    use crate::motor::compatibilidad::instalado::pruebas_apoyo::{modelo, motor_anterior_a_qwen4};
    use crate::motor::compatibilidad::Desconocido;

    #[test]
    fn cada_arquitectura_dice_quien_la_reconoce() {
        let motor = motor_b1();
        assert_eq!(
            motor.arquitectura(Some("llama")),
            Some(Reconocimiento::ElInstalado)
        );
        assert_eq!(
            motor.arquitectura(Some("gemma9")),
            Some(Reconocimiento::OtraCompilacion(numero("b2")))
        );
        assert_eq!(
            motor.arquitectura(Some("qwen5")),
            Some(Reconocimiento::Ninguna)
        );
        assert_eq!(motor.arquitectura(None), None, "sin arquitectura");
    }

    #[test]
    fn de_un_motor_que_no_se_sabe_no_se_dice_nada() {
        let sin_motor = MotorDelEquipo::del_binario(None);
        assert_eq!(sin_motor.instalada(), None);
        assert_eq!(sin_motor.arquitectura(Some("qwen5")), None);
        assert_eq!(sin_motor.lo_que_no_carga(Some("qwen5"), None), None);
        let fuera_de_la_lista = MotorDelEquipo::ya_sabido(lista_de_dos(), numero("b9"));
        assert_eq!(fuera_de_la_lista.instalada(), None);
        assert_eq!(fuera_de_la_lista.arquitectura(Some("qwen5")), None);
    }

    #[test]
    fn lo_que_no_carga_nombra_lo_que_falta_y_quien_lo_reconoce() {
        let motor = motor_b1();
        let no_carga = motor.lo_que_no_carga(Some("qwen4exp"), Some("qwen4"));
        let Some(no_carga) = no_carga else {
            panic!("la b1 no conoce el pre-tokenizador qwen4");
        };
        assert_eq!(no_carga.falta.que, Desconocido::PreTokenizador);
        for parte in ["(b1)", "«qwen4»", "la b2"] {
            assert!(
                no_carga.aviso.contains(parte),
                "{parte}: {}",
                no_carga.aviso
            );
        }
        assert_eq!(motor.lo_que_no_carga(Some("llama"), Some("llama3")), None);
    }

    /// Un motor anterior a Qwen4, preguntado de verdad (de mentira, pero con `--version`), no
    /// reconoce el pre-tokenizador de Qwen4; una arquitectura que no está en ninguna compilación
    /// sale como de ninguna.
    #[test]
    fn el_motor_de_la_configuracion_se_pregunta_por_su_compilacion() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = MotorDelEquipo::del_binario(Some(motor_anterior_a_qwen4(carpeta.path())));
        assert_eq!(motor.instalada(), Some(numero("b10993")));
        assert!(motor
            .lo_que_no_carga(Some("qwen4exp"), Some("qwen4"))
            .is_some());
        assert_eq!(
            motor.arquitectura(Some("arquitectura-que-no-existe")),
            Some(Reconocimiento::Ninguna)
        );
    }

    #[test]
    fn un_fichero_se_mira_por_su_cabecera_y_lo_que_no_se_lee_cuenta_como_que_carga() {
        let motor = motor_b1();
        let (_d1, nuevo) = modelo("qwen4exp", "qwen4");
        let (_d2, conocido) = modelo("llama", "llama3");
        assert!(!motor.carga_el_fichero(&nuevo));
        assert!(motor.carga_el_fichero(&conocido));
        let carpeta = tempfile::tempdir().unwrap();
        assert!(motor.carga_el_fichero(&carpeta.path().join("no-existe.gguf")));
        let sin_motor = MotorDelEquipo::del_binario(None);
        assert!(sin_motor.carga_el_fichero(&nuevo));
    }

    /// Lo mirado se recuerda: si el fichero cambia, la respuesta no cambia en la misma sesión.
    #[test]
    fn cada_fichero_se_mira_una_sola_vez() {
        let motor = motor_b1();
        let (_d, nuevo) = modelo("qwen4exp", "qwen4");
        assert!(!motor.carga_el_fichero(&nuevo));
        std::fs::write(&nuevo, b"ya no es un GGUF").unwrap();
        assert!(!motor.carga_el_fichero(&nuevo));
    }

    #[test]
    fn un_modelo_se_busca_por_su_nombre_en_la_carpeta() {
        let motor = motor_b1();
        let (_d, nuevo) = modelo("qwen4exp", "qwen4");
        let carpeta = nuevo.parent().unwrap();
        let fichero = nuevo.file_name().unwrap().to_string_lossy().into_owned();
        let nombre = nombre_del_modelo(&fichero).unwrap().to_string();
        let en_modelos = vec![(fichero, 1)];
        assert!(!motor.carga_el_modelo(carpeta, &en_modelos, &nombre));
        assert!(motor.carga_el_modelo(carpeta, &en_modelos, "otro"));
        assert!(motor.carga_el_modelo(carpeta, &[], &nombre));
    }

    /// Solo la primera parte trae la arquitectura: es la cabecera que se mira.
    #[test]
    fn de_un_partido_se_mira_la_cabecera_de_la_primera_parte() {
        let motor = motor_b1();
        let (dir, entero) = modelo("qwen4exp", "qwen4");
        let carpeta = dir.path().join("partido");
        std::fs::create_dir(&carpeta).unwrap();
        std::fs::copy(&entero, carpeta.join("p-00001-of-00002.gguf")).unwrap();
        std::fs::write(carpeta.join("p-00002-of-00002.gguf"), b"sin arquitectura").unwrap();
        let en_modelos = crate::motor::carpeta_de_modelos::modelos_con_tamano(&carpeta).unwrap();
        assert!(!motor.carga_el_modelo(&carpeta, &en_modelos, "p"));
    }
}
