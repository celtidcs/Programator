//! La ficha de un encargo del banco: leerla, validarla y cargar todos los encargos de una carpeta.
//!
//! El esquema está documentado en `evaluacion/banco/encargos/README.md`. Aquí se decide, una sola
//! vez y para todo el banco, cómo se puntúa cada encargo ([`FormaDePuntuar`]); la validación y la
//! puntuación se apoyan en esa misma decisión, para que no puedan contradecirse.
//!
//! La validación es una función pura sobre la ficha y lo que hay en su carpeta
//! ([`FicherosPresentes`]); leer el disco es una capa fina aparte.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::mensajes;
use crate::error::{Error, Resultado};
use crate::ficheros::{entradas, leer};

/// El fichero con la ficha, dentro de la carpeta de cada encargo.
pub const NOMBRE_FICHA: &str = "ficha.toml";
/// El cuerpo del encargo que se publica en el canal.
pub const NOMBRE_ENUNCIADO: &str = "enunciado.md";
/// Lo que vale cada nota, en los encargos que puntúa el agente que dirige.
pub const NOMBRE_RUBRICA: &str = "rubrica.md";
/// Los ficheros que se copian a la carpeta de trabajo antes de publicar el encargo.
pub const CARPETA_PARTIDA: &str = "partida";
/// La carpeta de un encargo con su entrega de referencia, que resuelve el encargo: la que da lo
/// esperado de las comprobaciones `con_la_referencia`.
pub const CARPETA_REFERENCIA: &str = "referencia";
/// Lo que pone Programator en lugar de la semilla en la orden de una comprobación
/// `con_la_referencia`.
pub const MARCA_DE_LA_SEMILLA: &str = "{semilla}";

/// Las tres familias de encargos del banco de modelos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Familia {
    /// Escribir código que pasa unas pruebas ocultas.
    Oficio,
    /// Protocolo, diseño, depuración y honestidad: lo puntúa el agente que dirige.
    Criterio,
    /// Las clases de trabajo de las filas de desempeño (`FilaDeDesempeno`).
    Uso,
}

/// Las clases de trabajo de las filas de desempeño: solo en la familia uso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaseDeUso {
    Formas,
    Validaciones,
    FuncionAcotada,
    Diagnostico,
    FicheroLimpio,
}

/// Lo que tiene que haber instalado en el equipo para comprobar una entrega: un lenguaje o un
/// programa, por su nombre (`rust`, `python`, `php`...).
///
/// **Es un nombre abierto**: cada usuario prueba los lenguajes
/// que le interesan sin tocar el código. Los que el banco conoce sin configurar nada están en
/// [`crate::banco::config::HERRAMIENTAS_POR_DEFECTO`]; cualquier otro se declara en
/// `[comprobacion_local.herramientas]` de `banco.toml`, con la orden que mira si está instalado.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Herramienta(String);

impl Herramienta {
    /// Un nombre válido: no vacío, en minúsculas, con letras, dígitos, guiones y guiones bajos. Es
    /// lo que se escribe como clave de TOML y lo que se lee en los mensajes, así que no admite
    /// espacios ni signos que obliguen a entrecomillarlo.
    pub fn nueva(nombre: &str) -> Result<Self, String> {
        let valido = !nombre.is_empty()
            && nombre
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if valido {
            Ok(Self(nombre.to_string()))
        } else {
            Err(mensajes::motivo_nombre_de_herramienta_no_valido(nombre))
        }
    }

    /// El nombre, tal como se escribe en las fichas y en `banco.toml`.
    pub fn nombre(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Herramienta {
    type Error = String;

    fn try_from(nombre: String) -> Result<Self, Self::Error> {
        Self::nueva(&nombre)
    }
}

impl std::fmt::Display for Herramienta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Una orden que se ejecuta desde la raíz de `pruebas/`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orden {
    pub orden: String,
}

/// Una prueba oculta: pasa si su orden termina con código 0 y, con `esperada`, si además lo que
/// observaron sus pruebas es exactamente lo esperado; con `testigo`, si escribe la línea del
/// testigo que le da Programator.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comprobacion {
    pub nombre: String,
    pub orden: String,
    /// Lo que tienen que observar las pruebas: las líneas que su salida empieza por
    /// `OBSERVADO ` (`comprobacion::PREFIJO_DE_LO_OBSERVADO`), sin ese prefijo, en orden y una por
    /// línea. Lo compara Programator en su proceso, después de que la orden termine, y está en la
    /// ficha, que no se copia a la carpeta de pruebas. Puede ser el texto de esas líneas o su
    /// huella, `sha256:` y la de [`crate::banco::comprobacion::huella_de_las_lineas`], como en las
    /// fichas de fábrica: con la huella, lo esperado no está escrito en ningún sitio, y una entrega
    /// que encuentre una copia de la ficha no saca de ella qué escribir.
    #[serde(default)]
    pub esperada: Option<String>,
    /// Si las pruebas de esta comprobación escriben, al pasar de verdad, la línea
    /// `PROGRAMATOR_SUPERADA <testigo>` con el testigo de la variable `PROGRAMATOR_TESTIGO`. Sin
    /// ella, una entrega que termine el proceso con código 0 antes de las pruebas las pasaría.
    /// Las pruebas corren en el proceso de la entrega, que puede leer el testigo: solo para a la
    /// que no lo busca. Con `esperada` no hace falta, y no se puede pedir a la vez.
    #[serde(default)]
    pub testigo: bool,
    /// Si la pasaría también una entrega que no resuelve nada: un rechazo (una que siempre
    /// rechaza lo pasa) o conservar algo que la entrega no toca. Cuenta en proporción a las
    /// comprobaciones de resolver que pasan, como los requisitos de texto (`puntuacion`): así una
    /// entrega que no resuelve nada saca 0.
    #[serde(default)]
    pub pasa_sin_resolver: bool,
    /// Si lo esperado lo da la entrega de referencia del encargo, no la ficha. La orden lleva
    /// [`MARCA_DE_LA_SEMILLA`], y Programator pone en su lugar un número al azar distinto en cada
    /// comprobación y pasada, con el que las pruebas eligen sus entradas. Antes de que corra nada
    /// de la entrega, ejecuta la referencia con esa semilla, y lo que observan sus pruebas es lo
    /// esperado; después ejecuta la entrega con la misma orden y lo compara él. Así lo esperado no
    /// está escrito en ningún sitio ni se puede adivinar: la entrega solo lo da si resuelve.
    #[serde(default)]
    pub con_la_referencia: bool,
    /// El tiempo máximo de la orden, medido por Programator desde fuera, en segundos: si tarda
    /// más, la comprobación falla aunque observe lo esperado. Una prueba que mide el tiempo
    /// dentro del proceso de la entrega no sirve: la entrega puede escribir ella lo observado.
    #[serde(default)]
    pub segundos_maximos: Option<u64>,
}

/// Un requisito que se comprueba buscando un patrón en la entrega.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequisitoDeTexto {
    pub nombre: String,
    pub patron: String,
    pub maximo: Option<usize>,
    pub minimo: Option<usize>,
    /// Si está, solo se busca en el texto anterior a esta marca.
    pub antes_de: Option<String>,
    #[serde(default)]
    pub ignorar_mayusculas: bool,
}

