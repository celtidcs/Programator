//! Las compilaciones de llama.cpp comprobadas con Programator: la de fábrica, que es la que instala
//! esta versión, y la lista `motor/compatibles.toml` de todas las que han pasado la comprobación
//! del motor.
//!
//! Este módulo solo decide: lee el texto de la lista, lo valida en la frontera y elige. Quien trae
//! el texto del disco o de la red es otro.
//!
//! La lista es la única fuente de la compilación: la leen también los guiones de preparación del
//! portable, línea a línea, y una prueba de este módulo comprueba que la constante de fábrica es la
//! misma que nombra el fichero.

pub mod fuentes;

use serde::Deserialize;
use std::fmt;

/// El texto de `motor/compatibles.toml` con que se compiló esta versión: lo que sabe Programator
/// sin red de las compilaciones comprobadas.
const LISTA_INCLUIDA: &str = include_str!("../../motor/compatibles.toml");

/// Lo que escribe `llama-server --version` delante del número de su compilación:
/// `version: %s (build %d, commit %s)`, en `llama_print_build_info`
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/common/build-info.cpp.in#L33). El motor de
/// fábrica contesta `version: 1.2.0-dev (build 13368, commit 7b923e60a)` (paquete de Linux para
/// CPU, 16/12/2026); la b12977 contestaba `version: 1.1.1-dev (build 12977, commit 1579b0254)` y
/// la b10993, `version: 0.4.1-dev (build 10993, commit 583926e3a)`.
const PREFIJO_DE_LA_VERSION: &str = "(build ";

/// La lista con que se compiló esta versión, ya validada; `None` si no vale, que una prueba
/// impide.
pub fn lista_incluida() -> Option<ListaDeCompatibles> {
    ListaDeCompatibles::leer(LISTA_INCLUIDA).ok()
}

/// La compilación de llama.cpp que instala esta versión de Programator: la que nombra `fabrica`
/// en `motor/compatibles.toml`, que es donde se cambia. La prueba
/// `la_constante_coincide_con_la_de_fabrica_del_fichero` falla si las dos no coinciden.
pub const COMPILACION_DEL_MOTOR_DE_FABRICA: &str = "b13368";

/// Caracteres hexadecimales de una huella SHA-256: 32 bytes, dos caracteres por byte
/// (FIPS 180-4, https://csrc.nist.gov/pubs/fips/180-4/upd1/final).
const LARGO_DE_LA_HUELLA: usize = 64;

/// La letra con que llama.cpp nombra sus compilaciones (`b10993`), en
/// https://github.com/ggml-org/llama.cpp/releases.
const PREFIJO_DE_COMPILACION: char = 'b';

/// La variante del motor: sistema, tarjeta y arquitectura de un juego de paquetes. Solo están las
/// que instalan los guiones de preparación; un motor de otra variante lo pone la persona a mano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variante {
    /// Windows con CUDA 12.4 en x86-64, la compilación que publica llama.cpp para Windows.
    WindowsCuda124X64,
    /// Linux con CUDA 12.8 en x86-64, la que publica llama.cpp para Ubuntu.
    LinuxCuda128X64,
}

impl Variante {
    /// Todas las variantes, para recorrerlas.
    pub const TODAS: [Variante; 2] = [Variante::WindowsCuda124X64, Variante::LinuxCuda128X64];

    /// El nombre con que se escribe en `motor/compatibles.toml` y en `herramientas/motor.toml`.
    pub fn nombre(self) -> &'static str {
        match self {
            Variante::WindowsCuda124X64 => "windows-cuda-12.4-x64",
            Variante::LinuxCuda128X64 => "linux-cuda-12.8-x64",
        }
    }

    /// La variante de un nombre, o `None` si no es ninguna de las conocidas.
    pub fn desde_nombre(nombre: &str) -> Option<Variante> {
        Variante::TODAS
            .into_iter()
            .find(|variante| variante.nombre() == nombre)
    }
}

/// El número de una compilación de llama.cpp (`b10993` es la 10993). Se compara por número: como
/// texto, `b9999` saldría más nueva que `b10000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NumeroDeCompilacion(u32);

impl NumeroDeCompilacion {
    /// Lee `bNNNNN`; `None` si no tiene esa forma.
    pub fn desde_texto(texto: &str) -> Option<NumeroDeCompilacion> {
        let cifras = texto.strip_prefix(PREFIJO_DE_COMPILACION)?;
        if cifras.is_empty() || !cifras.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        cifras.parse().ok().map(NumeroDeCompilacion)
    }

    /// Lee la línea de `llama-server --version` (`version: 0.4.1-dev (build 10993, commit
    /// 583926e3a)`); `None` si no trae el número.
    pub fn de_la_version(linea: &str) -> Option<NumeroDeCompilacion> {
        let (_, resto) = linea.split_once(PREFIJO_DE_LA_VERSION)?;
        let cifras: String = resto.chars().take_while(char::is_ascii_digit).collect();
        if cifras.is_empty() {
            return None;
        }
        cifras.parse().ok().map(NumeroDeCompilacion)
    }
}

impl fmt::Display for NumeroDeCompilacion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIJO_DE_COMPILACION}{}", self.0)
    }
}

/// La versión MAYOR.MENOR.PARCHE de Programator con que se comprobó una compilación. Solo cuentan
/// la mayor y la menor: una compilación vale para todos los parches de su versión. Se ordenan por
/// la mayor y luego por la menor: la más antigua es la menor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct VersionDeProgramator {
    mayor: u32,
    menor: u32,
}

impl VersionDeProgramator {
    /// La serie `MAYOR.MENOR`, para nombrar en el código una serie fija.
    pub const fn de_la_serie(mayor: u32, menor: u32) -> VersionDeProgramator {
        VersionDeProgramator { mayor, menor }
    }

