//! Lo común al aislamiento del código del modelo en Linux y en Windows: cuánto se exige, qué capa
//! falta y cómo se avisa.
//!
//! **De fábrica, se ejecuta con lo que haya.** Desde la 1.7.0, Programator funciona en
//! cualquier equipo sin configurar nada: aplica cada capa del aislamiento que el sistema permite,
//! cada una por separado, avisa una vez por sesión de cada una que falta
//! (qué falta, qué riesgo supone y cómo reforzarlo) y ejecuta igualmente. Quien prefiera la
//! conducta de antes, no ejecutar el código del modelo si falta algo, pone
//! `exigir_aislamiento_completo = true` en `[comprobacion_local]` o en `[preparacion]`
//! ([`Exigencia::Completa`]). Lo que no es seguridad sino corrección, como no lanzar una orden
//! fuera de su carpeta, no cambia.
//!
//! **Cómo se entera Programator de lo que falta.** Unas capas las decide Programator al lanzar (el
//! envoltorio de Linux, la cuota de procesos, el contenedor y el Job de Windows) y otras el
//! ayudante, ya dentro (`ayudante_aislado`). El ayudante escribe en su salida de errores, antes de
//! lanzar la orden, una línea con la marca de cada carencia ([`linea_de_la_marca`]); el lanzador
//! la quita de la salida de la orden ([`separar_las_marcas`]) y se la da a quien avisa
//! ([`avisos`]). Igual con cada ruta que dio Programator y no se pudo dar al código, que se salta
//! sin tirar la capa entera ([`RutaSaltada`], [`linea_de_la_ruta_saltada`]): en Linux, la que
//! Landlock no puede abrir; en Windows, la que no se deja conceder al AppContainer.
//!
//! **Un suelo que no se degrada.** En Linux, si no hay filtro de sockets ni carpetas tapadas, el
//! código del modelo podría salir del aislamiento por el bus de la sesión: no se ejecuta, con o
//! sin exigencia (`aislamiento_linux::sockets`).

pub mod antepasados;
pub mod avisos;
pub mod mensajes;

/// Cuánto aislamiento se exige para ejecutar el código del modelo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Exigencia {
    /// Se aplica lo que el sistema permite, se avisa de lo que falta y se ejecuta. De fábrica.
    #[default]
    LoQueSePueda,
    /// Si falta una capa, no se ejecuta y se dice por qué: `exigir_aislamiento_completo = true`.
    Completa,
}

impl Exigencia {
    /// La que pide la clave `exigir_aislamiento_completo`.
    pub fn de(exigir_aislamiento_completo: bool) -> Self {
        if exigir_aislamiento_completo {
            Self::Completa
        } else {
            Self::LoQueSePueda
        }
    }

    /// Si falta una capa, no se ejecuta.
    pub fn es_completa(self) -> bool {
        self == Self::Completa
    }
}

/// Una capa del aislamiento que falta en este equipo. Lista cerrada: cada una tiene su nombre, que
/// viaja en la marca del ayudante, y su aviso ([`mensajes::aviso_de`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Carencia {
    /// Linux: el envoltorio (`unshare` o bwrap) no funciona y la orden va sin él: sin espacio de
    /// red propio, con la red del equipo.
    SinRedPropia,
    /// Linux: no se taparon las carpetas de los sockets del equipo (`/run`, `/tmp`...).
    SinTapas,
    /// Linux: el sistema de ficheros no quedó de solo lectura fuera de lo que la orden escribe.
    SinSoloLectura,
    /// Linux: la orden no tiene un espacio de procesos propio con su `/proc`.
    SinEspacioDeProcesos,
    /// Linux: la orden no tiene un espacio IPC propio.
    SinEspacioIpc,
    /// Linux: la orden no va en el grupo de control con los topes del conjunto.
    SinGrupoDeControl,
    /// Linux: no se pudieron poner los topes de memoria o de procesos de cada proceso.
    SinTopes,
    /// Linux: la orden va sin tope de tareas: no se supo qué contaría o no se pudo medir la cuota
    /// de procesos de tu usuario.
    SinTopeDeTareas,
    /// Linux: a tu usuario le quedan pocos procesos libres y el código va con menos de los que
    /// suele necesitar.
    CuotaEscasa,
    /// Linux: la orden no tiene un llavero de sesión propio y vacío.
    SinLlavero,
    /// Linux: el núcleo no tiene Landlock activo.
    SinLandlock,
    /// Linux: el núcleo tiene Landlock, pero no aplicó las reglas.
    LandlockSinAplicar,
    /// Linux: el núcleo tiene Landlock en una versión anterior a la 3.
    LandlockAntiguo,
    /// Linux: no se pudo cargar el filtro de sockets (seccomp). Las carpetas de los sockets sí
    /// quedaron tapadas: sin ellas, la orden no se lanza.
    SinFiltroDeSockets,
    /// Linux: las carpetas tapadas no cubren alguna de las carpetas de los sockets del equipo
    /// (`carpetas_tapadas` propia que la deja fuera), así que el filtro niega los sockets UNIX
    /// aunque la clave los permita. Las carpetas que faltan viajan aparte
    /// ([`Marcas::sockets_sin_tapar`]).
    SocketsSinTapar,
    /// Windows: la orden no va en un AppContainer: Windows no lo creó, no dejó preparar su carpeta
    /// o la orden no arrancó dentro.
    SinAppContainer,
    /// Windows: la orden es del bash de Git del banco, que no arranca en un AppContainer y va
    /// siempre fuera de él.
    BashSinAppContainer,
    /// Windows: la orden no va con integridad baja.
    SinIntegridadBaja,
    /// Windows: la orden no va en un Job con topes.
    SinTrabajo,
}

