//! Aviso, puramente informativo, de si hay una versión más nueva de Programator en GitHub.
//!
//! Es el único módulo que habla con la biblioteca `aviso-version-github`, copiada en
//! `bibliotecas/aviso-version-github` y conectada según su `documentacion/norma-de-integracion.md`
//! (el módulo `aviso_de_version` de su `examples/integracion_de_referencia.rs`).
//!
//! **Solo avisa.** No descarga ninguna versión, no reemplaza el ejecutable y no decide nada por el
//! usuario. El mismo hilo pide además la lista de compilaciones del motor, que pone al día
//! `motor::puesta_al_dia` con sus propias reglas.
//! Y **nunca puede impedir que Programator arranque ni atienda encargos**: la consulta va en un
//! hilo de trabajo mientras el arranque mide la máquina, y sin red, con GitHub caído o con una
//! respuesta que no se entiende, el arranque sigue igual y la consola dice que no se pudo
//! comprobar.
//!
//! Dos diferencias con la referencia, anotadas en el registro común de proyectos y bibliotecas:
//! - Los ajustes siguen en `[actualizaciones]` del TOML (`comprobar`, `repositorio`,
//!   `tiempo_espera_segundos`), con los nombres de siempre, y se traducen aquí a los de la
//!   biblioteca.
//! - El fallo de la consulta viaja por el canal en vez de registrarse desde el hilo: el registro
//!   de Programator es su consola, y escribir desde el hilo lo metería en mitad del informe de
//!   arranque.

use crate::config::Actualizaciones;
use crate::motor::puesta_al_dia::lista_remota::FalloAlPedirLaLista;
use aviso_version_github::{
    comprobar, proxy_del_sistema, AjustesDeVersionNueva, AvisoDeVersionNueva, ConsultaDeVersion,
    ConsultaHttps, FalloDeComprobacion, OrigenDeLasVersiones, ProgramaQueConsulta,
};
use std::fmt;
use std::sync::{mpsc, Arc};
use std::thread;

/// Nombre con que Programator se presenta en la cabecera User-Agent.
pub const NOMBRE_DEL_PROGRAMA: &str = "programator";

/// Repositorio donde se publican las versiones de Programator (01/10/2026). Es el valor de
/// fábrica de `[actualizaciones] repositorio`.
pub const REPOSITORIO_DE_VERSIONES_POR_DEFECTO: &str = "celtidcs/Programator";

/// Nombre del hilo de trabajo, para reconocerlo en un depurador o en un volcado.
const NOMBRE_DEL_HILO: &str = "aviso-de-version";

/// Lo que dice la configuración sobre el aviso, con los nombres de la norma de la biblioteca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferenciasDeVersion {
    /// Si se comprueba al arrancar (`[actualizaciones] comprobar`).
    pub comprobar_version_nueva: bool,
    /// De qué repositorio se pregunta y cuánto se espera.
    pub ajustes_de_version: AjustesDeVersionNueva,
}

impl PreferenciasDeVersion {
    /// Traduce `[actualizaciones]` a los ajustes de la biblioteca: el repositorio y el tiempo de
    /// espera salen del TOML; las direcciones de GitHub y el límite de la respuesta, de la
    /// biblioteca.
    pub fn desde_la_configuracion(actualizaciones: &Actualizaciones) -> Self {
        let mut ajustes = AjustesDeVersionNueva::para_repositorio(&actualizaciones.repositorio);
        ajustes.segundos_de_espera = actualizaciones.tiempo_espera_segundos;
        Self {
            comprobar_version_nueva: actualizaciones.comprobar,
            ajustes_de_version: ajustes,
        }
    }
}

/// Dónde deja Programator un fallo que no viaja por el canal: la consola, como aviso.
pub type Registro = Arc<dyn Fn(&dyn fmt::Display) + Send + Sync>;

/// Lo que llega por el canal cuando termina la comprobación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultadoDeVersion {
    /// Hay una versión publicada más nueva que la instalada.
    VersionNueva(AvisoDeVersionNueva),
    /// La publicada es igual o anterior a la instalada.
    SinVersionNueva,
    /// No se pudo saber: el texto técnico del fallo, para registrarlo.
    NoComprobado(String),
}