    /// Lee `MAYOR.MENOR.PARCHE`, con o sin un sufijo `-algo` detrás del parche (Semantic
    /// Versioning 2.0.0, https://semver.org/lang/es/); `None` si no tiene esa forma.
    pub fn desde_texto(texto: &str) -> Option<VersionDeProgramator> {
        let nucleo = texto.split_once('-').map_or(texto, |(nucleo, _)| nucleo);
        let mut partes = nucleo.split('.');
        let numero = |parte: Option<&str>| -> Option<u32> {
            let parte = parte?;
            if parte.is_empty() || !parte.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parte.parse().ok()
        };
        let mayor = numero(partes.next())?;
        let menor = numero(partes.next())?;
        numero(partes.next())?;
        if partes.next().is_some() {
            return None;
        }
        Some(VersionDeProgramator { mayor, menor })
    }

    /// Si es de la misma versión MAYOR.MENOR que `otra`.
    pub fn misma_serie_que(self, otra: VersionDeProgramator) -> bool {
        self.mayor == otra.mayor && self.menor == otra.menor
    }

    /// La primera versión de su serie, `MAYOR.MENOR.0`, como texto: la que se escribe en la ficha
    /// de una descarga para decir con qué serie se comprobó, porque el parche no cuenta.
    pub fn primera_de_la_serie(self) -> String {
        format!("{}.{}.0", self.mayor, self.menor)
    }
}

/// Un fichero de la publicación de una compilación en GitHub. Invariante: el nombre es un nombre de
/// fichero sin carpetas, la huella son 64 caracteres hexadecimales en minúscula y los bytes no son
/// cero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paquete {
    variante: Variante,
    nombre: String,
    sha256: String,
    bytes: u64,
}

impl Paquete {
    /// La variante que lo usa.
    pub fn variante(&self) -> Variante {
        self.variante
    }
    /// El nombre del fichero en la publicación.
    pub fn nombre(&self) -> &str {
        &self.nombre
    }
    /// Su huella SHA-256, en hexadecimal y minúscula.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    /// Su tamaño exacto en bytes.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// Una compilación aceptada, con lo que reconoce y sus paquetes. Invariante: tiene al menos un
/// paquete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compilacion {
    version: NumeroDeCompilacion,
    fecha: String,
    programator: VersionDeProgramator,
    /// Las demás versiones con que se comprobó (`tambien_comprobada_con`), además de
    /// `programator`.
    tambien_comprobada_con: Vec<VersionDeProgramator>,
    arquitecturas: Vec<String>,
    pre_tokenizadores: Vec<String>,
    paquetes: Vec<Paquete>,
}

impl Compilacion {
    /// Su número.
    pub fn version(&self) -> NumeroDeCompilacion {
        self.version
    }
    /// La fecha de su publicación, `AAAA-MM-DD`.
    pub fn fecha(&self) -> &str {
        &self.fecha
    }
    /// La versión de Programator con que se comprobó.
    pub fn programator(&self) -> VersionDeProgramator {
        self.programator
    }
    /// La más antigua de las versiones con que se comprobó (la de `programator` o una de
    /// `tambien_comprobada_con`) que no sea anterior a la serie de `desde`; `None` si todas lo
    /// son.
    pub fn la_version_mas_antigua_desde(
        &self,
        desde: VersionDeProgramator,
    ) -> Option<VersionDeProgramator> {
        std::iter::once(self.programator)
            .chain(self.tambien_comprobada_con.iter().copied())
            .filter(|version| *version >= desde)
            .min()
    }
    /// Si se comprobó con alguna versión de la serie MAYOR.MENOR de `version`: la de
    /// `programator` o una de `tambien_comprobada_con`.
    pub fn comprobada_con_la_serie_de(&self, version: VersionDeProgramator) -> bool {
        std::iter::once(&self.programator)
            .chain(&self.tambien_comprobada_con)
            .any(|comprobada| comprobada.misma_serie_que(version))
    }
    /// Si reconoce la arquitectura `nombre` (`general.architecture` de la cabecera GGUF).
    pub fn reconoce_arquitectura(&self, nombre: &str) -> bool {
        self.arquitecturas.iter().any(|a| a == nombre)
    }
    /// Si reconoce el pre-tokenizador `nombre` (`tokenizer.ggml.pre` de la cabecera GGUF).
    pub fn reconoce_pre_tokenizador(&self, nombre: &str) -> bool {
        self.pre_tokenizadores.iter().any(|p| p == nombre)
    }
    /// Las arquitecturas que reconoce, en el orden del fichero.
    pub fn arquitecturas(&self) -> &[String] {
        &self.arquitecturas
    }
    /// Los pre-tokenizadores que reconoce, en el orden del fichero.
    pub fn pre_tokenizadores(&self) -> &[String] {
        &self.pre_tokenizadores
    }
    /// Los paquetes de `variante`, en el orden del fichero; vacío si no la publica.
    pub fn paquetes_de(&self, variante: Variante) -> Vec<&Paquete> {
        self.paquetes
            .iter()
            .filter(|paquete| paquete.variante == variante)
            .collect()
    }
}

/// La lista entera, ya validada. Invariante: la compilación de fábrica tiene entrada y ninguna
/// compilación se repite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListaDeCompatibles {
    fabrica: NumeroDeCompilacion,
    compilaciones: Vec<Compilacion>,
}

