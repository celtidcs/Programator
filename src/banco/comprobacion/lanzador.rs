//! Cómo se lanza cada orden de la comprobación local en este equipo.
//!
//! La carpeta local decide qué se ejecuta y dónde; el lanzador, cómo se crea el proceso. Así la
//! carpeta se prueba con un lanzador de mentira, sin crear procesos.
//!
//! Con `aislamiento = "integridad_baja"`, en Windows, cada carpeta preparada lleva su propio
//! AppContainer (`aislamiento_windows::preparada`), y cada orden va a través del ayudante
//! (`ayudante_aislado`): Programator se lanza a sí mismo con `--lanzar-aislado` y el nombre del
//! contenedor de la carpeta de la orden, lo mete en un Job y solo entonces le da la señal de
//! arrancar; el ayudante la lanza dentro del contenedor. Antes, se concede a la capacidad de los
//! contenedores leer las herramientas: las de `lectura_del_codigo`, el propio ayudante y la
//! instalación del programa de la orden. Mientras la orden corre, se mira cada poco si algún
//! proceso del Job tiene una conexión que sale del equipo.
//!
//! La excepción es el bash de Git, con el que va todo lo de las fichas del banco, también su
//! `preparar`: su runtime, msys, no arranca dentro de un AppContainer, así que va fuera de
//! cualquiera, solo con integridad baja, en el mismo Job y con el mismo entorno, como en la 1.6
//! (`aislado::encierro_para`). Ese bash lee lo que lee el usuario, salvo las fichas del banco
//! (`proteccion::ocultar_lo_esperado`), y tiene red; lo dicen el Manual y
//! `docs/defectos-conocidos.md`.
//!
//! Con `aislamiento = "espacio_de_nombres"`, en Linux, la orden va con el envoltorio en sus
//! argumentos, y se mira cada poco la tabla de conexiones de su espacio de red. En cuanto se ve un
//! destino fuera del equipo, la orden se corta.
//!
//! **Lo que falta.** De fábrica, si Windows no da contenedor, ni deja marcar la carpeta de
//! integridad baja, ni crear el Job, la orden va con lo que haya y la capa que falta se cuenta en
//! [`Vigilancia::carencias`]; con `exigir_aislamiento_completo = true`, no se lanza. Las marcas con
//! que el ayudante cuenta lo que le faltó a él se quitan de la salida de errores de la orden y van
//! al mismo sitio (`aislamiento::separar_las_marcas`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::tope_de_disco::{ConTopeDeDisco, TopeDeDisco};
use crate::aislamiento::{separar_las_marcas, Carencia, Exigencia, RutaSaltada};
use crate::banco::config::{Aislamiento, ComprobacionLocal};
use crate::banco::mensajes;
use crate::error::Resultado;
use crate::orden_acotada::{
    ejecutar_con_tope_entorno_y_contencion, DesenlaceDeOrden, EntornoDeLaOrden, TodoElArbol,
};

/// Lanza una orden en un directorio, con variables de entorno.
///
/// Las órdenes aisladas (con `espacio_de_nombres` o `integridad_baja`) reciben **solo** las
/// variables de `entorno`, sin heredar nada de Programator: quien llama pone ahí las permitidas del
/// sistema y las de la tanda (`local::entornos`). Las que no se aíslan las reciben encima de las
/// heredadas.
pub trait LanzadorConEntorno {
    /// Deja `carpeta` lista para que las órdenes trabajen en ella. Se llama una vez, recién creada
    /// y antes de la primera orden.
    fn preparar_carpeta(&mut self, _carpeta: &Path) -> Resultado<()> {
        Ok(())
    }

    fn lanzar(
        &mut self,
        argumentos: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
    ) -> DesenlaceDeOrden;

    /// Los destinos fuera del equipo a los que se vio conectarse a la última orden, y lo que
    /// impidió vigilarla, si algo lo impidió.
    fn vigilancia_de_la_ultima(&mut self) -> Vigilancia {
        Vigilancia::default()
    }

    /// El Programator que hace de ayudante del aislamiento (`--lanzar-aislado`): el que está
    /// corriendo, salvo que el lanzador diga otro.
    fn ejecutable_del_ayudante(&self) -> Resultado<PathBuf> {
        el_que_corre()
    }

    /// Deja a las órdenes que se lancen en `carpeta` (ya preparada) leer, solo leer, `rutas`,
    /// además de lo que lee de fábrica. En Windows se concede a la carpeta y se retira al
    /// soltarla; en Linux lo lleva la configuración de las órdenes, y aquí no hace nada.
    fn dejar_leer(&mut self, _carpeta: &Path, _rutas: &[PathBuf]) -> Resultado<()> {
        Ok(())
    }

    /// Desde ahora, corta la orden en marcha si las carpetas de `tope` pasan de su tamaño
    /// ([`super::tope_de_disco`]). Un lanzador que no lanza de verdad no hace nada.
    fn poner_tope_de_disco(&mut self, _tope: TopeDeDisco) {}
}

/// El ejecutable de este proceso, o por qué no se sabe.
fn el_que_corre() -> Resultado<PathBuf> {
    std::env::current_exe()
        .map_err(|causa| crate::error::Error::Aislamiento(mensajes::ejecutable_desconocido(&causa)))
}

/// Lo que se vio de la red mientras corría una orden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vigilancia {
    pub intentos_de_red: Vec<String>,
    /// Por qué no se pudo mirar, la primera vez que falló.
    pub fallo: Option<String>,
    /// Las capas del aislamiento que le faltaron a la orden y con las que se lanzó igualmente,
    /// sin repetir.
    pub carencias: Vec<Carencia>,
    /// Las rutas que no se le pudieron dar y se saltaron, sin repetir.
    pub rutas_saltadas: Vec<RutaSaltada>,
    /// Las carpetas de los sockets del equipo que no quedaron tapadas, sin repetir.
    pub sockets_sin_tapar: Vec<String>,
}

impl Vigilancia {
    /// Añade `carencias` a las suyas, sin repetir.
    fn con_las_carencias(mut self, carencias: impl IntoIterator<Item = Carencia>) -> Self {
        for carencia in carencias {
            if !self.carencias.contains(&carencia) {
                self.carencias.push(carencia);
            }
        }
        self
    }

    /// Añade `carpetas` a sus carpetas de los sockets sin tapar, sin repetir.
    fn con_los_sockets_sin_tapar(mut self, carpetas: impl IntoIterator<Item = String>) -> Self {
        for carpeta in carpetas {
            if !self.sockets_sin_tapar.contains(&carpeta) {
                self.sockets_sin_tapar.push(carpeta);
            }
        }
        self
    }

    /// Añade `saltadas` a sus rutas saltadas, sin repetir.
    fn con_las_rutas_saltadas(mut self, saltadas: impl IntoIterator<Item = RutaSaltada>) -> Self {
        for saltada in saltadas {
            if !self.rutas_saltadas.contains(&saltada) {
                self.rutas_saltadas.push(saltada);
            }
        }
        self
    }
}

/// Quita de la salida de errores de `desenlace` las marcas del ayudante y añade lo que cuentan a
/// las carencias y las rutas saltadas de `vigilancia`. Una orden que no terminó no deja salida: sus marcas se pierden, pero el
/// ayudante las escribe igual en cada orden.
fn con_las_marcas_aparte(
    desenlace: DesenlaceDeOrden,
    vigilancia: Vigilancia,
) -> (DesenlaceDeOrden, Vigilancia) {
    let DesenlaceDeOrden::Terminada {
        exito,
        codigo,
        estado,
        salida,
        errores,
    } = desenlace
    else {
        return (desenlace, vigilancia);
    };
    let (errores, marcas) = separar_las_marcas(&errores);
    (
        DesenlaceDeOrden::Terminada {
            exito,
            codigo,
            estado,
            salida,
            errores,
        },
        vigilancia
            .con_las_carencias(marcas.carencias)
            .con_las_rutas_saltadas(marcas.rutas_saltadas)
            .con_los_sockets_sin_tapar(marcas.sockets_sin_tapar),
    )
}

/// Los límites de una orden aislada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topes {
    pub procesos_maximos: u32,
    pub memoria_maxima_mib: u64,
    pub vigilar_red_cada: Duration,
}