/// La consulta real: HTTPS, con el proxy del sistema y Programator identificado.
pub fn consulta_real(origen: &OrigenDeLasVersiones) -> Box<dyn ConsultaDeVersion> {
    match ProgramaQueConsulta::nuevo(NOMBRE_DEL_PROGRAMA, env!("CARGO_PKG_VERSION")) {
        Ok(programa) => Box::new(ConsultaHttps::para_programa(
            origen,
            proxy_del_sistema(),
            &programa,
        )),
        // No ocurre con un nombre constante válido, que una prueba vigila; si ocurriera, la
        // consulta sale solo con el nombre de la biblioteca.
        Err(_) => Box::new(ConsultaHttps::nueva(origen, proxy_del_sistema())),
    }
}

/// Un trabajo más para el hilo del aviso, que corre después de la comprobación de versión: la
/// puesta al día del motor. Recibe con qué pedir a GitHub la lista de compilaciones comprobadas
/// (`motor/compatibles.toml` de la rama principal, por la API de contenidos), con la misma
/// consulta, el mismo proxy y el mismo tiempo de espera que el aviso; el fallo llega ya
/// clasificado por [`fallo_al_pedir_la_lista`].
pub type TrabajoEnElHilo = Box<dyn FnOnce(&dyn Fn() -> Result<String, FalloAlPedirLaLista>) + Send>;

/// Cómo escribe ureq el error de un estado HTTP 404, que la biblioteca entrega como
/// `FalloDeComprobacion::Red` con ese texto: `Error::StatusCode` se muestra como
/// «http status: {código}» (ureq 3.5.2, `src/error.rs`, línea 234). La biblioteca no da el código
/// aparte, y no se edita (norma N11), así que se reconoce por el texto; una prueba lo compara con
/// el que da ureq de verdad.
const TEXTO_DE_UN_404: &str = "http status: 404";

/// Clasifica el fallo de la consulta de la lista: un 404 es que el repositorio no tiene la lista,
/// no un fallo de red; lo demás va con su texto técnico.
pub fn fallo_al_pedir_la_lista(fallo: &FalloDeComprobacion) -> FalloAlPedirLaLista {
    match fallo {
        FalloDeComprobacion::Red(detalle) if detalle == TEXTO_DE_UN_404 => {
            FalloAlPedirLaLista::NoEsta
        }
        _ => FalloAlPedirLaLista::Otro(fallo.to_string()),
    }
}

/// La dirección de la API de contenidos para la lista de compilaciones del motor en el
/// repositorio de los ajustes
/// (https://docs.github.com/en/rest/repos/contents#get-repository-content).
pub fn url_de_la_lista_del_motor(ajustes: &AjustesDeVersionNueva) -> String {
    format!(
        "{}/repos/{}/contents/{}?ref={}",
        ajustes.url_api.trim_end_matches('/'),
        ajustes.repositorio,
        crate::motor::puesta_al_dia::lista_remota::RUTA_DE_LA_LISTA,
        crate::motor::puesta_al_dia::lista_remota::RAMA_DE_LA_LISTA
    )
}

