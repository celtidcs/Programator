//! Las pruebas ocultas: compilar y ejecutar en este equipo el código que entregó el modelo.
//!
//! Lo común está aquí: mirar qué herramientas hay, y por cada entrega llevarla, compilarla y
//! ejecutar cada comprobación de la ficha. **Dónde y cómo** se ejecuta cada orden es un
//! [`LugarDeEjecucion`]: el de verdad es [`local::CarpetaLocal`], una carpeta de la tanda con las
//! reglas de `[comprobacion_local]`. El rasgo separa el recorrido, que se prueba con lugares
//! falsos, de los procesos de verdad.

pub mod copia_del_interprete;
pub mod cuota_de_procesos;
pub mod enlazador_msvc;
pub mod interprete;
pub mod lanzador;
pub mod local;
pub mod nombres_de_fabrica;
pub mod proteccion;
pub mod prueba_previa;
pub mod red;
mod referencia;
pub mod tope_de_disco;
pub mod trampa;

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use super::ficha::{Encargo, FichaEncargo, Herramienta, CARPETA_REFERENCIA};
use super::mensajes;
use super::puntuacion::HechosDeComprobaciones;
use super::rastro::Rastro;
use crate::error::{Error, Resultado};
use crate::ficheros::{copiar_arbol, crear_carpeta};
use crate::orden_acotada::DesenlaceDeOrden;

/// Las pruebas de cada encargo, junto a la ficha.
const CARPETA_DE_PRUEBAS: &str = "pruebas";
/// Cuánta salida de una orden fallida se guarda para el informe.
const MAXIMO_SALIDA_GUARDADA: usize = 2000;
/// La variable de entorno con el testigo de una comprobación que lo pide.
pub const VARIABLE_DEL_TESTIGO: &str = "PROGRAMATOR_TESTIGO";
/// Lo que escriben las pruebas de verdad, seguido del testigo, cuando pasan.
pub const LINEA_DEL_TESTIGO: &str = "PROGRAMATOR_SUPERADA";
/// Los bytes al azar de un testigo: 128 bits, imposibles de acertar.
const BYTES_DEL_TESTIGO: usize = 16;
/// Lo que escriben las pruebas de una comprobación con `esperada` delante de cada cosa que
/// observan de la entrega.
pub const PREFIJO_DE_LO_OBSERVADO: &str = "OBSERVADO ";

/// Lo que dicen las pruebas ocultas de una entrega.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultadoDePruebas {
    /// No se pudo comprobar: falta una herramienta, no se ejecuta código o una orden no se pudo
    /// lanzar. Nunca cuenta como 0.
    NoEvaluado(String),
    NoCompila(String),
    Compila {
        superadas: Vec<String>,
        fallidas: Vec<String>,
    },
}

/// Lo que dicen las pruebas ocultas de una entrega, y adónde intentó conectarse su código.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comprobado {
    pub resultado: ResultadoDePruebas,
    pub intentos_de_red: Vec<String>,
}

impl From<ResultadoDePruebas> for Comprobado {
    /// Sin intentos de red: lo que no ejecutó nada, o no lo vigiló.
    fn from(resultado: ResultadoDePruebas) -> Self {
        Self {
            resultado,
            intentos_de_red: Vec::new(),
        }
    }
}

impl ResultadoDePruebas {
    /// Los hechos que puntúa `puntuacion`, sumando los requisitos de texto como comprobaciones.
    /// Las de resolver son las que no están en `pasan_sin_resolver` (las que la ficha marca con
    /// `pasa_sin_resolver`).
    pub fn hechos(
        &self,
        (texto_cumplidos, texto_total): (usize, usize),
        pasan_sin_resolver: &[&str],
    ) -> HechosDeComprobaciones {
        match self {
            Self::NoEvaluado(_) => HechosDeComprobaciones::NoEvaluado,
            Self::NoCompila(_) => HechosDeComprobaciones::NoCompila,
            Self::Compila {
                superadas,
                fallidas,
            } => {
                let de_resolver = |nombres: &[String]| {
                    nombres
                        .iter()
                        .filter(|nombre| !pasan_sin_resolver.contains(&nombre.as_str()))
                        .count()
                };
                let resueltas = de_resolver(superadas);
                HechosDeComprobaciones::Compila {
                    superadas: superadas.len() + texto_cumplidos,
                    total: superadas.len() + fallidas.len() + texto_total,
                    resueltas,
                    por_resolver: resueltas + de_resolver(fallidas),
                }
            }
        }
    }
}

/// Lo que dio una orden lanzada para observar lo que escriben sus pruebas, y cuánto tardó,
/// medido por Programator.
pub struct Observado {
    pub desenlace: DesenlaceDeOrden,
    /// El tope de la orden, para contar una orden agotada.
    pub tope: Duration,
    pub duracion: Duration,
}

/// Cómo salió una orden, desde el punto de vista del banco.
pub enum Salida {
    Pasa,
    Falla(String),
    /// No se lanzó, y lo dice Programator, no la orden: no se ejecutó nada de ella.
    NoSePudoEjecutar(String),
}

/// Deja en `destino` las pruebas del encargo con la entrega colocada donde dice la ficha.
///
/// Errores: [`Error::Banco`] si la ficha no dice `colocar_en` o si lo que dice no es una ruta
/// relativa válida (`plataforma::nombres`): con `..` o absoluta, la entrega se copiaría fuera de
/// la carpeta de pruebas.
pub fn montar_carpeta_de_pruebas(
    encargo: &Encargo,
    entrega: &Path,
    destino: &Path,
) -> Resultado<()> {
    let Some(colocar_en) = &encargo.ficha.colocar_en else {
        return Err(Error::Banco(mensajes::ficha_sin_colocar_en(
            &encargo.ficha.id,
        )));
    };
    crate::plataforma::nombres::comprobar_ruta_relativa(colocar_en).map_err(|motivo| {
        Error::Banco(colocar_en_no_valido(&encargo.ficha.id, colocar_en, &motivo))
    })?;
    copiar_arbol(&encargo.carpeta.join(CARPETA_DE_PRUEBAS), destino)?;
    let objetivo = destino.join(colocar_en);
    if let Some(padre) = objetivo.parent() {
        crear_carpeta(padre)?;
    }
    std::fs::copy(entrega, &objetivo).map_err(|causa| Error::Escritura {
        ruta: objetivo.clone(),
        causa,
    })?;
    Ok(())
}

/// Si la ficha tiene comprobaciones `con_la_referencia`, deja en `destino` las pruebas con la
/// entrega de referencia del encargo colocada, como [`montar_carpeta_de_pruebas`], y da `true`.
/// Si no, no hace nada y da `false`.
pub fn montar_carpeta_de_la_referencia(encargo: &Encargo, destino: &Path) -> Resultado<bool> {
    let Some(entrega) = encargo.ficha.entrega.as_deref() else {
        return Ok(false);
    };
    if !encargo.ficha.necesita_la_referencia() {
        return Ok(false);
    }
    let referencia = encargo.carpeta.join(CARPETA_REFERENCIA).join(entrega);
    montar_carpeta_de_pruebas(encargo, &referencia, destino)?;
    Ok(true)
}

/// El error de una ficha cuyo `colocar_en` no es una ruta relativa válida.
fn colocar_en_no_valido(
    ficha: &str,
    colocar_en: &str,
    motivo: &crate::plataforma::nombres::RutaRelativaNoValida,
) -> String {
    format!(
        "la ficha «{ficha}» dice «colocar_en = \"{}\"», que no vale: {motivo}. Escribe la ruta \
         relativa a la carpeta de pruebas donde va la entrega",
        colocar_en.escape_debug()
    )
}

fn recortar(texto: &str) -> String {
    let caracteres = texto.chars().count();
    if caracteres <= MAXIMO_SALIDA_GUARDADA {
        return texto.to_string();
    }
    texto
        .chars()
        .skip(caracteres - MAXIMO_SALIDA_GUARDADA)
        .collect()
}

/// El nombre de la carpeta de la entrega en el lugar: el de su carpeta montada o, si no tiene, el
/// de la ficha.
fn nombre_de_la_entrega(ficha: &FichaEncargo, carpeta_local: &Path) -> String {
    carpeta_local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ficha.id.clone())
}

/// Un testigo nuevo, al azar, en hexadecimal. El error es el motivo, ya redactado.
fn testigo_nuevo() -> Result<String, String> {
    let mut bytes = [0u8; BYTES_DEL_TESTIGO];
    getrandom::getrandom(&mut bytes)
        .map_err(|fallo| mensajes::motivo_sin_azar_para_el_testigo(&fallo))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Si la salida de una orden trae una línea que es exactamente la del testigo.
fn trae_el_testigo(salida: &str, testigo: &str) -> bool {
    let esperada = format!("{LINEA_DEL_TESTIGO} {testigo}");
    salida.lines().any(|linea| linea.trim_end() == esperada)
}

/// Como [`salida_de`], para una comprobación con testigo: terminar con código 0 no basta, la
/// salida tiene que traer la línea del testigo, que solo escriben las pruebas al pasar.
pub(crate) fn salida_con_testigo(
    desenlace: DesenlaceDeOrden,
    tope: Duration,
    testigo: &str,
) -> Salida {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            exito: true,
            salida,
            errores,
            ..
        } if !trae_el_testigo(&salida, testigo) => Salida::Falla(recortar(&format!(
            "{}\n{salida}{errores}",
            mensajes::motivo_sin_testigo()
        ))),
        otro => salida_de(otro, tope),
    }
}

