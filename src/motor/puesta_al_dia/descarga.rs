//! La descarga de una compilación del motor a `herramientas/motor-bNNNNN/`: baja sus paquetes con
//! la descarga de los modelos (reanudable y comprobada con su huella), los desempaqueta, deja el
//! motor en la raíz de esa carpeta y escribe la ficha. La ficha va la última y de una vez: una
//! carpeta sin ella es una descarga a medias, que no se adopta y se retoma la vez siguiente. Qué
//! carpetas son y cuáles están completas lo dice [`super::carpetas`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::carpetas::{
    borrar_la_descarga, carpeta_de_la_descarga, contenido, es_una_carpeta_de_verdad,
    nombre_del_motor_en_este_sistema, Contenido,
};
use super::ficheros_del_motor::{subir, DiscoDeVerdad};
use super::{incompletas, mensajes, sin_ejecutable};
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::compilacion::{
    Compilacion, NumeroDeCompilacion, Paquete, Variante, VersionDeProgramator,
};
use crate::motor::ficha::{ruta_de_la_ficha, FichaDelMotor};
use crate::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
use crate::revision::descarga::{descargar, enlazar, espacio_libre, Descarga, Fuente};

/// Dónde publica llama.cpp los paquetes de cada compilación: `<esto>/<compilación>/<paquete>`.
/// La misma dirección que usan los guiones de preparación (`$PublicacionesDeLlama`).
pub const PUBLICACIONES_DE_LLAMA: &str = "https://github.com/ggml-org/llama.cpp/releases/download";

/// Lo que se exige libre en el disco además de los paquetes, para desempaquetarlos: el motor de
/// fábrica desempaquetado (b13368 con CUDA 12.4 para Windows) ocupa 1.442 MB (1.376 MiB) en 56
/// ficheros, según el directorio central de sus dos paquetes, medido el 16/12/2026 (la b12977,
/// medida igual el 07/12/2026, 1.451 MB en 56, y la b10993, 1.168 MB en 55); el de Linux con
/// CUDA 12.8 ocupa menos, 1.175 MB. Dos GiB lo cubren con margen.
const MARGEN_DE_DISCO_EN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Lo que puede tardar `tar` en desempaquetar un paquete: el más grande de la compilación de
/// fábrica (b13368), el de las bibliotecas de CUDA para Linux, pesa 594 MB y se desempaqueta en
/// 3,1 s en un Linux de prueba con disco NVMe (16/12/2026; la b12977, igual el 07/12/2026); diez
/// minutos solo cortan un `tar` colgado.
pub(super) const TIEMPO_MAXIMO_DE_DESEMPAQUETAR: Duration = Duration::from_secs(600);

/// Hasta qué profundidad se busca el motor dentro de lo desempaquetado: el paquete de Linux lo
/// trae en una subcarpeta (`llama-b13368/`, en la b13368).
pub(super) const PROFUNDIDAD_DE_LA_BUSQUEDA: usize = 3;

/// La dirección de un paquete.
pub fn url_del_paquete(numero: NumeroDeCompilacion, nombre: &str) -> String {
    format!("{PUBLICACIONES_DE_LLAMA}/{numero}/{nombre}")
}

/// Lo que hace falta para descargar, con lo que toca el exterior inyectado para probarlo sin red.
pub struct Herramientas<'a> {
    /// La fuente de cada dirección.
    pub fuente_de: &'a dyn Fn(&str) -> Box<dyn Fuente>,
    /// Desempaqueta un paquete en una carpeta.
    pub desempaquetar: &'a dyn Fn(&Path, &Path) -> Resultado<()>,
    /// El espacio libre del disco de una carpeta, en bytes.
    pub espacio_libre: &'a dyn Fn(&Path) -> Resultado<u64>,
    /// Borra la carpeta de una descarga ([`super::carpetas::borrar_la_descarga`]).
    pub borrar: &'a dyn Fn(&Path) -> Resultado<()>,
}

impl<'a> Herramientas<'a> {
    /// Las de verdad, con las fuentes de `fuente_de`.
    pub fn del_sistema(fuente_de: &'a dyn Fn(&str) -> Box<dyn Fuente>) -> Self {
        Self {
            fuente_de,
            desempaquetar: &desempaquetar_con_tar,
            espacio_libre: &espacio_libre,
            borrar: &borrar_la_descarga,
        }
    }
}

/// Descarga `compilacion` para `variante` en la carpeta de las herramientas y devuelve la carpeta
/// donde queda. `programator` es la versión que la eligió; la ficha de una descarga nueva es la de
/// [`ficha_de_la_bajada`]. Si ya estaba
/// completa, con su motor y su ficha, no baja nada: solo anota en la ficha que esta versión
/// también la eligió ([`elegir_la_descargada`]), porque quien llama la eligió con la lista para
/// esta y sus paquetes ya se comprobaron con su huella al bajarlos. Una de otra variante, o que ha
/// perdido el motor, se borra y se baja entera: bajando encima, un corte dejaría una ficha y un
/// motor sin todas sus bibliotecas. A la que dejó incompleta la 1.6.0 le sube lo que falta y, si no
/// basta, la baja entera ([`super::incompletas`]). La que ha perdido el motor se cuenta
/// ([`super::sin_ejecutable`]) y deja de bajarse si le pasa siempre. De una a medias se aprovechan
/// los paquetes que ya están enteros ([`el_paquete_ya_esta`]), que se borran cuando el motor
/// está en la raíz.
///
/// Errores: [`Error::PuestaAlDiaDelMotor`] si la carpeta es un enlace, si un paquete no se baja o
/// su huella no cuadra (y entonces se borra), si no se puede desempaquetar, si dentro no está el
/// motor o si lo ha perdido demasiadas veces; los de borrar la que había, los de anotar la cuenta y
/// los de escribir la ficha.
pub fn descargar_compilacion(
    herramientas: &Path,
    compilacion: &Compilacion,
    variante: Variante,
    programator: &str,
    externos: &Herramientas,
) -> Resultado<PathBuf> {
    let numero = compilacion.version();
    let carpeta = carpeta_de_la_descarga(herramientas, numero);
    if std::fs::symlink_metadata(&carpeta).is_ok() && !es_una_carpeta_de_verdad(&carpeta) {
        return Err(Error::PuestaAlDiaDelMotor(
            mensajes::carpeta_que_es_un_enlace(&carpeta),
        ));
    }
    let estado = contenido(&carpeta, numero);
    let como = como_se_baja(herramientas, numero, variante, &estado);
    match como {
        ComoSeBaja::Normal => {}
        ComoSeBaja::OtraVez => {
            sin_ejecutable::sumar(herramientas, numero)?;
        }
        ComoSeBaja::NoMas => {
            return Err(Error::PuestaAlDiaDelMotor(
                mensajes::descarga_que_no_se_repite(numero, &carpeta),
            ))
        }
    }
    match estado {
        Contenido::Completa(ficha) if ficha.variante() == variante => {
            elegir_la_descargada(herramientas, ficha, compilacion, programator)?;
            return Ok(carpeta);
        }
        // Si no se puede completar, se baja entera, como cualquier otra que no sirve.
        Contenido::Incompleta(ficha)
            if ficha.variante() == variante
                && incompletas::completar(herramientas, numero).unwrap_or(false) =>
        {
            elegir_la_descargada(herramientas, ficha, compilacion, programator)?;
            return Ok(carpeta);
        }
        Contenido::Completa(_) | Contenido::Incompleta(_) | Contenido::SinMotor(_) => {
            if let Err(fallo) = (externos.borrar)(&carpeta) {
                // No se ha vuelto a bajar. Si no se puede descontar, a lo sumo cuenta una de más.
                if como == ComoSeBaja::OtraVez {
                    let _ = sin_ejecutable::descontar(herramientas, numero);
                }
                return Err(fallo);
            }
        }
        Contenido::SinFicha | Contenido::DeOtraCompilacion => {}
    }
    let paquetes = compilacion.paquetes_de(variante);
    if paquetes.is_empty() {
        return Err(Error::PuestaAlDiaDelMotor(mensajes::sin_paquetes(
            numero, variante,
        )));
    }
    ficheros::crear_carpeta(&carpeta)?;
    for paquete in &paquetes {
        let destino = carpeta.join(paquete.nombre());
        if el_paquete_ya_esta(&destino, paquete) {
            continue;
        }
        ficheros::borrar_fichero_si_existe(&destino)?;
        let fuente = (externos.fuente_de)(&url_del_paquete(numero, paquete.nombre()));
        let descarga = Descarga {
            fuente: fuente.as_ref(),
            destino: &destino,
            huella_sha256: paquete.sha256(),
            tamano: paquete.bytes(),
            margen_disco: MARGEN_DE_DISCO_EN_BYTES,
            avisar_cada: u64::MAX,
            espacio_libre: externos.espacio_libre,
            enlazar: &enlazar,
        };
        descargar(&descarga, &mut |_| {}).map_err(|fallo| {
            Error::PuestaAlDiaDelMotor(mensajes::paquete_sin_bajar(paquete.nombre(), &fallo))
        })?;
    }
    // El de una bajada que se cortó: con él en la raíz parecería que ya está todo subido.
    ficheros::borrar_fichero_si_existe(&carpeta.join(nombre_del_motor_en_este_sistema()))?;
    for paquete in &paquetes {
        (externos.desempaquetar)(&carpeta.join(paquete.nombre()), &carpeta)?;
    }
    subir_el_motor_a_la_raiz(&carpeta)?;
    incompletas::subir_las_bibliotecas(&carpeta)?;
    incompletas::quitar_los_restos(&carpeta)?;
    for paquete in &paquetes {
        ficheros::borrar_fichero_si_existe(&carpeta.join(paquete.nombre()))?;
    }
    let ficha = ficha_de_la_bajada(compilacion, variante, programator);
    escribir_la_ficha(&carpeta, &ficha)?;
    Ok(carpeta)
}