/// Por qué no vale el texto de una lista. Cada variante nombra la entrada que falla.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListaInvalida {
    #[error("la lista de compilaciones no es un TOML válido: {0}")]
    SintaxisToml(String),
    #[error("«{0}» no es un número de compilación de llama.cpp (se espera la forma b10993)")]
    NumeroDeCompilacion(String),
    #[error("la compilación de fábrica {0} no tiene entrada en la lista")]
    FabricaSinEntrada(String),
    #[error("la compilación {0} aparece dos veces en la lista")]
    Repetida(String),
    #[error("la compilación {compilacion} dice «{texto}» como versión de Programator (se espera MAYOR.MENOR.PARCHE)")]
    VersionDeProgramator { compilacion: String, texto: String },
    #[error("la compilación {compilacion} dice «{texto}» como fecha (se espera AAAA-MM-DD)")]
    Fecha { compilacion: String, texto: String },
    #[error("la compilación {0} no tiene paquetes")]
    SinPaquetes(String),
    #[error("la compilación {0} no dice qué arquitecturas reconoce")]
    SinArquitecturas(String),
    #[error("la compilación {0} no dice qué pre-tokenizadores reconoce")]
    SinPreTokenizadores(String),
    #[error("el paquete «{nombre}» de {compilacion} no tiene un nombre de fichero válido")]
    NombreDePaquete { compilacion: String, nombre: String },
    #[error("el paquete «{nombre}» de {compilacion} no tiene una huella SHA-256 de 64 caracteres hexadecimales")]
    Huella { compilacion: String, nombre: String },
    #[error("el paquete «{nombre}» de {compilacion} dice pesar 0 bytes")]
    BytesCero { compilacion: String, nombre: String },
}

impl ListaDeCompatibles {
    /// Lee y valida el texto de `motor/compatibles.toml`. Las claves que no conoce se ignoran, para
    /// que una lista escrita por una versión más nueva siga valiendo aquí.
    pub fn leer(texto: &str) -> Result<ListaDeCompatibles, ListaInvalida> {
        let cruda: ListaCruda = toml::from_str(texto)
            .map_err(|fallo| ListaInvalida::SintaxisToml(fallo.to_string()))?;
        let fabrica = numero_de_compilacion(&cruda.fabrica)?;
        let mut compilaciones: Vec<Compilacion> = Vec::with_capacity(cruda.compilacion.len());
        for entrada in cruda.compilacion {
            let compilacion = validar_compilacion(entrada)?;
            if compilaciones
                .iter()
                .any(|ya| ya.version == compilacion.version)
            {
                return Err(ListaInvalida::Repetida(compilacion.version.to_string()));
            }
            compilaciones.push(compilacion);
        }
        if !compilaciones.iter().any(|c| c.version == fabrica) {
            return Err(ListaInvalida::FabricaSinEntrada(fabrica.to_string()));
        }
        Ok(ListaDeCompatibles {
            fabrica,
            compilaciones,
        })
    }

    /// La compilación de fábrica de la lista. Siempre está: `leer` rechaza la lista que no la trae.
    pub fn de_fabrica(&self) -> Option<&Compilacion> {
        self.compilaciones
            .iter()
            .find(|compilacion| compilacion.version == self.fabrica)
    }

    /// La entrada de la compilación `numero`, si está en la lista.
    pub fn compilacion(&self, numero: NumeroDeCompilacion) -> Option<&Compilacion> {
        self.compilaciones
            .iter()
            .find(|compilacion| compilacion.version == numero)
    }

    /// Todas las compilaciones de la lista, en su orden.
    pub fn compilaciones(&self) -> &[Compilacion] {
        &self.compilaciones
    }

    /// La compilación más nueva que se comprobó con la misma versión MAYOR.MENOR que `version`
    /// (en `programator` o en `tambien_comprobada_con`) y
    /// que publica paquetes de `variante`. `None` si no hay ninguna: Programator se queda con la
    /// que trae.
    pub fn la_mas_nueva_para(
        &self,
        version: VersionDeProgramator,
        variante: Variante,
    ) -> Option<&Compilacion> {
        self.compilaciones
            .iter()
            .filter(|compilacion| compilacion.comprobada_con_la_serie_de(version))
            .filter(|compilacion| !compilacion.paquetes_de(variante).is_empty())
            .max_by_key(|compilacion| compilacion.version)
    }
}

/// La lista tal como viene en el TOML, antes de validarla. Sin `deny_unknown_fields` a propósito:
/// la lista se lee también de la rama principal del repositorio, y una versión más nueva de
/// Programator puede haberle añadido claves.
#[derive(Debug, Deserialize)]
struct ListaCruda {
    fabrica: String,
    #[serde(default)]
    compilacion: Vec<CompilacionCruda>,
}

#[derive(Debug, Deserialize)]
struct CompilacionCruda {
    version: String,
    fecha: String,
    programator: String,
    /// Opcional: las versiones de una entrada anterior a la 1.7.0 no la traen, y las anteriores la
    /// ignoran, así que una compilación anotada con una serie sigue valiendo para ella.
    #[serde(default)]
    tambien_comprobada_con: Vec<String>,
    arquitecturas: Vec<String>,
    /// Obligatoria, como `arquitecturas`, pero leída como opción: así la clave ausente se rechaza
    /// con `SinPreTokenizadores`, que nombra la compilación, y no con un fallo genérico del TOML.
    pre_tokenizadores: Option<Vec<String>>,
    #[serde(default)]
    paquete: Vec<PaqueteCrudo>,
}

#[derive(Debug, Deserialize)]
struct PaqueteCrudo {
    variante: String,
    nombre: String,
    sha256: String,
    bytes: u64,
}

fn numero_de_compilacion(texto: &str) -> Result<NumeroDeCompilacion, ListaInvalida> {
    NumeroDeCompilacion::desde_texto(texto)
        .ok_or_else(|| ListaInvalida::NumeroDeCompilacion(texto.to_string()))
}