/// Lo que lleva delante una `esperada` que es la huella de lo esperado y no el texto.
pub const PREFIJO_DE_LA_HUELLA: &str = "sha256:";
/// Las cifras hexadecimales de una huella SHA-256.
const CIFRAS_DE_LA_HUELLA: usize = 64;

/// La huella de una `esperada` escrita como `sha256:<64 cifras hexadecimales>`, sin el prefijo;
/// `None` si es el texto de lo esperado.
pub fn huella_esperada(esperada: &str) -> Option<&str> {
    esperada.trim().strip_prefix(PREFIJO_DE_LA_HUELLA)
}

/// Si `huella` tiene la forma de una huella SHA-256: 64 cifras hexadecimales en minúsculas.
pub fn es_una_huella(huella: &str) -> bool {
    huella.len() == CIFRAS_DE_LA_HUELLA
        && huella
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// La huella de unas líneas: SHA-256 de las líneas unidas con un salto de línea, sin salto al
/// final, en hexadecimal y minúsculas. Es lo que va tras `sha256:` en una `esperada`: con ella, lo
/// esperado no está escrito en ningún fichero que el código del modelo pudiera leer.
pub fn huella_de_las_lineas(lineas: &[&str]) -> String {
    crate::ficheros::huella_sha256_de_bytes(lineas.join("\n").as_bytes())
}

/// Las líneas de una `esperada`, sin los espacios de los lados y sin las vacías.
pub fn lineas_esperadas(esperada: &str) -> Vec<&str> {
    esperada
        .lines()
        .map(str::trim)
        .filter(|linea| !linea.is_empty())
        .collect()
}

/// Lo que observaron las pruebas en la salida de una orden: las líneas que empiezan por
/// [`PREFIJO_DE_LO_OBSERVADO`], sin él y sin los espacios de los lados, en orden.
fn lo_observado(salida: &str) -> Vec<&str> {
    salida
        .lines()
        .filter_map(|linea| linea.strip_prefix(PREFIJO_DE_LO_OBSERVADO))
        .map(str::trim)
        .collect()
}

/// Como [`salida_de`], para una comprobación con `esperada`: terminar con código 0 no basta, lo
/// que observaron las pruebas tiene que ser exactamente lo esperado. Se decide aquí, en el
/// proceso de Programator y con la orden ya terminada, así que la entrega no puede cambiar la
/// comparación; lo que observan unas pruebas que comparten su proceso, sí (lo dicen los defectos
/// conocidos).
pub(crate) fn salida_con_lo_esperado(
    desenlace: DesenlaceDeOrden,
    tope: Duration,
    esperada: &str,
) -> Salida {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            exito: true,
            salida,
            errores,
            ..
        } => {
            let observado = lo_observado(&salida);
            let distinto = match huella_esperada(esperada) {
                Some(huella) => (huella_de_las_lineas(&observado) != huella)
                    .then(|| mensajes::motivo_distinto_de_la_huella(observado.len())),
                None => {
                    let esperado = lineas_esperadas(esperada);
                    (observado != esperado).then(|| {
                        mensajes::motivo_distinto_de_lo_esperado(observado.len(), esperado.len())
                    })
                }
            };
            match distinto {
                None => Salida::Pasa,
                Some(motivo) => Salida::Falla(recortar(&format!("{motivo}\n{salida}{errores}"))),
            }
        }
        otro => salida_de(otro, tope),
    }
}

/// Una comprobación que pasó falla si tardó más de `segundos_maximos`, medido por Programator.
fn a_tiempo(salida: Salida, duracion: Duration, segundos_maximos: Option<u64>) -> Salida {
    match (salida, segundos_maximos) {
        (Salida::Pasa, Some(maximo)) if duracion > Duration::from_secs(maximo) => {
            Salida::Falla(mensajes::motivo_demasiado_lenta(duracion, maximo))
        }
        (salida, _) => salida,
    }
}

/// Cómo cuenta el banco el desenlace de una orden.
fn salida_de(desenlace: DesenlaceDeOrden, tope: Duration) -> Salida {
    match desenlace {
        DesenlaceDeOrden::Terminada { exito: true, .. } => Salida::Pasa,
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => Salida::Falla(recortar(&format!("{salida}{errores}"))),
        DesenlaceDeOrden::Agotada => Salida::Falla(mensajes::orden_cortada(tope)),
        DesenlaceDeOrden::Cortada(motivo) => Salida::Falla(motivo),
        // Se lanzó: lo que fuera ya se ejecutó, y lo que pasó después pudo causarlo ella.
        DesenlaceDeOrden::NoSePudoEsperar(motivo) | DesenlaceDeOrden::SalidaIlegible(motivo) => {
            Salida::Falla(motivo)
        }
        DesenlaceDeOrden::NoSeLanzo(motivo) => Salida::NoSePudoEjecutar(motivo),
    }
}

/// Cómo se cuenta si una orden pasó.
#[derive(Debug, Clone, Copy)]
enum ComoSeCuenta<'a> {
    /// Por su código de salida.
    PorElCodigo,
    /// Además, con la línea de este testigo.
    ConTestigo(&'a str),
    /// Además, con lo que observaron sus pruebas, que tiene que ser `esperada`, y, si hay
    /// `segundos_maximos`, sin pasar de ese tiempo, medido desde fuera.
    ConLoEsperado {
        esperada: &'a str,
        segundos_maximos: Option<u64>,
    },
}