/// Cómo se baja una compilación, según si ha perdido el motor otras veces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ComoSeBaja {
    /// No ha perdido el motor.
    Normal,
    /// Lo ha perdido: se vuelve a bajar.
    OtraVez,
    /// Lo ha perdido demasiadas veces: no se baja más.
    NoMas,
}

/// Cómo se baja la compilación `numero` para `variante`, con `estado`, lo que hay en su carpeta. Una
/// sin el motor de otra variante no lo ha perdido: es de otro sistema que comparte la carpeta.
pub(super) fn como_se_baja(
    herramientas: &Path,
    numero: NumeroDeCompilacion,
    variante: Variante,
    estado: &Contenido,
) -> ComoSeBaja {
    match estado {
        Contenido::SinMotor(ficha) if ficha.variante() == variante => {
            if sin_ejecutable::veces(herramientas, numero)
                < sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR
            {
                ComoSeBaja::OtraVez
            } else {
                ComoSeBaja::NoMas
            }
        }
        _ => ComoSeBaja::Normal,
    }
}

/// Si `ruta` es ya `paquete`, entero: con su tamaño y su huella. Lo es si la bajada se cortó
/// después de bajarlo; el tamaño se mira antes, para no leer entero uno que no puede serlo.
fn el_paquete_ya_esta(ruta: &Path, paquete: &Paquete) -> bool {
    std::fs::metadata(ruta).is_ok_and(|datos| datos.is_file() && datos.len() == paquete.bytes())
        && ficheros::huella_sha256(ruta)
            .is_ok_and(|huella| huella.eq_ignore_ascii_case(paquete.sha256()))
}

/// Escribe la ficha de la descarga de `carpeta` de una vez: si se corta, queda la de antes o
/// ninguna, nunca una a medias.
pub fn escribir_la_ficha(carpeta: &Path, ficha: &FichaDelMotor) -> Resultado<()> {
    ficheros::escribir_de_una_vez(&ruta_de_la_ficha(carpeta), &ficha.componer())
}

/// Elige la descarga completa de `ficha` para la versión `programator`, sin bajarla: deja en su
/// carpeta la ficha de [`ficha_de_la_elegida`], si es otra.
///
/// Errores: los de escribir la ficha; entonces sigue la que había.
pub fn elegir_la_descargada(
    herramientas: &Path,
    ficha: FichaDelMotor,
    compilacion: &Compilacion,
    programator: &str,
) -> Resultado<()> {
    let elegida = ficha_de_la_elegida(ficha.clone(), compilacion, programator);
    if elegida == ficha {
        return Ok(());
    }
    let carpeta = carpeta_de_la_descarga(herramientas, ficha.compilacion());
    escribir_la_ficha(&carpeta, &elegida)
}

/// La primera serie de Programator con puesta al día del motor, la 1.6: la 1.6.0 trajo la lista de
/// compilaciones comprobadas y la clave `motor` de `[actualizaciones]` (historial de cambios,
/// «Versión 1.6.0, publicada el 10/12/2026»). Las series anteriores no leen la ficha de una
/// descarga.
const PRIMERA_SERIE_CON_PUESTA_AL_DIA: VersionDeProgramator =
    VersionDeProgramator::de_la_serie(1, 6);

/// La ficha de `compilacion` recién bajada para `variante` por la versión `programator`: en
/// `programator`, la serie más antigua con que la lista dice que se comprobó (`MAYOR.MENOR.0`) de
/// las que tienen puesta al día del motor, desde [`PRIMERA_SERIE_CON_PUESTA_AL_DIA`], o la de
/// `programator` de la lista si ninguna la tiene; y como otras series que la eligieron, la de
/// `programator` de la lista y la de esta versión, si son otras. Las versiones anteriores solo
/// leen la clave `programator` (la 1.6.0 publicada no conoce las demás): con la más antigua ahí,
/// la adopta también una versión de esa serie si se vuelve a ella, como la 1.6.0 con una
/// compilación que la lista da por comprobada con la 1.7.0 y también con la 1.6.0, aunque la dé
/// además por comprobada con la 1.5.0, que no lee la ficha. Las series que entran en la ficha son
/// las mismas que con la de la lista en `programator`, más la elegida.
///
/// En uso siempre hay una serie desde la 1.6: solo se baja lo que la lista da por comprobado con la
/// serie de quien la baja, que ya tiene puesta al día. La de la lista es para el caso que no se da.
pub fn ficha_de_la_bajada(
    compilacion: &Compilacion,
    variante: Variante,
    programator: &str,
) -> FichaDelMotor {
    let serie = compilacion
        .la_version_mas_antigua_desde(PRIMERA_SERIE_CON_PUESTA_AL_DIA)
        .unwrap_or(compilacion.programator());
    FichaDelMotor::nueva(compilacion.version(), variante)
        .para_programator(&serie.primera_de_la_serie())
        .elegida_tambien_para(&compilacion.programator().primera_de_la_serie())
        .elegida_tambien_para(programator)
}