/// Arranca la comprobación en un hilo de trabajo y devuelve el canal por el que llegará el
/// resultado, o `None` si no hay nada que esperar. Si se da `trabajo`, el mismo hilo lo hace
/// después, también con la comprobación de versión desactivada.
///
/// Con la opción desactivada y sin trabajo, o con unos ajustes que no superan la validación, no
/// se llama a `fabricar`: no llega a existir nada capaz de salir a la red. El fallo de validación
/// y el de crear el hilo se registran aquí; el de la consulta llega por el canal. Nada provoca un
/// pánico.
pub fn arrancar<F>(
    preferencias: &PreferenciasDeVersion,
    version_local: &'static str,
    fabricar: F,
    registrar: Registro,
    trabajo: Option<TrabajoEnElHilo>,
) -> Option<mpsc::Receiver<ResultadoDeVersion>>
where
    F: FnOnce(&OrigenDeLasVersiones) -> Box<dyn ConsultaDeVersion>,
{
    let comprobar_version = preferencias.comprobar_version_nueva;
    if !comprobar_version && trabajo.is_none() {
        return None;
    }
    let origen = match OrigenDeLasVersiones::desde_ajustes(&preferencias.ajustes_de_version) {
        Ok(origen) => origen,
        Err(fallo) => {
            registrar(&fallo);
            return None;
        }
    };
    let consulta = fabricar(&origen);
    let url_de_la_lista = url_de_la_lista_del_motor(&preferencias.ajustes_de_version);
    let (enviar, recibir) = mpsc::channel();
    let hilo = thread::Builder::new()
        .name(NOMBRE_DEL_HILO.to_string())
        .spawn(move || {
            if comprobar_version {
                let resultado = decidir(comprobar(version_local, &origen, consulta.as_ref()));
                // Si el arranque ya cerró el receptor, nadie espera el resultado: no es un fallo.
                let _ = enviar.send(resultado);
            }
            drop(enviar);
            if let Some(trabajo) = trabajo {
                trabajo(&|| {
                    consulta
                        .pedir(&url_de_la_lista)
                        .map_err(|fallo| fallo_al_pedir_la_lista(&fallo))
                });
            }
        });
    match hilo {
        Ok(_) => comprobar_version.then_some(recibir),
        Err(error) => {
            registrar(&error);
            None
        }
    }
}

/// Convierte el resultado de la biblioteca en lo que espera el arranque.
fn decidir(
    resultado: Result<Option<AvisoDeVersionNueva>, FalloDeComprobacion>,
) -> ResultadoDeVersion {
    match resultado {
        Ok(Some(aviso)) => ResultadoDeVersion::VersionNueva(aviso),
        Ok(None) => ResultadoDeVersion::SinVersionNueva,
        Err(fallo) => ResultadoDeVersion::NoComprobado(fallo.to_string()),
    }
}

/// Lo que dice la consola de un resultado. El fallo no se cuenta aquí: va al registro.
pub fn mensaje(version_local: &str, resultado: &ResultadoDeVersion) -> Option<String> {
    match resultado {
        ResultadoDeVersion::VersionNueva(aviso) => Some(format!(
            "📦 Hay una versión nueva de Programator, la {} (tienes la {version_local}). Está en {}",
            aviso.version, aviso.enlace
        )),
        ResultadoDeVersion::SinVersionNueva => Some(format!(
            "✅ No hay en GitHub ninguna versión de Programator más nueva que la {version_local}."
        )),
        ResultadoDeVersion::NoComprobado(_) => None,
    }
}