impl Carencia {
    /// Todas, para reconocer un nombre.
    pub const TODAS: [Self; 19] = [
        Self::SinRedPropia,
        Self::SinTapas,
        Self::SinSoloLectura,
        Self::SinEspacioDeProcesos,
        Self::SinEspacioIpc,
        Self::SinGrupoDeControl,
        Self::SinTopes,
        Self::SinTopeDeTareas,
        Self::CuotaEscasa,
        Self::SinLlavero,
        Self::SinLandlock,
        Self::LandlockSinAplicar,
        Self::LandlockAntiguo,
        Self::SinFiltroDeSockets,
        Self::SocketsSinTapar,
        Self::SinAppContainer,
        Self::BashSinAppContainer,
        Self::SinIntegridadBaja,
        Self::SinTrabajo,
    ];

    /// El nombre con que viaja en la marca del ayudante y se anota en el registro técnico.
    pub fn nombre(self) -> &'static str {
        match self {
            Self::SinRedPropia => "sin-red-propia",
            Self::SinTapas => "sin-tapas",
            Self::SinSoloLectura => "sin-solo-lectura",
            Self::SinEspacioDeProcesos => "sin-espacio-de-procesos",
            Self::SinEspacioIpc => "sin-espacio-ipc",
            Self::SinGrupoDeControl => "sin-grupo-de-control",
            Self::SinTopes => "sin-topes",
            Self::SinTopeDeTareas => "sin-tope-de-tareas",
            Self::CuotaEscasa => "cuota-escasa",
            Self::SinLlavero => "sin-llavero",
            Self::SinLandlock => "sin-landlock",
            Self::LandlockSinAplicar => "landlock-sin-aplicar",
            Self::LandlockAntiguo => "landlock-antiguo",
            Self::SinFiltroDeSockets => "sin-filtro-de-sockets",
            Self::SocketsSinTapar => "sockets-sin-tapar",
            Self::SinAppContainer => "sin-appcontainer",
            Self::BashSinAppContainer => "bash-sin-appcontainer",
            Self::SinIntegridadBaja => "sin-integridad-baja",
            Self::SinTrabajo => "sin-job",
        }
    }

    /// La que se llama `nombre`, o `None`.
    pub fn desde_nombre(nombre: &str) -> Option<Self> {
        Self::TODAS
            .into_iter()
            .find(|carencia| carencia.nombre() == nombre)
    }
}

/// Lo que empieza la línea con que el ayudante cuenta una carencia en su salida de errores. Lleva
/// el nombre del programa para que, si alguien la ve en una salida en crudo, sepa de dónde sale.
const PREFIJO_DE_LA_MARCA: &str = "programator-aislamiento-incompleto: ";

/// Lo que empieza la línea con que el ayudante cuenta una ruta que se saltó.
const PREFIJO_DE_LA_RUTA_SALTADA: &str = "programator-ruta-saltada: ";
/// Lo que separa la causa de la ruta en esa línea: la causa va primero y no lo lleva, así que la
/// ruta sí puede llevarlo.
const SEPARADOR_DE_LA_RUTA_SALTADA: char = '\t';

/// Lo que empieza la línea con que el ayudante cuenta una carpeta de los sockets del equipo que no
/// quedó tapada ([`Carencia::SocketsSinTapar`]).
const PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR: &str = "programator-sockets-sin-tapar: ";