/// La ficha de una compilación ya descargada, de `ficha`, al elegirla la versión `programator`:
/// conserva las series que tenía y añade la de esta. Si la lista la da ahora por comprobada con
/// una serie con puesta al día del motor más antigua que la de su clave `programator`, pone esa
/// ahí, como [`ficha_de_la_bajada`]: así la adopta también una 1.6.0, que solo lee esa clave,
/// aunque la compilación se bajara cuando la lista aún no la daba para ella.
pub fn ficha_de_la_elegida(
    ficha: FichaDelMotor,
    compilacion: &Compilacion,
    programator: &str,
) -> FichaDelMotor {
    let de_la_lista = compilacion.la_version_mas_antigua_desde(PRIMERA_SERIE_CON_PUESTA_AL_DIA);
    let ficha = match de_la_lista {
        Some(serie)
            if !ficha
                .programator()
                .is_some_and(|suya| (PRIMERA_SERIE_CON_PUESTA_AL_DIA..=serie).contains(&suya)) =>
        {
            ficha.con_otra_serie_delante(&serie.primera_de_la_serie())
        }
        _ => ficha,
    };
    ficha.elegida_tambien_para(programator)
}

/// Si el motor quedó en una subcarpeta (el paquete de Linux lo trae en `llama-bNNNNN/`), sube los
/// ficheros de esa subcarpeta a la raíz, que es donde se busca, con el motor el último
/// ([`super::ficheros_del_motor`]): si está en la raíz, están también sus bibliotecas. Sin motor en
/// ninguna parte es un error: el paquete ha cambiado de forma.
fn subir_el_motor_a_la_raiz(carpeta: &Path) -> Resultado<()> {
    let nombre = nombre_del_motor_en_este_sistema();
    if carpeta.join(&nombre).is_file() {
        return Ok(());
    }
    let Some(donde) = buscar_el_motor(carpeta, &nombre, PROFUNDIDAD_DE_LA_BUSQUEDA) else {
        return Err(Error::PuestaAlDiaDelMotor(
            mensajes::sin_motor_en_el_paquete(carpeta),
        ));
    };
    subir(&DiscoDeVerdad, &donde, carpeta).map_err(|fallo| fallo.causa)
}

/// La subcarpeta de `carpeta` que tiene el fichero `nombre`, hasta `profundidad` niveles.
fn buscar_el_motor(carpeta: &Path, nombre: &str, profundidad: usize) -> Option<PathBuf> {
    if carpeta.join(nombre).is_file() {
        return Some(carpeta.to_path_buf());
    }
    if profundidad == 0 {
        return None;
    }
    ficheros::entradas(carpeta)
        .ok()?
        .into_iter()
        .filter(|entrada| entrada.is_dir())
        .find_map(|sub| buscar_el_motor(&sub, nombre, profundidad - 1))
}

/// El programa que desempaqueta: `tar`, que lee zip y tar.gz. En Windows, el del sistema
/// (`%SystemRoot%\System32\tar.exe`, que trae Windows 10 desde la 1803), para no tomar otro que
/// esté antes en el PATH y no lea zip.
fn programa_tar() -> String {
    #[cfg(windows)]
    {
        if let Some(sistema) = std::env::var_os("SystemRoot") {
            return Path::new(&sistema)
                .join("System32")
                .join("tar.exe")
                .display()
                .to_string();
        }
    }
    "tar".to_string()
}

/// Desempaqueta `paquete` en `destino` con `tar -xf`.
pub fn desempaquetar_con_tar(paquete: &Path, destino: &Path) -> Resultado<()> {
    let argumentos = [
        "-xf".to_string(),
        paquete.display().to_string(),
        "-C".to_string(),
        destino.display().to_string(),
    ];
    match ejecutar_con_tope(
        &programa_tar(),
        &argumentos,
        destino,
        TIEMPO_MAXIMO_DE_DESEMPAQUETAR,
    ) {
        DesenlaceDeOrden::Terminada { exito: true, .. } => Ok(()),
        otro => Err(Error::PuestaAlDiaDelMotor(mensajes::sin_desempaquetar(
            paquete, &otro,
        ))),
    }
}

