//! La descarga de una compilación del motor a `herramientas/motor-bNNNNN/`: baja sus paquetes con
//! la descarga de los modelos (reanudable y comprobada con su huella), los desempaqueta, deja el
//! motor en la raíz de esa carpeta y escribe la ficha. La ficha va la última: una carpeta sin ella
//! es una descarga a medias, que no se adopta y se retoma la vez siguiente.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::mensajes;
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::compilacion::{Compilacion, NumeroDeCompilacion, Variante};
use crate::motor::ficha::{ficha_junto_a, ruta_de_la_ficha, FichaDelMotor};
use crate::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
use crate::plataforma::EXTENSION_DE_LOS_EJECUTABLES;
use crate::revision::descarga::{descargar, Descarga, Fuente};

/// Dónde publica llama.cpp los paquetes de cada compilación: `<esto>/<compilación>/<paquete>`.
/// La misma dirección que usan los guiones de preparación (`$PublicacionesDeLlama`).
pub const PUBLICACIONES_DE_LLAMA: &str = "https://github.com/ggml-org/llama.cpp/releases/download";

/// Lo que precede al número en el nombre de la carpeta de una compilación descargada.
pub const PREFIJO_DE_LA_CARPETA: &str = "motor-";

/// El nombre del motor sin la extensión del sistema, como lo publica llama.cpp.
pub const NOMBRE_DEL_MOTOR: &str = "llama-server";

/// Lo que se exige libre en el disco además de los paquetes, para desempaquetarlos: el motor de
/// fábrica desempaquetado (b12977 con CUDA 12.4 para Windows) ocupa 1.451 MB (1.383 MiB) en 56
/// ficheros, según el directorio central de sus dos paquetes, medido el 07/12/2026 (la b10993,
/// medida igual, 1.168 MB en 55); el de Linux con CUDA 12.8 ocupa menos, 1.162 MB. Dos GiB lo
/// cubren con margen.
const MARGEN_DE_DISCO_EN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Lo que puede tardar `tar` en desempaquetar un paquete: el más grande de la compilación de
/// fábrica (b12977), el de las bibliotecas de CUDA para Linux, pesa 594 MB y se desempaqueta en
/// 3,1 s en un Linux de prueba con disco NVMe (07/12/2026); diez minutos solo cortan un `tar` colgado.
const TIEMPO_MAXIMO_DE_DESEMPAQUETAR: Duration = Duration::from_secs(600);

/// Hasta qué profundidad se busca el motor dentro de lo desempaquetado: el paquete de Linux lo
/// trae en `build/bin/`.
const PROFUNDIDAD_DE_LA_BUSQUEDA: usize = 3;

/// La carpeta de la compilación `numero` dentro de la de las herramientas.
pub fn carpeta_de_la_descarga(herramientas: &Path, numero: NumeroDeCompilacion) -> PathBuf {
    herramientas.join(format!("{PREFIJO_DE_LA_CARPETA}{numero}"))
}

/// La dirección de un paquete.
pub fn url_del_paquete(numero: NumeroDeCompilacion, nombre: &str) -> String {
    format!("{PUBLICACIONES_DE_LLAMA}/{numero}/{nombre}")
}

/// El nombre del motor en este sistema.
pub fn nombre_del_motor_en_este_sistema() -> String {
    format!("{NOMBRE_DEL_MOTOR}{EXTENSION_DE_LOS_EJECUTABLES}")
}

/// Lo que hace falta para descargar, con lo que toca el exterior inyectado para probarlo sin red.
pub struct Herramientas<'a> {
    /// La fuente de cada dirección.
    pub fuente_de: &'a dyn Fn(&str) -> Box<dyn Fuente>,
    /// Desempaqueta un paquete en una carpeta.
    pub desempaquetar: &'a dyn Fn(&Path, &Path) -> Resultado<()>,
    /// El espacio libre del disco de una carpeta, en bytes.
    pub espacio_libre: &'a dyn Fn(&Path) -> Resultado<u64>,
}