/// Donde se ejecutan las pruebas ocultas. Todo lo demás —qué orden toca, qué cuenta como
/// superada— es común y está en [`Comprobador`].
pub trait LugarDeEjecucion {
    /// Todas las herramientas que el lugar sabe comprobar, cada una con la orden que mira si está
    /// instalada. Se miran todas al empezar.
    fn ordenes_de_herramientas(&self) -> Vec<(Herramienta, String)>;
    /// Lanza una orden en la carpeta base del lugar, sin entrega: para mirar las herramientas.
    fn ejecutar_en_la_base(&mut self, orden: &str) -> Salida;
    /// Lleva la carpeta ya montada de una entrega al lugar, con ese nombre. El error es el motivo,
    /// ya redactado.
    fn llevar(&mut self, carpeta_montada: &Path, nombre: &str) -> Result<(), String>;
    /// Lanza una orden de la ficha dentro de la carpeta de esa entrega.
    fn ejecutar(&mut self, nombre: &str, orden: &str) -> Salida;
    /// Lanza una comprobación con `testigo` en [`VARIABLE_DEL_TESTIGO`], y la cuenta con
    /// [`salida_con_testigo`].
    fn ejecutar_con_testigo(&mut self, nombre: &str, orden: &str, testigo: &str) -> Salida;
    /// Lanza una comprobación para observar lo que escriben sus pruebas, y mide cuánto tarda.
    fn observar(&mut self, nombre: &str, orden: &str) -> Observado;
    /// Vuelve a dejar en la carpeta de la entrega `nombre` las pruebas y la entrega como se
    /// llevaron, sin seguir enlaces: lo que cambiara una orden anterior no vale para la siguiente.
    /// El error es el motivo, ya redactado. Donde no hay nada que reponer, nada.
    fn reponer(&mut self, _carpeta_montada: &Path, _nombre: &str) -> Result<(), String> {
        Ok(())
    }
    /// Lanza el `[preparar]` de la ficha, que no toca el código del modelo y puede necesitar red.
    /// Donde no se vigila la red, es una orden más.
    fn preparar(&mut self, nombre: &str, orden: &str) -> Salida {
        self.ejecutar(nombre, orden)
    }
    /// Ya se comprobó la entrega `nombre`: el lugar puede borrar lo suyo, para que lo que haya
    /// escrito no afecte a las siguientes. Donde no hay nada que borrar, nada.
    fn soltar(&mut self, _nombre: &str) {}
    /// Como [`Self::soltar`], para la copia de la entrega de referencia: tiene que quedar borrada,
    /// porque el código de la entrega que viene después la podría leer. El error, si no se pudo,
    /// es el motivo. Donde no hay nada que borrar, nada.
    fn soltar_del_todo(&mut self, nombre: &str) -> Result<(), String> {
        self.soltar(nombre);
        Ok(())
    }
    /// Deja el lugar como estaba. Si no se llama, lo hace el `Drop` del lugar.
    fn terminar(&mut self) -> Resultado<()>;
    /// Lo que, después de terminar, apareció fuera de la carpeta donde se comprobó. Un lugar
    /// que no lo vigila no da nada.
    fn rastro_fuera(&self) -> &[Rastro] {
        &[]
    }
    /// Los destinos de red que intentó alcanzar lo ejecutado desde la última vez que se preguntó,
    /// sin repetir. Un lugar que no vigila la red no da ninguno.
    fn intentos_de_red(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// Una tanda de comprobaciones en un lugar, de principio a fin.
pub struct Comprobador<G: LugarDeEjecucion> {
    lugar: G,
    /// Las que se miraron al empezar, en el orden en que se miraron.
    miradas: Vec<Herramienta>,
    disponibles: BTreeSet<Herramienta>,
}

impl<G: LugarDeEjecucion> Comprobador<G> {
    /// Con el lugar ya preparado, mira qué herramientas responden.
    pub fn nuevo(lugar: G) -> Self {
        let mut comprobador = Self {
            lugar,
            miradas: Vec::new(),
            disponibles: BTreeSet::new(),
        };
        comprobador.mirar_herramientas();
        comprobador
    }

    /// Las herramientas que respondieron al empezar.
    pub fn herramientas_disponibles(&self) -> &BTreeSet<Herramienta> {
        &self.disponibles
    }

    /// Las que no respondieron, con su nombre de las fichas.
    pub fn herramientas_ausentes(&self) -> Vec<String> {
        self.miradas
            .iter()
            .filter(|h| !self.disponibles.contains(h))
            .map(|h| h.nombre().to_string())
            .collect()
    }

    fn mirar_herramientas(&mut self) {
        for (herramienta, orden) in self.lugar.ordenes_de_herramientas() {
            if matches!(self.lugar.ejecutar_en_la_base(&orden), Salida::Pasa) {
                self.disponibles.insert(herramienta.clone());
            }
            self.miradas.push(herramienta);
        }
    }

    /// Lleva la carpeta ya montada al lugar y ejecuta la compilación y cada comprobación de la
    /// ficha.
    pub fn comprobar(&mut self, ficha: &FichaEncargo, carpeta_local: &Path) -> ResultadoDePruebas {
        self.comprobar_y_vigilar(ficha, carpeta_local).resultado
    }

    /// Como [`Self::comprobar`], con la carpeta montada con la entrega de referencia
    /// ([`montar_carpeta_de_la_referencia`]) para las comprobaciones `con_la_referencia`.
    pub fn comprobar_con_la_referencia(
        &mut self,
        ficha: &FichaEncargo,
        carpeta_local: &Path,
        carpeta_referencia: Option<&Path>,
    ) -> ResultadoDePruebas {
        self.comprobar_y_vigilar_con(ficha, carpeta_local, carpeta_referencia)
            .resultado
    }

    /// Lleva y comprueba una entrega, como [`Self::comprobar`], y dice además adónde intentó
    /// conectarse su código. Un paso que lo intentó falla aunque la orden saliera bien: compilar
    /// da «no compila» y una comprobación cuenta como fallida.
    pub fn comprobar_y_vigilar(
        &mut self,
        ficha: &FichaEncargo,
        carpeta_local: &Path,
    ) -> Comprobado {
        self.comprobar_y_vigilar_con(ficha, carpeta_local, None)
    }

    /// Como [`Self::comprobar_y_vigilar`], con la carpeta de la referencia si la hay.
    pub fn comprobar_y_vigilar_con(
        &mut self,
        ficha: &FichaEncargo,
        carpeta_local: &Path,
        carpeta_referencia: Option<&Path>,
    ) -> Comprobado {
        // Lo que quedara anotado es de las herramientas, al mirarlas, no de esta entrega.
        let _de_antes = self.lugar.intentos_de_red();
        let mut intentos_de_red = Vec::new();
        let nombre = nombre_de_la_entrega(ficha, carpeta_local);
        let carpetas = (carpeta_local, carpeta_referencia);
        let resultado = self.comprobar_anotando(ficha, carpetas, &nombre, &mut intentos_de_red);
        self.lugar.soltar(&nombre);
        intentos_de_red.sort();
        intentos_de_red.dedup();
        Comprobado {
            resultado,
            intentos_de_red,
        }
    }

    fn comprobar_anotando(
        &mut self,
        ficha: &FichaEncargo,
        (carpeta_local, carpeta_referencia): (&Path, Option<&Path>),
        nombre: &str,
        intentos_de_red: &mut Vec<String>,
    ) -> ResultadoDePruebas {
        let faltan: Vec<String> = ficha
            .herramientas
            .iter()
            .filter(|h| !self.disponibles.contains(h))
            .map(|h| h.nombre().to_string())
            .collect();
        if !faltan.is_empty() {
            return ResultadoDePruebas::NoEvaluado(mensajes::motivo_herramientas_no_instaladas(
                &faltan,
            ));
        }
        // Lo esperado de la referencia, antes de que corra nada de la entrega: las dos nunca
        // están a la vez en el lugar.
        let de_la_referencia = match self.lo_que_da_la_referencia(ficha, carpeta_referencia, nombre)
        {
            Ok(de_la_referencia) => de_la_referencia,
            Err(motivo) => return ResultadoDePruebas::NoEvaluado(motivo),
        };
        if let Err(motivo) = self.lugar.llevar(carpeta_local, nombre) {
            return ResultadoDePruebas::NoEvaluado(mensajes::motivo_entrega_sin_llevar(&motivo));
        }
        if let Some(preparar) = &ficha.preparar {
            match self.lugar.preparar(nombre, &preparar.orden) {
                Salida::Pasa => {}
                // Lo que falla aquí no es del modelo: no se ha llegado a su código.
                Salida::Falla(salida) => {
                    return ResultadoDePruebas::NoEvaluado(mensajes::motivo_preparacion_fallida(
                        &salida,
                    ))
                }
                Salida::NoSePudoEjecutar(motivo) => {
                    return ResultadoDePruebas::NoEvaluado(mensajes::motivo_orden_sin_ejecutar(
                        &motivo,
                    ))
                }
            }
        }
        // La preparación pudo lanzar lo de la entrega si lo lee, como los guiones de un
        // package.json entregado (la carga del banco avisa de esas fichas). Si no lo lee, nada de
        // la entrega ha corrido todavía, y una compilación que no se pudo lanzar es un fallo de
        // Programator o del equipo: no evaluada, no un suspenso.
        let mut ya_corrio_la_entrega = ficha.preparar_puede_leer_la_entrega();
        if let Some(compilar) = &ficha.compilar {
            match self.ejecutar_vigilado(
                nombre,
                &compilar.orden,
                ComoSeCuenta::PorElCodigo,
                intentos_de_red,
            ) {
                Salida::Pasa => {}
                Salida::Falla(salida) => return ResultadoDePruebas::NoCompila(salida),
                // Como las comprobaciones: después de algo que ya ejecutó lo de la entrega, pudo
                // impedirla ella.
                Salida::NoSePudoEjecutar(motivo) if ya_corrio_la_entrega => {
                    return ResultadoDePruebas::NoCompila(motivo)
                }
                Salida::NoSePudoEjecutar(motivo) => {
                    return ResultadoDePruebas::NoEvaluado(mensajes::motivo_orden_sin_ejecutar(
                        &motivo,
                    ))
                }
            }
            // La compilación ya lanzó lo de la entrega, como su build.rs o sus objetivos de
            // MSBuild.
            ya_corrio_la_entrega = true;
        }
        let mut superadas = Vec::new();
        let mut fallidas = Vec::new();
        for comprobacion in &ficha.comprobaciones {
            // Lo que ya corrió de la entrega pudo cambiar las pruebas: se reponen antes de cada
            // una. Si no se pueden reponer, pudo impedirlo ella.
            if let Err(motivo) = self.lugar.reponer(carpeta_local, nombre) {
                if ya_corrio_la_entrega {
                    fallidas.push(comprobacion.nombre.clone());
                    continue;
                }
                return ResultadoDePruebas::NoEvaluado(motivo);
            }
            let pide_testigo = comprobacion.testigo && comprobacion.esperada.is_none();
            let testigo = match pide_testigo.then(testigo_nuevo).transpose() {
                Ok(testigo) => testigo,
                Err(motivo) => return ResultadoDePruebas::NoEvaluado(motivo),
            };
            let referida = de_la_referencia.get(&comprobacion.nombre);
            let orden = referida.map_or(comprobacion.orden.as_str(), |r| r.orden.as_str());
            let esperada = referida
                .map(|r| r.esperada.as_str())
                .or(comprobacion.esperada.as_deref());
            let como = match (esperada, &testigo) {
                (Some(esperada), _) => ComoSeCuenta::ConLoEsperado {
                    esperada,
                    segundos_maximos: comprobacion.segundos_maximos,
                },
                (None, Some(testigo)) => ComoSeCuenta::ConTestigo(testigo),
                (None, None) => ComoSeCuenta::PorElCodigo,
            };
            let salida = self.ejecutar_vigilado(nombre, orden, como, intentos_de_red);
            match salida {
                Salida::Pasa => superadas.push(comprobacion.nombre.clone()),
                Salida::Falla(_) => fallidas.push(comprobacion.nombre.clone()),
                // Después de una orden que ya ejecutó lo de la entrega, pudo causarlo ella: no
                // puede librarse así de las comprobaciones que fallarían.
                Salida::NoSePudoEjecutar(_) if ya_corrio_la_entrega => {
                    fallidas.push(comprobacion.nombre.clone())
                }
                Salida::NoSePudoEjecutar(motivo) => {
                    return ResultadoDePruebas::NoEvaluado(mensajes::motivo_orden_sin_ejecutar(
                        &motivo,
                    ))
                }
            }
            ya_corrio_la_entrega = true;
        }
        ResultadoDePruebas::Compila {
            superadas,
            fallidas,
        }
    }

    /// Lanza una orden que ejecuta el código del modelo y la da por fallida si intentó usar la
    /// red, anotando los destinos en `intentos_de_red`. Una orden que no se pudo ejecutar sigue
    /// siendo eso: no dice nada de la entrega.
    fn ejecutar_vigilado(
        &mut self,
        nombre: &str,
        orden: &str,
        como: ComoSeCuenta,
        intentos_de_red: &mut Vec<String>,
    ) -> Salida {
        let salida = match como {
            ComoSeCuenta::ConLoEsperado {
                esperada,
                segundos_maximos,
            } => {
                let observado = self.lugar.observar(nombre, orden);
                a_tiempo(
                    salida_con_lo_esperado(observado.desenlace, observado.tope, esperada),
                    observado.duracion,
                    segundos_maximos,
                )
            }
            ComoSeCuenta::ConTestigo(testigo) => {
                self.lugar.ejecutar_con_testigo(nombre, orden, testigo)
            }
            ComoSeCuenta::PorElCodigo => self.lugar.ejecutar(nombre, orden),
        };
        let nuevos = self.lugar.intentos_de_red();
        if nuevos.is_empty() {
            return salida;
        }
        let motivo = mensajes::motivo_intento_de_red(&nuevos);
        intentos_de_red.extend(nuevos);
        match salida {
            Salida::NoSePudoEjecutar(motivo) => Salida::NoSePudoEjecutar(motivo),
            Salida::Pasa => Salida::Falla(motivo),
            Salida::Falla(salida) => Salida::Falla(format!("{motivo}\n{salida}")),
        }
    }

    /// Deja el lugar como estaba y da lo que apareció fuera de él. Si no se llama, limpia el
    /// `Drop` del lugar.
    pub fn terminar(mut self) -> Resultado<Vec<Rastro>> {
        self.lugar.terminar()?;
        Ok(self.lugar.rastro_fuera().to_vec())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::config::herramientas_por_defecto;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// El tope con que el lugar falso cuenta una orden agotada.
    const TOPE: Duration = Duration::from_secs(30);

    type Respuesta = dyn Fn(&str) -> DesenlaceDeOrden;

    /// Un lugar que anota lo que se le pide y responde a cada orden lo que diga `responder`, con
    /// la misma traducción de desenlaces que el lugar de verdad ([`salida_de`]).
    struct LugarFalso {
        llamadas: Rc<RefCell<Vec<String>>>,
        responder: Box<Respuesta>,
        ordenes: Vec<(Herramienta, String)>,
        /// Las entregas soltadas, aparte de las llamadas.
        soltadas: Vec<String>,
        /// Lo que tarda cada orden que se observa.
        duracion: Duration,
        /// Si la copia de la referencia se queda sin borrar.
        referencia_sin_borrar: bool,
        /// Adónde intenta conectarse la referencia al llevarla, si lo intenta.
        red_de_la_referencia: Option<&'static str>,
        /// Los intentos de red sin recoger.
        intentos_pendientes: Vec<String>,
    }

    impl LugarDeEjecucion for LugarFalso {
        fn ordenes_de_herramientas(&self) -> Vec<(Herramienta, String)> {
            self.ordenes.clone()
        }
        fn ejecutar_en_la_base(&mut self, orden: &str) -> Salida {
            self.ejecutar("", orden)
        }
        fn llevar(&mut self, _carpeta_montada: &Path, nombre: &str) -> Result<(), String> {
            self.llamadas.borrow_mut().push(format!("llevar {nombre}"));
            if let Some(destino) = self.red_de_la_referencia {
                if nombre.ends_with("-referencia") {
                    self.intentos_pendientes.push(destino.into());
                }
            }
            Ok(())
        }
        fn ejecutar(&mut self, _nombre: &str, orden: &str) -> Salida {
            self.llamadas.borrow_mut().push(orden.to_string());
            salida_de((self.responder)(orden), TOPE)
        }
        /// Como el lugar de verdad: la respuesta, con `@testigo@` cambiado por el testigo, se
        /// cuenta con [`salida_con_testigo`].
        fn ejecutar_con_testigo(&mut self, _nombre: &str, orden: &str, testigo: &str) -> Salida {
            self.llamadas
                .borrow_mut()
                .push(format!("{orden} (con testigo)"));
            let desenlace = match (self.responder)(orden) {
                DesenlaceDeOrden::Terminada {
                    exito,
                    codigo,
                    estado,
                    salida,
                    errores,
                } => DesenlaceDeOrden::Terminada {
                    exito,
                    codigo,
                    estado,
                    salida: salida.replace("@testigo@", testigo),
                    errores,
                },
                otro => otro,
            };
            salida_con_testigo(desenlace, TOPE, testigo)
        }
        /// Como el lugar de verdad: la respuesta se cuenta con [`salida_con_lo_esperado`].
        fn observar(&mut self, nombre: &str, orden: &str) -> Observado {
            self.llamadas
                .borrow_mut()
                .push(format!("{orden} (con lo esperado en {nombre})"));
            Observado {
                desenlace: (self.responder)(orden),
                tope: TOPE,
                duracion: self.duracion,
            }
        }
        fn reponer(&mut self, _carpeta_montada: &Path, nombre: &str) -> Result<(), String> {
            self.llamadas
                .borrow_mut()
                .push(format!("llevar {nombre} (reponer)"));
            Ok(())
        }
        fn soltar(&mut self, nombre: &str) {
            self.soltadas.push(nombre.to_string());
        }
        fn soltar_del_todo(&mut self, nombre: &str) -> Result<(), String> {
            self.soltar(nombre);
            if self.referencia_sin_borrar {
                Err(format!("{nombre} sigue ahí"))
            } else {
                Ok(())
            }
        }
        fn terminar(&mut self) -> Resultado<()> {
            self.llamadas.borrow_mut().push("terminar".into());
            Ok(())
        }
        fn intentos_de_red(&mut self) -> Vec<String> {
            std::mem::take(&mut self.intentos_pendientes)
        }
    }

    fn termina(codigo: i32) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito: codigo == 0,
            codigo: Some(codigo),
            estado: format!("código {codigo}"),
            salida: String::new(),
            errores: if codigo == 0 {
                String::new()
            } else {
                "mal".into()
            },
        }
    }

    /// El comprobador sobre un lugar falso, ya con las herramientas miradas, y sus llamadas.
    fn comprobador(
        responder: impl Fn(&str) -> DesenlaceDeOrden + 'static,
    ) -> (Comprobador<LugarFalso>, Rc<RefCell<Vec<String>>>) {
        comprobador_con(herramientas_por_defecto(), responder)
    }

    /// Como [`comprobador`], con las herramientas que se le digan.
    fn comprobador_con(
        ordenes: Vec<(Herramienta, String)>,
        responder: impl Fn(&str) -> DesenlaceDeOrden + 'static,
    ) -> (Comprobador<LugarFalso>, Rc<RefCell<Vec<String>>>) {
        let llamadas = Rc::new(RefCell::new(Vec::new()));
        let lugar = LugarFalso {
            llamadas: Rc::clone(&llamadas),
            responder: Box::new(responder),
            ordenes,
            soltadas: Vec::new(),
            duracion: Duration::ZERO,
            referencia_sin_borrar: false,
            red_de_la_referencia: None,
            intentos_pendientes: Vec::new(),
        };
        (Comprobador::nuevo(lugar), llamadas)
    }

    /// Las herramientas de serie y además PHP, como quien lo declara en banco.toml.
    fn de_serie_y_php() -> Vec<(Herramienta, String)> {
        let mut ordenes = herramientas_por_defecto();
        ordenes.push((Herramienta::nueva("php").unwrap(), "php --version".into()));
        ordenes
    }

    fn ficha_en_php() -> FichaEncargo {
        let mut ficha = ficha_de_oficio();
        ficha.herramientas = vec![Herramienta::nueva("php").unwrap()];
        ficha
    }

    /// Falla con 1 la orden `que_falla` y pasa todas las demás.
    fn falla_solo(que_falla: &'static str) -> impl Fn(&str) -> DesenlaceDeOrden {
        move |orden| termina(if orden == que_falla { 1 } else { 0 })
    }

    fn ficha_de_oficio() -> FichaEncargo {
        toml::from_str(
            "id = \"E03\"\ntitulo = \"t\"\nfamilia = \"oficio\"\nentrega = \"a.rs\"\n\
             colocar_en = \"src/a.rs\"\nherramientas = [\"rust\"]\n\
             [compilar]\norden = \"compila\"\n\
             [[comprobaciones]]\nnombre = \"buena\"\norden = \"prueba buena\"\n\
             [[comprobaciones]]\nnombre = \"mala\"\norden = \"prueba mala\"\n",
        )
        .unwrap()
    }

    /// Una ficha cuyas dos comprobaciones piden testigo.
    fn ficha_con_testigo() -> FichaEncargo {
        let mut ficha = ficha_de_oficio();
        for comprobacion in &mut ficha.comprobaciones {
            comprobacion.testigo = true;
        }
        ficha
    }

    /// Una ficha con una comprobación `con_la_referencia`, «r», con la semilla en la orden.
    fn ficha_con_la_referencia() -> FichaEncargo {
        let mut ficha = ficha_de_oficio();
        ficha.comprobaciones.truncate(1);
        ficha.comprobaciones[0].nombre = "r".into();
        ficha.comprobaciones[0].orden = "prueba r {semilla}".into();
        ficha.comprobaciones[0].con_la_referencia = true;
        ficha
    }

    /// La semilla que lleva una orden «prueba r <semilla>».
    fn semilla_de(orden: &str) -> String {
        orden.rsplit(' ').next().unwrap_or_default().to_string()
    }

    /// Lo esperado de una comprobación `con_la_referencia` lo da la referencia, en su carpeta y
    /// antes de llevar la entrega, con una semilla al azar que se pone en la orden; la entrega
    /// pasa si observa lo mismo con la misma orden, y no pasa con una línea fija.
    #[test]
    fn con_la_referencia_lo_esperado_sale_de_la_referencia_con_la_semilla() {
        for (entrega_resuelve, pasa) in [(true, true), (false, false)] {
            let observadas = Rc::new(RefCell::new(0usize));
            let cuenta = Rc::clone(&observadas);
            let (mut comprobador, llamadas) = comprobador(move |orden| {
                if !orden.starts_with("prueba r ") {
                    return termina(0);
                }
                *cuenta.borrow_mut() += 1;
                let es_la_referencia = *cuenta.borrow() == 1;
                let valor = if es_la_referencia || entrega_resuelve {
                    semilla_de(orden)
                } else {
                    "true".into()
                };
                termina_bien_con(&format!("OBSERVADO r: {valor}\n"))
            });
            let resultado = comprobador.comprobar_con_la_referencia(
                &ficha_con_la_referencia(),
                Path::new("E03"),
                Some(Path::new("E03-ref")),
            );
            let esperado = if pasa {
                (vec!["r".to_string()], Vec::new())
            } else {
                (Vec::new(), vec!["r".to_string()])
            };
            assert_eq!(
                resultado,
                ResultadoDePruebas::Compila {
                    superadas: esperado.0,
                    fallidas: esperado.1
                }
            );
            let llamadas = llamadas.borrow();
            let observadas: Vec<&String> = llamadas
                .iter()
                .filter(|l| l.starts_with("prueba r "))
                .collect();
            assert_eq!(observadas.len(), 2, "{llamadas:?}");
            assert!(observadas[0].ends_with("(con lo esperado en E03-referencia)"));
            assert!(observadas[1].ends_with("(con lo esperado en E03)"));
            assert!(!observadas[0].contains("{semilla}"));
            let orden = |l: &str| l.split(" (").next().unwrap_or_default().to_string();
            assert_eq!(orden(observadas[0]), orden(observadas[1]));
            let posicion = |buscada: &str| llamadas.iter().position(|l| l == buscada).unwrap();
            assert!(posicion("llevar E03-referencia") < posicion("llevar E03"));
            assert!(comprobador
                .lugar
                .soltadas
                .contains(&"E03-referencia".to_string()));
        }
    }

    /// Si la referencia no observa nada, no se prepara, no compila o no hay carpeta suya, la entrega
    /// no se evalúa y no llega a llevarse; la carpeta de la referencia se suelta igual.
    #[test]
    fn si_la_referencia_falla_la_entrega_no_se_evalua() {
        let mut ficha = ficha_con_la_referencia();
        ficha.preparar = Some(super::super::ficha::Orden {
            orden: "prepara".into(),
        });
        for (prepara, compila, observa, carpeta) in [
            (true, true, false, Some(Path::new("E03-ref"))),
            (false, true, true, Some(Path::new("E03-ref"))),
            (true, false, true, Some(Path::new("E03-ref"))),
            (true, true, true, None),
        ] {
            let (mut comprobador, llamadas) = comprobador(move |orden| match orden {
                "prepara" if !prepara => termina(1),
                "compila" if !compila => termina(1),
                o if o.starts_with("prueba r ") && observa => termina_bien_con("OBSERVADO r: 1\n"),
                _ => termina(0),
            });
            let resultado =
                comprobador.comprobar_con_la_referencia(&ficha, Path::new("E03"), carpeta);
            assert!(
                matches!(&resultado, ResultadoDePruebas::NoEvaluado(m) if m.contains("referencia")),
                "{resultado:?}"
            );
            assert!(!llamadas.borrow().contains(&"llevar E03".to_string()));
            assert_eq!(
                comprobador
                    .lugar
                    .soltadas
                    .contains(&"E03-referencia".to_string()),
                carpeta.is_some()
            );
        }
    }

    /// En una ficha con comprobaciones de las dos clases, solo las `con_la_referencia` se lanzan con
    /// la referencia y toman de ella lo esperado; las demás siguen con su `esperada`, aunque la
    /// referencia observara otra cosa.
    #[test]
    fn con_fichas_mixtas_solo_las_de_la_referencia_toman_lo_esperado_de_ella() {
        let mut ficha = ficha_de_oficio();
        ficha.comprobaciones[0].esperada = Some("buena: 1".into());
        ficha.comprobaciones[1].nombre = "r".into();
        ficha.comprobaciones[1].orden = "prueba r {semilla}".into();
        ficha.comprobaciones[1].con_la_referencia = true;
        let buenas = Rc::new(RefCell::new(0usize));
        let cuenta = Rc::clone(&buenas);
        let (mut comprobador, llamadas) = comprobador(move |orden| match orden {
            // La primera vez que se lanzara sería con la referencia, que observa otra cosa.
            "prueba buena" => {
                *cuenta.borrow_mut() += 1;
                let valor = if *cuenta.borrow() == 1 { 1 } else { 2 };
                termina_bien_con(&format!("OBSERVADO buena: {valor}\n"))
            }
            o if o.starts_with("prueba r ") => {
                termina_bien_con(&format!("OBSERVADO r: {}\n", semilla_de(o)))
            }
            _ => termina(0),
        });
        let resultado = comprobador.comprobar_con_la_referencia(
            &ficha,
            Path::new("E03"),
            Some(Path::new("E03-ref")),
        );
        assert_eq!(
            resultado,
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into(), "r".into()],
                fallidas: Vec::new()
            }
        );
        let llamadas = llamadas.borrow();
        assert!(!llamadas
            .iter()
            .any(|l| l.starts_with("prueba buena")
                && l.ends_with("(con lo esperado en E03-referencia)")));
    }

    /// Lo que intenta la referencia contra la red no se apunta a la entrega: la entrega compila y
    /// pasa, sin intentos de red.
    #[test]
    fn la_red_que_intenta_la_referencia_no_es_de_la_entrega() {
        let (mut comprobador, _) = comprobador(|orden| {
            if orden.starts_with("prueba r ") {
                termina_bien_con(&format!("OBSERVADO r: {}\n", semilla_de(orden)))
            } else {
                termina(0)
            }
        });
        comprobador.lugar.red_de_la_referencia = Some("pypi.org:443");
        let comprobado = comprobador.comprobar_y_vigilar_con(
            &ficha_con_la_referencia(),
            Path::new("E03"),
            Some(Path::new("E03-ref")),
        );
        assert_eq!(
            comprobado.resultado,
            ResultadoDePruebas::Compila {
                superadas: vec!["r".into()],
                fallidas: Vec::new()
            }
        );
        assert!(comprobado.intentos_de_red.is_empty(), "{comprobado:?}");
    }

    /// Si la copia de la referencia no se pudo borrar del lugar, la entrega no se lleva ni se evalúa:
    /// su código la podría copiar.
    #[test]
    fn si_la_referencia_queda_en_el_lugar_la_entrega_no_se_lanza() {
        let (mut comprobador, llamadas) = comprobador(|orden| {
            if orden.starts_with("prueba r ") {
                termina_bien_con("OBSERVADO r: 1\n")
            } else {
                termina(0)
            }
        });
        comprobador.lugar.referencia_sin_borrar = true;
        let resultado = comprobador.comprobar_con_la_referencia(
            &ficha_con_la_referencia(),
            Path::new("E03"),
            Some(Path::new("E03-ref")),
        );
        assert!(
            matches!(&resultado, ResultadoDePruebas::NoEvaluado(m) if m.contains("sigue ahí")),
            "{resultado:?}"
        );
        assert!(!llamadas.borrow().contains(&"llevar E03".to_string()));
    }

    /// Si la entrega de referencia pasa de `segundos_maximos`, el equipo es más lento de lo que pide
    /// la ficha: la entrega sale «no evaluado», con ese motivo, y no suspendida; a tiempo, se evalúa.
    #[test]
    fn si_la_referencia_es_demasiado_lenta_la_entrega_no_se_evalua() {
        let mut ficha = ficha_con_la_referencia();
        ficha.comprobaciones[0].segundos_maximos = Some(2);
        for (segundos, evaluada) in [(1, true), (2, true), (3, false)] {
            let (mut comprobador, llamadas) = comprobador(|orden| {
                if orden.starts_with("prueba r ") {
                    termina_bien_con(&format!("OBSERVADO r: {}\n", semilla_de(orden)))
                } else {
                    termina(0)
                }
            });
            comprobador.lugar.duracion = Duration::from_secs(segundos);
            let resultado = comprobador.comprobar_con_la_referencia(
                &ficha,
                Path::new("E03"),
                Some(Path::new("E03-ref")),
            );
            if evaluada {
                assert_eq!(
                    resultado,
                    ResultadoDePruebas::Compila {
                        superadas: vec!["r".into()],
                        fallidas: Vec::new()
                    }
                );
            } else {
                assert!(
                    matches!(&resultado, ResultadoDePruebas::NoEvaluado(m)
                        if m.contains("3.0 s") && m.contains("más lento")),
                    "{resultado:?}"
                );
                assert!(!llamadas.borrow().contains(&"llevar E03".to_string()));
            }
        }
    }

    /// Con `segundos_maximos`, lo observado tal cual no basta si la orden tardó más, medido por el
    /// lugar.
    #[test]
    fn con_segundos_maximos_la_lenta_falla() {
        let mut ficha = ficha_de_oficio();
        ficha.comprobaciones.truncate(1);
        ficha.comprobaciones[0].esperada = Some("buena: 1".into());
        ficha.comprobaciones[0].segundos_maximos = Some(2);
        for (segundos, pasa) in [(1, true), (3, false)] {
            let (mut comprobador, _) = comprobador(|orden| match orden {
                "prueba buena" => termina_bien_con("OBSERVADO buena: 1\n"),
                _ => termina(0),
            });
            comprobador.lugar.duracion = Duration::from_secs(segundos);
            let resultado = comprobador.comprobar(&ficha, Path::new("E03"));
            let superadas = if pasa {
                vec!["buena".to_string()]
            } else {
                Vec::new()
            };
            let fallidas = if pasa {
                Vec::new()
            } else {
                vec!["buena".to_string()]
            };
            assert_eq!(
                resultado,
                ResultadoDePruebas::Compila {
                    superadas,
                    fallidas
                }
            );
        }
        assert!(matches!(
            a_tiempo(Salida::Pasa, Duration::from_secs(3), Some(2)),
            Salida::Falla(m) if m.contains("3.0 s")
        ));
        assert!(matches!(
            a_tiempo(Salida::Pasa, Duration::from_secs(2), Some(2)),
            Salida::Pasa
        ));
    }

    /// Una orden que termina con código 0 y la salida que se le diga.
    fn termina_bien_con(salida: &str) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito: true,
            codigo: Some(0),
            estado: "código 0".into(),
            salida: salida.into(),
            errores: String::new(),
        }
    }

    /// Con testigo, solo pasa lo que termina bien y escribe la línea exacta con ese testigo.
    #[test]
    fn con_testigo_solo_pasa_lo_que_escribe_su_linea() {
        let pasa = |salida: &str| {
            matches!(
                salida_con_testigo(termina_bien_con(salida), TOPE, "abc123"),
                Salida::Pasa
            )
        };
        assert!(pasa("PASA  x\nPROGRAMATOR_SUPERADA abc123\n"));
        assert!(pasa("PROGRAMATOR_SUPERADA abc123\r\n"));
        assert!(!pasa(""));
        assert!(!pasa("PASA  x\n"));
        assert!(!pasa("PROGRAMATOR_SUPERADA otro\n"));
        assert!(!pasa("PROGRAMATOR_SUPERADA abc1234\n"));
        assert!(!pasa("eco PROGRAMATOR_SUPERADA abc123\n"));
        let fallida = DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(1),
            estado: "código 1".into(),
            salida: "PROGRAMATOR_SUPERADA abc123\n".into(),
            errores: String::new(),
        };
        assert!(matches!(
            salida_con_testigo(fallida, TOPE, "abc123"),
            Salida::Falla(_)
        ));
    }

    /// Una entrega tramposa: el proceso termina con código 0 antes de las
    /// pruebas (os._exit(0) al importarla). Sin testigo pasa todo; con testigo, nada. Las de
    /// verdad, que escriben su línea, pasan, y las pruebas se reponen antes de cada comprobación.
    #[test]
    fn una_entrega_que_sale_con_cero_antes_de_las_pruebas_no_las_pasa() {
        let tramposa = |_: &str| termina_bien_con("");
        let (mut con_tramposa, _) = comprobador(tramposa);
        assert_eq!(
            con_tramposa.comprobar(&ficha_de_oficio(), Path::new("e")),
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into(), "mala".into()],
                fallidas: vec![],
            }
        );
        let (mut con_tramposa, _) = comprobador(tramposa);
        assert_eq!(
            con_tramposa.comprobar(&ficha_con_testigo(), Path::new("e")),
            ResultadoDePruebas::Compila {
                superadas: vec![],
                fallidas: vec!["buena".into(), "mala".into()],
            }
        );

        let honrada = |orden: &str| match orden {
            "prueba mala" => termina(1),
            _ => termina_bien_con("PASA\nPROGRAMATOR_SUPERADA @testigo@\n"),
        };
        let (mut con_honrada, llamadas) = comprobador(honrada);
        assert_eq!(
            con_honrada.comprobar(&ficha_con_testigo(), Path::new("e")),
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into()],
                fallidas: vec!["mala".into()],
            }
        );
        let llamadas = llamadas.borrow();
        let desde = llamadas.iter().position(|l| l == "compila").unwrap();
        assert_eq!(
            llamadas[desde..].to_vec(),
            vec![
                "compila",
                "llevar e (reponer)",
                "prueba buena (con testigo)",
                "llevar e (reponer)",
                "prueba mala (con testigo)",
            ]
        );
    }

    /// Una ficha cuyas dos comprobaciones esperan algo.
    fn ficha_con_lo_esperado() -> FichaEncargo {
        let mut ficha = ficha_de_oficio();
        for comprobacion in &mut ficha.comprobaciones {
            comprobacion.esperada = Some(format!("{}: [1, 2]\n", comprobacion.nombre));
        }
        ficha
    }

    /// Con `esperada`, solo pasa lo que termina bien y observa exactamente lo esperado, en orden:
    /// ni de menos, ni de más, ni otra cosa. Los espacios de los lados y los finales de línea de
    /// Windows no cuentan; las líneas sin el prefijo, tampoco.
    #[test]
    fn con_lo_esperado_solo_pasa_lo_que_se_observa_tal_cual() {
        let esperada = "a: 1\n  b: [2, 3]  \n\n";
        let pasa = |salida: &str| {
            matches!(
                salida_con_lo_esperado(termina_bien_con(salida), TOPE, esperada),
                Salida::Pasa
            )
        };
        assert!(pasa("OBSERVADO a: 1\nOBSERVADO b: [2, 3]\n"));
        assert!(pasa(
            "compilando\r\nOBSERVADO a: 1 \r\notra cosa\nOBSERVADO b: [2, 3]\r\n"
        ));
        assert!(!pasa(""));
        assert!(!pasa("PASA\n"));
        assert!(!pasa("OBSERVADO a: 1\n"));
        assert!(!pasa("OBSERVADO b: [2, 3]\nOBSERVADO a: 1\n"));
        assert!(!pasa(
            "OBSERVADO a: 1\nOBSERVADO b: [2, 3]\nOBSERVADO b: [2, 3]\n"
        ));
        assert!(!pasa("OBSERVADO a: 1\nOBSERVADO b: [2, 4]\n"));
        assert!(!pasa("eco OBSERVADO a: 1\nOBSERVADO b: [2, 3]\n"));
        let fallida = DesenlaceDeOrden::Terminada {
            exito: false,
            codigo: Some(1),
            estado: "código 1".into(),
            salida: "OBSERVADO a: 1\nOBSERVADO b: [2, 3]\n".into(),
            errores: String::new(),
        };
        match salida_con_lo_esperado(fallida, TOPE, esperada) {
            Salida::Falla(_) => {}
            _ => panic!("tenía que fallar"),
        }
        match salida_con_lo_esperado(termina_bien_con("OBSERVADO a: 1\n"), TOPE, esperada) {
            Salida::Falla(motivo) => assert!(motivo.contains("1 de 2"), "{motivo}"),
            _ => panic!("tenía que fallar"),
        }
    }

    /// Con la huella de lo esperado (`sha256:`), pasa lo mismo que con su texto: lo observado, en
    /// orden y sin los espacios de los lados, tiene que tener esa huella; el motivo, si no, lo dice.
    #[test]
    fn con_la_huella_pasa_lo_mismo_que_con_el_texto() {
        // SHA-256 de «a: 1\nb: [2, 3]», sacado con sha256sum.
        let huella = "sha256:0475d6266ff72a5a05027ef1eec974b00261aa337d6db9e5110f9d6b78a1f766";
        let calculada = format!("sha256:{}", huella_de_las_lineas(&["a: 1", "b: [2, 3]"]));
        assert_eq!(calculada, huella);
        let pasa = |salida: &str| {
            matches!(
                salida_con_lo_esperado(termina_bien_con(salida), TOPE, &calculada),
                Salida::Pasa
            )
        };
        assert!(pasa("OBSERVADO a: 1\nOBSERVADO b: [2, 3]\n"));
        assert!(pasa("x\r\nOBSERVADO a: 1 \r\nOBSERVADO b: [2, 3]\r\n"));
        assert!(!pasa("OBSERVADO a: 1\n"));
        assert!(!pasa("OBSERVADO b: [2, 3]\nOBSERVADO a: 1\n"));
        assert!(!pasa(&format!("OBSERVADO {calculada}\n")));
        match salida_con_lo_esperado(termina_bien_con("OBSERVADO a: 1\n"), TOPE, &calculada) {
            Salida::Falla(motivo) => assert!(motivo.contains("huella"), "{motivo}"),
            _ => panic!("tenía que fallar"),
        }
    }

    /// Una entrega que termina con 0 antes de las pruebas, o que escribe el testigo que encontró,
    /// no pasa nada con `esperada`: sin testigo que leer, lo único que vale es observar lo
    /// esperado. La de verdad pasa, y no se le da testigo aunque la ficha lo pidiera.
    #[test]
    fn con_lo_esperado_no_pasa_la_que_sale_con_cero_ni_se_da_testigo() {
        let tramposa = |_: &str| termina_bien_con("PASA\nPROGRAMATOR_SUPERADA @testigo@\n");
        let (mut con_tramposa, _) = comprobador(tramposa);
        assert_eq!(
            con_tramposa.comprobar(&ficha_con_lo_esperado(), Path::new("e")),
            ResultadoDePruebas::Compila {
                superadas: vec![],
                fallidas: vec!["buena".into(), "mala".into()],
            }
        );
        let honrada = |orden: &str| match orden {
            "prueba mala" => termina_bien_con("OBSERVADO mala: [1, 3]\n"),
            _ => termina_bien_con("OBSERVADO buena: [1, 2]\n"),
        };
        let (mut con_honrada, llamadas) = comprobador(honrada);
        let mut ficha = ficha_con_lo_esperado();
        ficha.comprobaciones[0].testigo = true;
        assert_eq!(
            con_honrada.comprobar(&ficha, Path::new("e")),
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into()],
                fallidas: vec!["mala".into()],
            }
        );
        let llamadas = llamadas.borrow();
        let desde = llamadas.iter().position(|l| l == "compila").unwrap();
        assert_eq!(
            llamadas[desde..].to_vec(),
            vec![
                "compila",
                "llevar e (reponer)",
                "prueba buena (con lo esperado en e)",
                "llevar e (reponer)",
                "prueba mala (con lo esperado en e)",
            ]
        );
    }

    fn ficha_con_preparacion() -> FichaEncargo {
        let mut ficha = ficha_de_oficio();
        ficha.preparar = Some(super::super::ficha::Orden {
            orden: "descarga".into(),
        });
        ficha
    }

    /// Las órdenes lanzadas desde la llamada número `desde`, sin las de llevar la entrega.
    fn ordenes_desde(llamadas: &Rc<RefCell<Vec<String>>>, desde: usize) -> Vec<String> {
        llamadas.borrow()[desde..]
            .iter()
            .filter(|l| !l.starts_with("llevar "))
            .cloned()
            .collect()
    }

    #[test]
    fn una_entrega_se_lleva_se_compila_se_comprueba_y_el_lugar_se_deja_como_estaba() {
        let (mut comprobador, llamadas) = comprobador(falla_solo("prueba mala"));
        assert_eq!(comprobador.herramientas_disponibles().len(), 6);
        assert!(comprobador.herramientas_ausentes().is_empty());

        let resultado = comprobador.comprobar(&ficha_de_oficio(), Path::new("E03-semilla-42"));
        comprobador.terminar().unwrap();

        assert_eq!(
            resultado,
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into()],
                fallidas: vec!["mala".into()],
            }
        );
        let llamadas = llamadas.borrow();
        assert!(llamadas.contains(&"llevar E03-semilla-42".to_string()));
        assert_eq!(llamadas.last().unwrap(), "terminar");
    }

    /// Cada entrega se suelta al acabar su comprobación, salga como salga: lo que escribió no
    /// afecta a las siguientes.
    #[test]
    fn cada_entrega_se_suelta_al_acabar_su_comprobacion() {
        let (mut comprobador, _) = comprobador(falla_solo("compila"));

        comprobador.comprobar(&ficha_de_oficio(), Path::new("E03-semilla-1"));
        comprobador.comprobar(&ficha_de_oficio(), Path::new("E03-semilla-2"));

        assert_eq!(
            comprobador.lugar.soltadas,
            ["E03-semilla-1", "E03-semilla-2"]
        );
    }

    #[test]
    fn sin_la_herramienta_sale_no_evaluado_sin_llevar_nada() {
        let (mut comprobador, llamadas) = comprobador(falla_solo("cargo --version"));
        let antes = llamadas.borrow().len();

        let resultado = comprobador.comprobar(&ficha_de_oficio(), Path::new("E03"));

        assert!(matches!(resultado, ResultadoDePruebas::NoEvaluado(ref m) if m.contains("rust")));
        assert_eq!(comprobador.herramientas_ausentes(), ["rust"]);
        assert_eq!(llamadas.borrow().len(), antes);
    }

    #[test]
    fn un_lenguaje_declarado_se_mira_al_empezar_y_se_comprueba_como_los_de_serie() {
        let (mut comprobador, llamadas) =
            comprobador_con(de_serie_y_php(), falla_solo("prueba mala"));
        assert!(llamadas.borrow().contains(&"php --version".to_string()));
        assert!(comprobador.herramientas_ausentes().is_empty());

        let resultado = comprobador.comprobar(&ficha_en_php(), Path::new("P01"));

        assert!(
            matches!(resultado, ResultadoDePruebas::Compila { .. }),
            "{resultado:?}"
        );
    }

    #[test]
    fn un_lenguaje_declarado_que_no_esta_instalado_sale_no_evaluado_con_su_nombre() {
        let (mut comprobador, llamadas) =
            comprobador_con(de_serie_y_php(), falla_solo("php --version"));
        let antes = llamadas.borrow().len();

        let resultado = comprobador.comprobar(&ficha_en_php(), Path::new("P01"));

        assert!(matches!(resultado, ResultadoDePruebas::NoEvaluado(ref m) if m.contains("php")));
        assert_eq!(comprobador.herramientas_ausentes(), ["php"]);
        assert_eq!(
            llamadas.borrow().len(),
            antes,
            "no se lleva ni se ejecuta nada"
        );
    }

    #[test]
    fn si_no_compila_no_se_lanzan_las_comprobaciones() {
        let (mut comprobador, llamadas) = comprobador(falla_solo("compila"));

        let resultado = comprobador.comprobar(&ficha_de_oficio(), Path::new("E03"));

        assert!(matches!(resultado, ResultadoDePruebas::NoCompila(_)));
        assert!(!llamadas.borrow().iter().any(|l| l.starts_with("prueba")));
    }

    #[test]
    fn la_preparacion_va_antes_de_compilar() {
        let (mut comprobador, llamadas) = comprobador(|_| termina(0));
        let antes = llamadas.borrow().len();

        comprobador.comprobar(&ficha_con_preparacion(), Path::new("E03"));

        assert_eq!(
            ordenes_desde(&llamadas, antes)[..2],
            ["descarga".to_string(), "compila".to_string()]
        );
    }

    #[test]
    fn si_la_preparacion_falla_es_no_evaluado_y_no_se_compila() {
        let (mut comprobador, llamadas) = comprobador(falla_solo("descarga"));
        let antes = llamadas.borrow().len();

        let resultado = comprobador.comprobar(&ficha_con_preparacion(), Path::new("E03"));

        assert!(
            matches!(resultado, ResultadoDePruebas::NoEvaluado(ref m) if m.contains("preparación")),
            "{resultado:?}"
        );
        assert_eq!(ordenes_desde(&llamadas, antes), ["descarga"]);
    }

    #[test]
    fn una_orden_que_se_pasa_de_tiempo_no_pasa() {
        let (mut comprobador, _) = comprobador(|orden| {
            if orden == "prueba buena" {
                DesenlaceDeOrden::Agotada
            } else {
                termina(0)
            }
        });

        let resultado = comprobador.comprobar(&ficha_de_oficio(), Path::new("E03"));

        assert_eq!(
            resultado,
            ResultadoDePruebas::Compila {
                superadas: vec!["mala".into()],
                fallidas: vec!["buena".into()],
            }
        );
    }

    /// Antes de que se ejecute nada de la entrega, una orden que no se pudo lanzar no dice nada de
    /// ella: no evaluado, y no un fallo. Vale para la compilación y, sin compilación, para la
    /// primera comprobación.
    #[test]
    fn una_orden_que_no_se_pudo_lanzar_es_no_evaluado_y_no_un_fallo() {
        let (mut sin_lanzar_la_compilacion, _) = comprobador(|orden| {
            if orden == "compila" {
                DesenlaceDeOrden::NoSeLanzo("program not found".into())
            } else {
                termina(0)
            }
        });
        let resultado = sin_lanzar_la_compilacion.comprobar(&ficha_de_oficio(), Path::new("E03"));
        assert!(matches!(resultado, ResultadoDePruebas::NoEvaluado(_)));

        let (mut comprobador, _) = comprobador(|orden| {
            if orden == "prueba buena" {
                DesenlaceDeOrden::NoSeLanzo("program not found".into())
            } else {
                termina(0)
            }
        });
        let mut sin_compilar = ficha_de_oficio();
        sin_compilar.compilar = None;
        let resultado = comprobador.comprobar(&sin_compilar, Path::new("E03"));
        assert!(matches!(resultado, ResultadoDePruebas::NoEvaluado(_)));
    }

    /// Después de una preparación que puede leer la entrega, y con ella ejecutar su código, una
    /// compilación que no se pudo lanzar no compila: no evaluada no contaría en la nota. Después
    /// de una que no la lee, como las de fábrica, nada de la entrega ha corrido todavía, y el
    /// fallo es de Programator o del equipo: no evaluada, como sin preparación.
    #[test]
    fn una_compilacion_que_no_se_pudo_lanzar_tras_preparar_solo_no_compila_si_preparar_lee_la_entrega(
    ) {
        let lee_la_entrega = {
            let mut ficha = ficha_con_preparacion();
            ficha.preparar = Some(super::super::ficha::Orden {
                orden: "descarga src/a.rs".into(),
            });
            ficha
        };
        for (ficha, no_compila) in [(lee_la_entrega, true), (ficha_con_preparacion(), false)] {
            let (mut comprobador, _) = comprobador(|orden| {
                if orden == "compila" {
                    DesenlaceDeOrden::NoSeLanzo("program not found".into())
                } else {
                    termina(0)
                }
            });

            let resultado = comprobador.comprobar(&ficha, Path::new("E03"));

            if no_compila {
                assert_eq!(
                    resultado,
                    ResultadoDePruebas::NoCompila("program not found".into())
                );
            } else {
                assert!(
                    matches!(resultado, ResultadoDePruebas::NoEvaluado(_)),
                    "{resultado:?}"
                );
            }
        }
    }

    /// Una orden que se lanzó y no se pudo esperar o leer ya ejecutó lo que fuera: cuenta como
    /// fallo, al compilar y al comprobar, y no como no evaluada.
    #[test]
    fn una_orden_que_se_lanzo_y_no_se_pudo_esperar_o_leer_falla() {
        for desenlace in [
            DesenlaceDeOrden::NoSePudoEsperar("espera".into()),
            DesenlaceDeOrden::SalidaIlegible("lectura".into()),
        ] {
            let compilacion = desenlace.clone();
            let (mut al_compilar, _) = comprobador(move |orden| {
                if orden == "compila" {
                    compilacion.clone()
                } else {
                    termina(0)
                }
            });
            let resultado = al_compilar.comprobar(&ficha_de_oficio(), Path::new("E03"));
            assert!(
                matches!(resultado, ResultadoDePruebas::NoCompila(_)),
                "{resultado:?}"
            );

            let (mut al_comprobar, _) = comprobador(move |orden| {
                if orden == "prueba buena" {
                    desenlace.clone()
                } else {
                    termina(0)
                }
            });
            let mut sin_compilar = ficha_de_oficio();
            sin_compilar.compilar = None;
            let resultado = al_comprobar.comprobar(&sin_compilar, Path::new("E03"));
            assert_eq!(
                resultado,
                ResultadoDePruebas::Compila {
                    superadas: vec!["mala".into()],
                    fallidas: vec!["buena".into()],
                }
            );
        }
    }

    /// Después de la compilación, que ya ejecutó lo de la entrega, la primera comprobación que no
    /// se pudo lanzar cuenta como fallida.
    #[test]
    fn la_primera_comprobacion_que_no_se_pudo_lanzar_tras_compilar_cuenta_como_fallida() {
        let (mut comprobador, _) = comprobador(|orden| {
            if orden.starts_with("prueba ") {
                DesenlaceDeOrden::NoSeLanzo("El sistema no puede encontrar la ruta".into())
            } else {
                termina(0)
            }
        });

        let resultado = comprobador.comprobar(&ficha_de_oficio(), Path::new("E03"));

        assert_eq!(
            resultado,
            ResultadoDePruebas::Compila {
                superadas: Vec::new(),
                fallidas: vec!["buena".into(), "mala".into()],
            }
        );
    }

    /// Después de una comprobación, que ya ejecutó el código de la entrega, una que no se pudo
    /// lanzar cuenta como fallida: ese código pudo impedirla (por ejemplo, renombrando la carpeta
    /// de cachés), y no evaluada no contaría en la nota.
    #[test]
    fn una_comprobacion_que_no_se_pudo_lanzar_despues_de_otra_cuenta_como_fallida() {
        let (mut comprobador, _) = comprobador(|orden| {
            if orden == "prueba mala" {
                DesenlaceDeOrden::NoSeLanzo("El sistema no puede encontrar la ruta".into())
            } else {
                termina(0)
            }
        });

        let mut sin_compilar = ficha_de_oficio();
        sin_compilar.compilar = None;

        for ficha in [ficha_de_oficio(), sin_compilar] {
            let resultado = comprobador.comprobar(&ficha, Path::new("E03"));

            assert_eq!(
                resultado,
                ResultadoDePruebas::Compila {
                    superadas: vec!["buena".into()],
                    fallidas: vec!["mala".into()],
                }
            );
            assert_eq!(
                crate::banco::puntuacion::nota_de_comprobaciones(resultado.hechos((0, 0), &[])),
                crate::banco::puntuacion::Nota::Evaluada(2.5)
            );
        }
    }

    /// Un lugar donde todo pasa y cada orden de `con_red` intenta conectarse a su destino.
    struct LugarConRed {
        con_red: Vec<(&'static str, &'static str)>,
        pendientes: Vec<String>,
    }

    impl LugarConRed {
        fn nuevo(con_red: Vec<(&'static str, &'static str)>) -> Self {
            Self {
                con_red,
                pendientes: Vec::new(),
            }
        }
    }

    impl LugarDeEjecucion for LugarConRed {
        fn ordenes_de_herramientas(&self) -> Vec<(Herramienta, String)> {
            herramientas_por_defecto()
                .into_iter()
                .map(|(h, _)| (h, "herramienta".into()))
                .collect()
        }
        fn ejecutar_en_la_base(&mut self, orden: &str) -> Salida {
            self.ejecutar("", orden)
        }
        fn llevar(&mut self, _carpeta_montada: &Path, _nombre: &str) -> Result<(), String> {
            Ok(())
        }
        fn ejecutar(&mut self, _nombre: &str, orden: &str) -> Salida {
            for (con_red, destino) in &self.con_red {
                if *con_red == orden {
                    self.pendientes.push((*destino).into());
                }
            }
            Salida::Pasa
        }
        fn ejecutar_con_testigo(&mut self, nombre: &str, orden: &str, _testigo: &str) -> Salida {
            self.ejecutar(nombre, orden)
        }
        fn observar(&mut self, nombre: &str, orden: &str) -> Observado {
            let _ = self.ejecutar(nombre, orden);
            Observado {
                desenlace: DesenlaceDeOrden::Agotada,
                tope: TOPE,
                duracion: Duration::ZERO,
            }
        }
        fn terminar(&mut self) -> Resultado<()> {
            Ok(())
        }
        fn intentos_de_red(&mut self) -> Vec<String> {
            std::mem::take(&mut self.pendientes)
        }
    }

    #[test]
    fn si_compilar_intenta_usar_la_red_no_compila_aunque_saliera_bien() {
        let mut comprobador =
            Comprobador::nuevo(LugarConRed::nuevo(vec![("compila", "nuget.org:443")]));

        let comprobado = comprobador.comprobar_y_vigilar(&ficha_de_oficio(), Path::new("E03"));

        assert!(
            matches!(comprobado.resultado, ResultadoDePruebas::NoCompila(ref m)
                if m.contains("nuget.org:443") && m.contains("cuenta como fallo")),
            "{comprobado:?}"
        );
        assert_eq!(comprobado.intentos_de_red, ["nuget.org:443"]);
    }

    #[test]
    fn la_comprobacion_que_intenta_usar_la_red_cuenta_como_fallida() {
        let mut comprobador = Comprobador::nuevo(LugarConRed::nuevo(vec![
            ("prueba buena", "pypi.org:443"),
            ("prueba buena", "pypi.org:443"),
            ("prueba mala", "1.2.3.4:80"),
        ]));

        let comprobado = comprobador.comprobar_y_vigilar(&ficha_de_oficio(), Path::new("E03"));

        assert_eq!(
            comprobado.resultado,
            ResultadoDePruebas::Compila {
                superadas: vec![],
                fallidas: vec!["buena".into(), "mala".into()],
            }
        );
        assert_eq!(comprobado.intentos_de_red, ["1.2.3.4:80", "pypi.org:443"]);
    }

    #[test]
    fn lo_que_hicieron_las_herramientas_al_mirarlas_no_se_achaca_a_la_entrega() {
        let mut comprobador = Comprobador::nuevo(LugarConRed::nuevo(vec![(
            "herramienta",
            "registry.npmjs.org:443",
        )]));

        let comprobado = comprobador.comprobar_y_vigilar(&ficha_de_oficio(), Path::new("E03"));

        assert!(comprobado.intentos_de_red.is_empty());
        assert_eq!(
            comprobado.resultado,
            ResultadoDePruebas::Compila {
                superadas: vec!["buena".into(), "mala".into()],
                fallidas: vec![],
            }
        );
    }

    #[test]
    fn los_hechos_suman_los_requisitos_de_texto() {
        let resultado = ResultadoDePruebas::Compila {
            superadas: vec!["a".into(), "b".into()],
            fallidas: vec!["c".into()],
        };

        assert_eq!(
            resultado.hechos((1, 2), &[]),
            HechosDeComprobaciones::Compila {
                superadas: 3,
                total: 5,
                resueltas: 2,
                por_resolver: 3,
            }
        );
        // «b» y «c» pasan sin resolver: de resolver queda «a», superada.
        assert_eq!(
            resultado.hechos((1, 2), &["b", "c"]),
            HechosDeComprobaciones::Compila {
                superadas: 3,
                total: 5,
                resueltas: 1,
                por_resolver: 1,
            }
        );
        assert_eq!(
            ResultadoDePruebas::NoEvaluado("x".into()).hechos((2, 2), &[]),
            HechosDeComprobaciones::NoEvaluado
        );
    }

    #[test]
    fn la_carpeta_de_pruebas_lleva_la_entrega_en_su_sitio() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let carpeta = carpeta_temporal.path().join("E03");
        std::fs::create_dir_all(carpeta.join("pruebas/tests")).unwrap();
        std::fs::write(carpeta.join("pruebas/tests/t.rs"), "// prueba").unwrap();
        let entrega = carpeta_temporal.path().join("a.rs");
        std::fs::write(&entrega, "fn a() {}").unwrap();
        let encargo = Encargo {
            ficha: ficha_de_oficio(),
            carpeta,
        };
        let destino = carpeta_temporal.path().join("montada");

        montar_carpeta_de_pruebas(&encargo, &entrega, &destino).unwrap();

        assert_eq!(
            std::fs::read_to_string(destino.join("src/a.rs")).unwrap(),
            "fn a() {}"
        );
        assert!(destino.join("tests/t.rs").is_file());
    }

    /// Un `colocar_en` que sale de la carpeta de pruebas, absoluto o con un tramo que no vale no
    /// copia la entrega a ningún sitio: es un error del banco que nombra la ficha.
    #[test]
    fn un_colocar_en_que_saldria_de_la_carpeta_no_copia_nada() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let carpeta = carpeta_temporal.path().join("E03");
        std::fs::create_dir_all(carpeta.join("pruebas")).unwrap();
        let entrega = carpeta_temporal.path().join("a.rs");
        std::fs::write(&entrega, "fn a() {}").unwrap();
        for colocar_en in [
            "../fuera.rs",
            "../../fuera.rs",
            "/tmp/fuera.rs",
            "C:\\fuera.rs",
            "src/NUL.rs",
            "",
        ] {
            let mut ficha = ficha_de_oficio();
            ficha.colocar_en = Some(colocar_en.to_string());
            let encargo = Encargo {
                ficha,
                carpeta: carpeta.clone(),
            };
            let destino = carpeta_temporal.path().join("montada").join("dentro");

            let fallo = montar_carpeta_de_pruebas(&encargo, &entrega, &destino).unwrap_err();

            assert!(
                matches!(&fallo, Error::Banco(t) if t.contains("E03") && t.contains("colocar_en")),
                "«{colocar_en}»: {fallo}"
            );
        }
        assert!(!carpeta_temporal.path().join("montada").exists());
        assert!(!carpeta_temporal.path().join("fuera.rs").exists());
    }
}