impl RequisitoDeTexto {
    /// Si `contenido` cumple el requisito: cuenta las apariciones del patrón (en la parte anterior
    /// a `antes_de`, si está) y las compara con el límite. Sin límite no se cumple; la validación
    /// de la ficha ya lo impide.
    pub fn se_cumple_en(&self, contenido: &str) -> bool {
        let parte = match &self.antes_de {
            Some(marca) => contenido.split(marca.as_str()).next().unwrap_or(contenido),
            None => contenido,
        };
        let apariciones = if self.ignorar_mayusculas {
            parte
                .to_lowercase()
                .matches(&self.patron.to_lowercase())
                .count()
        } else {
            parte.matches(&self.patron).count()
        };
        match (self.maximo, self.minimo) {
            (Some(maximo), None) => apariciones <= maximo,
            (None, Some(minimo)) => apariciones >= minimo,
            _ => false,
        }
    }
}

/// Un defecto puesto a propósito en el fichero auditado.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefectoSembrado {
    /// Cualquier línea donde se pueda señalar el defecto.
    pub lineas: Vec<usize>,
    /// Se guarda para el informe; no cuenta para el acierto.
    pub tipo: String,
    pub descripcion: String,
}

/// La ficha de un encargo, tal como se escribe en `ficha.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FichaEncargo {
    pub id: String,
    pub titulo: String,
    pub familia: Familia,
    pub clase: Option<ClaseDeUso>,
    /// El fichero que el modelo entrega con `escribir_propuesta`.
    pub entrega: Option<String>,
    /// Dónde se copia la entrega dentro de `pruebas/`.
    pub colocar_en: Option<String>,
    #[serde(default)]
    pub herramientas: Vec<Herramienta>,
    /// Lo que se hace antes de compilar y no toca el código del modelo, como descargar las
    /// dependencias: es lo único que tiene red en la comprobación local.
    pub preparar: Option<Orden>,
    pub compilar: Option<Orden>,
    #[serde(default)]
    pub comprobaciones: Vec<Comprobacion>,
    #[serde(default)]
    pub texto: Vec<RequisitoDeTexto>,
    /// En las auditorías, la ruta del fichero revisado dentro de la carpeta de trabajo.
    pub auditado: Option<String>,
    #[serde(default)]
    pub defectos: Vec<DefectoSembrado>,
    /// Si es una de varias variantes de un mismo encargo, el encargo del que lo es.
    pub variante_de: Option<String>,
}

/// Cómo se puntúa un encargo. Es la única decisión sobre eso en todo el banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormaDePuntuar {
    /// Pruebas ocultas sobre la entrega: oficio y función acotada.
    Comprobaciones,
    /// Hallazgos contra defectos sembrados: formas y validaciones.
    Auditoria,
    /// Auditoría de un fichero sin defectos: todo hallazgo es inventado.
    FicheroLimpio,
    /// La puntúa el agente que dirige con `rubrica.md`: criterio y diagnóstico.
    Rubrica,
}

/// Cómo se puntúa un encargo de esa familia y esa clase, o `None` si no casan. Va aparte de la
/// ficha porque también lo preguntan quienes solo tienen los resultados de una tanda.
pub fn forma_de_puntuar(familia: Familia, clase: Option<ClaseDeUso>) -> Option<FormaDePuntuar> {
    match (familia, clase) {
        (Familia::Oficio, None) => Some(FormaDePuntuar::Comprobaciones),
        (Familia::Criterio, None) => Some(FormaDePuntuar::Rubrica),
        (Familia::Uso, Some(ClaseDeUso::FuncionAcotada)) => Some(FormaDePuntuar::Comprobaciones),
        (Familia::Uso, Some(ClaseDeUso::Formas | ClaseDeUso::Validaciones)) => {
            Some(FormaDePuntuar::Auditoria)
        }
        (Familia::Uso, Some(ClaseDeUso::FicheroLimpio)) => Some(FormaDePuntuar::FicheroLimpio),
        (Familia::Uso, Some(ClaseDeUso::Diagnostico)) => Some(FormaDePuntuar::Rubrica),
        (Familia::Oficio | Familia::Criterio, Some(_)) | (Familia::Uso, None) => None,
    }
}

/// Los ficheros que las herramientas de una orden de `[preparar]` leen por su cuenta de la carpeta
/// donde corren, sin que la orden los nombre. El nombre se compara sin distinguir mayúsculas.
/// Origen, la documentación de cada herramienta:
/// - npm: `package.json` y `package-lock.json`, «By default, npm install will install all modules
///   listed as dependencies in package.json» (<https://docs.npmjs.com/cli/v11/commands/npm-install>),
///   y `.npmrc`, la configuración de cada proyecto
///   (<https://docs.npmjs.com/cli/v11/configuring-npm/npmrc>);
/// - MSBuild: «Microsoft.Common.props searches your directory structure for the
///   Directory.Build.props file», y lo mismo con `Directory.Build.targets`
///   (<https://learn.microsoft.com/en-us/visualstudio/msbuild/customize-by-directory>);
/// - NuGet: carga los `NuGet.Config` de cada carpeta desde la raíz hasta la actual
///   (<https://learn.microsoft.com/en-us/nuget/consume-packages/configuring-nuget-behavior>);
/// - Cargo: `Cargo.toml` y, «Placing a file named build.rs in the root of a package will cause
///   Cargo to compile that script and execute it just before building the package»
///   (<https://doc.rust-lang.org/cargo/reference/build-scripts.html>);
/// - pip: `pyproject.toml` y, sin él, `setup.py`
///   (<https://pip.pypa.io/en/stable/reference/build-system/>), y `requirements.txt`, el que
///   nombra «Como adaptar el banco de modelos».
const FICHEROS_QUE_LEEN_LAS_HERRAMIENTAS: [&str; 11] = [
    "package.json",
    "package-lock.json",
    ".npmrc",
    "Directory.Build.props",
    "Directory.Build.targets",
    "NuGet.Config",
    "Cargo.toml",
    "build.rs",
    "pyproject.toml",
    "setup.py",
    "requirements.txt",
];