/// Cómo se crea cada proceso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormaDeLanzar {
    /// La orden tal cual. El envoltorio de Linux, si lo hay, ya va en los argumentos.
    Directa,
    /// Linux: la orden tal cual, con el envoltorio en los argumentos, y la tabla de conexiones de
    /// su espacio de red mirada cada tanto. En cuanto se ve un intento, se corta.
    EnEspacioDeRed { vigilar_red_cada: Duration },
    /// Windows: en el AppContainer de su carpeta, con integridad baja y dentro de un Job con estos
    /// topes.
    Aislada(Topes),
}

impl FormaDeLanzar {
    /// La que pide la configuración.
    pub fn para(config: &ComprobacionLocal) -> Self {
        let vigilar_red_cada = Duration::from_millis(config.vigilar_red_cada_ms);
        match config.aislamiento {
            Aislamiento::IntegridadBaja => Self::Aislada(Topes {
                procesos_maximos: config.procesos_maximos,
                memoria_maxima_mib: config.memoria_maxima_mib,
                vigilar_red_cada,
            }),
            Aislamiento::EspacioDeNombres => Self::EnEspacioDeRed { vigilar_red_cada },
            Aislamiento::Ninguno => Self::Directa,
        }
    }
}

/// Lanza de verdad, sin shell de por medio salvo el intérprete configurado.
pub struct LanzadorLocal {
    forma: FormaDeLanzar,
    ultima: Vigilancia,
    /// El Programator que hace de ayudante en el AppContainer. `None`, el que está corriendo.
    ayudante: Option<PathBuf>,
    /// Los AppContainer de las carpetas preparadas y lo que pueden leer (Windows). Al soltar el
    /// lanzador se retira lo concedido a cada carpeta y se borran sus contenedores.
    contenedores: aislado::Contenedores,
    /// Si falta una capa del aislamiento de Windows: lanzar con lo que haya o no lanzar.
    exigencia: Exigencia,
    /// Lo más que pueden ocupar las carpetas donde escriben las órdenes, si se puso.
    disco: Option<TopeDeDisco>,
    /// Lo más que se guarda de cada salida de una orden, en bytes.
    salida_maxima: usize,
}

impl LanzadorLocal {
    /// Uno que lanza de la forma `forma`. Con [`FormaDeLanzar::Aislada`], sus contenedores solo
    /// leen, además de lo que Windows deja leer a todos, el ayudante y el programa de cada orden;
    /// [`LanzadorLocal::para`] les da también `lectura_del_codigo`.
    pub fn nuevo(forma: FormaDeLanzar) -> Self {
        Self {
            forma,
            ultima: Vigilancia::default(),
            ayudante: None,
            contenedores: Default::default(),
            exigencia: Exigencia::default(),
            disco: None,
            salida_maxima: crate::orden_acotada::en_bytes(
                crate::orden_acotada::SALIDA_MAXIMA_MIB_POR_DEFECTO,
            ),
        }
    }

    /// El mismo, con otra exigencia del aislamiento.
    pub fn con_exigencia(self, exigencia: Exigencia) -> Self {
        Self { exigencia, ..self }
    }

    /// El mismo, con otro Programator de ayudante. Lo usan las pruebas de integración, que no
    /// corren dentro de Programator.
    pub fn con_el_ayudante(self, ejecutable: PathBuf) -> Self {
        Self {
            ayudante: Some(ejecutable),
            ..self
        }
    }

    /// El que pide la configuración.
    pub fn para(config: &ComprobacionLocal) -> Self {
        Self {
            contenedores: aislado::Contenedores::para(config),
            exigencia: config.exigencia(),
            salida_maxima: crate::orden_acotada::en_bytes(config.salida_maxima_mib),
            ..Self::nuevo(FormaDeLanzar::para(config))
        }
    }
}

impl LanzadorConEntorno for LanzadorLocal {
    fn preparar_carpeta(&mut self, carpeta: &Path) -> Resultado<()> {
        match self.forma {
            FormaDeLanzar::Directa | FormaDeLanzar::EnEspacioDeRed { .. } => Ok(()),
            FormaDeLanzar::Aislada(_) => self.contenedores.preparar(carpeta, self.exigencia),
        }
    }

    fn lanzar(
        &mut self,
        argumentos: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
    ) -> DesenlaceDeOrden {
        let Some((programa, resto)) = argumentos.split_first() else {
            return DesenlaceDeOrden::NoSeLanzo(mensajes::orden_vacia());
        };
        let disco = self.disco.as_ref();
        let salida_maxima = self.salida_maxima;
        match self.forma {
            FormaDeLanzar::Directa => {
                let mut arbol = TodoElArbol::default();
                ejecutar_con_tope_entorno_y_contencion(
                    programa,
                    resto,
                    directorio,
                    tope,
                    EntornoDeLaOrden::EncimaDelHeredado(entorno),
                    &mut ConTopeDeDisco::nueva(&mut arbol, disco),
                    salida_maxima,
                )
            }
            FormaDeLanzar::EnEspacioDeRed { vigilar_red_cada } => {
                let (desenlace, vigilancia) = en_espacio_de_red::lanzar(
                    programa,
                    resto,
                    directorio,
                    entorno,
                    tope,
                    (vigilar_red_cada, disco, salida_maxima),
                );
                let (desenlace, vigilancia) = con_las_marcas_aparte(desenlace, vigilancia);
                self.ultima = vigilancia;
                desenlace
            }
            FormaDeLanzar::Aislada(topes) => {
                let (desenlace, vigilancia) = aislado::lanzar(
                    argumentos,
                    directorio,
                    entorno,
                    tope,
                    (topes, self.exigencia, disco, salida_maxima),
                    self.ayudante.as_deref(),
                    &self.contenedores,
                );
                let (desenlace, vigilancia) = con_las_marcas_aparte(desenlace, vigilancia);
                self.ultima = vigilancia;
                desenlace
            }
        }
    }

    fn vigilancia_de_la_ultima(&mut self) -> Vigilancia {
        std::mem::take(&mut self.ultima)
    }

    fn ejecutable_del_ayudante(&self) -> Resultado<PathBuf> {
        self.ayudante.clone().map_or_else(el_que_corre, Ok)
    }

    fn poner_tope_de_disco(&mut self, tope: TopeDeDisco) {
        self.disco = Some(tope);
    }

    fn dejar_leer(&mut self, carpeta: &Path, rutas: &[PathBuf]) -> Resultado<()> {
        match self.forma {
            FormaDeLanzar::Aislada(_) => self.contenedores.dejar_leer(carpeta, rutas),
            FormaDeLanzar::Directa | FormaDeLanzar::EnEspacioDeRed { .. } => Ok(()),
        }
    }
}

