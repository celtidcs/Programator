//! Cómo se lanza cada orden de la comprobación local en este equipo.
//!
//! La carpeta local decide qué se ejecuta y dónde; el lanzador, cómo se crea el proceso. Así la
//! carpeta se prueba con un lanzador de mentira, sin crear procesos.
//!
//! Con `aislamiento = "integridad_baja"`, en Windows, cada orden va a través del ayudante
//! (`ayudante_aislado`): Programator se lanza a sí mismo con `--lanzar-aislado`, lo mete en un Job
//! y solo entonces le da la señal de arrancar. Mientras la orden corre, se mira cada poco si algún
//! proceso del Job tiene una conexión que sale del equipo.
//!
//! Con `aislamiento = "espacio_de_nombres"`, en Linux, la orden va con el envoltorio en sus
//! argumentos, y se mira cada poco la tabla de conexiones de su espacio de red. En cuanto se ve un
//! destino fuera del equipo, la orden se corta.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::banco::config::{Aislamiento, ComprobacionLocal};
use crate::banco::mensajes;
use crate::error::Resultado;
use crate::orden_acotada::{ejecutar_con_tope_y_entorno, DesenlaceDeOrden};

/// Lanza una orden en un directorio, con variables de entorno añadidas.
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
}

/// Lo que se vio de la red mientras corría una orden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vigilancia {
    pub intentos_de_red: Vec<String>,
    /// Por qué no se pudo mirar, la primera vez que falló.
    pub fallo: Option<String>,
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
    /// Windows: con integridad baja y dentro de un Job con estos topes.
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
    /// El Programator que hace de ayudante con integridad baja. `None`, el que está corriendo.
    ayudante: Option<PathBuf>,
}

impl LanzadorLocal {
    pub fn nuevo(forma: FormaDeLanzar) -> Self {
        Self {
            forma,
            ultima: Vigilancia::default(),
            ayudante: None,
        }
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
        Self::nuevo(FormaDeLanzar::para(config))
    }
}

impl LanzadorConEntorno for LanzadorLocal {
    fn preparar_carpeta(&mut self, carpeta: &Path) -> Resultado<()> {
        match self.forma {
            FormaDeLanzar::Directa | FormaDeLanzar::EnEspacioDeRed { .. } => Ok(()),
            FormaDeLanzar::Aislada(_) => aislado::marcar(carpeta),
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
        match self.forma {
            FormaDeLanzar::Directa => {
                ejecutar_con_tope_y_entorno(programa, resto, directorio, tope, entorno)
            }
            FormaDeLanzar::EnEspacioDeRed { vigilar_red_cada } => {
                let (desenlace, vigilancia) = en_espacio_de_red::lanzar(
                    programa,
                    resto,
                    directorio,
                    entorno,
                    tope,
                    vigilar_red_cada,
                );
                self.ultima = vigilancia;
                desenlace
            }
            FormaDeLanzar::Aislada(topes) => {
                let (desenlace, vigilancia) = aislado::lanzar(
                    argumentos,
                    directorio,
                    entorno,
                    tope,
                    topes,
                    self.ayudante.as_deref(),
                );
                self.ultima = vigilancia;
                desenlace
            }
        }
    }

    fn vigilancia_de_la_ultima(&mut self) -> Vigilancia {
        std::mem::take(&mut self.ultima)
    }
}

/// La orden a través del ayudante, en un Job.
#[cfg(windows)]
mod aislado {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::net::SocketAddr;
    use std::path::Path;
    use std::process::Child;
    use std::time::{Duration, Instant};

    use super::{Topes, Vigilancia};
    use crate::aislamiento_windows::{
        marcar_carpeta_de_integridad_baja, nombre_del_proceso, tabla_de_conexiones, Trabajo,
    };
    use crate::argumentos::orden_del_ayudante;
    use crate::ayudante_aislado::SENAL_DE_ARRANQUE;
    use crate::banco::comprobacion::red::{de_los_procesos, intentos_de_red};
    use crate::banco::mensajes;
    use crate::error::Resultado;
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, Contencion, DesenlaceDeOrden,
    };