#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use std::io::Read;
    use std::path::Path;

    use crate::error::Resultado;
    use crate::motor::compilacion::ListaDeCompatibles;
    use crate::revision::descarga::{Apertura, Fuente};

    /// Una fuente de mentira que da siempre los mismos bytes.
    pub(crate) struct FuenteFija(pub Vec<u8>);

    impl Fuente for FuenteFija {
        fn abrir(&self, _desde: u64) -> Resultado<Apertura> {
            Ok(Apertura {
                reanuda: false,
                lector: Box::new(std::io::Cursor::new(self.0.clone())),
            })
        }
        fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>> {
            Ok(Box::new(std::io::Cursor::new(self.0.clone()).take(bytes)))
        }
    }

    /// Un paquete de mentira: su contenido es la lista de ficheros que deja, uno por línea, como
    /// `ruta=contenido`. El desempaquetador de mentira los escribe.
    pub(crate) fn desempaquetar_de_mentira(paquete: &Path, destino: &Path) -> Resultado<()> {
        let texto = std::fs::read_to_string(paquete).unwrap();
        for linea in texto.lines() {
            let (ruta, contenido) = linea.split_once('=').unwrap();
            let ruta = destino.join(ruta);
            std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
            std::fs::write(ruta, contenido).unwrap();
        }
        Ok(())
    }

    /// Una lista con la compilación `numero`, comprobada con la 1.6.0, con un paquete de cada
    /// variante cuyo contenido es `contenido`.
    pub(crate) fn lista_con(numero: &str, contenido: &[u8]) -> ListaDeCompatibles {
        lista_comprobada_con(numero, contenido, "1.6.0", &[])
    }

    /// Como [`lista_con`], con la compilación comprobada con la versión `programator` y también
    /// con las versiones `tambien`.
    pub(crate) fn lista_comprobada_con(
        numero: &str,
        contenido: &[u8],
        programator: &str,
        tambien: &[&str],
    ) -> ListaDeCompatibles {
        let huella = crate::ficheros::huella_sha256_de_bytes(contenido);
        let bytes = contenido.len();
        let tambien: Vec<String> = tambien.iter().map(|v| format!("\"{v}\"")).collect();
        let mut texto = format!(
            "fabrica = \"{numero}\"\n[[compilacion]]\nversion = \"{numero}\"\n\
             fecha = \"2026-12-01\"\nprogramator = \"{programator}\"\n\
             tambien_comprobada_con = [{}]\narquitecturas = [\"llama\"]\n\
             pre_tokenizadores = [\"qwen2\"]\n",
            tambien.join(", ")
        );
        for variante in ["windows-cuda-12.4-x64", "linux-cuda-12.8-x64"] {
            texto.push_str(&format!(
                "[[compilacion.paquete]]\nvariante = \"{variante}\"\nnombre = \"motor.zip\"\n\
                 sha256 = \"{huella}\"\nbytes = {bytes}\n"
            ));
        }
        ListaDeCompatibles::leer(&texto).unwrap()
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::{desempaquetar_de_mentira, lista_con, FuenteFija};
    use super::*;
    use crate::motor::ficha::ficha_junto_a;
    use crate::revision::pruebas_comunes::sobra_espacio;

    fn externos<'a>(fuente_de: &'a dyn Fn(&str) -> Box<dyn Fuente>) -> Herramientas<'a> {
        Herramientas {
            fuente_de,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
            borrar: &borrar_la_descarga,
        }
    }

    fn paquete_con_el_motor_en(subcarpeta: &str) -> Vec<u8> {
        format!(
            "{subcarpeta}{}=motor\n{subcarpeta}ggml.dll=biblioteca\n",
            nombre_del_motor_en_este_sistema()
        )
        .into_bytes()
    }

    #[test]
    fn la_descarga_deja_el_motor_en_la_raiz_con_su_ficha() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("build/bin/");
        let lista = lista_con("b200", &contenido);
        let compilacion = lista.de_fabrica().unwrap();
        let pedidas = std::cell::RefCell::new(Vec::new());
        let fuente_de = |url: &str| -> Box<dyn Fuente> {
            pedidas.borrow_mut().push(url.to_string());
            Box::new(FuenteFija(contenido.clone()))
        };
        let carpeta = descargar_compilacion(
            herramientas.path(),
            compilacion,
            Variante::LinuxCuda128X64,
            "1.6.0",
            &externos(&fuente_de),
        )
        .unwrap();
        assert_eq!(carpeta, herramientas.path().join("motor-b200"));
        assert_eq!(
            pedidas.borrow().as_slice(),
            ["https://github.com/ggml-org/llama.cpp/releases/download/b200/motor.zip"]
        );
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        assert!(motor.is_file());
        assert!(carpeta.join("ggml.dll").is_file());
        assert!(!carpeta.join("motor.zip").exists(), "el paquete se borra");
        let ficha = ficha_junto_a(&motor).unwrap();
        assert_eq!(ficha.compilacion().to_string(), "b200");
        assert_eq!(ficha.variante(), Variante::LinuxCuda128X64);
        assert!(ficha.programator().is_some());

        // Completa, no se vuelve a bajar.
        pedidas.borrow_mut().clear();
        descargar_compilacion(
            herramientas.path(),
            compilacion,
            Variante::LinuxCuda128X64,
            "1.6.0",
            &externos(&fuente_de),
        )
        .unwrap();
        assert!(pedidas.borrow().is_empty());
    }

    /// Una descarga que conserva su ficha pero ha perdido el motor (un antivirus se lo llevó) no
    /// está completa: se vuelve a bajar entera, sin dejar nada de la de antes, y queda el motor con
    /// su ficha. Si mientras tanto falla, no queda una ficha que la dé por buena.
    #[test]
    fn la_que_perdio_el_motor_se_vuelve_a_bajar() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("build/bin/");
        let lista = lista_con("b200", &contenido);
        let bajados = std::cell::RefCell::new(0);
        let bajar = |da: &[u8]| {
            let fuente_de = |_: &str| -> Box<dyn Fuente> {
                *bajados.borrow_mut() += 1;
                Box::new(FuenteFija(da.to_vec()))
            };
            descargar_compilacion(
                herramientas.path(),
                lista.de_fabrica().unwrap(),
                Variante::WindowsCuda124X64,
                "1.6.0",
                &externos(&fuente_de),
            )
        };
        let carpeta = bajar(&contenido).unwrap();
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        std::fs::write(carpeta.join("de-la-de-antes"), "sobra").unwrap();
        std::fs::remove_file(&motor).unwrap();
        assert!(ficha_junto_a(&motor).is_some());

        assert!(bajar(b"otra cosa").is_err());
        assert_eq!(*bajados.borrow(), 2, "se pide el paquete");
        assert!(
            ficha_junto_a(&motor).is_none(),
            "sin ficha que la dé por buena"
        );

        bajar(&contenido).unwrap();
        assert_eq!(*bajados.borrow(), 3);
        assert!(motor.is_file());
        assert!(ficha_junto_a(&motor).is_some());
        assert!(!carpeta.join("de-la-de-antes").exists());
    }

    /// Una sin el motor y de otra variante también se borra antes de bajarla: no quedan bibliotecas
    /// de las dos.
    #[test]
    fn sin_motor_y_de_otra_variante_se_baja_entera() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("");
        let lista = lista_con("b200", &contenido);
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let bajar = |variante| {
            descargar_compilacion(
                herramientas.path(),
                lista.de_fabrica().unwrap(),
                variante,
                "1.6.0",
                &externos(&fuente_de),
            )
            .unwrap()
        };
        let carpeta = bajar(Variante::WindowsCuda124X64);
        std::fs::write(carpeta.join("cublas64_12.dll"), "sobra").unwrap();
        std::fs::remove_file(carpeta.join(nombre_del_motor_en_este_sistema())).unwrap();
        bajar(Variante::LinuxCuda128X64);
        assert!(!carpeta.join("cublas64_12.dll").exists());
        assert!(carpeta.join(nombre_del_motor_en_este_sistema()).is_file());
    }

    /// Si no se puede borrar la que hay (de otra variante o sin el motor), es un error y no se baja
    /// nada encima.
    #[test]
    fn si_no_se_puede_borrar_la_que_hay_no_se_baja_encima() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("");
        let lista = lista_con("b200", &contenido);
        let bajados = std::cell::RefCell::new(0);
        let fuente_de = |_: &str| -> Box<dyn Fuente> {
            *bajados.borrow_mut() += 1;
            Box::new(FuenteFija(contenido.clone()))
        };
        let en_uso =
            |_: &Path| -> Resultado<()> { Err(Error::PuestaAlDiaDelMotor("en uso".into())) };
        let externos = Herramientas {
            borrar: &en_uso,
            ..externos(&fuente_de)
        };
        let bajar = |variante| {
            descargar_compilacion(
                herramientas.path(),
                lista.de_fabrica().unwrap(),
                variante,
                "1.6.0",
                &externos,
            )
        };
        bajar(Variante::WindowsCuda124X64).unwrap();
        let fallo = bajar(Variante::LinuxCuda128X64).unwrap_err().to_string();
        assert!(fallo.contains("en uso"), "{fallo}");
        assert_eq!(*bajados.borrow(), 1);

        // Sin el motor y sin poder borrarla no se ha vuelto a bajar: no gasta ningún intento.
        let carpeta = herramientas.path().join("motor-b200");
        std::fs::remove_file(carpeta.join(nombre_del_motor_en_este_sistema())).unwrap();
        let b200 = NumeroDeCompilacion::desde_texto("b200").unwrap();
        for _ in 0..=sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR {
            let fallo = bajar(Variante::WindowsCuda124X64).unwrap_err().to_string();
            assert!(fallo.contains("en uso"), "{fallo}");
        }
        assert_eq!(sin_ejecutable::veces(herramientas.path(), b200), 0);
        assert_eq!(*bajados.borrow(), 1);
    }

    /// La ficha de la que ya está descargada: si la lista la da por comprobada con una serie desde
    /// la 1.6 más antigua que la de su clave `programator`, pasa a esa clave; si no, se conserva la
    /// que tenía. Las series que tenía siguen, y la de quien la elige se añade.
    #[test]
    fn la_ficha_de_la_elegida_dice_la_serie_mas_antigua_que_puede_adoptarla() {
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        // La lista, la ficha que había, quien la elige y las series que quedan, en orden.
        type Caso<'a> = (&'a [&'a str], &'a [&'a str], &'a str, &'a [&'a str]);
        let casos: [Caso; 8] = [
            // La bajó la 1.7 cuando la lista solo la daba para ella; ahora también para la 1.6.
            (
                &["1.7.0", "1.6.0"],
                &["1.7.0"],
                "1.7.0",
                &["1.6.0", "1.7.0"],
            ),
            // Lo de siempre: la bajó una 1.6 y la elige la 1.7.
            (
                &["1.6.0", "1.7.0"],
                &["1.6.0"],
                "1.7.0",
                &["1.6.0", "1.7.0"],
            ),
            // Se vuelve de una serie posterior: la de la 1.8 no se pierde.
            (
                &["1.8.0", "1.7.0"],
                &["1.8.0"],
                "1.7.0",
                &["1.7.0", "1.8.0"],
            ),
            // La lista ya no nombra la 1.6: la ficha la conserva donde estaba.
            (&["1.7.0"], &["1.6.0"], "1.7.0", &["1.6.0", "1.7.0"]),
            // Una serie sin puesta al día del motor no vale en esa clave.
            (
                &["1.6.0", "1.5.0"],
                &["1.5.0"],
                "1.6.0",
                &["1.6.0", "1.5.0"],
            ),
            (&["1.7.0", "1.5.0"], &["1.7.0"], "1.7.0", &["1.7.0"]),
            // Sin versión en la ficha.
            (&["1.6.0", "1.7.0"], &[], "1.7.0", &["1.6.0", "1.7.0"]),
            // La lista no da ninguna serie con puesta al día.
            (&["1.5.0"], &["1.5.0"], "1.7.0", &["1.5.0", "1.7.0"]),
        ];
        for (en_la_lista, en_la_ficha, quien, quedan) in casos {
            let lista = super::pruebas_apoyo::lista_comprobada_con(
                "b200",
                &paquete_con_el_motor_en(""),
                en_la_lista[0],
                &en_la_lista[1..],
            );
            let compilacion = lista.de_fabrica().unwrap();
            let ficha = en_la_ficha.iter().fold(
                FichaDelMotor::nueva(compilacion.version(), Variante::LinuxCuda128X64),
                |ficha, version| ficha.elegida_tambien_para(version),
            );
            let elegida = ficha_de_la_elegida(ficha, compilacion, quien);
            let esperadas: Vec<VersionDeProgramator> =
                quedan.iter().map(|texto| serie(*texto)).collect();
            assert_eq!(
                elegida.series(),
                esperadas,
                "lista {en_la_lista:?}, ficha {en_la_ficha:?}, elige {quien}"
            );
        }
    }

    /// Si la ficha ya dice la serie más antigua y la de quien la elige, no cambia nada, tampoco el
    /// parche con que se bajó.
    #[test]
    fn la_ficha_que_ya_vale_no_cambia_al_elegirla() {
        let lista = super::pruebas_apoyo::lista_comprobada_con(
            "b200",
            &paquete_con_el_motor_en(""),
            "1.7.0",
            &["1.6.0"],
        );
        let compilacion = lista.de_fabrica().unwrap();
        let ficha = FichaDelMotor::nueva(compilacion.version(), Variante::LinuxCuda128X64)
            .para_programator("1.6.2")
            .elegida_tambien_para("1.7.1");
        for quien in ["1.6.0", "1.7.0"] {
            assert_eq!(
                ficha_de_la_elegida(ficha.clone(), compilacion, quien),
                ficha
            );
        }
    }

    /// La ficha se escribe de una vez: si no se puede escribir (aquí, porque el nombre de su
    /// temporal es el de una carpeta), sigue la que había, entera; y bien escrita no deja rastro.
    #[test]
    fn la_ficha_se_escribe_entera_o_no_se_toca() {
        let carpeta = tempfile::tempdir().unwrap();
        let numero = NumeroDeCompilacion::desde_texto("b200").unwrap();
        let ficha = FichaDelMotor::nueva(numero, Variante::LinuxCuda128X64);
        let ruta = ruta_de_la_ficha(carpeta.path());
        let temporal = ficheros::ruta_del_temporal(&ruta);
        escribir_la_ficha(carpeta.path(), &ficha).unwrap();
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), ficha.componer());
        assert!(!temporal.exists());

        std::fs::create_dir_all(temporal.join("dentro")).unwrap();
        let otra = ficha.clone().para_programator("1.7.0");
        assert!(escribir_la_ficha(carpeta.path(), &otra).is_err());
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), ficha.componer());
    }

    /// Una compilación completa que se bajó para otra serie de Programator, elegida ahora con la
    /// lista para esta, no se vuelve a bajar: su ficha anota que esta también la eligió y conserva
    /// la versión con que se bajó. La misma serie no la toca. Una de otra variante se borra y se
    /// baja entera.
    #[test]
    fn la_bajada_para_otra_serie_solo_cambia_de_ficha() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("");
        let lista = lista_con("b200", &contenido);
        let compilacion = lista.de_fabrica().unwrap();
        let pedidas = std::cell::RefCell::new(0);
        let fuente_de = |_: &str| -> Box<dyn Fuente> {
            *pedidas.borrow_mut() += 1;
            Box::new(FuenteFija(contenido.clone()))
        };
        let bajar = |variante, programator| {
            descargar_compilacion(
                herramientas.path(),
                compilacion,
                variante,
                programator,
                &externos(&fuente_de),
            )
            .unwrap()
        };
        let carpeta = bajar(Variante::WindowsCuda124X64, "1.6.0");
        assert_eq!(*pedidas.borrow(), 1);
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        let serie = crate::motor::compilacion::VersionDeProgramator::desde_texto;
        std::fs::write(carpeta.join("de-la-descarga"), "se queda").unwrap();

        bajar(Variante::WindowsCuda124X64, "1.7.0");
        assert_eq!(*pedidas.borrow(), 1, "no se vuelve a bajar");
        let ficha = ficha_junto_a(&motor).unwrap();
        assert_eq!(ficha.programator(), serie("1.6.0"), "se conserva");
        assert!(ficha.elegida_para_la_serie_de(serie("1.7.0").unwrap()));
        assert!(ficha.elegida_para_la_serie_de(serie("1.6.0").unwrap()));
        assert_eq!(ficha.compilacion().to_string(), "b200");
        assert_eq!(ficha.variante(), Variante::WindowsCuda124X64);
        assert!(carpeta.join("de-la-descarga").is_file());

        let ruta = ruta_de_la_ficha(&carpeta);
        std::fs::write(&ruta, ficha.componer().replace("1.7.0", "1.7.4")).unwrap();
        bajar(Variante::WindowsCuda124X64, "1.7.0");
        assert!(
            std::fs::read_to_string(&ruta).unwrap().contains("1.7.4"),
            "la misma serie no la reescribe"
        );

        bajar(Variante::LinuxCuda128X64, "1.7.0");
        assert_eq!(*pedidas.borrow(), 2, "otra variante se baja entera");
        let ficha = ficha_junto_a(&motor).unwrap();
        assert_eq!(ficha.variante(), Variante::LinuxCuda128X64);
        // Bajada entera, con la ficha de una descarga nueva: la serie de la lista y la suya.
        assert_eq!(ficha.programator(), serie("1.6.0"));
        assert!(ficha.elegida_para_la_serie_de(serie("1.7.0").unwrap()));
        assert!(!carpeta.join("de-la-descarga").exists());
    }

    /// Una compilación que la lista da por comprobada con la 1.6.0 y también con la 1.7.0, en
    /// cualquier orden, lleva en `programator` la 1.6.0, la más antigua, la baje la 1.7.0 o una
    /// 1.6.x: la 1.6.0 publicada, que solo lee esa clave, la adopta si se vuelve a ella, y la que
    /// la bajó también. La 1.7.0 entra en la ficha si la bajó ella o si es la de `programator` de
    /// la lista; bajada por una 1.6.x con la 1.6.0 en `programator` de la lista, la ficha dice la
    /// 1.6.0 y nada más. Con la 1.7.0 en `programator` de la lista, la ficha decía la 1.7.0, y la
    /// 1.6.0 publicada no la adoptaba (medido el 25/12/2026 con la 1.6.0 publicada en una máquina
    /// Linux de pruebas). Lo mismo si la lista la da también por comprobada con la 1.5.0, que no
    /// tiene puesta al día del motor: la ficha decía la 1.5.0, y la 1.6.0 publicada tampoco la
    /// adoptaba (medido el 26/12/2026 igual).
    #[test]
    fn la_ficha_de_una_descarga_dice_la_serie_mas_antigua_de_la_lista() {
        use crate::config::ModoDelMotor;
        use crate::motor::compilacion::{NumeroDeCompilacion, VersionDeProgramator};
        use crate::motor::ficha::pruebas_apoyo::como_la_lee_la_160;
        use crate::motor::puesta_al_dia::{adoptar_al_arrancar, MotorInstalado};
        let contenido = paquete_con_el_motor_en("");
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        let b = |texto| NumeroDeCompilacion::desde_texto(texto).unwrap();
        let instalado = MotorInstalado::DeProgramator(FichaDelMotor::nueva(
            b("b100"),
            Variante::WindowsCuda124X64,
        ));
        let con_la_1_6_primero =
            super::pruebas_apoyo::lista_comprobada_con("b200", &contenido, "1.6.0", &["1.7.0"]);
        let con_la_1_7_primero =
            super::pruebas_apoyo::lista_comprobada_con("b200", &contenido, "1.7.0", &["1.6.0"]);
        let tambien_con_la_1_5 = super::pruebas_apoyo::lista_comprobada_con(
            "b200",
            &contenido,
            "1.7.0",
            &["1.5.0", "1.6.0"],
        );
        for (lista, quien, otras) in [
            (&con_la_1_6_primero, "1.7.0", vec![serie("1.7.0")]),
            (&con_la_1_6_primero, "1.6.3", vec![]),
            (&con_la_1_7_primero, "1.7.0", vec![serie("1.7.0")]),
            (&con_la_1_7_primero, "1.7.3", vec![serie("1.7.0")]),
            (&con_la_1_7_primero, "1.6.3", vec![serie("1.7.0")]),
            (&tambien_con_la_1_5, "1.7.0", vec![serie("1.7.0")]),
            (&tambien_con_la_1_5, "1.6.3", vec![serie("1.7.0")]),
        ] {
            let herramientas = tempfile::tempdir().unwrap();
            let carpeta = descargar_compilacion(
                herramientas.path(),
                lista.de_fabrica().unwrap(),
                Variante::WindowsCuda124X64,
                quien,
                &externos(&fuente_de),
            )
            .unwrap();
            let texto = std::fs::read_to_string(ruta_de_la_ficha(&carpeta)).unwrap();
            assert_eq!(
                como_la_lee_la_160(&texto),
                (
                    "b200".to_string(),
                    "windows-cuda-12.4-x64".to_string(),
                    Some("1.6.0".to_string())
                ),
                "{quien}: {texto}"
            );
            let ficha = FichaDelMotor::leer(&texto).unwrap();
            let mut series = vec![serie("1.6.0")];
            series.extend(otras);
            assert_eq!(ficha.series(), series, "{quien}");
            for version in ["1.6.0", quien] {
                assert_eq!(
                    adoptar_al_arrancar(
                        ModoDelMotor::Automatico,
                        serie(version),
                        &instalado,
                        std::slice::from_ref(&ficha),
                        &[],
                    ),
                    Some(b("b200")),
                    "{quien}, adopta la {version}"
                );
            }
        }
    }

    /// Una compilación que la lista solo da por comprobada con series sin puesta al día del motor
    /// lleva en la ficha la de `programator` de la lista, y no la más antigua; la de quien la baja
    /// va en las otras series.
    #[test]
    fn sin_ninguna_serie_con_puesta_al_dia_la_ficha_dice_la_de_la_lista() {
        use crate::motor::compilacion::VersionDeProgramator;
        let serie = |texto| VersionDeProgramator::desde_texto(texto).unwrap();
        let lista = super::pruebas_apoyo::lista_comprobada_con(
            "b200",
            &paquete_con_el_motor_en(""),
            "1.5.0",
            &["1.4.0"],
        );
        let ficha = ficha_de_la_bajada(
            lista.de_fabrica().unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
        );
        assert_eq!(ficha.series(), vec![serie("1.5.0"), serie("1.7.0")]);
    }

    /// La ficha de una bajada con tres series distintas: la más antigua desde la 1.6, la que la
    /// lista pone en `programator` (aunque sea anterior a la 1.6 o a la elegida) y la de quien la
    /// baja, con su parche.
    #[test]
    fn la_ficha_de_la_bajada_lleva_las_tres_series() {
        let ficha = |programator, tambien: &[&str], quien| {
            let lista = super::pruebas_apoyo::lista_comprobada_con(
                "b200",
                &paquete_con_el_motor_en(""),
                programator,
                tambien,
            );
            ficha_de_la_bajada(
                lista.de_fabrica().unwrap(),
                Variante::LinuxCuda128X64,
                quien,
            )
            .componer()
        };
        for (programator, tambien, quien, delante, detras) in [
            (
                "1.7.0",
                &["1.5.0", "1.6.0", "1.8.0"][..],
                "1.8.3",
                "programator = \"1.6.0\"\n",
                "tambien_elegida_para = [\"1.7.0\", \"1.8.3\"]",
            ),
            (
                "1.5.0",
                &["1.7.0"][..],
                "1.6.2",
                "programator = \"1.7.0\"\n",
                "tambien_elegida_para = [\"1.5.0\", \"1.6.2\"]",
            ),
        ] {
            let texto = ficha(programator, tambien, quien);
            assert!(texto.contains(&format!("\n{delante}")), "{texto}");
            assert!(texto.contains(detras), "{texto}");
        }
    }

    /// Si la fuente da otra cosa, la huella no cuadra: no se desempaqueta nada, no hay ficha y el
    /// paquete no se queda.
    #[test]
    fn una_huella_mala_no_deja_motor_ni_ficha() {
        let herramientas = tempfile::tempdir().unwrap();
        let lista = lista_con("b200", &paquete_con_el_motor_en(""));
        let otra = paquete_con_el_motor_en("otra/");
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(otra.clone())) };
        let fallo = descargar_compilacion(
            herramientas.path(),
            lista.de_fabrica().unwrap(),
            Variante::WindowsCuda124X64,
            "1.6.0",
            &externos(&fuente_de),
        )
        .unwrap_err();
        assert!(matches!(fallo, Error::PuestaAlDiaDelMotor(_)), "{fallo:?}");
        let carpeta = herramientas.path().join("motor-b200");
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        assert!(!motor.exists());
        assert!(ficha_junto_a(&motor).is_none());
        assert!(!carpeta.join("motor.zip").exists());
    }

    /// Una bajada cortada con el motor ya en la raíz y sin sus bibliotecas, como las dejaban las
    /// versiones anteriores: al retomarla sube todo, no solo se escribe la ficha.
    #[test]
    fn la_bajada_cortada_al_subir_el_motor_se_completa() {
        let herramientas = tempfile::tempdir().unwrap();
        let carpeta = herramientas.path().join("motor-b200");
        std::fs::create_dir_all(carpeta.join("build/bin")).unwrap();
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        std::fs::write(&motor, "de antes").unwrap();
        std::fs::write(carpeta.join("build/bin/ggml.dll"), "de antes").unwrap();
        let contenido = paquete_con_el_motor_en("build/bin/");
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        descargar_compilacion(
            herramientas.path(),
            lista_con("b200", &contenido).de_fabrica().unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
            &externos(&fuente_de),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&motor).unwrap(), "motor");
        assert_eq!(
            std::fs::read_to_string(carpeta.join("ggml.dll")).unwrap(),
            "biblioteca"
        );
        assert!(ficha_junto_a(&motor).is_some());
    }

    /// Si una biblioteca no se puede subir a la raíz (aquí, porque hay una carpeta con su nombre),
    /// el motor no se queda en ella: parecería que ya está todo.
    #[test]
    fn si_una_biblioteca_no_sube_el_motor_tampoco() {
        let herramientas = tempfile::tempdir().unwrap();
        let carpeta = herramientas.path().join("motor-b200");
        std::fs::create_dir_all(carpeta.join("zz.dll").join("dentro")).unwrap();
        let motor = nombre_del_motor_en_este_sistema();
        let contenido = format!("build/bin/{motor}=motor\nbuild/bin/zz.dll=biblioteca\n");
        let contenido = contenido.into_bytes();
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let fallo = descargar_compilacion(
            herramientas.path(),
            lista_con("b200", &contenido).de_fabrica().unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
            &externos(&fuente_de),
        );
        assert!(fallo.is_err());
        assert!(!carpeta.join(&motor).exists());
        assert!(carpeta.join("build/bin").join(&motor).is_file());
        // El paquete, ya comprobado, se queda para la vez siguiente.
        assert!(carpeta.join("motor.zip").is_file());
    }

    /// El paquete de Linux trae las bibliotecas con enlaces en cadena (`libggml.so` →
    /// `libggml.so.1` → `libggml.so.1.3.0`, en la b13368) dentro de `llama-b13368/`. Suben todos,
    /// sea cual sea el orden en que los da el sistema de ficheros: sin uno, el motor no arranca.
    #[cfg(unix)]
    #[test]
    fn los_enlaces_de_las_bibliotecas_suben_con_el_motor() {
        use std::os::unix::fs::symlink;
        const FICHERO: &str = "libggml.so.1.3.0";
        const ENLACES: [(&str, &str); 2] =
            [("libggml.so", "libggml.so.1"), ("libggml.so.1", FICHERO)];
        let contenido = b"paquete".to_vec();
        for el_fichero_primero in [true, false] {
            let herramientas = tempfile::tempdir().unwrap();
            let desempaquetar = |_: &Path, destino: &Path| -> Resultado<()> {
                let dentro = destino.join("llama-b200");
                std::fs::create_dir_all(&dentro).unwrap();
                let poner_el_fichero = || std::fs::write(dentro.join(FICHERO), "b").unwrap();
                if el_fichero_primero {
                    poner_el_fichero();
                }
                for (enlace, a) in ENLACES {
                    symlink(a, dentro.join(enlace)).unwrap();
                }
                if !el_fichero_primero {
                    poner_el_fichero();
                }
                std::fs::write(dentro.join(nombre_del_motor_en_este_sistema()), "motor").unwrap();
                Ok(())
            };
            let fuente_de =
                |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
            let carpeta = descargar_compilacion(
                herramientas.path(),
                lista_con("b200", &contenido).de_fabrica().unwrap(),
                Variante::LinuxCuda128X64,
                "1.7.0",
                &Herramientas {
                    desempaquetar: &desempaquetar,
                    ..externos(&fuente_de)
                },
            )
            .unwrap();
            for (enlace, _) in ENLACES {
                assert!(carpeta.join(enlace).is_file(), "falta {enlace}");
            }
            assert!(ficheros::entradas(&carpeta.join("llama-b200"))
                .unwrap()
                .is_empty());
        }
    }

    /// La que dejó incompleta la 1.6.0 se completa sin pedir nada y anota a quien la eligió; si no
    /// basta con lo que hay, o es de otra variante, se borra y se baja entera.
    #[cfg(unix)]
    #[test]
    fn la_incompleta_se_completa_o_se_baja_entera() {
        use crate::motor::puesta_al_dia::incompletas::pruebas_apoyo::{
            como_la_deja_la_160, tiene_sus_enlaces, BIBLIOTECA,
        };
        const LA_DE_LA_FICHA: Variante = Variante::LinuxCuda128X64;
        for (variante, falta, se_pide) in [
            (LA_DE_LA_FICHA, false, 0),
            (LA_DE_LA_FICHA, true, 1),
            (Variante::WindowsCuda124X64, false, 1),
        ] {
            let herramientas = tempfile::tempdir().unwrap();
            let contenido_del_paquete = paquete_con_el_motor_en("");
            let pedidos = std::cell::Cell::new(0);
            let fuente_de = |_: &str| -> Box<dyn Fuente> {
                pedidos.set(pedidos.get() + 1);
                Box::new(FuenteFija(contenido_del_paquete.clone()))
            };
            let bajar = |variante, programator| {
                descargar_compilacion(
                    herramientas.path(),
                    lista_con("b200", &contenido_del_paquete)
                        .de_fabrica()
                        .unwrap(),
                    variante,
                    programator,
                    &externos(&fuente_de),
                )
                .unwrap()
            };
            let carpeta = bajar(LA_DE_LA_FICHA, "1.6.0");
            como_la_deja_la_160(&carpeta);
            if falta {
                std::fs::remove_file(carpeta.join(BIBLIOTECA)).unwrap();
            }
            pedidos.set(0);
            bajar(variante, "1.7.0");
            let caso = format!("{variante:?}, falta {falta}");
            assert_eq!(pedidos.get(), se_pide, "{caso}");
            assert_eq!(tiene_sus_enlaces(&carpeta), se_pide == 0, "{caso}");
            assert_eq!(carpeta.join("llama-b200").exists(), se_pide == 0, "{caso}");
            let numero = NumeroDeCompilacion::desde_texto("b200").unwrap();
            let Contenido::Completa(ficha) = contenido(&carpeta, numero) else {
                panic!("{caso}");
            };
            let la_170 = VersionDeProgramator::desde_texto("1.7.0").unwrap();
            assert!(ficha.elegida_para_la_serie_de(la_170), "{caso}");
        }
    }

    /// Una recién bajada es siempre completa, aunque su paquete traiga en otra subcarpeta un enlace
    /// roto u otro motor: si no, se volvería a bajar en cada arranque. Lo corriente de sus
    /// subcarpetas se queda.
    #[cfg(unix)]
    #[test]
    fn una_recien_bajada_nunca_parece_incompleta() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido_del_paquete = b"paquete".to_vec();
        let motor = nombre_del_motor_en_este_sistema();
        let desempaquetar = |_: &Path, destino: &Path| -> Resultado<()> {
            let otra = destino.join("otra");
            std::fs::create_dir_all(&otra).unwrap();
            std::os::unix::fs::symlink("no-esta", otra.join("roto.so")).unwrap();
            std::fs::write(otra.join(&motor), "otro").unwrap();
            std::fs::write(otra.join("LICENSE"), "texto").unwrap();
            std::fs::write(destino.join(&motor), "motor").unwrap();
            Ok(())
        };
        let fuente_de =
            |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido_del_paquete.clone())) };
        let carpeta = descargar_compilacion(
            herramientas.path(),
            lista_con("b200", &contenido_del_paquete)
                .de_fabrica()
                .unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
            &Herramientas {
                desempaquetar: &desempaquetar,
                ..externos(&fuente_de)
            },
        )
        .unwrap();
        let numero = NumeroDeCompilacion::desde_texto("b200").unwrap();
        assert!(matches!(
            contenido(&carpeta, numero),
            Contenido::Completa(_)
        ));
        assert_eq!(
            std::fs::read_to_string(carpeta.join(&motor)).unwrap(),
            "motor"
        );
        assert!(carpeta.join("otra/LICENSE").is_file());
    }

    /// El paquete de las bibliotecas de CUDA para Linux las trae en su propia carpeta: suben junto al
    /// motor, que las busca a su lado.
    #[test]
    fn las_bibliotecas_de_cuda_suben_con_el_motor() {
        let herramientas = tempfile::tempdir().unwrap();
        let motor = nombre_del_motor_en_este_sistema();
        let contenido = format!(
            "llama-b200/{motor}=motor\nllama-b200/libggml-cuda.so=biblioteca\n\
             cudart-llama-b200-x64/libcudart.so.12=de CUDA"
        )
        .into_bytes();
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let carpeta = descargar_compilacion(
            herramientas.path(),
            lista_con("b200", &contenido).de_fabrica().unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
            &externos(&fuente_de),
        )
        .unwrap();
        for nombre in [motor.as_str(), "libggml-cuda.so", "libcudart.so.12"] {
            assert!(carpeta.join(nombre).is_file(), "{nombre}");
        }
    }

    /// Un paquete que ya está con su tamaño y su huella no se vuelve a pedir; con otra huella u otro
    /// tamaño, sí, y se sustituye.
    #[test]
    fn el_paquete_que_ya_esta_entero_no_se_pide_otra_vez() {
        let contenido = paquete_con_el_motor_en("build/bin/");
        let mut otra_huella = contenido.clone();
        *otra_huella.last_mut().unwrap() ^= 1;
        for (hay, se_pide) in [
            (contenido.clone(), 0),
            (otra_huella, 1),
            (b"cortado".to_vec(), 1),
        ] {
            let herramientas = tempfile::tempdir().unwrap();
            let carpeta = herramientas.path().join("motor-b200");
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join("motor.zip"), hay).unwrap();
            let pedidos = std::cell::Cell::new(0);
            let fuente_de = |_: &str| -> Box<dyn Fuente> {
                pedidos.set(pedidos.get() + 1);
                Box::new(FuenteFija(contenido.clone()))
            };
            descargar_compilacion(
                herramientas.path(),
                lista_con("b200", &contenido).de_fabrica().unwrap(),
                Variante::LinuxCuda128X64,
                "1.7.0",
                &externos(&fuente_de),
            )
            .unwrap();
            assert_eq!(pedidos.get(), se_pide);
            assert!(!carpeta.join("motor.zip").exists());
            assert!(carpeta.join("ggml.dll").is_file());
        }
    }

    /// La que pierde el motor cada vez se vuelve a bajar hasta el tope, y después es un error que
    /// dice cómo seguir; la de otra variante no cuenta.
    #[test]
    fn la_que_pierde_siempre_el_motor_deja_de_bajarse() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("");
        let lista = lista_con("b200", &contenido);
        let pedidos = std::cell::Cell::new(0);
        let fuente_de = |_: &str| -> Box<dyn Fuente> {
            pedidos.set(pedidos.get() + 1);
            Box::new(FuenteFija(contenido.clone()))
        };
        let bajar = |variante| {
            descargar_compilacion(
                herramientas.path(),
                lista.de_fabrica().unwrap(),
                variante,
                "1.7.0",
                &externos(&fuente_de),
            )
        };
        let carpeta = herramientas.path().join("motor-b200");
        let motor = carpeta.join(nombre_del_motor_en_este_sistema());
        bajar(Variante::LinuxCuda128X64).unwrap();
        for vez in 1..=sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR {
            std::fs::remove_file(&motor).unwrap();
            bajar(Variante::LinuxCuda128X64).unwrap();
            assert_eq!(pedidos.get(), 1 + vez);
        }
        std::fs::remove_file(&motor).unwrap();
        let fallo = bajar(Variante::LinuxCuda128X64).unwrap_err().to_string();
        assert_eq!(
            pedidos.get(),
            1 + sin_ejecutable::VECES_QUE_SE_VUELVE_A_BAJAR
        );
        assert!(
            fallo.contains(sin_ejecutable::NOMBRE_DE_LAS_PERDIDAS),
            "{fallo}"
        );
        assert!(carpeta.join("ggml.dll").is_file(), "no se borra");

        bajar(Variante::WindowsCuda124X64).unwrap();
        assert!(motor.is_file());
    }

    /// Si la carpeta de la descarga es un enlace, no se escribe nada al otro lado.
    #[test]
    fn en_un_enlace_no_se_descarga() {
        let herramientas = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let contenido = paquete_con_el_motor_en("");
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let enlace = herramientas.path().join("motor-b200");
        crate::ficheros::para_pruebas::enlazar_carpeta(fuera.path(), &enlace);
        let fallo = descargar_compilacion(
            herramientas.path(),
            lista_con("b200", &contenido).de_fabrica().unwrap(),
            Variante::LinuxCuda128X64,
            "1.7.0",
            &externos(&fuente_de),
        );
        assert!(fallo.unwrap_err().to_string().contains("es un enlace"));
        assert_eq!(std::fs::read_dir(fuera.path()).unwrap().count(), 0);
    }

    #[test]
    fn un_paquete_sin_motor_es_un_error_y_no_deja_ficha() {
        let herramientas = tempfile::tempdir().unwrap();
        let contenido = b"otra-cosa.txt=nada\n".to_vec();
        let lista = lista_con("b200", &contenido);
        let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
        let fallo = descargar_compilacion(
            herramientas.path(),
            lista.de_fabrica().unwrap(),
            Variante::WindowsCuda124X64,
            "1.6.0",
            &externos(&fuente_de),
        );
        assert!(matches!(fallo, Err(Error::PuestaAlDiaDelMotor(_))));
        assert!(!ruta_de_la_ficha(&herramientas.path().join("motor-b200")).exists());
    }

    /// El `tar` del sistema desempaqueta un `.tar.gz` hecho con él mismo.
    #[test]
    fn tar_desempaqueta_un_paquete_de_verdad() {
        let origen = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(origen.path().join("build/bin")).unwrap();
        std::fs::write(origen.path().join("build/bin/llama-server"), "motor").unwrap();
        let paquete = origen.path().join("paquete.tar.gz");
        let hecho = ejecutar_con_tope(
            &programa_tar(),
            &[
                "-czf".to_string(),
                paquete.display().to_string(),
                "build".to_string(),
            ],
            origen.path(),
            TIEMPO_MAXIMO_DE_DESEMPAQUETAR,
        );
        assert!(
            matches!(hecho, DesenlaceDeOrden::Terminada { exito: true, .. }),
            "{hecho:?}"
        );
        let destino = tempfile::tempdir().unwrap();
        desempaquetar_con_tar(&paquete, destino.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(destino.path().join("build/bin/llama-server")).unwrap(),
            "motor"
        );
        let roto = origen.path().join("roto.zip");
        std::fs::write(&roto, "no es un paquete").unwrap();
        assert!(desempaquetar_con_tar(&roto, destino.path()).is_err());
    }
}