/// La orden a través del ayudante, en un Job y en el AppContainer de su carpeta.
#[cfg(windows)]
mod aislado {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use super::{ConTopeDeDisco, TopeDeDisco, Topes, Vigilancia};
    use crate::aislamiento::{Carencia, Exigencia, RutaSaltada};
    use crate::aislamiento_windows::preparada::{
        limpiar_los_contenedores_huerfanos, mensaje_carpeta_sin_contenedor,
    };
    use crate::aislamiento_windows::{
        conceder_las_herramientas, marcar_carpeta_de_integridad_baja, nombre_del_proceso,
        tabla_de_conexiones, CarpetaDelContenedor, Trabajo,
    };
    use crate::argumentos::orden_del_ayudante;
    use crate::ayudante_aislado::{EncierroDeWindows, SENAL_DE_ARRANQUE};
    use crate::banco::comprobacion::copia_del_interprete::raiz_de_git;
    use crate::banco::comprobacion::red::{de_los_procesos, intentos_de_red};
    use crate::banco::config::ComprobacionLocal;
    use crate::banco::mensajes;
    use crate::banco::rastro::expandir;
    use crate::error::Resultado;
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, variables_del_sistema, Contencion,
        DesenlaceDeOrden, EntornoDeLaOrden,
    };

    /// Las carpetas preparadas, cada una con su AppContainer, y lo que pueden leer y ejecutar
    /// todos ellos.
    #[derive(Default)]
    pub struct Contenedores {
        preparadas: Vec<CarpetaDelContenedor>,
        /// Las que Windows no dejó preparar enteras, sin contenedor.
        a_medias: Vec<AMedias>,
        /// `lectura_del_codigo`, con las variables sustituidas por las de este proceso.
        lectura: Vec<PathBuf>,
    }

    /// Una carpeta que Windows no dejó preparar entera: no tiene contenedor, y su código va con
    /// `encierro` y le faltan `carencias`.
    struct AMedias {
        carpeta: PathBuf,
        encierro: EncierroDeWindows,
        carencias: Vec<Carencia>,
    }

    impl AMedias {
        /// La de `carpeta`, sin contenedor: con integridad baja si Windows deja marcar la carpeta,
        /// y si no, solo en el Job.
        fn de(carpeta: &Path) -> Self {
            let (encierro, carencias) = match marcar_carpeta_de_integridad_baja(carpeta) {
                Ok(()) => (
                    EncierroDeWindows::SoloIntegridadBaja,
                    vec![Carencia::SinAppContainer],
                ),
                Err(_) => (
                    EncierroDeWindows::SoloTrabajo,
                    vec![Carencia::SinAppContainer, Carencia::SinIntegridadBaja],
                ),
            };
            Self {
                carpeta: carpeta.to_path_buf(),
                encierro,
                carencias,
            }
        }
    }

    impl Contenedores {
        /// Los de la configuración: sin carpetas aún, y con lo que pueden leer.
        ///
        /// Antes, borra los perfiles que dejó un Programator que murió sin soltar sus carpetas, con
        /// el permiso que les dio. Lo que no se pueda borrar se intenta la vez siguiente: no impide
        /// lanzar, porque el código de una carpeta nueva va en un contenedor nuevo, que no ve las
        /// carpetas de los viejos.
        pub fn para(config: &ComprobacionLocal) -> Self {
            let _ = limpiar_los_contenedores_huerfanos();
            let sistema = variables_del_sistema();
            Self {
                preparadas: Vec::new(),
                a_medias: Vec::new(),
                lectura: config
                    .lectura_del_codigo
                    .iter()
                    .filter_map(|ruta| expandir(ruta, &sistema))
                    .map(PathBuf::from)
                    .collect(),
            }
        }

        /// Prepara `carpeta` con un contenedor nuevo. Las preparadas antes cuya carpeta ya no
        /// existe, o que son esta misma, se retiran: su contenedor ya no hace falta.
        ///
        /// Si Windows no deja prepararla entera, con exigencia completa es un error; si no, queda
        /// a medias ([`AMedias`]) y su código va sin contenedor.
        pub fn preparar(&mut self, carpeta: &Path, exigencia: Exigencia) -> Resultado<()> {
            self.preparadas
                .retain(|preparada| preparada.carpeta() != carpeta && preparada.carpeta().exists());
            self.a_medias
                .retain(|a_medias| a_medias.carpeta != carpeta && a_medias.carpeta.exists());
            match CarpetaDelContenedor::preparar(carpeta) {
                Ok(preparada) => self.preparadas.push(preparada),
                Err(fallo) if exigencia.es_completa() => return Err(fallo),
                Err(_) => self.a_medias.push(AMedias::de(carpeta)),
            }
            Ok(())
        }

        /// Deja leer `rutas` al código de la carpeta preparada `carpeta`, por su capacidad, hasta
        /// que se suelte ([`CarpetaDelContenedor::dejar_leer`]). Una carpeta que quedó a medias
        /// va con integridad baja, que ya lee todo: no hace falta nada.
        pub fn dejar_leer(&mut self, carpeta: &Path, rutas: &[PathBuf]) -> Resultado<()> {
            match self
                .preparadas
                .iter_mut()
                .find(|preparada| preparada.carpeta() == carpeta)
            {
                Some(preparada) => preparada.dejar_leer(rutas),
                None => Ok(()),
            }
        }

        /// Cómo va el código de la carpeta preparada más honda que contiene `directorio`: en su
        /// contenedor, o, si quedó a medias, con lo que le falta.
        fn de(&self, directorio: &Path) -> Option<(EncierroDeWindows, Vec<Carencia>)> {
            let enteras = self
                .preparadas
                .iter()
                .filter(|preparada| preparada.contiene(directorio))
                .filter_map(|preparada| {
                    let nombre = preparada.nombre_del_contenedor()?;
                    Some((
                        preparada.carpeta(),
                        EncierroDeWindows::Contenedor(nombre.to_string()),
                        Vec::new(),
                    ))
                });
            let a_medias = self
                .a_medias
                .iter()
                .filter(|a_medias| directorio.starts_with(&a_medias.carpeta))
                .map(|a_medias| {
                    (
                        a_medias.carpeta.as_path(),
                        a_medias.encierro.clone(),
                        a_medias.carencias.clone(),
                    )
                });
            enteras
                .chain(a_medias)
                .max_by_key(|(carpeta, ..)| carpeta.components().count())
                .map(|(_, encierro, carencias)| (encierro, carencias))
        }

        /// Lo que la orden necesita leer y ejecutar: `lectura_del_codigo`, el ayudante, que se
        /// relanza dentro del contenedor, y la instalación del programa de la orden, si se
        /// encuentra.
        fn herramientas(&self, ayudante: &Path, programa: Option<PathBuf>) -> Vec<PathBuf> {
            let mut herramientas = self.lectura.clone();
            herramientas.push(ayudante.to_path_buf());
            herramientas.extend(programa.as_deref().and_then(instalacion_del_programa));
            herramientas
        }
    }

    /// La carpeta de la instalación de `programa`: la raíz de Git si es su `bin\bash.exe`, que
    /// necesita todo msys; si no, la carpeta del programa.
    fn instalacion_del_programa(programa: &Path) -> Option<PathBuf> {
        raiz_de_git(programa).or_else(|| programa.parent().map(Path::to_path_buf))
    }

    /// Dónde está `programa`: tal cual si es una ruta, o buscado en el `PATH` de la orden, con
    /// `.exe` si no lo trae, como lo busca `std::process::Command` en Windows.
    fn programa_resuelto(programa: &str, entorno: &[(String, String)]) -> Option<PathBuf> {
        let candidatos = |base: PathBuf| {
            let mut con_exe = base.clone().into_os_string();
            con_exe.push(EXTENSION_DE_LOS_PROGRAMAS);
            [base, PathBuf::from(con_exe)]
        };
        let ruta = Path::new(programa);
        if ruta.components().count() > 1 {
            return candidatos(ruta.to_path_buf())
                .into_iter()
                .find(|c| c.is_file());
        }
        let path = entorno
            .iter()
            .find(|(nombre, _)| nombre.eq_ignore_ascii_case(VARIABLE_PATH))
            .map(|(_, valor)| valor.as_str())?;
        std::env::split_paths(path)
            .flat_map(|carpeta| candidatos(carpeta.join(programa)))
            .find(|candidato| candidato.is_file())
    }

    /// El encierro de una orden cuyo programa es `programa` (ya resuelto, si se encontró), en una
    /// carpeta cuyo código va en `de_la_carpeta`, con lo que le falta por ir así: en un contenedor,
    /// el bash de Git va solo con integridad baja, porque su runtime (msys) no arranca dentro de un
    /// AppContainer (no puede crear su directorio de objetos ni su tubería de señales; medido en
    /// una máquina Windows de pruebas el 17/12/2026), y le falta
    /// [`Carencia::BashSinAppContainer`]; lo demás, y todo en una carpeta a medias, como el de la
    /// carpeta, sin que le falte nada más.
    fn encierro_para(
        programa: Option<&Path>,
        de_la_carpeta: EncierroDeWindows,
    ) -> (EncierroDeWindows, Option<Carencia>) {
        match de_la_carpeta {
            EncierroDeWindows::Contenedor(_) if programa.and_then(raiz_de_git).is_some() => (
                EncierroDeWindows::SoloIntegridadBaja,
                Some(Carencia::BashSinAppContainer),
            ),
            otro => (otro, None),
        }
    }

    /// Lo que pasa con las herramientas que Windows no dejó conceder, `saltadas`, de las que
    /// `lectura` son de `lectura_del_codigo`: estas el código no las lee y se avisa de ellas; si se
    /// saltó otra, el ayudante o la instalación del programa, el contenedor no podría lanzar la
    /// orden.
    #[derive(Debug, PartialEq, Eq)]
    enum SinConceder {
        /// Solo se saltaron rutas de `lectura_del_codigo`, estas.
        SoloLectura(Vec<RutaSaltada>),
        /// Se saltó lo que la orden necesita: esta.
        LoQueLaOrdenNecesita(RutaSaltada),
    }

    /// Lo que se hace con el bash de Git que va fuera del contenedor (`del_bash`, su carencia):
    /// exigiendo, no se lanza (`Err` con el motivo); si no, la carencia va en la vigilancia.
    fn lo_del_bash(
        del_bash: Option<Carencia>,
        exigencia: Exigencia,
    ) -> Result<Option<Carencia>, String> {
        match del_bash {
            Some(_) if exigencia.es_completa() => Err(mensajes::bash_sin_appcontainer_exigiendo()),
            otra => Ok(otra),
        }
    }

    /// Lo que se hace con lo que no se pudo conceder (`sin`): las rutas de `lectura_del_codigo`
    /// saltadas, que van en la vigilancia, y, si se saltó lo que la orden necesita, por qué va sin
    /// contenedor. Exigiendo, una ruta saltada de lectura no deja lanzar la orden (`Err`).
    fn lo_sin_conceder(
        sin: SinConceder,
        exigencia: Exigencia,
    ) -> Result<(Vec<RutaSaltada>, Option<String>), String> {
        match sin {
            SinConceder::SoloLectura(saltadas) if exigencia.es_completa() => {
                match saltadas.first() {
                    Some(saltada) => Err(mensajes::ruta_saltada_exigiendo(saltada)),
                    None => Ok((Vec::new(), None)),
                }
            }
            SinConceder::SoloLectura(saltadas) => Ok((saltadas, None)),
            SinConceder::LoQueLaOrdenNecesita(saltada) => {
                Ok((Vec::new(), Some(mensajes::ruta_saltada_exigiendo(&saltada))))
            }
        }
    }

    fn sin_conceder(saltadas: Vec<RutaSaltada>, lectura: &[PathBuf]) -> SinConceder {
        match saltadas.iter().find(|saltada| {
            !lectura
                .iter()
                .any(|ruta| ruta.display().to_string() == saltada.ruta())
        }) {
            Some(necesaria) => SinConceder::LoQueLaOrdenNecesita(necesaria.clone()),
            None => SinConceder::SoloLectura(saltadas),
        }
    }

    /// Lo que dio `resultado`, si salió; si no, con `exigencia` completa, el motivo de no lanzar la
    /// orden, y de fábrica, nada, con `carencia` anotada en `carencias`.
    fn o_carencia<T>(
        resultado: Resultado<T>,
        exigencia: Exigencia,
        carencia: Carencia,
        carencias: &mut Vec<Carencia>,
    ) -> Result<Option<T>, String> {
        match resultado {
            Ok(valor) => Ok(Some(valor)),
            Err(fallo) if exigencia.es_completa() => Err(fallo.to_string()),
            Err(_) => {
                carencias.push(carencia);
                Ok(None)
            }
        }
    }

    /// La variable con las carpetas donde se buscan los programas.
    const VARIABLE_PATH: &str = "PATH";
    /// Lo que `std::process::Command` añade en Windows al programa que no trae extensión.
    const EXTENSION_DE_LOS_PROGRAMAS: &str = ".exe";

    /// Lanza la orden a través del ayudante, en su encierro y en un Job. De fábrica, una ruta de
    /// `lectura_del_codigo` que Windows no deja conceder se salta y va en la vigilancia; si no deja
    /// conceder lo que la orden necesita (el ayudante o la instalación del programa), va solo con
    /// integridad baja; si no deja crear el Job, sin él; y el bash de Git, fuera del contenedor; y
    /// lo que falta va en la vigilancia. Con `exigencia` completa, nada de eso: no se lanza.
    pub fn lanzar(
        argumentos: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        (topes, exigencia, disco, salida_maxima): (Topes, Exigencia, Option<&TopeDeDisco>, usize),
        ayudante: Option<&Path>,
        contenedores: &Contenedores,
    ) -> (DesenlaceDeOrden, Vigilancia) {
        let no_se_lanzo =
            |motivo: String| (DesenlaceDeOrden::NoSeLanzo(motivo), Vigilancia::default());
        // El ayudante lanza el programa por su nombre, como `orden_acotada`: el alias de la Tienda
        // tampoco se lanza desde él; si hay un programa de verdad detrás, se le pasa ese.
        let sin_el_alias = match argumentos.split_first() {
            Some((programa, resto)) => {
                match crate::orden_acotada::programa_sin_el_alias(programa, entorno) {
                    Ok(programa) => std::iter::once(programa)
                        .chain(resto.iter().cloned())
                        .collect(),
                    Err(negativa) => return (negativa, Vigilancia::default()),
                }
            }
            None => Vec::new(),
        };
        let argumentos = sin_el_alias.as_slice();
        let Some((de_la_carpeta, mut carencias)) = contenedores.de(directorio) else {
            return no_se_lanzo(mensaje_carpeta_sin_contenedor(directorio));
        };
        let ruta_del_ayudante = match ayudante
            .map(Path::to_path_buf)
            .map_or_else(std::env::current_exe, Ok)
        {
            Ok(ruta) => ruta,
            Err(causa) => return no_se_lanzo(mensajes::ejecutable_desconocido(&causa)),
        };
        let programa = argumentos
            .first()
            .and_then(|programa| programa_resuelto(programa, entorno));
        let (mut encierro, del_bash) = encierro_para(programa.as_deref(), de_la_carpeta);
        match lo_del_bash(del_bash, exigencia) {
            Ok(carencia) => carencias.extend(carencia),
            Err(motivo) => return no_se_lanzo(motivo),
        }
        let herramientas = contenedores.herramientas(&ruta_del_ayudante, programa);
        let mut rutas_saltadas = Vec::new();
        // Lo concedido solo lo lee un contenedor: fuera de él, no hace falta.
        if matches!(encierro, EncierroDeWindows::Contenedor(_)) {
            let sin_contenedor = match conceder_las_herramientas(&herramientas) {
                Ok(hecho) => match lo_sin_conceder(
                    sin_conceder(hecho.saltadas, &contenedores.lectura),
                    exigencia,
                ) {
                    Ok((saltadas, sin_contenedor)) => {
                        rutas_saltadas = saltadas;
                        sin_contenedor
                    }
                    Err(motivo) => return no_se_lanzo(motivo),
                },
                Err(fallo) => Some(fallo.to_string()),
            };
            if let Some(motivo) = sin_contenedor {
                if exigencia.es_completa() {
                    return no_se_lanzo(motivo);
                }
                encierro = EncierroDeWindows::SoloIntegridadBaja;
                carencias.push(Carencia::SinAppContainer);
            }
        }
        // En el contenedor, rustc no encuentra Visual Studio si no puede leer su configuración:
        // se le da el entorno del enlazador medido aquí fuera.
        let entorno = match (
            &encierro,
            crate::banco::comprobacion::enlazador_msvc::del_equipo(),
        ) {
            (EncierroDeWindows::Contenedor(_), Some(enlazador)) => {
                crate::banco::comprobacion::enlazador_msvc::con_el_enlazador(entorno, enlazador)
            }
            _ => entorno.to_vec(),
        };
        let entorno = entorno.as_slice();
        let ejecutable = ruta_del_ayudante.display().to_string();
        let trabajo = match o_carencia(
            Trabajo::nuevo(topes.procesos_maximos, topes.memoria_maxima_mib),
            exigencia,
            Carencia::SinTrabajo,
            &mut carencias,
        ) {
            Ok(trabajo) => trabajo,
            Err(motivo) => return no_se_lanzo(motivo),
        };
        let orden = orden_del_ayudante(&ejecutable, &encierro, exigencia, argumentos);
        let Some((programa, resto)) = orden.split_first() else {
            let motivo = mensajes::orden_del_ayudante_vacia();
            return (DesenlaceDeOrden::NoSeLanzo(motivo), Vigilancia::default());
        };
        let mut contencion = EnUnTrabajo::nuevo(trabajo, topes.vigilar_red_cada);
        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            programa,
            resto,
            directorio,
            tope,
            EntornoDeLaOrden::SoloEste(entorno),
            &mut ConTopeDeDisco::nueva(&mut contencion, disco),
            salida_maxima,
        );
        (
            desenlace,
            contencion
                .vigilancia()
                .con_las_carencias(carencias)
                .con_las_rutas_saltadas(rutas_saltadas),
        )
    }

    /// Mete al ayudante en el Job antes de dejarle arrancar; mientras espera, mira las conexiones
    /// de los procesos del Job; y lo corta entero al vencer el plazo y también al terminar, para
    /// que no quede nada vivo de la orden. Al soltarse, el Job se cierra y mata lo que quedara.
    /// Sin Job (`None`), solo da la señal de arrancar, no mira la red y corta solo al ayudante.
    struct EnUnTrabajo {
        trabajo: Option<Trabajo>,
        vigilar_cada: Duration,
        ultima_mirada: Instant,
        /// Cada destino visto, con el programa que lo abrió si se supo.
        remotas: Vec<(SocketAddr, Option<String>)>,
        /// El programa de cada proceso ya preguntado, para no preguntarlo en cada mirada.
        programas: BTreeMap<u32, Option<String>>,
        fallo: Option<String>,
    }

    impl EnUnTrabajo {
        fn nuevo(trabajo: Option<Trabajo>, vigilar_cada: Duration) -> Self {
            Self {
                trabajo,
                vigilar_cada,
                ultima_mirada: Instant::now(),
                remotas: Vec::new(),
                programas: BTreeMap::new(),
                fallo: None,
            }
        }

        fn mirar_la_red(&mut self) {
            self.ultima_mirada = Instant::now();
            let Some(trabajo) = &self.trabajo else {
                return;
            };
            let vistas = trabajo.procesos().and_then(|antes| {
                let tabla = tabla_de_conexiones()?;
                let despues = trabajo.procesos()?;
                Ok(de_los_procesos(&tabla, &antes, &despues))
            });
            match vistas {
                Ok(vistas) => {
                    for (remota, proceso) in vistas {
                        let programa = self
                            .programas
                            .entry(proceso)
                            .or_insert_with(|| nombre_del_proceso(proceso))
                            .clone();
                        self.remotas.push((remota, programa));
                    }
                }
                Err(fallo) => {
                    self.fallo.get_or_insert(fallo.to_string());
                }
            }
        }

        fn vigilancia(self) -> Vigilancia {
            Vigilancia {
                intentos_de_red: intentos_de_red(&self.remotas),
                fallo: self.fallo,
                ..Vigilancia::default()
            }
        }
    }

    impl Contencion for EnUnTrabajo {
        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            if let Some(trabajo) = &self.trabajo {
                trabajo.meter(hijo).map_err(|fallo| fallo.to_string())?;
            }
            let Some(mut entrada) = hijo.stdin.take() else {
                return Err(mensajes::ayudante_sin_entrada());
            };
            // Al soltar `entrada` se cierra, y lo que lance el ayudante lee el final al momento.
            entrada
                .write_all(&[SENAL_DE_ARRANQUE])
                .map_err(|causa| mensajes::senal_sin_dar(&causa))
        }

        fn mientras_espera(&mut self) {
            if self.ultima_mirada.elapsed() >= self.vigilar_cada {
                self.mirar_la_red();
            }
        }

        fn cortar(&mut self, hijo: &mut Child) {
            if let Some(trabajo) = &self.trabajo {
                trabajo.cortar();
            }
            let _ = hijo.kill();
        }

        fn al_terminar(&mut self) {
            // Una última mirada antes de cortar: lo que quede vivo puede tener algo abierto.
            self.mirar_la_red();
            if let Some(trabajo) = &self.trabajo {
                trabajo.cortar();
            }
        }
    }

    #[cfg(test)]
    mod pruebas {
        use super::*;

        /// Un nombre que en el PATH de la orden solo lleva a una carpeta `WindowsApps` no se pasa
        /// al ayudante: sale la negativa del alias antes de mirar la carpeta, que aquí ni siquiera
        /// está preparada (sin la negativa, lo que saldría es que no tiene contenedor). El nombre
        /// no está en ninguna otra carpeta de la máquina.
        #[test]
        fn el_alias_de_la_tienda_no_llega_al_ayudante() {
            let raiz = tempfile::tempdir().unwrap();
            let alias = raiz.path().join("Microsoft").join("WindowsApps");
            std::fs::create_dir_all(&alias).unwrap();
            std::fs::write(alias.join("programator-prueba-del-alias.exe"), b"").unwrap();
            let entorno = [("PATH".to_string(), alias.display().to_string())];
            let topes = Topes {
                procesos_maximos: 1,
                memoria_maxima_mib: 1,
                vigilar_red_cada: Duration::from_secs(1),
            };

            let (desenlace, _) = lanzar(
                &["programator-prueba-del-alias".to_string()],
                raiz.path(),
                &entorno,
                Duration::from_secs(10),
                (topes, Exigencia::LoQueSePueda, None, 1024),
                None,
                &Contenedores::default(),
            );

            assert!(
                matches!(&desenlace, DesenlaceDeOrden::NoSeLanzo(m) if m.contains("alias de WindowsApps")),
                "{desenlace:?}"
            );
        }

        /// Exigiendo, el bash de Git fuera del contenedor no se lanza; si no, va su carencia.
        #[test]
        fn exigiendo_el_bash_de_git_no_se_lanza() {
            let carencia = Some(Carencia::BashSinAppContainer);

            assert_eq!(
                lo_del_bash(carencia, Exigencia::Completa),
                Err(mensajes::bash_sin_appcontainer_exigiendo())
            );
            assert_eq!(lo_del_bash(carencia, Exigencia::LoQueSePueda), Ok(carencia));
            assert_eq!(lo_del_bash(None, Exigencia::Completa), Ok(None));
        }

        /// Las rutas saltadas de lectura van a la vigilancia (y de ahí al aviso que las nombra);
        /// exigiendo, no se lanza; si se saltó lo que la orden necesita, va sin contenedor.
        #[test]
        fn las_rutas_saltadas_de_lectura_van_a_la_vigilancia() {
            let saltada = RutaSaltada::nueva(Path::new(r"C:\ProgramData\VS"), "Acceso denegado");

            assert_eq!(
                lo_sin_conceder(
                    SinConceder::SoloLectura(vec![saltada.clone()]),
                    Exigencia::LoQueSePueda
                ),
                Ok((vec![saltada.clone()], None))
            );
            assert_eq!(
                lo_sin_conceder(
                    SinConceder::SoloLectura(vec![saltada.clone()]),
                    Exigencia::Completa
                ),
                Err(mensajes::ruta_saltada_exigiendo(&saltada))
            );
            assert_eq!(
                lo_sin_conceder(
                    SinConceder::LoQueLaOrdenNecesita(saltada.clone()),
                    Exigencia::LoQueSePueda
                ),
                Ok((Vec::new(), Some(mensajes::ruta_saltada_exigiendo(&saltada))))
            );
        }

        /// Solo un `bin\bash.exe` (el de Git, sea la copia del banco o la de fábrica, o el de msys)
        /// sale del contenedor; lo demás, también otro bash, como el de WSL, o un programa sin
        /// resolver, va en él. En una carpeta a medias, todo va como la carpeta.
        #[test]
        fn solo_el_bash_de_git_va_fuera_del_contenedor() {
            let contenedor = "Programator.Codigo.1.a";
            let en_el_contenedor = || EncierroDeWindows::Contenedor(contenedor.to_string());
            for a_medias in [
                EncierroDeWindows::SoloIntegridadBaja,
                EncierroDeWindows::SoloTrabajo,
            ] {
                for programa in [r"C:\Program Files\Git\bin\bash.exe", r"C:\x\cargo.exe"] {
                    assert_eq!(
                        encierro_para(Some(Path::new(programa)), a_medias.clone()),
                        (a_medias.clone(), None)
                    );
                }
            }
            for bash in [
                r"C:\banco\interprete-aislado\bin\bash.exe",
                r"C:\Program Files\Git\bin\BASH.EXE",
                r"C:\Program Files\Git\usr\bin\bash.exe",
            ] {
                assert_eq!(
                    encierro_para(Some(Path::new(bash)), en_el_contenedor()),
                    (
                        EncierroDeWindows::SoloIntegridadBaja,
                        Some(Carencia::BashSinAppContainer)
                    ),
                    "{bash}"
                );
            }
            for otro in [
                Some(r"C:\Windows\System32\bash.exe"),
                Some(r"C:\Windows\System32\cmd.exe"),
                Some(r"C:\Herramientas\cargo\bin\cargo.exe"),
                None,
            ] {
                assert_eq!(
                    encierro_para(otro.map(Path::new), en_el_contenedor()),
                    (en_el_contenedor(), None),
                    "{otro:?}"
                );
            }
        }

        /// Si no se puede crear el Job, de fábrica va sin él y se anota que falta; exigiendo, el
        /// motivo es el fallo; si se crea, no falta nada.
        #[test]
        fn sin_job_se_anota_que_falta_o_se_niega_exigiendo() {
            let fallo =
                || -> Resultado<u8> { Err(crate::error::Error::Aislamiento("sin Job".into())) };
            let mut carencias = Vec::new();
            assert_eq!(
                o_carencia(
                    fallo(),
                    Exigencia::LoQueSePueda,
                    Carencia::SinTrabajo,
                    &mut carencias
                ),
                Ok(None)
            );
            assert_eq!(carencias, [Carencia::SinTrabajo]);

            let mut carencias = Vec::new();
            let exigiendo = o_carencia(
                fallo(),
                Exigencia::Completa,
                Carencia::SinTrabajo,
                &mut carencias,
            );
            assert!(exigiendo.unwrap_err().contains("sin Job"));
            assert!(carencias.is_empty());

            assert_eq!(
                o_carencia(
                    Ok(7),
                    Exigencia::LoQueSePueda,
                    Carencia::SinTrabajo,
                    &mut carencias
                ),
                Ok(Some(7))
            );
            assert!(carencias.is_empty());
        }

        /// Si Windows solo no deja conceder rutas de `lectura_del_codigo`, se saltan; si no deja
        /// conceder otra, la orden no puede ir en el contenedor.
        #[test]
        fn solo_las_rutas_de_lectura_se_saltan() {
            let lectura = vec![
                PathBuf::from(r"C:\ProgramData\Microsoft\VisualStudio"),
                PathBuf::from(r"C:\Users\x\.rustup"),
            ];
            let de_lectura = RutaSaltada::nueva(&lectura[0], "Acceso denegado. (os error 5)");
            let ayudante =
                RutaSaltada::nueva(Path::new(r"C:\p\programator.exe"), "Acceso denegado.");

            assert_eq!(
                sin_conceder(vec![de_lectura.clone()], &lectura),
                SinConceder::SoloLectura(vec![de_lectura.clone()])
            );
            assert_eq!(
                sin_conceder(Vec::new(), &lectura),
                SinConceder::SoloLectura(Vec::new())
            );
            assert_eq!(
                sin_conceder(vec![de_lectura, ayudante.clone()], &lectura),
                SinConceder::LoQueLaOrdenNecesita(ayudante)
            );
        }

        /// Una carpeta que Windows no deja preparar (aquí, porque no existe: falla al marcarla,
        /// antes de crear ningún perfil) niega exigiendo; de fábrica queda a medias, y su código va
        /// solo en el Job, sin contenedor ni integridad baja, con las dos carencias. Antes de la
        /// 1.7.0 era siempre un error.
        #[test]
        fn la_carpeta_que_no_se_deja_preparar_va_a_medias_de_fabrica() {
            let raiz = tempfile::tempdir().unwrap();
            let no_existe = raiz.path().join("no-existe");
            let mut contenedores = Contenedores::default();

            assert!(contenedores
                .preparar(&no_existe, Exigencia::Completa)
                .is_err());
            assert!(contenedores.de(&no_existe).is_none());
            contenedores
                .preparar(&no_existe, Exigencia::LoQueSePueda)
                .unwrap();

            let (encierro, carencias) = contenedores.de(&no_existe.join("copia")).unwrap();
            assert_eq!(encierro, EncierroDeWindows::SoloTrabajo);
            assert_eq!(
                carencias,
                [Carencia::SinAppContainer, Carencia::SinIntegridadBaja]
            );
            assert!(contenedores.de(raiz.path()).is_none());
        }
    }
}