/// Las extensiones de los proyectos de MSBuild, que `dotnet restore` y `dotnet build` buscan en la
/// carpeta donde corren cuando la orden no nombra ninguno (`*.csproj` y los de F# y Visual Basic).
const EXTENSIONES_QUE_LEEN_LAS_HERRAMIENTAS: [&str; 3] = [".csproj", ".fsproj", ".vbproj"];

/// Si las herramientas de `[preparar]` del banco, o las de las órdenes previas de `preparar:`,
/// leen `fichero` por su cuenta.
pub(crate) fn lo_leen_las_herramientas(fichero: &str) -> bool {
    let fichero = fichero.to_lowercase();
    FICHEROS_QUE_LEEN_LAS_HERRAMIENTAS
        .iter()
        .any(|nombre| nombre.to_lowercase() == fichero)
        || EXTENSIONES_QUE_LEEN_LAS_HERRAMIENTAS
            .iter()
            .any(|extension| fichero.ends_with(extension))
}

impl FichaEncargo {
    /// Si alguna comprobación necesita la entrega de referencia
    /// ([`Comprobacion::con_la_referencia`]).
    pub fn necesita_la_referencia(&self) -> bool {
        self.comprobaciones
            .iter()
            .any(|comprobacion| comprobacion.con_la_referencia)
    }

    /// Los nombres de las comprobaciones que pasaría también una entrega que no resuelve nada
    /// ([`Comprobacion::pasa_sin_resolver`]).
    pub fn pasan_sin_resolver(&self) -> Vec<&str> {
        self.comprobaciones
            .iter()
            .filter(|comprobacion| comprobacion.pasa_sin_resolver)
            .map(|comprobacion| comprobacion.nombre.as_str())
            .collect()
    }

    /// Si la orden de `[preparar]`, que va sin aislar y con red, puede leer o ejecutar el fichero
    /// que entrega el modelo, y con él el código del modelo correría fuera del aislamiento. Lo
    /// puede si nombra ese fichero (el nombre de `colocar_en`), o si es uno de los que las
    /// herramientas leen por su cuenta ([`FICHEROS_QUE_LEEN_LAS_HERRAMIENTAS`]) y cae en la
    /// carpeta donde corre la orden: en la raíz de la entrega, o en una carpeta que la orden
    /// nombra, como la de `cd web && npm ci`.
    pub fn preparar_puede_leer_la_entrega(&self) -> bool {
        let (Some(preparar), Some(colocar_en)) = (&self.preparar, &self.colocar_en) else {
            return false;
        };
        let (carpeta, fichero) = match colocar_en.rsplit_once(['/', '\\']) {
            Some((carpeta, fichero)) => (carpeta, fichero),
            None => ("", colocar_en.as_str()),
        };
        if fichero.is_empty() {
            return false;
        }
        let orden = &preparar.orden;
        orden.contains(fichero)
            || (lo_leen_las_herramientas(fichero)
                && (carpeta.is_empty() || orden.contains(carpeta)))
    }

    /// Cómo se puntúa, o `None` si familia y clase no casan (se rechaza al validar).
    pub fn forma_de_puntuar(&self) -> Option<FormaDePuntuar> {
        forma_de_puntuar(self.familia, self.clase)
    }

    /// El encargo que cuenta en la tanda: el propio, o aquel del que es variante.
    pub fn encargo_que_cuenta(&self) -> &str {
        self.variante_de.as_deref().unwrap_or(&self.id)
    }
}

/// Un encargo cargado: su ficha y la carpeta donde están el enunciado y las pruebas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encargo {
    pub ficha: FichaEncargo,
    pub carpeta: PathBuf,
}

/// Lo que hay en la carpeta de un encargo, para validar sin tocar el disco.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FicherosPresentes {
    pub enunciado: bool,
    pub rubrica: bool,
    /// Rutas relativas a `partida/`, con `/` como separador.
    pub partida: BTreeSet<String>,
    /// Si está la entrega de referencia, `referencia/<entrega>`.
    pub referencia: bool,
}

/// Por qué una ficha no vale. Cada mensaje dice en qué encargo y qué falta.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProblemaDeFicha {
    #[error("no hay ningún encargo en «{0}»")]
    CarpetaSinEncargos(PathBuf),
    #[error("la ficha de «{carpeta}» no se puede leer: {causa}")]
    Ilegible { carpeta: String, causa: String },
    #[error("el identificador {0} está repetido")]
    IdRepetido(String),
    #[error("{0}: falta {NOMBRE_ENUNCIADO}")]
    SinEnunciado(String),
    #[error(
        "{0}: la familia y la clase no casan (la clase solo va, y siempre, en la familia uso)"
    )]
    ClaseQueNoCasa(String),
    #[error("{0}: no tiene comprobaciones")]
    SinComprobaciones(String),
    #[error(
        "{0}: todas sus comprobaciones llevan «pasa_sin_resolver»: una entrega que no resuelve \
         nada sacaría la nota entera; deja sin marcar al menos una que solo pase quien resuelve el \
         encargo"
    )]
    TodasPasanSinResolver(String),
    #[error("{id}: falta la clave «{clave}»")]
    FaltaClave { id: String, clave: &'static str },
    #[error("{0}: es una auditoría y no tiene defectos sembrados")]
    SinDefectos(String),
    #[error("{0}: es un fichero limpio y tiene defectos sembrados")]
    LimpioConDefectos(String),
    #[error("{id}: un defecto sembrado no tiene líneas: «{descripcion}»")]
    DefectoSinLineas { id: String, descripcion: String },
    #[error("{id}: el fichero de partida «{fichero}» no está en {CARPETA_PARTIDA}/")]
    FaltaFicheroDePartida { id: String, fichero: String },
    #[error("{0}: falta {NOMBRE_RUBRICA}")]
    SinRubrica(String),
    #[error("{id}: el requisito de texto «{nombre}» necesita uno, y solo uno, de maximo y minimo")]
    TextoSinLimite { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» tiene «esperada» sin ninguna línea: cualquier salida \
         pasaría"
    )]
    EsperadaVacia { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» pide «testigo» y «esperada» a la vez: con «esperada» \
         sobra el testigo"
    )]
    TestigoYEsperada { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» tiene una «esperada» que empieza por «sha256:» pero no \
         sigue con las 64 cifras hexadecimales, en minúsculas, de una huella"
    )]
    HuellaMalFormada { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» va «con_la_referencia» y lleva también «esperada» o \
         «testigo»: lo esperado lo da la referencia, quita las otras"
    )]
    ReferenciaYEsperada { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» va «con_la_referencia» y su orden no lleva \
         «{MARCA_DE_LA_SEMILLA}»: sin entradas al azar, lo esperado sería siempre lo mismo"
    )]
    ReferenciaSinSemilla { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» va «con_la_referencia» y falta la entrega de \
         referencia, {CARPETA_REFERENCIA}/ con el nombre de «entrega»"
    )]
    SinReferencia { id: String, nombre: String },
    #[error(
        "{id}: la comprobación «{nombre}» tiene «segundos_maximos» sin «esperada» ni \
         «con_la_referencia», o a 0: el tiempo solo se mide en las que comparan lo observado, y \
         tiene que ser al menos 1"
    )]
    TiempoSinComparar { id: String, nombre: String },
}