    pub fn marcar(carpeta: &Path) -> Resultado<()> {
        marcar_carpeta_de_integridad_baja(carpeta)
    }

    pub fn lanzar(
        argumentos: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        topes: Topes,
        ayudante: Option<&Path>,
    ) -> (DesenlaceDeOrden, Vigilancia) {
        let ejecutable = match ayudante
            .map(Path::to_path_buf)
            .map_or_else(std::env::current_exe, Ok)
        {
            Ok(ruta) => ruta.display().to_string(),
            Err(causa) => {
                let motivo = mensajes::ejecutable_desconocido(&causa);
                return (DesenlaceDeOrden::NoSeLanzo(motivo), Vigilancia::default());
            }
        };
        let trabajo = match Trabajo::nuevo(topes.procesos_maximos, topes.memoria_maxima_mib) {
            Ok(trabajo) => trabajo,
            Err(fallo) => {
                return (
                    DesenlaceDeOrden::NoSeLanzo(fallo.to_string()),
                    Vigilancia::default(),
                )
            }
        };
        let orden = orden_del_ayudante(&ejecutable, argumentos);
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
            entorno,
            &mut contencion,
        );
        (desenlace, contencion.vigilancia())
    }

    /// Mete al ayudante en el Job antes de dejarle arrancar; mientras espera, mira las conexiones
    /// de los procesos del Job; y lo corta entero al vencer el plazo y también al terminar, para
    /// que no quede nada vivo de la orden. Al soltarse, el Job se cierra y mata lo que quedara.
    struct EnUnTrabajo {
        trabajo: Trabajo,
        vigilar_cada: Duration,
        ultima_mirada: Instant,
        /// Cada destino visto, con el programa que lo abrió si se supo.
        remotas: Vec<(SocketAddr, Option<String>)>,
        /// El programa de cada proceso ya preguntado, para no preguntarlo en cada mirada.
        programas: BTreeMap<u32, Option<String>>,
        fallo: Option<String>,
    }

    impl EnUnTrabajo {
        fn nuevo(trabajo: Trabajo, vigilar_cada: Duration) -> Self {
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
            let vistas = self.trabajo.procesos().and_then(|antes| {
                let tabla = tabla_de_conexiones()?;
                let despues = self.trabajo.procesos()?;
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
            }
        }
    }

    impl Contencion for EnUnTrabajo {
        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            self.trabajo
                .meter(hijo)
                .map_err(|fallo| fallo.to_string())?;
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
            self.trabajo.cortar();
            let _ = hijo.kill();
        }

        fn al_terminar(&mut self) {
            // Una última mirada antes de cortar: lo que quede vivo puede tener algo abierto.
            self.mirar_la_red();
            self.trabajo.cortar();
        }
    }
}