/// Una ruta de las que puede tocar el código del modelo (`lectura_del_codigo`, las herramientas)
/// que no se le pudo dar y se saltó: el código no la ve, y el resto del aislamiento sigue. Saltarla
/// no le abre nada: solo le quita esa ruta.
///
/// Invariante: ni `ruta` ni `causa` llevan saltos de línea, y `causa` no lleva tabuladores, para
/// viajar en una marca ([`linea_de_la_ruta_saltada`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RutaSaltada {
    ruta: String,
    causa: String,
}

impl RutaSaltada {
    /// La de `ruta`, saltada por `causa`, con cada salto de línea cambiado por un espacio, y cada
    /// tabulador de la causa también.
    pub fn nueva(ruta: &std::path::Path, causa: &str) -> Self {
        Self {
            ruta: ruta.display().to_string().replace(['\n', '\r'], " "),
            causa: causa.replace(['\n', '\r', SEPARADOR_DE_LA_RUTA_SALTADA], " "),
        }
    }

    /// La ruta, como se muestra.
    pub fn ruta(&self) -> &str {
        &self.ruta
    }

    /// Por qué se saltó, como lo dijo el sistema.
    pub fn causa(&self) -> &str {
        &self.causa
    }
}

/// La línea, sin salto, con que el ayudante cuenta `carencia`.
pub fn linea_de_la_marca(carencia: Carencia) -> String {
    format!("{PREFIJO_DE_LA_MARCA}{}", carencia.nombre())
}

/// La línea, sin salto, con que el ayudante cuenta que saltó `saltada`.
pub fn linea_de_la_ruta_saltada(saltada: &RutaSaltada) -> String {
    format!(
        "{PREFIJO_DE_LA_RUTA_SALTADA}{}{SEPARADOR_DE_LA_RUTA_SALTADA}{}",
        saltada.causa, saltada.ruta
    )
}

/// La línea, sin salto, con que el ayudante cuenta que `carpeta`, de los sockets del equipo, no
/// quedó tapada. Un salto de línea en la ruta se cambia por un espacio.
pub fn linea_de_los_sockets_sin_tapar(carpeta: &std::path::Path) -> String {
    format!(
        "{PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR}{}",
        carpeta.display().to_string().replace(['\n', '\r'], " ")
    )
}

/// La ruta saltada que cuenta `linea` (sin salto), si es una marca de ruta saltada completa.
fn ruta_saltada_de(linea: &str) -> Option<RutaSaltada> {
    let (causa, ruta) = linea
        .strip_prefix(PREFIJO_DE_LA_RUTA_SALTADA)?
        .split_once(SEPARADOR_DE_LA_RUTA_SALTADA)?;
    if ruta.is_empty() {
        return None;
    }
    Some(RutaSaltada {
        ruta: ruta.to_string(),
        causa: causa.to_string(),
    })
}

/// Lo que el ayudante contó con sus marcas: las capas que faltaron, las rutas que saltó y las
/// carpetas de los sockets del equipo que no quedaron tapadas, cada una una vez y en su orden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marcas {
    pub carencias: Vec<Carencia>,
    pub rutas_saltadas: Vec<RutaSaltada>,
    pub sockets_sin_tapar: Vec<String>,
}