/// El aviso de que no se pudo comprobar, con su causa técnica para quien quiera saberla.
pub fn mensaje_no_comprobado(causa: &dyn fmt::Display) -> String {
    format!(
        "⚠️ No se pudo comprobar si hay una versión más nueva de Programator en GitHub. No afecta \
         al arranque y no hace falta hacer nada. Causa: {causa}"
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;

    /// Versión local de las pruebas.
    const VERSION_LOCAL: &str = "1.2.0";

    /// Consulta falsa que devuelve siempre la misma respuesta.
    struct ConsultaFalsa(Result<String, FalloDeComprobacion>);

    impl ConsultaDeVersion for ConsultaFalsa {
        fn pedir(&self, _url: &str) -> Result<String, FalloDeComprobacion> {
            self.0.clone()
        }
    }

    /// Respuesta de la API con la etiqueta dada.
    fn publicada(etiqueta: &str) -> Result<String, FalloDeComprobacion> {
        Ok(format!(r#"{{"tag_name":"{etiqueta}"}}"#))
    }

    fn de_fabrica() -> PreferenciasDeVersion {
        PreferenciasDeVersion::desde_la_configuracion(&Actualizaciones::default())
    }

    /// Un registro que guarda lo que recibe, para comprobarlo.
    fn registro_de_prueba() -> (Registro, Arc<Mutex<Vec<String>>>) {
        let apuntes = Arc::new(Mutex::new(Vec::new()));
        let destino = Arc::clone(&apuntes);
        let registro: Registro = Arc::new(move |fallo: &dyn fmt::Display| {
            destino.lock().unwrap().push(fallo.to_string());
        });
        (registro, apuntes)
    }

    /// Arranca con las preferencias y la respuesta dadas y devuelve si se fabricó la consulta,
    /// lo que llegó por el canal (`None` si no hubo canal) y lo registrado.
    fn arrancar_con(
        preferencias: &PreferenciasDeVersion,
        respuesta: Result<String, FalloDeComprobacion>,
    ) -> (bool, Option<ResultadoDeVersion>, Vec<String>) {
        let fabricada = Cell::new(false);
        let (registro, apuntes) = registro_de_prueba();
        let canal = arrancar(
            preferencias,
            VERSION_LOCAL,
            |_origen: &OrigenDeLasVersiones| -> Box<dyn ConsultaDeVersion> {
                fabricada.set(true);
                Box::new(ConsultaFalsa(respuesta))
            },
            registro,
            None,
        );
        let llegado = canal.map(|recibir| recibir.recv().unwrap());
        let registrado = apuntes.lock().unwrap().clone();
        (fabricada.get(), llegado, registrado)
    }

    /// Una consulta que devuelve la dirección que se le pidió.
    struct ConsultaEco;

    impl ConsultaDeVersion for ConsultaEco {
        fn pedir(&self, url: &str) -> Result<String, FalloDeComprobacion> {
            Ok(url.to_string())
        }
    }

    /// Con la comprobación de versión apagada, el trabajo del motor corre igual en el hilo y pide
    /// la lista a la API de contenidos del repositorio configurado; no hay canal de versión.
    #[test]
    fn el_trabajo_del_motor_corre_en_el_hilo_y_pide_la_lista() {
        let preferencias = PreferenciasDeVersion {
            comprobar_version_nueva: false,
            ..de_fabrica()
        };
        let (registro, _) = registro_de_prueba();
        let (enviar, recibir) = mpsc::channel();
        let trabajo: TrabajoEnElHilo = Box::new(move |pedir| {
            let _ = enviar.send(pedir());
        });
        let canal = arrancar(
            &preferencias,
            VERSION_LOCAL,
            |_: &OrigenDeLasVersiones| -> Box<dyn ConsultaDeVersion> { Box::new(ConsultaEco) },
            registro,
            Some(trabajo),
        );
        assert!(canal.is_none());
        assert_eq!(
            recibir.recv().unwrap(),
            Ok(
                "https://api.github.com/repos/celtidcs/Programator/contents/motor/compatibles.toml\
                 ?ref=main"
                    .to_string()
            )
        );
    }

    /// Con las dos cosas, primero llega el resultado de la versión y después corre el trabajo.
    #[test]
    fn con_version_y_trabajo_llegan_los_dos() {
        let (registro, _) = registro_de_prueba();
        let (enviar, recibir) = mpsc::channel();
        let trabajo: TrabajoEnElHilo = Box::new(move |_| {
            let _ = enviar.send(());
        });
        let canal = arrancar(
            &de_fabrica(),
            VERSION_LOCAL,
            |_: &OrigenDeLasVersiones| -> Box<dyn ConsultaDeVersion> {
                Box::new(ConsultaFalsa(publicada("v9.0.0")))
            },
            registro,
            Some(trabajo),
        );
        assert!(matches!(
            canal.unwrap().recv().unwrap(),
            ResultadoDeVersion::VersionNueva(_)
        ));
        assert_eq!(recibir.recv(), Ok(()));
    }

    /// Norma N10.1: con la opción desactivada no se fabrica ninguna consulta.
    #[test]
    fn desactivada_no_fabrica_la_consulta() {
        let preferencias = PreferenciasDeVersion {
            comprobar_version_nueva: false,
            ..de_fabrica()
        };
        assert_eq!(
            arrancar_con(&preferencias, publicada("v9.0.0")),
            (false, None, Vec::new())
        );
    }

    /// Norma N10.2: con ajustes no válidos no se fabrica la consulta y el fallo se registra.
    #[test]
    fn ajustes_no_validos_se_registran_sin_fabricar() {
        let preferencias = PreferenciasDeVersion::desde_la_configuracion(&Actualizaciones {
            tiempo_espera_segundos: 0,
            ..Actualizaciones::default()
        });
        let (fabricada, llegado, registrado) = arrancar_con(&preferencias, publicada("v9.0.0"));
        assert!(!fabricada && llegado.is_none());
        assert_eq!(registrado.len(), 1, "{registrado:?}");
    }

    /// Norma N10.3: una versión publicada mayor llega como aviso, con el enlace a su página.
    #[test]
    fn version_mayor_llega_como_aviso() {
        let (fabricada, llegado, registrado) = arrancar_con(&de_fabrica(), publicada("v1.3.0"));
        assert!(fabricada && registrado.is_empty());
        let Some(ResultadoDeVersion::VersionNueva(aviso)) = llegado else {
            panic!("se esperaba un aviso: {llegado:?}");
        };
        assert_eq!(aviso.version, "1.3.0");
        assert!(
            aviso
                .enlace
                .starts_with("https://github.com/celtidcs/Programator/"),
            "{}",
            aviso.enlace
        );
    }

    /// Norma N10.4: la misma versión no avisa ni registra nada.
    #[test]
    fn misma_version_no_avisa() {
        let (_, llegado, registrado) = arrancar_con(&de_fabrica(), publicada("v1.2.0"));
        assert_eq!(llegado, Some(ResultadoDeVersion::SinVersionNueva));
        assert!(registrado.is_empty());
    }

    /// Norma N10.5: un fallo de red no avisa, llega con su causa y no provoca un pánico.
    #[test]
    fn fallo_de_red_llega_con_su_causa_sin_avisar() {
        let (_, llegado, registrado) = arrancar_con(
            &de_fabrica(),
            Err(FalloDeComprobacion::Red("sin conexión".into())),
        );
        let Some(ResultadoDeVersion::NoComprobado(causa)) = llegado else {
            panic!("se esperaba el fallo: {llegado:?}");
        };
        assert!(causa.contains("sin conexión"), "{causa}");
        assert!(registrado.is_empty());
    }

    /// Visto antes de publicar la 1.6.0: la rama principal no tenía `motor/compatibles.toml`, GitHub
    /// contestaba 404 y el arranque decía «fallo de red». Un 404 es que no está la lista; un fallo
    /// de red de verdad, u otro estado, sigue siendo otro fallo con su texto.
    #[test]
    fn un_404_de_la_lista_no_es_un_fallo_de_red() {
        // El texto que reconoce es el que da ureq de verdad, el que envuelve la biblioteca.
        let de_ureq = FalloDeComprobacion::Red(ureq::Error::StatusCode(404).to_string());
        assert_eq!(
            fallo_al_pedir_la_lista(&de_ureq),
            FalloAlPedirLaLista::NoEsta
        );
        for otro in [
            FalloDeComprobacion::Red(ureq::Error::StatusCode(500).to_string()),
            FalloDeComprobacion::Red(ureq::Error::StatusCode(403).to_string()),
            FalloDeComprobacion::Red("sin conexión".into()),
            FalloDeComprobacion::RespuestaIlegible(TEXTO_DE_UN_404.into()),
        ] {
            assert_eq!(
                fallo_al_pedir_la_lista(&otro),
                FalloAlPedirLaLista::Otro(otro.to_string()),
                "{otro}"
            );
        }
    }

    /// El 404 llega clasificado al trabajo del hilo.
    #[test]
    fn el_404_de_la_lista_llega_clasificado_al_trabajo() {
        let preferencias = PreferenciasDeVersion {
            comprobar_version_nueva: false,
            ..de_fabrica()
        };
        let (registro, _) = registro_de_prueba();
        let (enviar, recibir) = mpsc::channel();
        let trabajo: TrabajoEnElHilo = Box::new(move |pedir| {
            let _ = enviar.send(pedir());
        });
        arrancar(
            &preferencias,
            VERSION_LOCAL,
            |_: &OrigenDeLasVersiones| -> Box<dyn ConsultaDeVersion> {
                Box::new(ConsultaFalsa(Err(FalloDeComprobacion::Red(
                    TEXTO_DE_UN_404.to_string(),
                ))))
            },
            registro,
            Some(trabajo),
        );
        assert_eq!(recibir.recv().unwrap(), Err(FalloAlPedirLaLista::NoEsta));
    }

    /// N10, recomendada desde la 0.3.0: la consulta real se presenta con el nombre y la versión
    /// de Programator (`para_programa`), sin red. Si cae en `ConsultaHttps::nueva`, da rojo.
    #[test]
    fn la_consulta_real_se_presenta_como_programator() {
        let origen = OrigenDeLasVersiones::desde_ajustes(&de_fabrica().ajustes_de_version).unwrap();
        let programa =
            ProgramaQueConsulta::nuevo(NOMBRE_DEL_PROGRAMA, env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(
            consulta_real(&origen).cabecera_de_usuario(),
            Some(aviso_version_github::cabecera_de_usuario_para(Some(
                &programa
            )))
        );
    }

    /// Las constantes son válidas para la biblioteca y `[actualizaciones]` llega entero.
    #[test]
    fn las_constantes_y_la_configuracion_llegan_a_la_biblioteca() {
        assert!(ProgramaQueConsulta::nuevo(NOMBRE_DEL_PROGRAMA, "1.0.0").is_ok());
        let preferencias = PreferenciasDeVersion::desde_la_configuracion(&Actualizaciones {
            comprobar: true,
            repositorio: "otro/repositorio".to_string(),
            tiempo_espera_segundos: 7,
            ..Actualizaciones::default()
        });
        assert!(preferencias.comprobar_version_nueva);
        assert_eq!(
            preferencias.ajustes_de_version.repositorio,
            "otro/repositorio"
        );
        assert_eq!(preferencias.ajustes_de_version.segundos_de_espera, 7);
        let apagada = PreferenciasDeVersion::desde_la_configuracion(&Actualizaciones {
            comprobar: false,
            ..Actualizaciones::default()
        });
        assert!(!apagada.comprobar_version_nueva);
        assert!(OrigenDeLasVersiones::desde_ajustes(&de_fabrica().ajustes_de_version).is_ok());
        assert_eq!(
            de_fabrica().ajustes_de_version.repositorio,
            REPOSITORIO_DE_VERSIONES_POR_DEFECTO
        );
    }

    #[test]
    fn la_consola_cuenta_cada_resultado_menos_el_fallo() {
        let aviso = AvisoDeVersionNueva {
            version: "1.3.0".to_string(),
            enlace: "https://github.com/celtidcs/Programator/releases/tag/v1.3.0".to_string(),
        };
        let nueva = mensaje("1.2.0", &ResultadoDeVersion::VersionNueva(aviso)).unwrap();
        assert!(
            nueva.contains("la 1.3.0") && nueva.contains("tienes la 1.2.0"),
            "{nueva}"
        );
        assert!(nueva.contains("/releases/tag/v1.3.0"), "{nueva}");

        // Con una versión instalada más nueva que la publicada, «ya es la más reciente publicada»
        // no era verdad. Esta frase vale para los dos casos.
        let sin = mensaje("1.0.0", &ResultadoDeVersion::SinVersionNueva).unwrap();
        assert!(
            sin.contains("ninguna versión") && sin.contains("1.0.0"),
            "{sin}"
        );

        assert_eq!(
            mensaje("1.2.0", &ResultadoDeVersion::NoComprobado("x".into())),
            None
        );
    }

    #[test]
    fn el_aviso_de_fallo_da_la_causa_y_dice_que_no_hace_falta_actuar() {
        let texto = mensaje_no_comprobado(&"tiempo agotado");
        assert!(texto.contains("No se pudo comprobar"), "{texto}");
        assert!(texto.contains("no hace falta hacer nada"), "{texto}");
        assert!(texto.contains("Causa: tiempo agotado"), "{texto}");
    }
}