/// La orden en su espacio de red propio, en Linux, con la tabla de conexiones de ese espacio
/// vigilada: `/proc/<pid>/net/{tcp,tcp6,udp,udp6}` muestra las del espacio de red del proceso
/// (`proc(5)`). Se miran el hijo y sus descendientes: con el vigía de Linux
/// (`arbol_de_procesos::vigia`), el hijo es el vigía, que sigue en el espacio de Programator, y la
/// orden (el envoltorio de serie, `unshare` sin `--fork` y `sh -c ... exec`) es su hijo.
#[cfg(target_os = "linux")]
mod en_espacio_de_red {
    use std::collections::BTreeSet;
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use super::{ConTopeDeDisco, TopeDeDisco, Vigilancia};
    use crate::banco::comprobacion::red::{destinos_de_la_tabla_de_linux, intentos_de_red};
    use crate::banco::mensajes;
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, Contencion, DesenlaceDeOrden, EntornoDeLaOrden,
        TodoElArbol,
    };

    /// Las tablas que se miran: TCP y UDP, de IPv4 y de IPv6. De UDP solo cuentan los conectados,
    /// que son los que llevan destino (los del resolutor de nombres lo son).
    const TABLAS: [&str; 4] = ["tcp", "tcp6", "udp", "udp6"];
    /// El enlace que nombra el espacio de red de un proceso (`proc(5)`, `/proc/pid/ns/`).
    const ESPACIO_DE_RED: &str = "ns/net";
    /// La carpeta de `/proc` del propio Programator.
    const ESTE_PROCESO: &str = "/proc/self";
    /// La carpeta del sistema con un directorio por proceso.
    const CARPETA_DE_PROCESOS: &str = "/proc";

    pub fn lanzar(
        programa: &str,
        resto: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        (vigilar_cada, disco, salida_maxima): (Duration, Option<&TopeDeDisco>, usize),
    ) -> (DesenlaceDeOrden, Vigilancia) {
        let mut vigilada = EnSuEspacioDeRed::nuevo(vigilar_cada);
        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            programa,
            resto,
            directorio,
            tope,
            EntornoDeLaOrden::SoloEste(entorno),
            &mut ConTopeDeDisco::nueva(&mut vigilada, disco),
            salida_maxima,
        );
        (desenlace, vigilada.vigilancia())
    }

    /// Mira la tabla de conexiones del espacio de red del hijo mientras espera, y pide cortar en
    /// cuanto ve un destino fuera del equipo: con la ruta por defecto hacia `lo`, un `connect`
    /// esperaría en SYN_SENT a los reintentos de TCP (135,9 s medidos en Ubuntu 26.04,
    /// 28/11/2026), y el paso ya cuenta como fallido.
    struct EnSuEspacioDeRed {
        /// El pid del hijo lanzado, el vigía o la orden misma.
        hijo: Option<u32>,
        /// El espacio de red de Programator. Un proceso del árbol que siga en él (aún no ha entrado
        /// en el suyo, o es el vigía) tiene la tabla del equipo, y esa no se mira.
        espacio_propio: Option<PathBuf>,
        vigilar_cada: Duration,
        ultima_mirada: Instant,
        destinos: BTreeSet<SocketAddr>,
        fallo: Option<String>,
        /// El árbol de la orden: se corta entero al vencer el plazo y al terminar.
        arbol: TodoElArbol,
    }

    impl EnSuEspacioDeRed {
        fn nuevo(vigilar_cada: Duration) -> Self {
            Self {
                hijo: None,
                espacio_propio: std::fs::read_link(Path::new(ESTE_PROCESO).join(ESPACIO_DE_RED))
                    .ok(),
                vigilar_cada,
                ultima_mirada: Instant::now(),
                destinos: BTreeSet::new(),
                fallo: None,
                arbol: TodoElArbol::default(),
            }
        }

        fn mirar_la_red(&mut self) {
            self.ultima_mirada = Instant::now();
            let Some(hijo) = self.hijo else {
                return;
            };
            let mut mirados = BTreeSet::new();
            for proceso in crate::arbol_de_procesos::procesos_del_arbol(hijo) {
                let carpeta = Path::new(CARPETA_DE_PROCESOS).join(proceso.to_string());
                // Si ya no está, terminó entre la espera y esta mirada: no hay nada que mirar.
                let Ok(espacio) = std::fs::read_link(carpeta.join(ESPACIO_DE_RED)) else {
                    continue;
                };
                if self.espacio_propio.as_ref() == Some(&espacio) || !mirados.insert(espacio) {
                    continue;
                }
                self.mirar_las_tablas(&carpeta);
            }
        }

        /// Los destinos de las tablas de conexiones del espacio de red del proceso de `carpeta`.
        fn mirar_las_tablas(&mut self, carpeta: &Path) {
            for tabla in TABLAS {
                let ruta = carpeta.join("net").join(tabla);
                match std::fs::read_to_string(&ruta) {
                    Ok(texto) => self.destinos.extend(destinos_de_la_tabla_de_linux(&texto)),
                    // Sin IPv6 en el núcleo no hay `tcp6` ni `udp6`; y si el hijo terminó, ya no
                    // hay ninguna.
                    Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => {}
                    Err(causa) => {
                        self.fallo
                            .get_or_insert_with(|| mensajes::tabla_de_red_ilegible(&ruta, &causa));
                    }
                }
            }
        }

        fn intentos(&self) -> Vec<String> {
            let remotas: Vec<_> = self.destinos.iter().map(|d| (*d, None)).collect();
            intentos_de_red(&remotas)
        }

        fn vigilancia(self) -> Vigilancia {
            Vigilancia {
                intentos_de_red: self.intentos(),
                fallo: self.fallo,
                ..Vigilancia::default()
            }
        }
    }

    impl Contencion for EnSuEspacioDeRed {
        fn antes_de_lanzar(&mut self, orden: &mut std::process::Command) {
            self.arbol.antes_de_lanzar(orden);
        }

        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            self.arbol.tras_lanzar(hijo)?;
            self.hijo = Some(hijo.id());
            Ok(())
        }

        fn mientras_espera(&mut self) {
            if self.ultima_mirada.elapsed() >= self.vigilar_cada {
                self.mirar_la_red();
            }
        }

        fn motivo_para_cortar(&self) -> Option<String> {
            let intentos = self.intentos();
            (!intentos.is_empty()).then(|| mensajes::orden_cortada_por_intento_de_red(&intentos))
        }

        fn cortar(&mut self, hijo: &mut Child) {
            self.arbol.cortar(hijo);
        }

        fn al_terminar(&mut self) {
            self.arbol.al_terminar();
        }
    }
}