/// Las líneas de `errores` que no son marcas, en su orden y con sus saltos, y lo que cuentan las
/// que lo son. Una marca se reconoce solo como línea completa, con un nombre conocido o con causa
/// y ruta: lo demás, también una línea que solo la contenga, es de la orden y se queda.
pub fn separar_las_marcas(errores: &str) -> (String, Marcas) {
    let mut resto = String::with_capacity(errores.len());
    let mut marcas = Marcas::default();
    for linea in errores.split_inclusive('\n') {
        let sin_salto = linea.trim_end_matches(['\n', '\r']);
        let carencia = sin_salto
            .strip_prefix(PREFIJO_DE_LA_MARCA)
            .and_then(Carencia::desde_nombre);
        if let Some(carencia) = carencia {
            if !marcas.carencias.contains(&carencia) {
                marcas.carencias.push(carencia);
            }
        } else if let Some(saltada) = ruta_saltada_de(sin_salto) {
            if !marcas.rutas_saltadas.contains(&saltada) {
                marcas.rutas_saltadas.push(saltada);
            }
        } else if let Some(carpeta) = sin_salto
            .strip_prefix(PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR)
            .filter(|carpeta| !carpeta.is_empty())
        {
            if !marcas.sockets_sin_tapar.iter().any(|ya| ya == carpeta) {
                marcas.sockets_sin_tapar.push(carpeta.to_string());
            }
        } else {
            resto.push_str(linea);
        }
    }
    (resto, marcas)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_exigencia_sale_de_la_clave() {
        assert_eq!(Exigencia::de(true), Exigencia::Completa);
        assert_eq!(Exigencia::de(false), Exigencia::LoQueSePueda);
        assert_eq!(Exigencia::default(), Exigencia::LoQueSePueda);
        assert!(Exigencia::Completa.es_completa());
        assert!(!Exigencia::LoQueSePueda.es_completa());
    }

    #[test]
    fn cada_carencia_tiene_un_nombre_propio_que_se_reconoce() {
        let mut nombres: Vec<&str> = Carencia::TODAS.iter().map(|c| c.nombre()).collect();
        nombres.sort_unstable();
        nombres.dedup();
        assert_eq!(nombres.len(), Carencia::TODAS.len());
        for carencia in Carencia::TODAS {
            assert_eq!(Carencia::desde_nombre(carencia.nombre()), Some(carencia));
        }
        assert_eq!(Carencia::desde_nombre("otra"), None);
    }

    /// Las marcas salen de la salida de errores; lo demás se queda tal cual, también una línea que
    /// solo contiene una marca o una marca con un nombre que no existe.
    #[test]
    fn las_marcas_se_separan_de_la_salida_de_errores() {
        let errores = format!(
            "{}\n{}\r\nerror: de la orden\n  {}\n{}\n{PREFIJO_DE_LA_MARCA}otra\n{}",
            linea_de_la_marca(Carencia::SinLandlock),
            linea_de_la_marca(Carencia::SinTapas),
            linea_de_la_marca(Carencia::SinTrabajo),
            linea_de_la_marca(Carencia::SinLandlock),
            "sin salto al final"
        );
        let (resto, marcas) = separar_las_marcas(&errores);
        assert_eq!(
            marcas.carencias,
            [Carencia::SinLandlock, Carencia::SinTapas]
        );
        assert!(marcas.rutas_saltadas.is_empty());
        assert_eq!(
            resto,
            format!(
                "error: de la orden\n  {}\n{PREFIJO_DE_LA_MARCA}otra\nsin salto al final",
                linea_de_la_marca(Carencia::SinTrabajo)
            )
        );
        assert_eq!(separar_las_marcas(""), (String::new(), Marcas::default()));
    }

    /// Las rutas saltadas viajan en su marca con su causa, también con un tabulador en la ruta, y
    /// se separan una vez; una marca sin ruta es de la orden y se queda.
    #[test]
    fn las_rutas_saltadas_se_separan_de_la_salida_de_errores() {
        let saltada = RutaSaltada::nueva(
            std::path::Path::new("/root/con\ttab\ny salto"),
            "Permission denied\t(os error 13)",
        );
        assert_eq!(saltada.ruta(), "/root/con\ttab y salto");
        assert_eq!(saltada.causa(), "Permission denied (os error 13)");
        let errores = format!(
            "{}\nde la orden\n{}\n{PREFIJO_DE_LA_RUTA_SALTADA}sin ruta\t\n{}\n",
            linea_de_la_ruta_saltada(&saltada),
            linea_de_la_ruta_saltada(&saltada),
            linea_de_la_marca(Carencia::SinTapas),
        );
        let (resto, marcas) = separar_las_marcas(&errores);
        assert_eq!(
            resto,
            format!("de la orden\n{PREFIJO_DE_LA_RUTA_SALTADA}sin ruta\t\n")
        );
        assert_eq!(marcas.carencias, [Carencia::SinTapas]);
        assert_eq!(marcas.rutas_saltadas, [saltada]);
    }

    /// Las carpetas de los sockets sin tapar viajan en su marca y se separan una vez; una marca
    /// sin carpeta es de la orden y se queda.
    #[test]
    fn los_sockets_sin_tapar_se_separan_de_la_salida_de_errores() {
        let run = std::path::Path::new("/run");
        assert_eq!(
            linea_de_los_sockets_sin_tapar(std::path::Path::new("/a\nb")),
            format!("{PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR}/a b")
        );
        let errores = format!(
            "{}\n{}\nde la orden\n{PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR}\n{}\n{}\n",
            linea_de_los_sockets_sin_tapar(run),
            linea_de_los_sockets_sin_tapar(run),
            linea_de_los_sockets_sin_tapar(std::path::Path::new("/tmp")),
            linea_de_la_marca(Carencia::SocketsSinTapar),
        );
        let (resto, marcas) = separar_las_marcas(&errores);
        assert_eq!(
            resto,
            format!("de la orden\n{PREFIJO_DE_LOS_SOCKETS_SIN_TAPAR}\n")
        );
        assert_eq!(marcas.sockets_sin_tapar, ["/run", "/tmp"]);
        assert_eq!(marcas.carencias, [Carencia::SocketsSinTapar]);
    }
}