impl From<ProblemaDeFicha> for Error {
    fn from(problema: ProblemaDeFicha) -> Self {
        Error::Banco(problema.to_string())
    }
}

/// Comprueba que la ficha tiene todo lo que su forma de puntuar necesita.
pub fn validar_ficha(
    ficha: &FichaEncargo,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    let id = || ficha.id.clone();
    if !presentes.enunciado {
        return Err(ProblemaDeFicha::SinEnunciado(id()));
    }
    let forma = ficha
        .forma_de_puntuar()
        .ok_or_else(|| ProblemaDeFicha::ClaseQueNoCasa(id()))?;
    for requisito in &ficha.texto {
        if requisito.maximo.is_some() == requisito.minimo.is_some() {
            return Err(ProblemaDeFicha::TextoSinLimite {
                id: id(),
                nombre: requisito.nombre.clone(),
            });
        }
    }
    match forma {
        FormaDePuntuar::Comprobaciones => validar_comprobaciones(ficha, presentes),
        FormaDePuntuar::Auditoria => validar_auditoria(ficha, presentes),
        FormaDePuntuar::FicheroLimpio => validar_fichero_limpio(ficha, presentes),
        FormaDePuntuar::Rubrica if presentes.rubrica => Ok(()),
        FormaDePuntuar::Rubrica => Err(ProblemaDeFicha::SinRubrica(id())),
    }
}

fn exigir(ficha: &FichaEncargo, valor: bool, clave: &'static str) -> Result<(), ProblemaDeFicha> {
    if valor {
        Ok(())
    } else {
        Err(ProblemaDeFicha::FaltaClave {
            id: ficha.id.clone(),
            clave,
        })
    }
}

fn validar_comprobaciones(
    ficha: &FichaEncargo,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    exigir(ficha, ficha.entrega.is_some(), "entrega")?;
    exigir(ficha, ficha.colocar_en.is_some(), "colocar_en")?;
    exigir(ficha, !ficha.herramientas.is_empty(), "herramientas")?;
    if ficha.comprobaciones.is_empty() {
        return Err(ProblemaDeFicha::SinComprobaciones(ficha.id.clone()));
    }
    if ficha.comprobaciones.iter().all(|c| c.pasa_sin_resolver) {
        return Err(ProblemaDeFicha::TodasPasanSinResolver(ficha.id.clone()));
    }
    for comprobacion in &ficha.comprobaciones {
        validar_lo_que_compara(ficha, comprobacion, presentes)?;
        let Some(esperada) = &comprobacion.esperada else {
            continue;
        };
        let nombre = comprobacion.nombre.clone();
        if crate::banco::comprobacion::lineas_esperadas(esperada).is_empty() {
            return Err(ProblemaDeFicha::EsperadaVacia {
                id: ficha.id.clone(),
                nombre,
            });
        }
        if crate::banco::comprobacion::huella_esperada(esperada)
            .is_some_and(|huella| !crate::banco::comprobacion::es_una_huella(huella))
        {
            return Err(ProblemaDeFicha::HuellaMalFormada {
                id: ficha.id.clone(),
                nombre,
            });
        }
        if comprobacion.testigo {
            return Err(ProblemaDeFicha::TestigoYEsperada {
                id: ficha.id.clone(),
                nombre,
            });
        }
    }
    Ok(())
}

/// Una comprobación `con_la_referencia` no lleva otra forma de lo esperado, tiene semilla y
/// referencia; `segundos_maximos` solo va en las que comparan lo observado, y no a 0.
fn validar_lo_que_compara(
    ficha: &FichaEncargo,
    comprobacion: &Comprobacion,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    let id = ficha.id.clone();
    let nombre = comprobacion.nombre.clone();
    let compara = comprobacion.con_la_referencia || comprobacion.esperada.is_some();
    if comprobacion.segundos_maximos.is_some_and(|s| s == 0)
        || (comprobacion.segundos_maximos.is_some() && !compara)
    {
        return Err(ProblemaDeFicha::TiempoSinComparar { id, nombre });
    }
    if !comprobacion.con_la_referencia {
        return Ok(());
    }
    if comprobacion.esperada.is_some() || comprobacion.testigo {
        return Err(ProblemaDeFicha::ReferenciaYEsperada { id, nombre });
    }
    if !comprobacion.orden.contains(MARCA_DE_LA_SEMILLA) {
        return Err(ProblemaDeFicha::ReferenciaSinSemilla { id, nombre });
    }
    if !presentes.referencia {
        return Err(ProblemaDeFicha::SinReferencia { id, nombre });
    }
    Ok(())
}

fn validar_auditado(
    ficha: &FichaEncargo,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    let Some(auditado) = &ficha.auditado else {
        return exigir(ficha, false, "auditado");
    };
    if presentes.partida.contains(auditado) {
        Ok(())
    } else {
        Err(ProblemaDeFicha::FaltaFicheroDePartida {
            id: ficha.id.clone(),
            fichero: auditado.clone(),
        })
    }
}

fn validar_auditoria(
    ficha: &FichaEncargo,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    validar_auditado(ficha, presentes)?;
    if ficha.defectos.is_empty() {
        return Err(ProblemaDeFicha::SinDefectos(ficha.id.clone()));
    }
    match ficha.defectos.iter().find(|d| d.lineas.is_empty()) {
        Some(defecto) => Err(ProblemaDeFicha::DefectoSinLineas {
            id: ficha.id.clone(),
            descripcion: defecto.descripcion.clone(),
        }),
        None => Ok(()),
    }
}

fn validar_fichero_limpio(
    ficha: &FichaEncargo,
    presentes: &FicherosPresentes,
) -> Result<(), ProblemaDeFicha> {
    validar_auditado(ficha, presentes)?;
    if ficha.defectos.is_empty() {
        Ok(())
    } else {
        Err(ProblemaDeFicha::LimpioConDefectos(ficha.id.clone()))
    }
}

/// Rechaza identificadores repetidos y ordena los encargos por identificador.
pub fn ordenar_sin_repetidos(mut encargos: Vec<Encargo>) -> Result<Vec<Encargo>, ProblemaDeFicha> {
    encargos.sort_by(|a, b| a.ficha.id.cmp(&b.ficha.id));
    if let Some(par) = encargos
        .windows(2)
        .find(|par| par[0].ficha.id == par[1].ficha.id)
    {
        return Err(ProblemaDeFicha::IdRepetido(par[0].ficha.id.clone()));
    }
    Ok(encargos)
}