/// Descarga `compilacion` para `variante` en la carpeta de las herramientas y devuelve la carpeta
/// donde queda. `programator` es la versión que la eligió, que se anota en la ficha. Si ya estaba
/// completa, no baja nada.
///
/// Errores: [`Error::PuestaAlDiaDelMotor`] si un paquete no se baja o su huella no cuadra (y
/// entonces se borra), si no se puede desempaquetar o si dentro no está el motor.
pub fn descargar_compilacion(
    herramientas: &Path,
    compilacion: &Compilacion,
    variante: Variante,
    programator: &str,
    externos: &Herramientas,
) -> Resultado<PathBuf> {
    let numero = compilacion.version();
    let carpeta = carpeta_de_la_descarga(herramientas, numero);
    let motor = carpeta.join(nombre_del_motor_en_este_sistema());
    if ficha_junto_a(&motor).is_some_and(|ficha| ficha.compilacion() == numero) {
        return Ok(carpeta);
    }
    let paquetes = compilacion.paquetes_de(variante);
    if paquetes.is_empty() {
        return Err(Error::PuestaAlDiaDelMotor(mensajes::sin_paquetes(
            numero, variante,
        )));
    }
    ficheros::crear_carpeta(&carpeta)?;
    for paquete in &paquetes {
        let fuente = (externos.fuente_de)(&url_del_paquete(numero, paquete.nombre()));
        let destino = carpeta.join(paquete.nombre());
        let descarga = Descarga {
            fuente: fuente.as_ref(),
            destino: &destino,
            huella_sha256: paquete.sha256(),
            tamano: paquete.bytes(),
            margen_disco: MARGEN_DE_DISCO_EN_BYTES,
            avisar_cada: u64::MAX,
            espacio_libre: externos.espacio_libre,
        };
        descargar(&descarga, &mut |_| {}).map_err(|fallo| {
            Error::PuestaAlDiaDelMotor(mensajes::paquete_sin_bajar(paquete.nombre(), &fallo))
        })?;
    }
    for paquete in &paquetes {
        let ruta = carpeta.join(paquete.nombre());
        (externos.desempaquetar)(&ruta, &carpeta)?;
        ficheros::borrar_fichero_si_existe(&ruta)?;
    }
    subir_el_motor_a_la_raiz(&carpeta)?;
    let ficha = FichaDelMotor::nueva(numero, variante).para_programator(programator);
    ficheros::escribir(&ruta_de_la_ficha(&carpeta), &ficha.componer())?;
    Ok(carpeta)
}

/// Si el motor quedó en una subcarpeta (el paquete de Linux lo trae en `build/bin/`), sube los
/// ficheros de esa subcarpeta a la raíz, que es donde se busca. Sin motor en ninguna parte es un
/// error: el paquete ha cambiado de forma.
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
    for entrada in ficheros::entradas(&donde)? {
        if entrada.is_file() {
            if let Some(nombre) = entrada.file_name() {
                ficheros::renombrar(&entrada, &carpeta.join(nombre))?;
            }
        }
    }
    Ok(())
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
        let huella = crate::ficheros::huella_sha256_de_bytes(contenido);
        let bytes = contenido.len();
        let mut texto = format!(
            "fabrica = \"{numero}\"\n[[compilacion]]\nversion = \"{numero}\"\n\
             fecha = \"2026-12-01\"\nprogramator = \"1.6.0\"\narquitecturas = [\"llama\"]\n"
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
    use crate::revision::pruebas_comunes::sobra_espacio;

    fn externos<'a>(fuente_de: &'a dyn Fn(&str) -> Box<dyn Fuente>) -> Herramientas<'a> {
        Herramientas {
            fuente_de,
            desempaquetar: &desempaquetar_de_mentira,
            espacio_libre: &sobra_espacio,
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