/// Una entrada de la lista, con cada campo comprobado en la frontera.
fn validar_compilacion(cruda: CompilacionCruda) -> Result<Compilacion, ListaInvalida> {
    let version = numero_de_compilacion(&cruda.version)?;
    let nombre = version.to_string();
    let version_de = |texto: &String| {
        VersionDeProgramator::desde_texto(texto).ok_or_else(|| {
            ListaInvalida::VersionDeProgramator {
                compilacion: nombre.clone(),
                texto: texto.clone(),
            }
        })
    };
    let programator = version_de(&cruda.programator)?;
    let tambien_comprobada_con = cruda
        .tambien_comprobada_con
        .iter()
        .map(version_de)
        .collect::<Result<Vec<_>, _>>()?;
    if !es_fecha(&cruda.fecha) {
        return Err(ListaInvalida::Fecha {
            compilacion: nombre,
            texto: cruda.fecha,
        });
    }
    if cruda.arquitecturas.is_empty() {
        return Err(ListaInvalida::SinArquitecturas(nombre));
    }
    // Sin pre-tokenizadores, todo modelo que nombra el suyo saldría «el motor no lo carga».
    let pre_tokenizadores = match cruda.pre_tokenizadores {
        Some(pre_tokenizadores) if !pre_tokenizadores.is_empty() => pre_tokenizadores,
        _ => return Err(ListaInvalida::SinPreTokenizadores(nombre)),
    };
    if cruda.paquete.is_empty() {
        return Err(ListaInvalida::SinPaquetes(nombre));
    }
    // Un paquete de una variante que esta versión no conoce se deja fuera, sin invalidar la lista:
    // la de la rama principal puede traer variantes que añadió una versión más nueva.
    let paquetes = cruda
        .paquete
        .into_iter()
        .filter_map(|paquete| {
            let variante = Variante::desde_nombre(&paquete.variante)?;
            Some(validar_paquete(&nombre, variante, paquete))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Compilacion {
        version,
        fecha: cruda.fecha,
        programator,
        tambien_comprobada_con,
        arquitecturas: cruda.arquitecturas,
        pre_tokenizadores,
        paquetes,
    })
}

/// Un paquete, con su nombre, su huella y su tamaño comprobados. El nombre se compone luego en una
/// dirección y en una ruta del disco: no puede llevar carpetas ni subir de nivel.
fn validar_paquete(
    compilacion: &str,
    variante: Variante,
    crudo: PaqueteCrudo,
) -> Result<Paquete, ListaInvalida> {
    if !es_nombre_de_fichero(&crudo.nombre) {
        return Err(ListaInvalida::NombreDePaquete {
            compilacion: compilacion.to_string(),
            nombre: crudo.nombre,
        });
    }
    if crudo.sha256.len() != LARGO_DE_LA_HUELLA
        || !crudo.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(ListaInvalida::Huella {
            compilacion: compilacion.to_string(),
            nombre: crudo.nombre,
        });
    }
    if crudo.bytes == 0 {
        return Err(ListaInvalida::BytesCero {
            compilacion: compilacion.to_string(),
            nombre: crudo.nombre,
        });
    }
    Ok(Paquete {
        variante,
        nombre: crudo.nombre,
        sha256: crudo.sha256.to_ascii_lowercase(),
        bytes: crudo.bytes,
    })
}

/// Los caracteres que no puede llevar el nombre de un paquete: los separadores de carpeta y `:`,
/// que en Windows nombra una unidad (`C:x.zip` es `x.zip` en la carpeta actual de `C:`) o un flujo
/// alternativo del fichero.
const PROHIBIDOS_EN_UN_NOMBRE: [char; 3] = ['/', '\\', ':'];

/// Un nombre de fichero suelto: sin separadores de carpeta, sin `:`, sin `..` y no vacío.
fn es_nombre_de_fichero(nombre: &str) -> bool {
    !nombre.is_empty() && !nombre.contains(PROHIBIDOS_EN_UN_NOMBRE) && !nombre.contains("..")
}