/// Fuera de Linux no hay espacio de red propio: la orden va tal cual y no se vigila.
#[cfg(not(target_os = "linux"))]
mod en_espacio_de_red {
    use std::path::Path;
    use std::time::Duration;

    use super::{ConTopeDeDisco, TopeDeDisco, Vigilancia};
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, DesenlaceDeOrden, EntornoDeLaOrden, TodoElArbol,
    };

    /// Sin heredar el entorno de Programator, como en Linux: es código del modelo.
    pub fn lanzar(
        programa: &str,
        resto: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        (_vigilar_cada, disco, salida_maxima): (Duration, Option<&TopeDeDisco>, usize),
    ) -> (DesenlaceDeOrden, Vigilancia) {
        let mut arbol = TodoElArbol::default();
        (
            ejecutar_con_tope_entorno_y_contencion(
                programa,
                resto,
                directorio,
                tope,
                EntornoDeLaOrden::SoloEste(entorno),
                &mut ConTopeDeDisco::nueva(&mut arbol, disco),
                salida_maxima,
            ),
            Vigilancia::default(),
        )
    }
}

/// Fuera de Windows no hay integridad baja: la configuración la rechaza antes de llegar aquí.
#[cfg(not(windows))]
mod aislado {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{Topes, Vigilancia};
    use crate::banco::mensajes;
    use crate::error::{Error, Resultado};
    use crate::orden_acotada::DesenlaceDeOrden;