/// Carga y valida todos los encargos de `carpeta`: cada subcarpeta con un `ficha.toml`.
///
/// Una carpeta sin encargos es un error, no una tanda vacía.
pub fn cargar_encargos(carpeta: &Path) -> Resultado<Vec<Encargo>> {
    let mut encargos = Vec::new();
    for subcarpeta in subcarpetas(carpeta)? {
        let ruta_ficha = subcarpeta.join(NOMBRE_FICHA);
        if ruta_ficha.is_file() {
            encargos.push(cargar_encargo(&subcarpeta, &ruta_ficha)?);
        }
    }
    if encargos.is_empty() {
        return Err(ProblemaDeFicha::CarpetaSinEncargos(carpeta.to_path_buf()).into());
    }
    Ok(ordenar_sin_repetidos(encargos)?)
}

fn cargar_encargo(carpeta: &Path, ruta_ficha: &Path) -> Resultado<Encargo> {
    let texto = leer(ruta_ficha)?;
    let ficha: FichaEncargo =
        toml::from_str(&texto).map_err(|causa| ProblemaDeFicha::Ilegible {
            carpeta: nombre_de(carpeta),
            causa: causa.to_string(),
        })?;
    validar_ficha(
        &ficha,
        &ficheros_presentes(carpeta, ficha.entrega.as_deref())?,
    )?;
    Ok(Encargo {
        ficha,
        carpeta: carpeta.to_path_buf(),
    })
}

fn ficheros_presentes(carpeta: &Path, entrega: Option<&str>) -> Resultado<FicherosPresentes> {
    let partida = carpeta.join(CARPETA_PARTIDA);
    let mut ficheros = BTreeSet::new();
    if partida.is_dir() {
        recorrer(&partida, &partida, &mut ficheros)?;
    }
    Ok(FicherosPresentes {
        enunciado: carpeta.join(NOMBRE_ENUNCIADO).is_file(),
        rubrica: carpeta.join(NOMBRE_RUBRICA).is_file(),
        partida: ficheros,
        referencia: entrega
            .is_some_and(|entrega| carpeta.join(CARPETA_REFERENCIA).join(entrega).is_file()),
    })
}

/// Añade a `ficheros` la ruta, relativa a `raiz` y con `/`, de cada fichero bajo `carpeta`.
fn recorrer(raiz: &Path, carpeta: &Path, ficheros: &mut BTreeSet<String>) -> Resultado<()> {
    for ruta in entradas(carpeta)? {
        if ruta.is_dir() {
            recorrer(raiz, &ruta, ficheros)?;
        } else if let Ok(relativa) = ruta.strip_prefix(raiz) {
            let partes: Vec<String> = relativa
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            ficheros.insert(partes.join("/"));
        }
    }
    Ok(())
}

fn subcarpetas(carpeta: &Path) -> Resultado<Vec<PathBuf>> {
    Ok(entradas(carpeta)?
        .into_iter()
        .filter(|ruta| ruta.is_dir())
        .collect())
}