/// `AAAA-MM-DD`, con cifras donde tiene que haberlas. No comprueba el calendario: la fecha solo se
/// muestra.
fn es_fecha(texto: &str) -> bool {
    let bytes = texto.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const HUELLA: &str = "525111b022813aca68e8a16dfdb95b26f113dc232348bcab621211dff73efaf3";

    /// Una entrada con un paquete de cada variante, o solo de las que se pidan.
    fn entrada(version: &str, programator: &str, variantes: &[&str]) -> String {
        let mut texto = format!(
            "[[compilacion]]\nversion = \"{version}\"\nfecha = \"2026-09-16\"\n\
             programator = \"{programator}\"\narquitecturas = [\"llama\", \"qwen4exp\"]\n\
             pre_tokenizadores = [\"qwen2\"]\n"
        );
        for variante in variantes {
            texto.push_str(&format!(
                "[[compilacion.paquete]]\nvariante = \"{variante}\"\n\
                 nombre = \"llama-{version}-{variante}.zip\"\nsha256 = \"{HUELLA}\"\nbytes = 10\n"
            ));
        }
        texto
    }

    const LAS_DOS: [&str; 2] = ["windows-cuda-12.4-x64", "linux-cuda-12.8-x64"];

    fn lista(fabrica: &str, entradas: &[String]) -> String {
        format!("fabrica = \"{fabrica}\"\n{}", entradas.join("\n"))
    }

    fn version(texto: &str) -> VersionDeProgramator {
        VersionDeProgramator::desde_texto(texto).unwrap()
    }

    #[test]
    fn una_lista_valida_se_lee_con_sus_paquetes() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)]);
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let fabrica = leida.de_fabrica().unwrap();
        assert_eq!(fabrica.version().to_string(), "b100");
        assert_eq!(fabrica.fecha(), "2026-09-16");
        assert!(fabrica.reconoce_arquitectura("qwen4exp"));
        assert!(!fabrica.reconoce_arquitectura("qwen5"));
        assert!(fabrica.reconoce_pre_tokenizador("qwen2"));
        assert!(!fabrica.reconoce_pre_tokenizador("qwen4"));
        let windows = fabrica.paquetes_de(Variante::WindowsCuda124X64);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].nombre(), "llama-b100-windows-cuda-12.4-x64.zip");
        assert_eq!(windows[0].sha256(), HUELLA);
        assert_eq!(windows[0].bytes(), 10);
        assert_eq!(windows[0].variante(), Variante::WindowsCuda124X64);
    }

    #[test]
    fn la_huella_se_guarda_en_minuscula() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)])
            .replace(HUELLA, &HUELLA.to_uppercase());
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let paquetes = leida
            .de_fabrica()
            .unwrap()
            .paquetes_de(Variante::LinuxCuda128X64);
        assert_eq!(paquetes[0].sha256(), HUELLA);
    }

    #[test]
    fn una_huella_que_no_son_64_hexadecimales_se_rechaza() {
        let base = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)]);
        let corta = base.replace(HUELLA, &HUELLA[1..]);
        let larga = base.replace(HUELLA, &format!("{HUELLA}0"));
        let no_hex = base.replace(HUELLA, &format!("g{}", &HUELLA[1..]));
        for texto in [corta, larga, no_hex] {
            assert!(matches!(
                ListaDeCompatibles::leer(&texto),
                Err(ListaInvalida::Huella { .. })
            ));
        }
    }

    #[test]
    fn un_paquete_de_cero_bytes_se_rechaza() {
        let texto =
            lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)]).replace("bytes = 10", "bytes = 0");
        assert!(matches!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::BytesCero { .. })
        ));
    }

    /// Un paquete de una variante que no se conoce se ignora, sin invalidar la lista: una versión
    /// más nueva puede haber añadido variantes a la de la rama principal.
    #[test]
    fn una_variante_desconocida_se_ignora_sin_invalidar_la_lista() {
        let texto = lista(
            "b100",
            &[entrada(
                "b100",
                "1.5.0",
                &["windows-vulkan-x64", "linux-cuda-12.8-x64"],
            )],
        );
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let fabrica = leida.de_fabrica().unwrap();
        assert_eq!(fabrica.paquetes_de(Variante::LinuxCuda128X64).len(), 1);
        assert!(fabrica.paquetes_de(Variante::WindowsCuda124X64).is_empty());
        // Solo con variantes desconocidas, la compilación sigue diciendo qué reconoce.
        let solo_nuevas = lista("b100", &[entrada("b100", "1.5.0", &["windows-vulkan-x64"])]);
        let leida = ListaDeCompatibles::leer(&solo_nuevas).unwrap();
        assert!(leida.de_fabrica().unwrap().reconoce_arquitectura("llama"));
    }

    #[test]
    fn un_nombre_de_paquete_con_carpetas_se_rechaza() {
        let base = lista(
            "b100",
            &[entrada("b100", "1.5.0", &["linux-cuda-12.8-x64"])],
        );
        let nombre = "llama-b100-linux-cuda-12.8-x64.zip";
        // La barra invertida va doble porque el TOML la lee como escape: `a\\b.zip` es `a\b.zip`.
        for malo in [
            "../x.zip",
            "a/b.zip",
            "a\\\\b.zip",
            "..",
            "",
            "C:x.zip",
            "x.zip:flujo",
        ] {
            let texto = base.replace(nombre, malo);
            assert!(
                matches!(
                    ListaDeCompatibles::leer(&texto),
                    Err(ListaInvalida::NombreDePaquete { .. })
                ),
                "{malo}"
            );
        }
    }

    #[test]
    fn la_fabrica_sin_entrada_se_rechaza() {
        let texto = lista("b200", &[entrada("b100", "1.5.0", &LAS_DOS)]);
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::FabricaSinEntrada("b200".into()))
        );
    }

    #[test]
    fn un_numero_de_compilacion_mal_escrito_se_rechaza() {
        // «b+1» lo aceptaría `parse` de Rust, que admite el signo.
        for malo in ["10993", "bx", "b", "b-1", "B100", "b+1"] {
            let texto = lista(malo, &[entrada(malo, "1.5.0", &LAS_DOS)]);
            assert_eq!(
                ListaDeCompatibles::leer(&texto),
                Err(ListaInvalida::NumeroDeCompilacion(malo.into())),
                "{malo}"
            );
        }
    }

    #[test]
    fn una_compilacion_repetida_se_rechaza() {
        let texto = lista(
            "b100",
            &[
                entrada("b100", "1.5.0", &LAS_DOS),
                entrada("b100", "1.6.0", &LAS_DOS),
            ],
        );
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::Repetida("b100".into()))
        );
    }

    #[test]
    fn una_version_de_programator_o_una_fecha_mal_escritas_se_rechazan() {
        let texto = lista("b100", &[entrada("b100", "1.5", &LAS_DOS)]);
        assert!(matches!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::VersionDeProgramator { .. })
        ));
        for mala in ["16/09/2026", "2026x09x16", "2026-0a-16"] {
            let texto =
                lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)]).replace("2026-09-16", mala);
            assert!(
                matches!(
                    ListaDeCompatibles::leer(&texto),
                    Err(ListaInvalida::Fecha { .. })
                ),
                "{mala}"
            );
        }
    }

    #[test]
    fn una_compilacion_sin_paquetes_o_sin_arquitecturas_se_rechaza() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &[])]);
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::SinPaquetes("b100".into()))
        );
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)])
            .replace("[\"llama\", \"qwen4exp\"]", "[]");
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::SinArquitecturas("b100".into()))
        );
    }

    /// Una compilación sin pre-tokenizadores haría que todo modelo con `tokenizer.ggml.pre`
    /// saliera «el motor no lo carga»: la lista entera se rechaza, como sin arquitecturas.
    #[test]
    fn una_compilacion_con_los_pre_tokenizadores_vacios_se_rechaza() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)])
            .replace("pre_tokenizadores = [\"qwen2\"]", "pre_tokenizadores = []");
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::SinPreTokenizadores("b100".into()))
        );
    }

    #[test]
    fn una_compilacion_sin_la_clave_de_pre_tokenizadores_se_rechaza() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)])
            .replace("pre_tokenizadores = [\"qwen2\"]\n", "");
        assert!(!texto.contains("pre_tokenizadores"));
        assert_eq!(
            ListaDeCompatibles::leer(&texto),
            Err(ListaInvalida::SinPreTokenizadores("b100".into()))
        );
    }

    /// El texto del error nombra la compilación, para que quien lea el registro sepa qué entrada
    /// de la lista falla.
    #[test]
    fn el_error_sin_pre_tokenizadores_nombra_la_compilacion() {
        let texto = ListaInvalida::SinPreTokenizadores("b13368".into()).to_string();
        assert!(texto.contains("b13368"), "{texto}");
        assert!(texto.contains("pre-tokenizadores"), "{texto}");
    }

    #[test]
    fn un_toml_roto_se_rechaza() {
        assert!(matches!(
            ListaDeCompatibles::leer("fabrica = "),
            Err(ListaInvalida::SintaxisToml(_))
        ));
    }

    #[test]
    fn las_claves_que_no_se_conocen_se_ignoran() {
        let texto = lista("b100", &[entrada("b100", "1.5.0", &LAS_DOS)])
            .replace("fecha = ", "nota = \"de una versión futura\"\nfecha = ");
        assert!(ListaDeCompatibles::leer(&texto).is_ok());
    }

    #[test]
    fn se_elige_la_mas_nueva_de_la_misma_mayor_menor_y_con_la_variante() {
        let texto = lista(
            "b100",
            &[
                entrada("b100", "1.5.0", &LAS_DOS),
                entrada("b9999", "1.6.0", &LAS_DOS),
                entrada("b10000", "1.6.3", &["windows-cuda-12.4-x64"]),
                entrada("b20000", "1.7.0", &LAS_DOS),
            ],
        );
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let elegida = |v: &str, variante| {
            leida
                .la_mas_nueva_para(version(v), variante)
                .map(|c| c.version().to_string())
        };
        assert_eq!(
            elegida("1.6.1", Variante::WindowsCuda124X64).as_deref(),
            Some("b10000"),
            "por número, no como texto"
        );
        assert_eq!(
            elegida("1.6.1", Variante::LinuxCuda128X64).as_deref(),
            Some("b9999"),
            "solo las que publican la variante"
        );
        assert_eq!(
            elegida("1.5.7-rc.1", Variante::LinuxCuda128X64).as_deref(),
            Some("b100")
        );
        assert_eq!(elegida("1.8.0", Variante::LinuxCuda128X64), None);
        assert_eq!(elegida("2.6.0", Variante::LinuxCuda128X64), None);
    }

    /// Una entrada comprobada con dos series vale para las dos, y para ninguna más; un valor mal
    /// escrito en `tambien_comprobada_con` invalida la lista, como en `programator`.
    #[test]
    fn una_entrada_comprobada_tambien_con_otra_serie_vale_para_las_dos() {
        let con_las_dos = entrada("b200", "1.6.0", &LAS_DOS).replace(
            "programator = \"1.6.0\"\n",
            "programator = \"1.6.0\"\ntambien_comprobada_con = [\"1.7.0\"]\n",
        );
        let texto = lista("b100", &[entrada("b100", "1.6.0", &LAS_DOS), con_las_dos]);
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let elegida = |v: &str| {
            leida
                .la_mas_nueva_para(version(v), Variante::LinuxCuda128X64)
                .map(|c| c.version().to_string())
        };
        assert_eq!(elegida("1.6.2").as_deref(), Some("b200"));
        assert_eq!(elegida("1.7.0").as_deref(), Some("b200"));
        assert_eq!(elegida("1.8.0"), None);

        let mal = texto.replace("[\"1.7.0\"]", "[\"1.7\"]");
        assert!(matches!(
            ListaDeCompatibles::leer(&mal),
            Err(ListaInvalida::VersionDeProgramator { texto, .. }) if texto == "1.7"
        ));
    }

    /// La más antigua desde una serie cuenta la de `programator` y las de
    /// `tambien_comprobada_con`, la propia serie incluida, y pasa por alto las anteriores. Compara
    /// por número: la 1.10 no es anterior a la 1.6 ni a la 1.9, aunque como texto lo sería, y la
    /// 2.0 no es anterior a la 1.11, aunque su menor sea más baja.
    #[test]
    fn la_version_mas_antigua_desde_una_serie_pasa_por_alto_las_anteriores() {
        let comprobada_con = |programator: &str, tambien: &str| {
            let con_tambien = entrada("b200", programator, &LAS_DOS).replace(
                &format!("programator = \"{programator}\"\n"),
                &format!("programator = \"{programator}\"\ntambien_comprobada_con = [{tambien}]\n"),
            );
            ListaDeCompatibles::leer(&lista("b200", &[con_tambien])).unwrap()
        };
        let mas_antigua = |lista: &ListaDeCompatibles, desde: &str| {
            lista
                .de_fabrica()
                .unwrap()
                .la_version_mas_antigua_desde(version(desde))
                .map(VersionDeProgramator::primera_de_la_serie)
        };
        let c = comprobada_con("1.7.0", "\"1.5.0\", \"1.6.0\"");
        assert_eq!(mas_antigua(&c, "1.6.0").as_deref(), Some("1.6.0"));
        assert_eq!(mas_antigua(&c, "1.5.0").as_deref(), Some("1.5.0"));
        assert_eq!(mas_antigua(&c, "1.7.4").as_deref(), Some("1.7.0"));
        assert_eq!(mas_antigua(&c, "1.8.0"), None);
        let primero_la_1_6 = comprobada_con("1.6.0", "\"1.7.0\"");
        assert_eq!(
            mas_antigua(&primero_la_1_6, "1.6.0").as_deref(),
            Some("1.6.0")
        );
        let sola = comprobada_con("1.7.0", "");
        assert_eq!(mas_antigua(&sola, "1.6.0").as_deref(), Some("1.7.0"));
        let con_dos_cifras = comprobada_con("2.0.0", "\"1.10.0\"");
        assert_eq!(
            mas_antigua(&con_dos_cifras, "1.6.0").as_deref(),
            Some("1.10.0")
        );
        assert_eq!(
            mas_antigua(&con_dos_cifras, "1.11.0").as_deref(),
            Some("2.0.0")
        );
        let una_y_dos_cifras = comprobada_con("1.10.0", "\"1.9.0\"");
        assert_eq!(
            mas_antigua(&una_y_dos_cifras, "1.6.0").as_deref(),
            Some("1.9.0")
        );
    }

    /// Las versiones se ordenan por número, primero la mayor y luego la menor: una mayor nueva va
    /// después de cualquier menor de la anterior, y la 1.10 va después de la 1.9, aunque como
    /// texto iría antes. El parche no cuenta.
    #[test]
    fn las_versiones_se_ordenan_por_la_mayor_y_luego_por_la_menor_como_numeros() {
        for (antes, despues) in [
            ("1.9.0", "1.10.0"),
            ("1.10.0", "2.0.0"),
            ("1.99.0", "2.0.0"),
            ("1.6.9", "1.7.0"),
            ("2.0.0", "2.1.0"),
        ] {
            assert!(version(antes) < version(despues), "{antes} < {despues}");
            assert!(version(despues) > version(antes), "{despues} > {antes}");
        }
        assert_eq!(
            version("1.6.0").cmp(&version("1.6.7")),
            std::cmp::Ordering::Equal
        );
        let mas_antigua = [version("2.0.0"), version("1.10.0"), version("1.9.3")]
            .into_iter()
            .min()
            .map(VersionDeProgramator::primera_de_la_serie);
        assert_eq!(mas_antigua.as_deref(), Some("1.9.0"));
    }

    /// Una versión son tres números, solo con cifras y que quepan; el sufijo empieza en el primer
    /// guion. La mayor y la menor se conservan cada una en su sitio.
    #[test]
    fn una_version_son_tres_numeros_y_un_sufijo() {
        for mala in [
            "",
            "1",
            "1.6.x",
            "1.6.",
            "1..0",
            ".6.0",
            "+1.6.0",
            "1.+6.0",
            "1.6.+0",
            "1.6.0.",
            "1.6.0.1",
            "4294967296.6.0",
            "1.4294967296.0",
            "1.6.4294967296",
            "-1.6.0",
        ] {
            assert_eq!(VersionDeProgramator::desde_texto(mala), None, "{mala}");
        }
        for (texto, serie) in [("1.6.0-rc-1", "1.6.0"), ("2.11.3-a.1-b.2", "2.11.0")] {
            assert_eq!(version(texto).primera_de_la_serie(), serie, "{texto}");
        }
        assert_eq!(VersionDeProgramator::de_la_serie(2, 11), version("2.11.0"));
        assert_eq!(
            VersionDeProgramator::de_la_serie(2, 11).primera_de_la_serie(),
            "2.11.0"
        );
    }

    /// La serie es la mayor y la menor juntas: ni una sola de las dos, ni un orden entre ellas. Y
    /// una menor de tres cifras no pasa por encima de la mayor.
    #[test]
    fn la_serie_es_la_mayor_y_la_menor() {
        for (una, otra) in [("1.6.0", "2.6.0"), ("1.6.0", "1.7.0"), ("1.7.0", "2.6.0")] {
            assert!(!version(una).misma_serie_que(version(otra)), "{una} {otra}");
            assert!(!version(otra).misma_serie_que(version(una)), "{otra} {una}");
            assert_ne!(version(una), version(otra));
        }
        assert!(version("1.6.0").misma_serie_que(version("1.6.7")));
        assert!(version("1.100.0") < version("2.0.0"));
        assert_eq!(
            version("1.100.0").cmp(&version("2.0.0")),
            std::cmp::Ordering::Less
        );
    }

    /// La más antigua desde una serie, con otra mayor y con más de dos versiones en
    /// `tambien_comprobada_con`: cuentan todas, en el orden que sea.
    #[test]
    fn la_mas_antigua_desde_mira_todas_las_series_y_la_mayor_primero() {
        let comprobada_con = |programator: &str, tambien: &str| {
            let con_tambien = entrada("b200", programator, &LAS_DOS).replace(
                &format!("programator = \"{programator}\"\n"),
                &format!("programator = \"{programator}\"\ntambien_comprobada_con = [{tambien}]\n"),
            );
            ListaDeCompatibles::leer(&lista("b200", &[con_tambien])).unwrap()
        };
        for (programator, tambien, desde, esperada) in [
            ("2.0.0", "\"1.10.0\"", "2.0.0", "2.0.0"),
            ("2.0.0", "\"1.100.0\"", "1.6.0", "1.100.0"),
            ("2.0.0", "\"1.7.0\"", "1.100.0", "2.0.0"),
            ("2.0.0", "\"1.100.0\"", "2.0.0", "2.0.0"),
            ("1.9.0", "\"1.8.0\", \"1.7.0\", \"1.6.0\"", "1.6.0", "1.6.0"),
        ] {
            let lista = comprobada_con(programator, tambien);
            assert_eq!(
                lista
                    .de_fabrica()
                    .unwrap()
                    .la_version_mas_antigua_desde(version(desde))
                    .map(VersionDeProgramator::primera_de_la_serie)
                    .as_deref(),
                Some(esperada),
                "{programator} {tambien} desde {desde}"
            );
        }
    }

    #[test]
    fn el_numero_de_compilacion_y_la_version_se_leen() {
        assert_eq!(
            NumeroDeCompilacion::desde_texto("b10993").map(|n| n.to_string()),
            Some("b10993".to_string())
        );
        assert!(
            NumeroDeCompilacion::desde_texto("b9999") < NumeroDeCompilacion::desde_texto("b10000")
        );
        assert!(VersionDeProgramator::desde_texto("1.6.0").is_some());
        assert!(VersionDeProgramator::desde_texto("1.6.0-rc.2").is_some());
        assert!(VersionDeProgramator::desde_texto("1.6").is_none());
        assert!(VersionDeProgramator::desde_texto("1.6.0.1").is_none());
        assert!(VersionDeProgramator::desde_texto("1.x.0").is_none());
        assert_eq!(
            VersionDeProgramator::desde_texto("1.16.3-rc.1").map(|v| v.primera_de_la_serie()),
            Some("1.16.0".to_string())
        );
        for variante in Variante::TODAS {
            assert_eq!(Variante::desde_nombre(variante.nombre()), Some(variante));
        }
        assert_eq!(Variante::desde_nombre("windows"), None);
    }

    /// La constante y el fichero que leen los guiones nombran la misma compilación, y esa
    /// compilación trae los paquetes de las dos variantes que instalan.
    #[test]
    fn el_numero_sale_de_la_linea_de_la_version_del_motor() {
        assert_eq!(
            NumeroDeCompilacion::de_la_version(
                "version: 0.4.1-dev (build 10993, commit 583926e3a)"
            ),
            NumeroDeCompilacion::desde_texto("b10993")
        );
        assert_eq!(
            NumeroDeCompilacion::de_la_version("version: 1.1.1 (build 7)"),
            NumeroDeCompilacion::desde_texto("b7")
        );
        assert_eq!(
            NumeroDeCompilacion::de_la_version("version: 0.4.1 (build , commit x)"),
            None
        );
        assert_eq!(NumeroDeCompilacion::de_la_version("version: 10993"), None);
        assert_eq!(NumeroDeCompilacion::de_la_version("desconocida"), None);
    }

    #[test]
    fn una_compilacion_se_busca_por_su_numero() {
        let texto = lista(
            "b2",
            &[
                entrada("b1", "1.6.0", &["windows-cuda-12.4-x64"]),
                entrada("b2", "1.6.0", &["windows-cuda-12.4-x64"]),
            ],
        );
        let leida = ListaDeCompatibles::leer(&texto).unwrap();
        let buscada = NumeroDeCompilacion::desde_texto("b1").unwrap();
        assert_eq!(
            leida.compilacion(buscada).map(Compilacion::version),
            Some(buscada)
        );
        assert!(leida
            .compilacion(NumeroDeCompilacion::desde_texto("b3").unwrap())
            .is_none());
        assert_eq!(leida.compilaciones().len(), 2);
    }

    #[test]
    fn la_constante_coincide_con_la_de_fabrica_del_fichero() {
        let leida = lista_incluida().unwrap();
        let fabrica = leida.de_fabrica().unwrap();
        assert_eq!(
            fabrica.version().to_string(),
            COMPILACION_DEL_MOTOR_DE_FABRICA
        );
        for variante in Variante::TODAS {
            assert!(
                !fabrica.paquetes_de(variante).is_empty(),
                "{}",
                variante.nombre()
            );
        }
    }

    /// Esta versión de Programator tiene en la lista incluida una compilación comprobada con su serie
    /// en cada variante, la de fábrica: si no, quien venga de la anterior no se pone al día nunca
    /// («no hay ninguna compilación comprobada con esta versión de Programator para tu motor»), y
    /// la comprobación diaria no vuelve a comprobar una compilación que ya está en la lista. Al
    /// subir de serie, la entrada de fábrica tiene que decir que se comprobó también con ella.
    #[test]
    fn esta_version_se_pone_al_dia_a_la_compilacion_de_fabrica() {
        let leida = lista_incluida().unwrap();
        let esta = version(env!("CARGO_PKG_VERSION"));
        for variante in Variante::TODAS {
            let elegida = leida.la_mas_nueva_para(esta, variante);
            assert_eq!(
                elegida.map(|c| c.version().to_string()).as_deref(),
                Some(COMPILACION_DEL_MOTOR_DE_FABRICA),
                "{}",
                variante.nombre()
            );
        }
    }

    /// La compilación de fábrica carga Qwen4 (arquitectura `qwen4exp`, pre-tokenizador `qwen4`),
    /// que la b10993, la de fábrica hasta la 1.5.0, no cargaba.
    #[test]
    fn la_compilacion_de_fabrica_carga_qwen4() {
        let leida = lista_incluida().unwrap();
        let fabrica = leida.de_fabrica().unwrap();
        assert!(fabrica.reconoce_arquitectura("qwen4exp"));
        assert!(fabrica.reconoce_pre_tokenizador("qwen4"));
    }

    /// La lista de la rama principal la leen también las versiones ya publicadas. La 1.5.0, la
    /// última antes de que la fábrica pasara a b12977, no adopta la compilación de fábrica de
    /// esta versión, que no se comprobó con ella: se queda con la b10993, la suya.
    #[test]
    fn una_version_anterior_no_adopta_la_compilacion_de_fabrica() {
        let leida = lista_incluida().unwrap();
        let anterior = version("1.5.0");
        for variante in Variante::TODAS {
            let elegida = leida.la_mas_nueva_para(anterior, variante).unwrap();
            assert_eq!(
                elegida.version().to_string(),
                "b10993",
                "{}",
                variante.nombre()
            );
        }
    }
}