/// La orden en su espacio de red propio, en Linux, con la tabla de conexiones de ese espacio
/// vigilada: `/proc/<pid>/net/{tcp,tcp6,udp,udp6}` muestra las del espacio de red del proceso
/// (`proc(5)`). El envoltorio de serie (`unshare` sin `--fork` y `sh -c ... exec`) conserva el pid,
/// así que el del hijo es el de la orden.
#[cfg(target_os = "linux")]
mod en_espacio_de_red {
    use std::collections::BTreeSet;
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use super::Vigilancia;
    use crate::banco::comprobacion::red::{destinos_de_la_tabla_de_linux, intentos_de_red};
    use crate::banco::mensajes;
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, Contencion, DesenlaceDeOrden,
    };

    /// Las tablas que se miran: TCP y UDP, de IPv4 y de IPv6. De UDP solo cuentan los conectados,
    /// que son los que llevan destino (los del resolutor de nombres lo son).
    const TABLAS: [&str; 4] = ["tcp", "tcp6", "udp", "udp6"];
    /// El enlace que nombra el espacio de red de un proceso (`proc(5)`, `/proc/pid/ns/`).
    const ESPACIO_DE_RED: &str = "ns/net";
    /// La carpeta de `/proc` del propio Programator.
    const ESTE_PROCESO: &str = "/proc/self";

    pub fn lanzar(
        programa: &str,
        resto: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        vigilar_cada: Duration,
    ) -> (DesenlaceDeOrden, Vigilancia) {
        let mut vigilada = EnSuEspacioDeRed::nuevo(vigilar_cada);
        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            programa,
            resto,
            directorio,
            tope,
            entorno,
            &mut vigilada,
        );
        (desenlace, vigilada.vigilancia())
    }

    /// Mira la tabla de conexiones del espacio de red del hijo mientras espera, y pide cortar en
    /// cuanto ve un destino fuera del equipo: con la ruta por defecto hacia `lo`, un `connect`
    /// esperaría en SYN_SENT a los reintentos de TCP (135,9 s medidos en Ubuntu 26.04,
    /// 28/11/2026), y el paso ya cuenta como fallido.
    struct EnSuEspacioDeRed {
        carpeta_del_hijo: Option<PathBuf>,
        /// El espacio de red de Programator. Mientras el hijo siga en él (aún no ha entrado en el
        /// suyo, o un envoltorio propio hizo `fork`), su tabla es la del equipo y no se mira.
        espacio_propio: Option<PathBuf>,
        vigilar_cada: Duration,
        ultima_mirada: Instant,
        destinos: BTreeSet<SocketAddr>,
        fallo: Option<String>,
    }

    impl EnSuEspacioDeRed {
        fn nuevo(vigilar_cada: Duration) -> Self {
            Self {
                carpeta_del_hijo: None,
                espacio_propio: std::fs::read_link(Path::new(ESTE_PROCESO).join(ESPACIO_DE_RED))
                    .ok(),
                vigilar_cada,
                ultima_mirada: Instant::now(),
                destinos: BTreeSet::new(),
                fallo: None,
            }
        }

        fn mirar_la_red(&mut self) {
            self.ultima_mirada = Instant::now();
            let Some(carpeta) = &self.carpeta_del_hijo else {
                return;
            };
            // Si ya no está, terminó entre la espera y esta mirada: no hay nada que mirar.
            let Ok(espacio) = std::fs::read_link(carpeta.join(ESPACIO_DE_RED)) else {
                return;
            };
            if self.espacio_propio.as_ref() == Some(&espacio) {
                return;
            }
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
            }
        }
    }

    impl Contencion for EnSuEspacioDeRed {
        fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
            self.carpeta_del_hijo = Some(Path::new("/proc").join(hijo.id().to_string()));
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
            let _ = hijo.kill();
        }
    }
}

/// Fuera de Linux no hay espacio de red propio: la orden va tal cual y no se vigila.
#[cfg(not(target_os = "linux"))]
mod en_espacio_de_red {
    use std::path::Path;
    use std::time::Duration;

    use super::Vigilancia;
    use crate::orden_acotada::{ejecutar_con_tope_y_entorno, DesenlaceDeOrden};

    pub fn lanzar(
        programa: &str,
        resto: &[String],
        directorio: &Path,
        entorno: &[(String, String)],
        tope: Duration,
        _vigilar_cada: Duration,
    ) -> (DesenlaceDeOrden, Vigilancia) {
        (
            ejecutar_con_tope_y_entorno(programa, resto, directorio, tope, entorno),
            Vigilancia::default(),
        )
    }
}

/// Fuera de Windows no hay integridad baja: la configuración la rechaza antes de llegar aquí.
#[cfg(not(windows))]
mod aislado {
    use std::path::Path;
    use std::time::Duration;

    use super::{Topes, Vigilancia};
    use crate::banco::mensajes;
    use crate::error::{Error, Resultado};
    use crate::orden_acotada::DesenlaceDeOrden;

    pub fn marcar(_carpeta: &Path) -> Resultado<()> {
        Err(Error::Aislamiento(mensajes::aislamiento_solo_en_windows()))
    }

    pub fn lanzar(
        _argumentos: &[String],
        _directorio: &Path,
        _entorno: &[(String, String)],
        _tope: Duration,
        _topes: Topes,
        _ayudante: Option<&Path>,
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

    /// D2, D3 y D5, con el envoltorio de serie de verdad: un programa que intenta conectarse fuera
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
}