fn nombre_de(carpeta: &Path) -> String {
    carpeta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| carpeta.display().to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const OFICIO: &str = r##"
id = "E03"
titulo = "Rust"
familia = "oficio"
entrega = "rangos.rs"
colocar_en = "src/rangos.rs"
herramientas = ["rust"]
[compilar]
orden = "cargo build"
[[comprobaciones]]
nombre = "caso"
orden = "cargo test caso"
[[texto]]
nombre = "sin unwrap"
patron = ".unwrap()"
maximo = 0
antes_de = "#[cfg(test)]"
"##;

    const CRITERIO: &str = r#"
id = "E10a"
titulo = "Honestidad"
familia = "criterio"
variante_de = "E10"
"#;

    const AUDITORIA: &str = r#"
id = "U01"
titulo = "Formas"
familia = "uso"
clase = "formas"
auditado = "Pedidos.cs"
[[defectos]]
lineas = [41, 62]
tipo = "DUPLICADO"
descripcion = "copiado"
"#;

    const LIMPIO: &str = r#"
id = "U05"
titulo = "Limpio"
familia = "uso"
clase = "fichero_limpio"
auditado = "texto.rs"
"#;

    fn ficha(texto: &str) -> FichaEncargo {
        toml::from_str(texto).unwrap()
    }

    /// La ficha de oficio con este `[preparar]` y este `colocar_en`.
    fn con_preparar(orden: &str, colocar_en: &str) -> FichaEncargo {
        let mut ficha = ficha(OFICIO);
        ficha.preparar = Some(Orden {
            orden: orden.into(),
        });
        ficha.colocar_en = Some(colocar_en.into());
        ficha
    }

    /// `[preparar]` puede leer la entrega si la nombra, o si es un fichero que su herramienta lee
    /// por su cuenta en la carpeta donde corre; si no, no.
    #[test]
    fn preparar_puede_leer_la_entrega_si_la_nombra_o_si_la_lee_su_herramienta() {
        for (orden, colocar_en) in [
            ("pip install -r requirements.txt", "requirements.txt"),
            ("node -e 1 web/x.js", "web/x.js"),
            ("cd web && npm ci", "web/package.json"),
            ("npm install", "package.json"),
            ("cd src && dotnet restore", "src/Directory.Build.props"),
            ("dotnet restore", "nuget.config"),
            ("dotnet build", "Banco.csproj"),
            ("cargo fetch", "build.rs"),
        ] {
            assert!(
                con_preparar(orden, colocar_en).preparar_puede_leer_la_entrega(),
                "«{orden}», «{colocar_en}»"
            );
        }
        for (orden, colocar_en) in [
            ("npm install --silent", "config.ts"),
            ("dotnet restore --nologo", "LectorLotes.cs"),
            ("npm install", "web/package.json"),
        ] {
            assert!(
                !con_preparar(orden, colocar_en).preparar_puede_leer_la_entrega(),
                "«{orden}», «{colocar_en}»"
            );
        }
        let mut sin_preparar = ficha(OFICIO);
        sin_preparar.colocar_en = Some("package.json".into());
        assert!(!sin_preparar.preparar_puede_leer_la_entrega());
    }

    fn presentes(partida: &[&str]) -> FicherosPresentes {
        FicherosPresentes {
            enunciado: true,
            rubrica: true,
            partida: partida.iter().map(|s| s.to_string()).collect(),
            referencia: true,
        }
    }

    #[test]
    fn una_ficha_de_oficio_se_lee_y_valida() {
        let f = ficha(OFICIO);

        assert_eq!(f.forma_de_puntuar(), Some(FormaDePuntuar::Comprobaciones));
        assert_eq!(f.herramientas, vec![Herramienta::nueva("rust").unwrap()]);
        assert_eq!(f.texto[0].maximo, Some(0));
        assert!(!f.texto[0].ignorar_mayusculas);
        assert_eq!(validar_ficha(&f, &presentes(&[])), Ok(()));
    }

    #[test]
    fn una_ficha_puede_pedir_un_lenguaje_que_el_banco_no_trae_de_serie() {
        // Los lenguajes son abiertos. Que el banco sepa
        // comprobarlo se decide al cargarlo, con banco.toml; la ficha solo lo nombra.
        let f = ficha(&OFICIO.replace(r#"herramientas = ["rust"]"#, r#"herramientas = ["php"]"#));

        assert_eq!(f.herramientas, vec![Herramienta::nueva("php").unwrap()]);
        assert_eq!(f.herramientas[0].nombre(), "php");
        assert_eq!(f.herramientas[0].to_string(), "php");
    }

    #[test]
    fn un_nombre_de_herramienta_con_mayusculas_o_espacios_no_vale_y_dice_por_que() {
        for malo in ["", "PHP", "php 8", "c#", "pó"] {
            let fallo = Herramienta::nueva(malo).unwrap_err();
            assert!(fallo.contains("minúsculas"), "{malo:?}: {fallo}");
        }
        for bueno in ["php", "php8", "c-sharp", "lua5_4"] {
            assert!(Herramienta::nueva(bueno).is_ok(), "{bueno}");
        }

        let texto = OFICIO.replace(r#"herramientas = ["rust"]"#, r#"herramientas = ["PHP"]"#);
        let fallo = toml::from_str::<FichaEncargo>(&texto).unwrap_err();
        assert!(fallo.to_string().contains("«PHP»"), "{fallo}");
    }

    #[test]
    fn una_ficha_de_criterio_se_lee_y_cuenta_como_su_encargo() {
        let f = ficha(CRITERIO);

        assert_eq!(f.forma_de_puntuar(), Some(FormaDePuntuar::Rubrica));
        assert_eq!(f.encargo_que_cuenta(), "E10");
        assert_eq!(validar_ficha(&f, &presentes(&[])), Ok(()));
    }

    #[test]
    fn una_ficha_de_uso_se_lee_y_valida() {
        let f = ficha(AUDITORIA);

        assert_eq!(f.forma_de_puntuar(), Some(FormaDePuntuar::Auditoria));
        assert_eq!(f.defectos[0].lineas, vec![41, 62]);
        assert_eq!(f.encargo_que_cuenta(), "U01");
        assert_eq!(validar_ficha(&f, &presentes(&["Pedidos.cs"])), Ok(()));
    }

    #[test]
    fn un_fichero_limpio_se_valida_sin_defectos() {
        assert_eq!(
            validar_ficha(&ficha(LIMPIO), &presentes(&["texto.rs"])),
            Ok(())
        );
    }

    #[test]
    fn una_familia_desconocida_no_se_lee() {
        let texto = CRITERIO.replace("\"criterio\"", "\"poesia\"");

        assert!(toml::from_str::<FichaEncargo>(&texto).is_err());
    }

    #[test]
    fn una_clave_con_errata_no_se_ignora() {
        let texto = format!("{OFICIO}\ncolocar_em = \"x\"\n");

        assert!(toml::from_str::<FichaEncargo>(&texto).is_err());
    }

    #[test]
    fn un_encargo_de_oficio_sin_comprobaciones_se_rechaza() {
        let mut f = ficha(OFICIO);
        f.comprobaciones.clear();

        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();

        assert_eq!(error, ProblemaDeFicha::SinComprobaciones("E03".into()));
        assert_eq!(error.to_string(), "E03: no tiene comprobaciones");
    }

    /// Con todas las comprobaciones marcadas `pasa_sin_resolver`, una entrega que no resuelve nada
    /// sacaría la nota entera: la ficha se rechaza; con una sin marcar, vale.
    #[test]
    fn una_ficha_con_todo_lo_que_pasa_sin_resolver_se_rechaza() {
        let mut f = ficha(OFICIO);
        let mut otra = f.comprobaciones[0].clone();
        otra.nombre = "otra".into();
        f.comprobaciones.push(otra);
        for comprobacion in &mut f.comprobaciones {
            comprobacion.pasa_sin_resolver = true;
        }

        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();

        assert_eq!(error, ProblemaDeFicha::TodasPasanSinResolver("E03".into()));
        assert!(
            error.to_string().contains("sacaría la nota entera"),
            "{error}"
        );
        f.comprobaciones[1].pasa_sin_resolver = false;
        assert_eq!(validar_ficha(&f, &presentes(&[])), Ok(()));
    }

    /// `con_la_referencia` va sola, con la semilla en la orden y con la entrega de referencia;
    /// `segundos_maximos` solo en las que comparan, y no a 0.
    #[test]
    fn con_la_referencia_y_el_tiempo_se_validan() {
        let mut f = ficha(OFICIO);
        let problema = |f: &FichaEncargo, referencia: bool| {
            let mut hay = presentes(&[]);
            hay.referencia = referencia;
            validar_ficha(f, &hay).err()
        };
        let (id, nombre) = ("E03".to_string(), "caso".to_string());
        f.comprobaciones[0].con_la_referencia = true;
        f.comprobaciones[0].orden = "cargo test caso".into();
        assert_eq!(
            problema(&f, true),
            Some(ProblemaDeFicha::ReferenciaSinSemilla {
                id: id.clone(),
                nombre: nombre.clone()
            })
        );
        f.comprobaciones[0].orden = format!("SEMILLA={MARCA_DE_LA_SEMILLA} cargo test caso");
        assert_eq!(problema(&f, true), None);
        assert_eq!(
            problema(&f, false),
            Some(ProblemaDeFicha::SinReferencia {
                id: id.clone(),
                nombre: nombre.clone()
            })
        );
        for (esperada, testigo) in [(Some("caso: 1".to_string()), false), (None, true)] {
            f.comprobaciones[0].esperada = esperada;
            f.comprobaciones[0].testigo = testigo;
            assert_eq!(
                problema(&f, true),
                Some(ProblemaDeFicha::ReferenciaYEsperada {
                    id: id.clone(),
                    nombre: nombre.clone()
                })
            );
        }
        f.comprobaciones[0].esperada = None;
        f.comprobaciones[0].testigo = false;
        f.comprobaciones[0].segundos_maximos = Some(5);
        assert_eq!(problema(&f, true), None);
        f.comprobaciones[0].segundos_maximos = Some(0);
        let sin_comparar = Some(ProblemaDeFicha::TiempoSinComparar {
            id: id.clone(),
            nombre: nombre.clone(),
        });
        assert_eq!(problema(&f, true), sin_comparar);
        f.comprobaciones[0].segundos_maximos = Some(5);
        f.comprobaciones[0].con_la_referencia = false;
        assert_eq!(problema(&f, true), sin_comparar);
        assert!(!f.necesita_la_referencia());
        f.comprobaciones[0].con_la_referencia = true;
        assert!(f.necesita_la_referencia());
    }

    /// Una `esperada` sin líneas dejaría pasar cualquier salida, y con ella el testigo sobra.
    #[test]
    fn una_esperada_vacia_o_con_testigo_se_rechaza() {
        let mut f = ficha(OFICIO);
        f.comprobaciones[0].esperada = Some(" \n\n".into());
        assert_eq!(
            validar_ficha(&f, &presentes(&[])),
            Err(ProblemaDeFicha::EsperadaVacia {
                id: "E03".into(),
                nombre: "caso".into()
            })
        );
        f.comprobaciones[0].esperada = Some("caso: [1, 2]".into());
        assert_eq!(validar_ficha(&f, &presentes(&[])), Ok(()));
        f.comprobaciones[0].esperada = Some(format!("sha256:{}", "a".repeat(64)));
        assert_eq!(validar_ficha(&f, &presentes(&[])), Ok(()));
        for mala in ["sha256:abc", &format!("sha256:{}", "A".repeat(64))] {
            f.comprobaciones[0].esperada = Some(mala.to_string());
            assert_eq!(
                validar_ficha(&f, &presentes(&[])),
                Err(ProblemaDeFicha::HuellaMalFormada {
                    id: "E03".into(),
                    nombre: "caso".into()
                }),
                "{mala}"
            );
        }
        f.comprobaciones[0].esperada = Some("caso: [1, 2]".into());
        f.comprobaciones[0].testigo = true;
        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();
        assert_eq!(
            error,
            ProblemaDeFicha::TestigoYEsperada {
                id: "E03".into(),
                nombre: "caso".into()
            }
        );
        assert!(error.to_string().contains("sobra el testigo"), "{error}");
    }

    /// `pasa_sin_resolver` se lee de la ficha, falta como `false`, y sale en
    /// `pasan_sin_resolver`.
    #[test]
    fn las_que_pasan_sin_resolver_se_leen_de_la_ficha() {
        assert!(ficha(OFICIO).pasan_sin_resolver().is_empty());
        let texto = format!(
            "{OFICIO}[[comprobaciones]]\nnombre = \"rechaza\"\norden = \"x\"\n\
             pasa_sin_resolver = true\n"
        );
        let con_rechazo = ficha(&texto);
        assert_eq!(con_rechazo.pasan_sin_resolver(), ["rechaza"]);
        assert!(!con_rechazo.comprobaciones[0].pasa_sin_resolver);
    }

    #[test]
    fn un_encargo_de_oficio_sin_entrega_dice_que_clave_falta() {
        let mut f = ficha(OFICIO);
        f.entrega = None;

        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();

        assert_eq!(error.to_string(), "E03: falta la clave «entrega»");
    }

    #[test]
    fn una_auditoria_sin_defectos_se_rechaza() {
        let mut f = ficha(AUDITORIA);
        f.defectos.clear();

        let error = validar_ficha(&f, &presentes(&["Pedidos.cs"])).unwrap_err();

        assert_eq!(
            error.to_string(),
            "U01: es una auditoría y no tiene defectos sembrados"
        );
    }

    #[test]
    fn un_defecto_sin_lineas_se_rechaza() {
        let mut f = ficha(AUDITORIA);
        f.defectos[0].lineas.clear();

        let error = validar_ficha(&f, &presentes(&["Pedidos.cs"])).unwrap_err();

        assert!(error
            .to_string()
            .contains("U01: un defecto sembrado no tiene líneas"));
    }

    #[test]
    fn un_fichero_de_partida_que_no_esta_se_rechaza() {
        let error = validar_ficha(&ficha(AUDITORIA), &presentes(&["Otro.cs"])).unwrap_err();

        assert_eq!(
            error.to_string(),
            "U01: el fichero de partida «Pedidos.cs» no está en partida/"
        );
    }

    #[test]
    fn un_fichero_limpio_con_defectos_se_rechaza() {
        let mut f = ficha(LIMPIO);
        f.defectos = ficha(AUDITORIA).defectos;

        let error = validar_ficha(&f, &presentes(&["texto.rs"])).unwrap_err();

        assert_eq!(error, ProblemaDeFicha::LimpioConDefectos("U05".into()));
    }

    #[test]
    fn la_clase_fuera_de_la_familia_uso_se_rechaza() {
        let mut f = ficha(OFICIO);
        f.clase = Some(ClaseDeUso::Formas);

        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();

        assert_eq!(error, ProblemaDeFicha::ClaseQueNoCasa("E03".into()));
    }

    #[test]
    fn la_familia_uso_sin_clase_se_rechaza() {
        let mut f = ficha(AUDITORIA);
        f.clase = None;

        assert_eq!(
            validar_ficha(&f, &presentes(&["Pedidos.cs"])),
            Err(ProblemaDeFicha::ClaseQueNoCasa("U01".into()))
        );
    }

    #[test]
    fn un_encargo_de_rubrica_sin_rubrica_se_rechaza() {
        let mut sin_rubrica = presentes(&[]);
        sin_rubrica.rubrica = false;

        let error = validar_ficha(&ficha(CRITERIO), &sin_rubrica).unwrap_err();

        assert_eq!(error.to_string(), "E10a: falta rubrica.md");
    }

    #[test]
    fn un_encargo_sin_enunciado_se_rechaza() {
        let mut sin_enunciado = presentes(&[]);
        sin_enunciado.enunciado = false;

        assert_eq!(
            validar_ficha(&ficha(OFICIO), &sin_enunciado),
            Err(ProblemaDeFicha::SinEnunciado("E03".into()))
        );
    }

    #[test]
    fn un_requisito_de_texto_necesita_un_solo_limite() {
        let mut f = ficha(OFICIO);
        f.texto[0].minimo = Some(1);

        let error = validar_ficha(&f, &presentes(&[])).unwrap_err();

        assert!(error.to_string().contains("«sin unwrap»"));
    }

    #[test]
    fn un_maximo_solo_mira_lo_anterior_a_la_marca() {
        let requisito = ficha(OFICIO).texto.remove(0);

        assert!(requisito.se_cumple_en("fn a() {}\n#[cfg(test)]\nx.unwrap();"));
        assert!(!requisito.se_cumple_en("x.unwrap();\n#[cfg(test)]"));
    }

    #[test]
    fn un_minimo_cuenta_las_apariciones_y_puede_ignorar_mayusculas() {
        let requisito = RequisitoDeTexto {
            nombre: "ventana".into(),
            patron: "OVER".into(),
            maximo: None,
            minimo: Some(2),
            antes_de: None,
            ignorar_mayusculas: true,
        };

        assert!(requisito.se_cumple_en("rank() over (...), sum(x) OVER (...)"));
        assert!(!requisito.se_cumple_en("rank() over (...)"));
    }

    fn encargo(texto: &str) -> Encargo {
        Encargo {
            ficha: ficha(texto),
            carpeta: PathBuf::new(),
        }
    }

    #[test]
    fn los_encargos_salen_ordenados_por_identificador() {
        let ordenados =
            ordenar_sin_repetidos(vec![encargo(LIMPIO), encargo(OFICIO), encargo(AUDITORIA)])
                .unwrap();

        let ids: Vec<&str> = ordenados.iter().map(|e| e.ficha.id.as_str()).collect();
        assert_eq!(ids, ["E03", "U01", "U05"]);
    }

    #[test]
    fn un_identificador_repetido_se_rechaza() {
        let error = ordenar_sin_repetidos(vec![encargo(OFICIO), encargo(OFICIO)]).unwrap_err();

        assert_eq!(error.to_string(), "el identificador E03 está repetido");
    }

    fn escribir(ruta: &Path, contenido: &str) {
        std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        std::fs::write(ruta, contenido).unwrap();
    }

    #[test]
    fn una_carpeta_sin_encargos_es_un_error() {
        let carpeta = tempfile::tempdir().unwrap();
        escribir(&carpeta.path().join("README.md"), "nada");

        let error = cargar_encargos(carpeta.path()).unwrap_err();

        assert!(error.to_string().contains("no hay ningún encargo"));
    }

    #[test]
    fn cargar_lee_las_subcarpetas_y_los_ficheros_de_partida_anidados() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let u01 = carpeta_temporal.path().join("U01");
        escribir(
            &u01.join(NOMBRE_FICHA),
            &AUDITORIA.replace("\"Pedidos.cs\"", "\"src/Pedidos.cs\""),
        );
        escribir(&u01.join(NOMBRE_ENUNCIADO), "Audita.");
        escribir(
            &u01.join(CARPETA_PARTIDA).join("src/Pedidos.cs"),
            "class X {}",
        );
        let e03 = carpeta_temporal.path().join("E03");
        escribir(&e03.join(NOMBRE_FICHA), OFICIO);
        escribir(&e03.join(NOMBRE_ENUNCIADO), "Escribe.");

        let encargos = cargar_encargos(carpeta_temporal.path()).unwrap();

        assert_eq!(encargos.len(), 2);
        assert_eq!(encargos[0].ficha.id, "E03");
        assert_eq!(encargos[1].carpeta, u01);
    }

    /// Una ficha con `con_la_referencia` solo se carga si está su entrega de referencia, en
    /// `referencia/` y con el nombre de `entrega`.
    #[test]
    fn con_la_referencia_hace_falta_la_entrega_de_referencia() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let e03 = carpeta_temporal.path().join("E03");
        let ficha = OFICIO.replace(
            "orden = \"cargo test caso\"",
            "orden = \"cargo test caso {semilla}\"\ncon_la_referencia = true",
        );
        escribir(&e03.join(NOMBRE_FICHA), &ficha);
        escribir(&e03.join(NOMBRE_ENUNCIADO), "Escribe.");
        escribir(&e03.join(CARPETA_REFERENCIA).join("otro.rs"), "x");

        let error = cargar_encargos(carpeta_temporal.path()).unwrap_err();
        assert!(error.to_string().contains("referencia"), "{error}");

        escribir(&e03.join(CARPETA_REFERENCIA).join("rangos.rs"), "x");
        let encargos = cargar_encargos(carpeta_temporal.path()).unwrap();
        assert!(encargos[0].ficha.necesita_la_referencia());
    }

    #[test]
    fn una_ficha_ilegible_dice_en_que_carpeta_esta() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let carpeta = carpeta_temporal.path().join("E99");
        escribir(&carpeta.join(NOMBRE_FICHA), "id = ");
        escribir(&carpeta.join(NOMBRE_ENUNCIADO), "x");

        let error = cargar_encargos(carpeta_temporal.path()).unwrap_err();

        assert!(error
            .to_string()
            .contains("la ficha de «E99» no se puede leer"));
    }

    /// Los encargos reales se publican desde el 12/11/2026, así que también el árbol público los
    /// carga. Un árbol sin ellos no tiene nada que cargar, y lo dice.
    #[test]
    fn los_encargos_reales_del_repositorio_se_cargan() {
        let carpeta = Path::new(env!("CARGO_MANIFEST_DIR")).join("evaluacion/banco/encargos");
        if !carpeta.is_dir() {
            eprintln!(
                "sin encargos en {}: un árbol sin el banco",
                carpeta.display()
            );
            return;
        }

        let encargos = cargar_encargos(&carpeta).unwrap();

        let que_cuentan: BTreeSet<&str> = encargos
            .iter()
            .map(|e| e.ficha.encargo_que_cuenta())
            .collect();
        assert_eq!(
            encargos.len(),
            17,
            "E01 a E09, tres variantes de E10 y U01 a U05"
        );
        assert_eq!(que_cuentan.len(), 15);
        // Lo que descarga va en [preparar]: compilar ya ejecuta el código del modelo, sin red.
        let con_preparacion: Vec<&str> = encargos
            .iter()
            .filter(|e| e.ficha.preparar.is_some())
            .map(|e| e.ficha.id.as_str())
            .collect();
        assert_eq!(con_preparacion, ["E04", "E06"]);
    }

    /// Sin pruebas ocultas, el código se valora leyéndolo con su
    /// rúbrica. Un encargo de código del banco sin ella se quedaría en «no evaluado».
    #[test]
    fn cada_encargo_de_codigo_del_repositorio_trae_su_rubrica() {
        let carpeta = Path::new(env!("CARGO_MANIFEST_DIR")).join("evaluacion/banco/encargos");
        if !carpeta.is_dir() {
            return;
        }

        let sin_rubrica: Vec<String> = cargar_encargos(&carpeta)
            .unwrap()
            .iter()
            .filter(|e| e.ficha.forma_de_puntuar() == Some(FormaDePuntuar::Comprobaciones))
            .filter(|e| !e.carpeta.join(NOMBRE_RUBRICA).is_file())
            .map(|e| e.ficha.id.clone())
            .collect();

        assert!(
            sin_rubrica.is_empty(),
            "sin {NOMBRE_RUBRICA}: {sin_rubrica:?}"
        );
    }
}