    /// Fuera de Windows no hay contenedores.
    #[derive(Default)]
    pub struct Contenedores;

    impl Contenedores {
        pub fn para(_config: &crate::banco::config::ComprobacionLocal) -> Self {
            Self
        }

        pub fn preparar(
            &mut self,
            _carpeta: &Path,
            _exigencia: crate::aislamiento::Exigencia,
        ) -> Resultado<()> {
            Err(Error::Aislamiento(mensajes::aislamiento_solo_en_windows()))
        }

        pub fn dejar_leer(&mut self, _carpeta: &Path, _rutas: &[PathBuf]) -> Resultado<()> {
            Err(Error::Aislamiento(mensajes::aislamiento_solo_en_windows()))
        }
    }

    pub fn lanzar(
        _argumentos: &[String],
        _directorio: &Path,
        _entorno: &[(String, String)],
        _tope: Duration,
        _topes: (
            Topes,
            crate::aislamiento::Exigencia,
            Option<&super::TopeDeDisco>,
            usize,
        ),
        _ayudante: Option<&Path>,
        _contenedores: &Contenedores,
    ) -> (DesenlaceDeOrden, Vigilancia) {
        (
            DesenlaceDeOrden::NoSeLanzo(mensajes::aislamiento_solo_en_windows()),
            Vigilancia::default(),
        )
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Las marcas del ayudante salen de la salida de errores de la orden y van, sin repetir, a la
    /// vigilancia; lo demás de la salida de errores se queda como estaba.
    #[test]
    fn las_marcas_del_ayudante_van_a_la_vigilancia_y_no_a_la_salida() {
        let saltada = RutaSaltada::nueva(Path::new("/root/x"), "Permission denied");
        let errores = format!(
            "{}\nerror: roto\n{}\n{}\n{}\n",
            crate::aislamiento::linea_de_la_marca(Carencia::SinLandlock),
            crate::aislamiento::linea_de_la_marca(Carencia::SinTapas),
            crate::aislamiento::linea_de_la_ruta_saltada(&saltada),
            crate::aislamiento::linea_de_los_sockets_sin_tapar(Path::new("/run"))
        );
        let terminada = DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(1),
            estado: "1".into(),
            salida: "hola\n".into(),
            errores,
        };
        let vista = Vigilancia {
            carencias: vec![Carencia::SinTapas],
            ..Default::default()
        };

        let (desenlace, vigilancia) = con_las_marcas_aparte(terminada, vista);

        assert_eq!(
            desenlace,
            DesenlaceDeOrden::Terminada {
                exito: false,
                codigo: Some(1),
                estado: "1".into(),
                salida: "hola\n".into(),
                errores: "error: roto\n".into(),
            }
        );
        assert_eq!(
            vigilancia.carencias,
            [Carencia::SinTapas, Carencia::SinLandlock]
        );
        assert_eq!(vigilancia.rutas_saltadas, [saltada]);
        assert_eq!(vigilancia.sockets_sin_tapar, ["/run"]);
        let (agotada, sin_nada) =
            con_las_marcas_aparte(DesenlaceDeOrden::Agotada, Vigilancia::default());
        assert_eq!(agotada, DesenlaceDeOrden::Agotada);
        assert!(sin_nada.carencias.is_empty());
    }

    /// El lanzador de la configuración exige lo que dice `exigir_aislamiento_completo`.
    #[test]
    fn el_lanzador_exige_lo_que_dice_la_configuracion() {
        assert_eq!(
            LanzadorLocal::para(&ComprobacionLocal::default()).exigencia,
            Exigencia::LoQueSePueda
        );
        let exigiendo = ComprobacionLocal {
            exigir_aislamiento_completo: true,
            ..ComprobacionLocal::default()
        };
        assert_eq!(
            LanzadorLocal::para(&exigiendo).exigencia,
            Exigencia::Completa
        );
        assert_eq!(
            LanzadorLocal::nuevo(FormaDeLanzar::Directa)
                .con_exigencia(Exigencia::Completa)
                .exigencia,
            Exigencia::Completa
        );
    }

    #[test]
    fn la_integridad_baja_lanza_aislado_con_los_topes_y_lo_demas_directo() {
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::IntegridadBaja,
            procesos_maximos: 8,
            memoria_maxima_mib: 512,
            vigilar_red_cada_ms: 250,
            ..ComprobacionLocal::default()
        };
        assert_eq!(
            FormaDeLanzar::para(&config),
            FormaDeLanzar::Aislada(Topes {
                procesos_maximos: 8,
                memoria_maxima_mib: 512,
                vigilar_red_cada: Duration::from_millis(250),
            })
        );
        let config_ninguno = ComprobacionLocal {
            aislamiento: Aislamiento::Ninguno,
            ..config.clone()
        };
        assert_eq!(FormaDeLanzar::para(&config_ninguno), FormaDeLanzar::Directa);
        // Desde la 1.3.0, el espacio de nombres vigila su red (bloque D).
        let config_espacio = ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            ..config.clone()
        };
        assert_eq!(
            FormaDeLanzar::para(&config_espacio),
            FormaDeLanzar::EnEspacioDeRed {
                vigilar_red_cada: Duration::from_millis(250)
            }
        );
    }

    /// Con el envoltorio de serie de verdad: un programa que intenta conectarse fuera
    /// (y trata el error) se corta en cuanto se ve, mucho antes del tope, y el intento queda
    /// anotado; uno que no se conecta pasa. Necesita `unshare` sin privilegios y `python3`, así
    /// que se lanza a mano en la máquina Linux de pruebas:
    /// `cargo test --lib lanzador -- --ignored --nocapture`. No sale del equipo: el destino es de
    /// documentación (RFC 5737) y el paquete vuelve por `lo`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "necesita espacios de nombres sin privilegios y python3: se lanza a mano en Linux"]
    fn en_linux_un_intento_de_conexion_corta_la_orden_y_se_anota() {
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::EspacioDeNombres,
            ..ComprobacionLocal::default()
        };
        let carpeta = tempfile::tempdir().unwrap();
        let mut lanzador = LanzadorLocal::para(&config);
        let con_python = |codigo: &str| -> Vec<String> {
            config
                .envoltorio
                .iter()
                .cloned()
                .chain(["python3".to_string(), "-c".to_string(), codigo.to_string()])
                .collect()
        };
        let tope = Duration::from_secs(60);

        let intenta = con_python(
            "import socket\ns=socket.socket()\ntry:\n s.connect(('203.0.113.1',80))\nexcept OSError:\n pass\n",
        );
        let inicio = std::time::Instant::now();
        let desenlace = lanzador.lanzar(&intenta, carpeta.path(), &[], tope);
        let tardo = inicio.elapsed();
        let vigilancia = lanzador.vigilancia_de_la_ultima();
        println!("intenta: {desenlace:?} en {tardo:?}, {vigilancia:?}");
        assert!(
            matches!(desenlace, DesenlaceDeOrden::Cortada(ref motivo) if motivo.contains("203.0.113.1:80")),
            "{desenlace:?}"
        );
        assert_eq!(vigilancia.intentos_de_red, ["203.0.113.1:80"]);
        assert!(tardo < Duration::from_secs(5), "{tardo:?}");

        let no_intenta = con_python("print('hola')");
        let desenlace = lanzador.lanzar(&no_intenta, carpeta.path(), &[], tope);
        let vigilancia = lanzador.vigilancia_de_la_ultima();
        println!("no intenta: {desenlace:?}, {vigilancia:?}");
        assert!(
            matches!(desenlace, DesenlaceDeOrden::Terminada { exito: true, .. }),
            "{desenlace:?}"
        );
        assert_eq!(vigilancia, Vigilancia::default());
    }

    /// En Linux, al cortar por tiempo una orden de la comprobación, muere también lo que ella
    /// lanzó. No necesita espacios de nombres: sin ellos la red no se mira, pero se corta igual.
    #[cfg(target_os = "linux")]
    #[test]
    fn en_linux_al_cortar_la_comprobacion_no_queda_vivo_lo_que_lanzo() {
        use crate::plataforma::ordenes_de_prueba::{
            esperar_a_que_muera, lanzar_un_nieto_que_tarda, matar_proceso, nieto_anotado,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = lanzar_un_nieto_que_tarda(&fichero);

        let (desenlace, _) = en_espacio_de_red::lanzar(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            &[],
            Duration::from_secs(3),
            (Duration::from_millis(250), None, 1024 * 1024),
        );

        assert_eq!(desenlace, DesenlaceDeOrden::Agotada);
        let nieto = nieto_anotado(&fichero);
        let murio = esperar_a_que_muera(nieto, Duration::from_secs(5));
        if !murio {
            matar_proceso(nieto);
        }
        assert!(
            murio,
            "el nieto {nieto} sigue vivo tras cortar la comprobación"
        );
    }

    /// En Linux, una orden de la comprobación que termina dejando un nieto con la salida abierta
    /// vuelve a tiempo y el nieto no queda vivo.
    #[cfg(target_os = "linux")]
    #[test]
    fn en_linux_la_comprobacion_que_termina_no_deja_vivo_lo_que_lanzo() {
        use crate::arbol_de_procesos::pruebas_del_arbol::{
            deja_un_nieto_y_termina, pids_anotados, vivos_tras,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("nieto.pid");
        let orden = deja_un_nieto_y_termina(&fichero);
        let tope = Duration::from_secs(15);
        let inicio = std::time::Instant::now();

        let (desenlace, _) = en_espacio_de_red::lanzar(
            &orden[0],
            &orden[1..],
            carpeta.path(),
            &[],
            tope,
            (Duration::from_millis(250), None, 1024 * 1024),
        );
        let tardo = inicio.elapsed();
        let vivos = vivos_tras(&pids_anotados(&fichero), Duration::from_secs(5));

        assert!(
            matches!(desenlace, DesenlaceDeOrden::Terminada { exito: true, .. }),
            "{desenlace:?}"
        );
        assert!(tardo < tope, "tardó {tardo:?} con un tope de {tope:?}");
        assert!(vivos.is_empty(), "el nieto {vivos:?} sigue vivo");
    }

    /// Con el lanzador real y una orden inocua, como las pruebas de `orden_acotada`.
    #[test]
    fn el_lanzador_local_pasa_las_variables_a_la_orden() {
        let carpeta = tempfile::tempdir().unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::eco_de_variable("PROGRAMATOR_LOCAL");
        let mut lanzador = LanzadorLocal::nuevo(FormaDeLanzar::Directa);

        let desenlace = lanzador.lanzar(
            &orden,
            carpeta.path(),
            &[("PROGRAMATOR_LOCAL".into(), "desde-la-tanda".into())],
            Duration::from_secs(30),
        );

        match desenlace {
            DesenlaceDeOrden::Terminada { exito, salida, .. } => {
                assert!(exito);
                assert!(salida.contains("desde-la-tanda"), "{salida}");
            }
            otro => panic!("{otro:?}"),
        }
        assert_eq!(lanzador.vigilancia_de_la_ultima(), Vigilancia::default());
    }

    /// El lanzador de la configuración guarda de cada salida lo que dice `salida_maxima_mib`: de
    /// una orden que escribe 3 MiB con un tope de 1, se queda con el final y el aviso.
    #[test]
    fn el_lanzador_local_guarda_la_salida_que_dice_la_configuracion() {
        let carpeta = tempfile::tempdir().unwrap();
        let fichero = carpeta.path().join("grande.txt");
        let linea = format!("{}\n", "0123456789".repeat(10));
        std::fs::write(&fichero, linea.repeat(30_000)).unwrap();
        let ruta = fichero.display().to_string();
        let orden: Vec<String> = crate::plataforma::ordenes_de_prueba::volcar_fichero()
            .into_iter()
            .map(|a| a.replace("{fichero}", &ruta))
            .collect();
        let config = ComprobacionLocal {
            aislamiento: Aislamiento::Ninguno,
            salida_maxima_mib: 1,
            ..ComprobacionLocal::default()
        };
        let mut lanzador = LanzadorLocal::para(&config);

        let desenlace = lanzador.lanzar(&orden, carpeta.path(), &[], Duration::from_secs(30));

        match desenlace {
            DesenlaceDeOrden::Terminada { exito, salida, .. } => {
                assert!(exito);
                assert!(
                    salida.starts_with("[Programator:"),
                    "{}",
                    salida.chars().take(80).collect::<String>()
                );
                assert!(salida.len() < 1024 * 1024 + 1024, "{}", salida.len());
            }
            otro => panic!("{otro:?}"),
        }
    }

    /// Con el tope de disco puesto y la carpeta ya por encima, el lanzador real corta la orden
    /// con el motivo; sin tope, la misma orden corta solo al vencer el plazo.
    #[test]
    fn el_lanzador_local_corta_lo_que_pasa_del_tope_de_disco() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("lleno"), vec![0u8; 2048]).unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let mut lanzador = LanzadorLocal::nuevo(FormaDeLanzar::Directa);
        lanzador.poner_tope_de_disco(TopeDeDisco {
            carpetas: vec![carpeta.path().to_path_buf()],
            bytes: 1024,
        });

        let desenlace = lanzador.lanzar(&orden, carpeta.path(), &[], Duration::from_secs(30));

        assert!(
            matches!(&desenlace, DesenlaceDeOrden::Cortada(motivo) if motivo.contains("disco_maximo_mib")),
            "{desenlace:?}"
        );
        let mut sin_tope = LanzadorLocal::nuevo(FormaDeLanzar::Directa);
        let desenlace = sin_tope.lanzar(&orden, carpeta.path(), &[], Duration::from_secs(2));
        assert_eq!(desenlace, DesenlaceDeOrden::Agotada);
    }
}
