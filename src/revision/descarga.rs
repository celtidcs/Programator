//! La descarga de un modelo: a `<fichero>.parcial`, reanudable, y comprobada con su huella antes
//! de quedarse con su nombre.
//!
//! De dónde salen los bytes es un [`Fuente`]: HTTP con `ureq` en producción y una de mentira en
//! las pruebas. El espacio libre llega como una función, para que las pruebas digan cuánto hay.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::catalogo::AGENTE;
use super::mensajes;
use super::traer::PorQueSeQueda;
use crate::error::{Error, Resultado};
use crate::ficheros::{self, Enlazar, Sello};

/// Lo que se añade al nombre del fichero mientras se descarga.
pub(crate) const SUFIJO_PARCIAL: &str = ".parcial";
use crate::ficheros::TAMANO_DEL_TROZO;
/// La respuesta HTTP de un trozo pedido con `Range`.
const ESTADO_CONTENIDO_PARCIAL: u16 = 206;
/// La de un `Range` que empieza donde el fichero ya se ha acabado.
const ESTADO_RANGO_IMPOSIBLE: u16 = 416;
/// Cuántas veces se lee un fichero que cambia mientras se calcula su huella: la segunda, por si ya ha
/// terminado de cambiar o solo le habían tocado la fecha. En lo normal basta con una.
const LECTURAS_MAXIMAS: usize = 2;

/// De dónde se descarga.
pub trait Fuente {
    /// El contenido desde el byte `desde`. Si la fuente no sabe empezar por ahí, da el contenido
    /// entero y lo dice con `reanuda = false`.
    fn abrir(&self, desde: u64) -> Resultado<Apertura>;
    /// Los primeros `bytes` bytes del contenido, como mucho, para mirar su cabecera antes de
    /// bajarlo entero.
    fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>>;
}

pub struct Apertura {
    /// Si lo que llega empieza en el byte pedido o en el primero.
    pub reanuda: bool,
    pub lector: Box<dyn Read>,
}

/// Lo que pasa durante la descarga, para decirlo según ocurre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aviso {
    /// Había un `.parcial` y el servidor acepta seguir desde ahí.
    Reanuda {
        desde: u64,
    },
    /// Había un `.parcial`, pero el servidor no acepta `Range`.
    EmpiezaDeCero {
        tenia: u64,
    },
    Avance {
        llevados: u64,
        total: u64,
    },
    CompruebaLaHuella,
    /// Empieza una de las partes de un modelo partido.
    Parte {
        nombre: String,
        puesto: usize,
        de: usize,
    },
    /// Se va a calcular la huella de un fichero que ya estaba, que en uno grande tarda.
    MiraLoQueHay {
        fichero: PathBuf,
    },
    /// Estaba en la subcarpeta de una versión anterior y se ha movido.
    Movido {
        desde: PathBuf,
    },
    /// Otro modelo ya tenía ese fichero: los dos comparten el mismo contenido del disco.
    Compartido {
        con: PathBuf,
    },
    /// Otro modelo ya tenía ese fichero y se va a copiar.
    Copia {
        desde: PathBuf,
    },
    /// No se pudo tomar el cerrojo de la carpeta de modelos, y no porque lo tenga otro.
    SinCerrojo {
        causa: String,
    },
    /// Una versión anterior dejó una descarga a medias en la subcarpeta del repositorio.
    ParcialAntiguo {
        parcial: PathBuf,
    },
    /// En Windows, otro programa lo tiene abierto y no deja moverlo: el modelo se queda donde está.
    NoSeMueve {
        ruta: PathBuf,
    },
    /// Algo lo usa, o lo puede usar, donde está: el modelo no se mueve.
    SeQuedaDondeEsta {
        por_que: PorQueSeQueda,
    },
    /// El fichero ya está en la carpeta de modelos y sigue también, como otro igual, en la subcarpeta de
    /// una versión anterior.
    CopiaSobrante {
        copia: PathBuf,
    },
    /// Podría ser el mismo fichero, pero no se ha podido leer entero.
    NoSeAprovecha {
        fichero: PathBuf,
        causa: String,
    },
    /// Una descarga a medias que ya no hace falta y no se ha podido borrar.
    ParcialSobrante {
        parcial: PathBuf,
    },
}

/// Una descarga.
pub struct Descarga<'a> {
    pub fuente: &'a dyn Fuente,
    /// Dónde se queda el fichero si la huella cuadra.
    pub destino: &'a Path,
    pub huella_sha256: &'a str,
    /// En bytes.
    pub tamano: u64,
    /// Lo que se deja libre en el disco además de lo que falta por bajar, en bytes.
    pub margen_disco: u64,
    /// Cada cuántos bytes se dice el avance.
    pub avisar_cada: u64,
    pub espacio_libre: &'a dyn Fn(&Path) -> Resultado<u64>,
    /// Pone al fichero otro nombre, sin copiarlo.
    pub enlazar: Enlazar<'a>,
}

/// Una descarga terminada y comprobada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descargado {
    pub ruta: PathBuf,
    /// Lo que se bajó en esta vez; menos que el tamaño si se reanudó.
    pub bajados: u64,
}

/// Descarga, reanudando lo que haya, y se queda con el fichero solo si su huella es la esperada.
/// Si se corta, el `.parcial` se queda para la siguiente vez; si la huella no cuadra, se borra.
pub fn descargar(descarga: &Descarga, avisar: &mut dyn FnMut(Aviso)) -> Resultado<Descargado> {
    descargar_con_sello(descarga, avisar).map(|(hecha, _)| hecha)
}

/// Lo de [`descargar`], con el sello del fichero en su sitio: mientras siga igual, su huella es la
/// que se acaba de comprobar.
pub(super) fn descargar_con_sello(
    descarga: &Descarga,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<(Descargado, Sello)> {
    let carpeta = descarga.destino.parent().unwrap_or(Path::new(""));
    ficheros::crear_carpeta(carpeta)?;
    let parcial = ruta_parcial(descarga.destino);
    comprobar_que_no_es_un_enlace(&parcial)?;
    let mut desde = tamano_de(&parcial);
    if desde > descarga.tamano {
        ficheros::borrar_fichero_si_existe(&parcial)?;
        desde = 0;
    }
    comprobar_el_espacio(descarga, carpeta, desde)?;
    let mut bajados = 0;
    if desde < descarga.tamano {
        let apertura = descarga.fuente.abrir(desde)?;
        if desde > 0 && apertura.reanuda {
            avisar(Aviso::Reanuda { desde });
        } else if desde > 0 {
            avisar(Aviso::EmpiezaDeCero { tenia: desde });
            desde = 0;
        }
        bajados = copiar(apertura.lector, &parcial, desde, descarga, avisar)?;
        let llevados = desde.saturating_add(bajados);
        if desde > 0 && bajados == 0 {
            return Err(Error::Revision(mensajes::no_hay_mas_que_bajar(
                llevados,
                descarga.tamano,
                &parcial,
            )));
        }
        if llevados < descarga.tamano {
            return Err(Error::Revision(mensajes::descarga_cortada(
                llevados,
                descarga.tamano,
                &parcial,
            )));
        }
    }
    avisar(Aviso::CompruebaLaHuella);
    // Un parcial que ya estaba entero no lo ha escrito esta descarga.
    let tomar = if bajados > 0 {
        Sello::de_lo_recien_escrito
    } else {
        Sello::de
    };
    let (huella, comprobado) = huella_con_sello(&parcial, tomar, ficheros::huella_sha256)?;
    if !huella.eq_ignore_ascii_case(descarga.huella_sha256) {
        comprobado.soltar();
        ficheros::borrar_fichero_si_existe(&parcial)?;
        return Err(Error::Revision(mensajes::huella_distinta(
            descarga.huella_sha256,
            &huella,
        )));
    }
    let puesto = poner_en_su_sitio(
        &parcial,
        descarga.destino,
        &Comprobado {
            huella: descarga.huella_sha256,
            sello: comprobado,
        },
        descarga.enlazar,
    )
    .map_err(|fallo| match fallo {
        Error::Escritura { causa, .. } if ficheros::lo_tiene_ocupado_otro(&causa) => {
            Error::Revision(mensajes::no_deja_darle_su_nombre(&parcial))
        }
        otro => otro,
    })?;
    let hecha = Descargado {
        ruta: descarga.destino.to_path_buf(),
        bajados,
    };
    Ok((hecha, puesto))
}

/// Un fichero del que se ha comprobado la huella, con el sello que tenía al empezar a calcularla.
pub(super) struct Comprobado<'a> {
    pub huella: &'a str,
    pub sello: Sello,
}

/// Le pone a `origen` el nombre `destino`, sin pisar lo que haya, y comprueba que lo que queda en
/// `destino` es lo comprobado. Si no lo es, lo devuelve a `origen` y falla.
pub(super) fn poner_en_su_sitio(
    origen: &Path,
    destino: &Path,
    comprobado: &Comprobado,
    enlazar: Enlazar,
) -> Resultado<Sello> {
    ficheros::mover_sin_pisar(origen, destino, enlazar)
        .map_err(|causa| al_colocar(origen, destino, causa))?;
    lo_que_ha_quedado(destino, comprobado).inspect_err(|_| {
        // Si tampoco se puede devolver, el fallo que se cuenta es el primero.
        let _ = ficheros::mover_sin_pisar(destino, origen, enlazar);
    })
}

/// El fallo de poner `origen` en `destino`: que ha aparecido otro, o lo que diga el sistema.
pub(super) fn al_colocar(origen: &Path, destino: &Path, causa: std::io::Error) -> Error {
    if causa.kind() == std::io::ErrorKind::AlreadyExists {
        return Error::Revision(mensajes::aparecio_otro(destino, origen));
    }
    Error::Escritura {
        ruta: destino.to_path_buf(),
        causa,
    }
}

/// El sello de lo que hay en `destino`, recién puesto, si es lo que se comprobó. Solo se vuelve a leer
/// si el sello no lo demuestra.
pub(super) fn lo_que_ha_quedado(destino: &Path, comprobado: &Comprobado) -> Resultado<Sello> {
    let ahora = sello(destino, Sello::de_lo_recien_escrito)?;
    if comprobado.sello.sigue_igual_tras_moverlo(&ahora) {
        return Ok(ahora);
    }
    exigir_la_huella(destino, comprobado.huella)
}

/// La huella de un fichero, con el sello de antes de empezar a leerlo. Un cambio durante la lectura no
/// tiene por qué verse en la huella, si es en lo ya leído: entonces se lee otra vez.
pub(super) fn huella_con_sello(
    ruta: &Path,
    tomar: fn(&Path) -> std::io::Result<Sello>,
    calcular: impl Fn(&Path) -> Resultado<String>,
) -> Resultado<(String, Sello)> {
    ficheros::mandar_al_disco(ruta);
    for _ in 0..LECTURAS_MAXIMAS {
        let antes = sello(ruta, tomar)?;
        let huella = calcular(ruta)?;
        if !antes.ha_cambiado(&sello(ruta, tomar)?) {
            return Ok((huella, antes));
        }
    }
    Err(Error::Revision(mensajes::no_deja_de_cambiar(ruta)))
}

/// Vuelve a leer `ruta` y falla si su huella ya no es la que se comprobó.
pub(super) fn exigir_la_huella(ruta: &Path, huella: &str) -> Resultado<Sello> {
    let (la_de_ahora, sello) = huella_con_sello(ruta, Sello::de, ficheros::huella_sha256)?;
    if la_de_ahora.eq_ignore_ascii_case(huella) {
        return Ok(sello);
    }
    Err(Error::Revision(mensajes::cambio_mientras_tanto(ruta)))
}

pub(super) fn sello(
    ruta: &Path,
    tomar: impl Fn(&Path) -> std::io::Result<Sello>,
) -> Resultado<Sello> {
    tomar(ruta).map_err(|causa| {
        if ficheros::lo_tiene_ocupado_otro(&causa) {
            return Error::Revision(mensajes::lo_tiene_abierto_otro(ruta));
        }
        Error::Lectura {
            ruta: ruta.to_path_buf(),
            causa,
        }
    })
}

/// `modelo.gguf` → `modelo.gguf.parcial`.
pub fn ruta_parcial(destino: &Path) -> PathBuf {
    let mut nombre = destino.as_os_str().to_owned();
    nombre.push(SUFIJO_PARCIAL);
    PathBuf::from(nombre)
}

/// Un `.parcial` que es un enlace se escribiría fuera de la carpeta, encima de lo que haya allí.
pub(super) fn comprobar_que_no_es_un_enlace(ruta: &Path) -> Resultado<()> {
    match std::fs::symlink_metadata(ruta) {
        Ok(datos) if !datos.is_file() => Err(Error::Revision(mensajes::no_es_un_fichero(ruta))),
        _ => Ok(()),
    }
}

/// Lo que ya pesa un fichero; 0 si no existe.
fn tamano_de(ruta: &Path) -> u64 {
    std::fs::metadata(ruta).map_or(0, |datos| datos.len())
}

/// Lo que falta por bajar más el margen tiene que caber en el disco; si no, no se pide nada.
fn comprobar_el_espacio(descarga: &Descarga, carpeta: &Path, desde: u64) -> Resultado<()> {
    let necesita = (descarga.tamano - desde).saturating_add(descarga.margen_disco);
    let libre = (descarga.espacio_libre)(carpeta)?;
    if libre < necesita {
        return Err(Error::Revision(mensajes::sin_espacio(
            necesita, libre, carpeta,
        )));
    }
    Ok(())
}

/// Copia lo que llega al `.parcial`: detrás de lo que había si se reanuda, o desde cero. Devuelve
/// lo que se ha escrito. Si la lectura falla, lo escrito se queda.
///
/// No escribe más allá del tamaño anunciado: si el servidor manda más, se para ahí, se borra el
/// `.parcial` (lo que llega no es lo anunciado) y se dice. Sin el corte, un servidor que no
/// terminara llenaría el disco antes de que la huella pudiera decir nada.
fn copiar(
    mut lector: Box<dyn Read>,
    parcial: &Path,
    desde: u64,
    descarga: &Descarga,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<u64> {
    let error_de_escritura = |causa| Error::Escritura {
        ruta: parcial.to_path_buf(),
        causa,
    };
    let mut fichero = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(desde > 0)
        .truncate(desde == 0)
        .open(parcial)
        .map_err(error_de_escritura)?;
    let cada = descarga.avisar_cada.max(1);
    let mut siguiente_aviso = (desde / cada).saturating_add(1).saturating_mul(cada);
    let mut trozo = vec![0u8; TAMANO_DEL_TROZO];
    let mut escritos: u64 = 0;
    let restante = descarga.tamano.saturating_sub(desde);
    loop {
        let leidos = match lector.read(&mut trozo) {
            Ok(0) => break,
            Ok(leidos) => leidos,
            Err(causa) if causa.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(causa) => {
                let llevados = desde.saturating_add(escritos);
                return Err(Error::Revision(mensajes::descarga_cortada_por(
                    llevados,
                    descarga.tamano,
                    parcial,
                    &causa,
                )));
            }
        };
        let cabe = restante.saturating_sub(escritos);
        if leidos as u64 > cabe {
            drop(fichero);
            ficheros::borrar_fichero_si_existe(parcial)?;
            return Err(Error::Revision(mensajes::descarga_mas_larga(
                descarga.tamano,
                parcial,
            )));
        }
        fichero
            .write_all(&trozo[..leidos])
            .map_err(error_de_escritura)?;
        escritos = escritos.saturating_add(leidos as u64);
        let llevados = desde.saturating_add(escritos);
        if llevados >= siguiente_aviso {
            avisar(Aviso::Avance {
                llevados,
                total: descarga.tamano,
            });
            siguiente_aviso = (llevados / cada).saturating_add(1).saturating_mul(cada);
        }
    }
    fichero.flush().map_err(error_de_escritura)?;
    Ok(escritos)
}

/// La descarga de verdad, por HTTP. Guarda el agente que recibe y lo reutiliza en cada apertura,
/// también al reanudar; ver [`agente_de_descarga`].
pub struct FuenteHttp {
    url: String,
    agente: ureq::Agent,
}

impl FuenteHttp {
    /// La fuente del fichero en `url`, pedido con `agente`, que puede ser compartido: clonar un
    /// agente de `ureq` comparte su configuración y sus conexiones.
    pub fn nueva(url: String, agente: ureq::Agent) -> Self {
        Self { url, agente }
    }
}

/// El agente HTTP de las descargas: `tiempo_espera` para conectar y para cada lectura, como
/// `timeout_connect` y `timeout_read` de `ureq` 2; sin tope total, porque la descarga entera puede
/// durar una hora.
pub fn agente_de_descarga(tiempo_espera: Duration) -> ureq::Agent {
    crate::red::configuracion()
        .timeout_connect(Some(tiempo_espera))
        .timeout_per_read(Some(tiempo_espera))
        .build()
        .into()
}

impl Fuente for FuenteHttp {
    fn abrir(&self, desde: u64) -> Resultado<Apertura> {
        let mut peticion = self.agente.get(&self.url).header("User-Agent", AGENTE);
        if desde > 0 {
            peticion = peticion.header("Range", &format!("bytes={desde}-"));
        }
        let respuesta = match peticion.call() {
            Err(ureq::Error::StatusCode(ESTADO_RANGO_IMPOSIBLE)) if desde > 0 => {
                return Ok(Apertura {
                    reanuda: true,
                    lector: Box::new(std::io::empty()),
                });
            }
            contestado => contestado.map_err(|causa| {
                Error::Revision(mensajes::descarga_sin_empezar(&self.url, &causa))
            })?,
        };
        Ok(Apertura {
            reanuda: respuesta.status().as_u16() == ESTADO_CONTENIDO_PARCIAL,
            lector: Box::new(respuesta.into_body().into_reader()),
        })
    }

    /// Pide los primeros `bytes` con `Range: bytes=0-<bytes-1>`. Hugging Face contesta a
    /// `resolve/main` con un 302 hacia su CDN, y `ureq` lleva la cabecera `Range` también tras la
    /// redirección (solo quita `Authorization`, `Cookie` y `Content-Length`). Si un servidor no
    /// entiende `Range` y manda el fichero entero, se lee igual solo hasta `bytes`.
    fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>> {
        let ultimo = bytes.saturating_sub(1);
        let respuesta = self
            .agente
            .get(&self.url)
            .header("User-Agent", AGENTE)
            .header("Range", &format!("bytes=0-{ultimo}"))
            .call()
            .map_err(|causa| Error::Revision(mensajes::descarga_sin_empezar(&self.url, &causa)))?;
        Ok(Box::new(respuesta.into_body().into_reader().take(bytes)))
    }
}

/// Una copia de otro fichero del disco, con las mismas comprobaciones que una descarga.
pub(super) struct FuenteDeFichero {
    ruta: PathBuf,
}

impl FuenteDeFichero {
    pub fn nueva(ruta: PathBuf) -> Self {
        Self { ruta }
    }

    fn desde(&self, desde: u64) -> Resultado<std::fs::File> {
        let abierto = std::fs::File::open(&self.ruta).and_then(|mut fichero| {
            fichero.seek(SeekFrom::Start(desde))?;
            Ok(fichero)
        });
        abierto.map_err(|causa| Error::Lectura {
            ruta: self.ruta.clone(),
            causa,
        })
    }
}

impl Fuente for FuenteDeFichero {
    fn abrir(&self, desde: u64) -> Resultado<Apertura> {
        Ok(Apertura {
            reanuda: true,
            lector: Box::new(self.desde(desde)?),
        })
    }

    fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>> {
        Ok(Box::new(self.desde(0)?.take(bytes)))
    }
}

/// La dirección de un fichero de un repositorio, con cada tramo del repositorio y del fichero
/// codificado para la URL: un nombre con `?`, `#` o un espacio pediría otra cosa.
pub fn url_del_fichero(sitio: &str, repositorio: &str, fichero: &str) -> String {
    use crate::revision::catalogo::ruta_del_repositorio;
    format!(
        "{}/{}/resolve/main/{}",
        sitio.trim_end_matches('/'),
        ruta_del_repositorio(repositorio),
        ruta_del_repositorio(fichero)
    )
}

/// Pone a `origen` el nombre `destino`, sin copiarlo. Falla si el disco no lo admite o si `destino` ya
/// existe.
pub fn enlazar(origen: &Path, destino: &Path) -> std::io::Result<()> {
    std::fs::hard_link(origen, destino)
}

/// El espacio libre de verdad, del disco donde está `carpeta`.
pub fn espacio_libre(carpeta: &Path) -> Resultado<u64> {
    fs4::available_space(carpeta).map_err(|causa| Error::Lectura {
        ruta: carpeta.to_path_buf(),
        causa,
    })
}

#[cfg(test)]
mod pruebas {
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;
    use crate::revision::pruebas_comunes::sobra_espacio;

    const CONTENIDO: &[u8] = b"Esto es un modelo de mentira.";

    fn huella(bytes: &[u8]) -> String {
        crate::ficheros::huella_sha256_de_bytes(bytes)
    }

    /// Da el contenido de tres en tres bytes y, si se le dice, falla tras unos cuantos.
    struct Lector {
        datos: Vec<u8>,
        posicion: usize,
        falla_en: Option<usize>,
    }

    impl Read for Lector {
        fn read(&mut self, destino: &mut [u8]) -> std::io::Result<usize> {
            if self.falla_en.is_some_and(|n| self.posicion >= n) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionReset,
                    "se cayó la red",
                ));
            }
            let hasta = (self.posicion + 3)
                .min(self.datos.len())
                .min(self.falla_en.unwrap_or(usize::MAX));
            let n = hasta - self.posicion;
            destino[..n].copy_from_slice(&self.datos[self.posicion..hasta]);
            self.posicion = hasta;
            Ok(n)
        }
    }

    struct FuenteFalsa {
        admite_rango: bool,
        falla_en: Option<usize>,
        pedidos: RefCell<Vec<u64>>,
    }

    impl FuenteFalsa {
        fn nueva() -> Self {
            Self {
                admite_rango: true,
                falla_en: None,
                pedidos: RefCell::new(vec![]),
            }
        }
    }

    impl Fuente for FuenteFalsa {
        fn abrir(&self, desde: u64) -> Resultado<Apertura> {
            self.pedidos.borrow_mut().push(desde);
            let reanuda = self.admite_rango && desde > 0;
            let inicio = if reanuda { desde as usize } else { 0 };
            Ok(Apertura {
                reanuda,
                lector: Box::new(Lector {
                    datos: CONTENIDO[inicio..].to_vec(),
                    posicion: 0,
                    falla_en: self.falla_en,
                }),
            })
        }

        fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>> {
            Ok(Box::new(CONTENIDO.take(bytes)))
        }
    }

    fn descarga<'a>(
        fuente: &'a dyn Fuente,
        destino: &'a Path,
        huella: &'a str,
        espacio: &'a dyn Fn(&Path) -> Resultado<u64>,
    ) -> Descarga<'a> {
        Descarga {
            fuente,
            destino,
            huella_sha256: huella,
            tamano: CONTENIDO.len() as u64,
            margen_disco: 0,
            avisar_cada: 1024,
            espacio_libre: espacio,
            enlazar: &enlazar,
        }
    }

    fn sin_avisos(_: Aviso) {}

    /// Alguien escribe en lo que ya se ha leído y devuelve la fecha. En Linux se nota y se lee otra
    /// vez; en Windows no le deja el sistema.
    #[test]
    fn un_cambio_mientras_se_calcula_la_huella_no_pasa_por_bueno() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("m.gguf");
        let escribir_con_su_fecha = |contenido: &str| {
            let fichero = std::fs::File::options().write(true).open(&ruta)?;
            let fecha = fichero.metadata()?.modified()?;
            std::fs::write(&ruta, contenido)?;
            fichero.set_modified(fecha)
        };
        for siempre in [false, true] {
            std::fs::write(&ruta, "bueno").unwrap();
            // La fecha del cambio avanza a saltos de unos milisegundos.
            std::thread::sleep(Duration::from_millis(50));
            let lecturas = std::cell::Cell::new(0);
            let calculada = huella_con_sello(&ruta, Sello::de, |ruta| {
                let leida = ficheros::huella_sha256(ruta);
                lecturas.set(lecturas.get() + 1);
                if siempre || lecturas.get() == 1 {
                    std::thread::sleep(Duration::from_millis(50));
                    let escrito = escribir_con_su_fecha(&format!("malo{}", lecturas.get()));
                    assert_eq!(escrito.is_ok(), cfg!(unix), "{escrito:?}");
                }
                leida
            });
            let ahora = ficheros::huella_sha256(&ruta).unwrap();
            match calculada {
                Ok((huella, _)) => assert_eq!(huella, ahora),
                Err(fallo) => assert!(siempre && fallo.to_string().contains("cambia mientras")),
            }
            assert_eq!(lecturas.get(), if cfg!(unix) { 2 } else { 1 });
        }
    }

    #[test]
    fn con_la_huella_buena_se_queda_con_su_nombre() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("modelos").join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let hecha = descargar(
            &descarga(&fuente, &destino, &buena, &sobra_espacio),
            &mut sin_avisos,
        )
        .unwrap();
        assert_eq!(hecha.ruta, destino);
        assert_eq!(hecha.bajados, CONTENIDO.len() as u64);
        assert_eq!(std::fs::read(&destino).unwrap(), CONTENIDO);
        assert!(!ruta_parcial(&destino).exists());
    }

    /// Un servidor que manda más de lo anunciado no llena el disco: se corta en el tamaño, se
    /// borra el `.parcial` y se dice por qué, sin llegar a mirar la huella.
    #[test]
    fn lo_que_pasa_del_tamano_anunciado_se_corta() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let anunciado = &CONTENIDO[..CONTENIDO.len() - 5];
        let buena = huella(anunciado);
        let mut avisos = Vec::new();
        let fallo = descargar(
            &Descarga {
                tamano: anunciado.len() as u64,
                ..descarga(&fuente, &destino, &buena, &sobra_espacio)
            },
            &mut |aviso| avisos.push(aviso),
        )
        .unwrap_err()
        .to_string();
        assert!(
            fallo.contains(&format!("más de los {} bytes anunciados", anunciado.len())),
            "{fallo}"
        );
        assert!(!avisos.contains(&Aviso::CompruebaLaHuella), "{avisos:?}");
        assert!(!destino.exists());
        assert!(!ruta_parcial(&destino).exists());
    }

    #[test]
    fn con_la_huella_mala_se_borra_el_parcial() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let mala = huella(b"otra cosa");
        let fallo = descargar(
            &descarga(&fuente, &destino, &mala, &sobra_espacio),
            &mut sin_avisos,
        )
        .unwrap_err()
        .to_string();
        assert!(
            fallo.contains(&mala) && fallo.contains(&huella(CONTENIDO)),
            "{fallo}"
        );
        assert!(!destino.exists());
        assert!(!ruta_parcial(&destino).exists());
    }

    #[test]
    fn un_corte_deja_el_parcial_y_la_siguiente_vez_pide_lo_que_falta() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let buena = huella(CONTENIDO);
        let que_se_corta = FuenteFalsa {
            falla_en: Some(10),
            ..FuenteFalsa::nueva()
        };
        let fallo = descargar(
            &descarga(&que_se_corta, &destino, &buena, &sobra_espacio),
            &mut sin_avisos,
        )
        .unwrap_err()
        .to_string();
        assert!(fallo.contains("se cayó la red"), "{fallo}");
        assert_eq!(
            std::fs::read(ruta_parcial(&destino)).unwrap(),
            &CONTENIDO[..10]
        );

        let fuente = FuenteFalsa::nueva();
        let mut avisos = vec![];
        let hecha = descargar(
            &descarga(&fuente, &destino, &buena, &sobra_espacio),
            &mut |aviso| avisos.push(aviso),
        )
        .unwrap();
        assert_eq!(*fuente.pedidos.borrow(), [10]);
        assert_eq!(hecha.bajados, CONTENIDO.len() as u64 - 10);
        assert_eq!(avisos[0], Aviso::Reanuda { desde: 10 });
        assert_eq!(std::fs::read(&destino).unwrap(), CONTENIDO);
    }

    #[test]
    fn un_servidor_sin_range_empieza_de_cero_y_lo_dice() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        std::fs::write(ruta_parcial(&destino), &CONTENIDO[..10]).unwrap();
        let fuente = FuenteFalsa {
            admite_rango: false,
            ..FuenteFalsa::nueva()
        };
        let buena = huella(CONTENIDO);
        let mut avisos = vec![];
        descargar(
            &descarga(&fuente, &destino, &buena, &sobra_espacio),
            &mut |aviso| avisos.push(aviso),
        )
        .unwrap();
        assert_eq!(avisos[0], Aviso::EmpiezaDeCero { tenia: 10 });
        assert_eq!(std::fs::read(&destino).unwrap(), CONTENIDO);
    }

    #[test]
    fn un_parcial_ya_completo_no_pide_nada_y_se_comprueba() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        std::fs::write(ruta_parcial(&destino), CONTENIDO).unwrap();
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let hecha = descargar(
            &descarga(&fuente, &destino, &buena, &sobra_espacio),
            &mut sin_avisos,
        )
        .unwrap();
        assert!(fuente.pedidos.borrow().is_empty());
        assert_eq!(hecha.bajados, 0);
        assert!(destino.exists());
    }

    #[test]
    fn un_parcial_mas_grande_que_el_fichero_se_tira_y_se_empieza_de_cero() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        std::fs::write(ruta_parcial(&destino), [CONTENIDO, b"sobra"].concat()).unwrap();
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        descargar(
            &descarga(&fuente, &destino, &buena, &sobra_espacio),
            &mut sin_avisos,
        )
        .unwrap();
        assert_eq!(*fuente.pedidos.borrow(), [0]);
        assert_eq!(std::fs::read(&destino).unwrap(), CONTENIDO);
    }

    #[test]
    fn sin_espacio_no_se_pide_nada_y_se_dice_cuanto_falta() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let poco = |_: &Path| -> Resultado<u64> { Ok(5) };
        let mut con_margen = descarga(&fuente, &destino, &buena, &poco);
        con_margen.margen_disco = 100;
        let fallo = descargar(&con_margen, &mut sin_avisos)
            .unwrap_err()
            .to_string();
        assert!(fuente.pedidos.borrow().is_empty());
        let necesita = CONTENIDO.len() as u64 + 100;
        assert!(
            fallo.contains(&format!("({necesita} bytes)")) && fallo.contains("(5 bytes)"),
            "{fallo}"
        );
    }

    /// Lo que baja más el margen, al byte: con uno menos no se empieza.
    #[test]
    fn el_margen_de_disco_cuenta_hasta_el_ultimo_byte() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let necesita = CONTENIDO.len() as u64 + 100;
        for (libre, cabe) in [(necesita - 1, false), (necesita, true)] {
            let hay = |_: &Path| -> Resultado<u64> { Ok(libre) };
            let mut con_margen = descarga(&fuente, &destino, &buena, &hay);
            con_margen.margen_disco = 100;
            assert_eq!(descargar(&con_margen, &mut sin_avisos).is_ok(), cabe);
        }
    }

    /// La lista dice más de lo que tiene el servidor: repetir no puede dar otra cosa, y se dice qué
    /// hacer en vez de pedir que se repita.
    #[test]
    fn si_ya_esta_bajado_todo_lo_que_hay_y_falta_se_dice_que_hacer() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let mut de_mas = descarga(&fuente, &destino, &buena, &sobra_espacio);
        de_mas.tamano += 5;
        let fallo = || {
            let fallo = descargar(&de_mas, &mut sin_avisos).unwrap_err();
            fallo.to_string()
        };
        assert!(fallo().contains("se cortó"));
        let repetida = fallo();
        assert!(
            repetida.contains("el servidor no tiene más") && repetida.contains("m.gguf.parcial"),
            "{repetida}"
        );
        assert!(ruta_parcial(&destino).exists());
    }

    /// Un servidor contesta 416 al pedirle desde donde el fichero ya se ha acabado.
    #[test]
    fn por_http_un_416_es_que_no_hay_mas() {
        let contestar_416 = || {
            let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/m.gguf", escucha.local_addr().unwrap());
            std::thread::spawn(move || {
                let (mut conexion, _) = escucha.accept().unwrap();
                let mut lector = BufReader::new(conexion.try_clone().unwrap());
                let mut linea = String::new();
                while lector.read_line(&mut linea).unwrap() > 2 {
                    linea.clear();
                }
                conexion
                    .write_all(
                        b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\
                          Connection: close\r\n\r\n",
                    )
                    .unwrap();
            });
            url
        };
        assert_eq!(
            leer_todo(http(contestar_416()).abrir(10).unwrap()),
            b"".to_vec()
        );
        // Sin haber pedido un trozo, es un fallo como otro cualquiera.
        assert!(http(contestar_416()).abrir(0).is_err());
    }

    #[test]
    fn el_avance_se_dice_cada_vez_que_se_pasa_la_cifra() {
        let carpeta = tempfile::tempdir().unwrap();
        let destino = carpeta.path().join("m.gguf");
        let fuente = FuenteFalsa::nueva();
        let buena = huella(CONTENIDO);
        let mut cada_diez = descarga(&fuente, &destino, &buena, &sobra_espacio);
        cada_diez.avisar_cada = 10;
        let mut avances = vec![];
        descargar(&cada_diez, &mut |aviso| {
            if let Aviso::Avance { llevados, .. } = aviso {
                avances.push(llevados);
            }
        })
        .unwrap();
        // De tres en tres: se pasa el 10 al llegar a 12, y el 20 al llegar a 21.
        assert_eq!(avances, [12, 21]);
    }

    #[test]
    fn la_url_de_un_fichero_es_la_de_resolve() {
        assert_eq!(
            url_del_fichero("https://huggingface.co/", "a/b", "m-Q4_K_M.gguf"),
            "https://huggingface.co/a/b/resolve/main/m-Q4_K_M.gguf"
        );
        assert_eq!(
            url_del_fichero("https://h.co", "a/b c", "carpeta/m?#.gguf"),
            "https://h.co/a/b%20c/resolve/main/carpeta/m%3F%23.gguf"
        );
    }

    /// Un servidor HTTP de una sola petición en 127.0.0.1, que entiende `Range` o no. Devuelve
    /// la URL y lo que le llegó en la cabecera `Range`.
    fn servidor(entiende_range: bool) -> (String, std::thread::JoinHandle<Option<String>>) {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.gguf", escucha.local_addr().unwrap());
        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut lector = BufReader::new(conexion.try_clone().unwrap());
            let mut rango = None;
            loop {
                let mut linea = String::new();
                lector.read_line(&mut linea).unwrap();
                if linea.trim().is_empty() {
                    break;
                }
                if let Some(valor) = linea.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    rango = Some(valor.trim().to_string());
                }
            }
            let desde: usize = match (&rango, entiende_range) {
                (Some(r), true) => r.trim_end_matches('-').parse().unwrap(),
                _ => 0,
            };
            let cuerpo = &CONTENIDO[desde..];
            let estado = if desde > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            write!(
                conexion,
                "HTTP/1.1 {estado}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                cuerpo.len()
            )
            .unwrap();
            conexion.write_all(cuerpo).unwrap();
            rango
        });
        (url, hilo)
    }

    fn leer_todo(apertura: Apertura) -> Vec<u8> {
        let mut leido = vec![];
        let mut lector = apertura.lector;
        lector.read_to_end(&mut leido).unwrap();
        leido
    }

    fn http(url: String) -> FuenteHttp {
        FuenteHttp::nueva(url, agente_de_descarga(Duration::from_secs(5)))
    }

    #[test]
    fn por_http_se_pide_el_resto_con_range_y_el_206_reanuda() {
        let (url, hilo) = servidor(true);
        let apertura = http(url).abrir(10).unwrap();
        assert!(apertura.reanuda);
        assert_eq!(leer_todo(apertura), &CONTENIDO[10..]);
        assert_eq!(hilo.join().unwrap().as_deref(), Some("10-"));
    }

    #[test]
    fn por_http_un_200_no_reanuda() {
        let (url, hilo) = servidor(false);
        let apertura = http(url).abrir(10).unwrap();
        assert!(!apertura.reanuda);
        assert_eq!(leer_todo(apertura), CONTENIDO);
        hilo.join().unwrap();
    }

    /// Contesta una petición con un 302 hacia `destino`, como `resolve/main` de Hugging Face, que
    /// manda los ficheros grandes a su CDN.
    fn redirigir_a(destino: String) -> String {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/resolve/main/m.gguf",
            escucha.local_addr().unwrap()
        );
        std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut lector = BufReader::new(conexion.try_clone().unwrap());
            let mut linea = String::new();
            while lector.read_line(&mut linea).unwrap() > 2 {
                linea.clear();
            }
            write!(
                conexion,
                "HTTP/1.1 302 Found\r\nLocation: {destino}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            )
            .unwrap();
        });
        url
    }

    #[test]
    fn por_http_el_range_sobrevive_a_una_redireccion() {
        let (destino, hilo) = servidor(true);
        let apertura = http(redirigir_a(destino)).abrir(10).unwrap();
        assert!(apertura.reanuda);
        assert_eq!(leer_todo(apertura), &CONTENIDO[10..]);
        assert_eq!(hilo.join().unwrap().as_deref(), Some("10-"));
    }

    /// Contesta una petición como el CDN de Hugging Face a una lectura parcial: con `Range`, un
    /// 206 con `Content-Range` y solo los bytes pedidos; sin él, un 200 con todo. Devuelve la URL
    /// y lo que le llegó en la cabecera `Range`.
    fn servidor_parcial(contenido: Vec<u8>) -> (String, std::thread::JoinHandle<Option<String>>) {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/xet-bridge/m.gguf", escucha.local_addr().unwrap());
        let hilo = std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut lector = BufReader::new(conexion.try_clone().unwrap());
            let mut rango = None;
            loop {
                let mut linea = String::new();
                lector.read_line(&mut linea).unwrap();
                if linea.trim().is_empty() {
                    break;
                }
                if let Some(valor) = linea.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    rango = Some(valor.trim().to_string());
                }
            }
            let total = contenido.len();
            let hasta = rango
                .as_deref()
                .and_then(|r| r.strip_prefix("0-"))
                .and_then(|ultimo| ultimo.parse::<usize>().ok())
                .map_or(total, |ultimo| (ultimo + 1).min(total));
            let cabeceras = if rango.is_some() {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{total}\r\n",
                    hasta - 1
                )
            } else {
                "HTTP/1.1 200 OK\r\n".to_string()
            };
            write!(
                conexion,
                "{cabeceras}Content-Length: {hasta}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            conexion.write_all(&contenido[..hasta]).unwrap();
            rango
        });
        (url, hilo)
    }

    /// Lo que se ha visto en Hugging Face con un `.gguf`: un 302 hacia otra dirección y, allí, un
    /// 206 con `Content-Range`. El cliente lleva `Range` tras la redirección y solo llegan los
    /// bytes pedidos.
    #[test]
    fn por_http_el_principio_se_pide_con_range_tambien_tras_la_redireccion() {
        let contenido: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        let (destino, hilo) = servidor_parcial(contenido.clone());
        let mut lector = http(redirigir_a(destino)).principio(1024).unwrap();
        let mut leido = vec![];
        lector.read_to_end(&mut leido).unwrap();
        assert_eq!(hilo.join().unwrap().as_deref(), Some("0-1023"));
        assert_eq!(leido, &contenido[..1024]);
    }

    /// Un servidor que no entiende `Range` manda todo, y se lee solo lo pedido.
    #[test]
    fn por_http_sin_range_el_principio_se_queda_en_lo_pedido() {
        let (url, hilo) = servidor(false);
        let mut leido = vec![];
        http(url)
            .principio(5)
            .unwrap()
            .read_to_end(&mut leido)
            .unwrap();
        assert_eq!(leido, &CONTENIDO[..5]);
        assert_eq!(hilo.join().unwrap().as_deref(), Some("0-4"));
    }

    /// Contesta las cabeceras y unos pocos bytes y se calla sin cerrar, hasta que la prueba suelte
    /// el emisor que devuelve.
    fn servidor_que_se_calla() -> (String, std::sync::mpsc::Sender<()>) {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.gguf", escucha.local_addr().unwrap());
        let (soltar, esperar) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let (mut conexion, _) = escucha.accept().unwrap();
            let mut lector = BufReader::new(conexion.try_clone().unwrap());
            let mut linea = String::new();
            while lector.read_line(&mut linea).unwrap() > 2 {
                linea.clear();
            }
            write!(
                conexion,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                CONTENIDO.len()
            )
            .unwrap();
            conexion.write_all(&CONTENIDO[..5]).unwrap();
            let _ = esperar.recv();
        });
        (url, soltar)
    }

    #[test]
    fn por_http_una_descarga_que_se_calla_falla_por_el_plazo_de_lectura() {
        let (url, soltar) = servidor_que_se_calla();
        let tiempo_espera = Duration::from_millis(300);
        let fuente = FuenteHttp::nueva(url, agente_de_descarga(tiempo_espera));
        let configuracion = fuente.agente.config().clone();
        assert_eq!(configuracion.timeouts().connect, Some(tiempo_espera));
        assert_eq!(configuracion.timeouts().global, None);

        let (dar, recibir) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let resultado = fuente.abrir(0).and_then(|apertura| {
                let mut lector = apertura.lector;
                let mut leido = vec![];
                lector
                    .read_to_end(&mut leido)
                    .map_err(|e| Error::Revision(e.to_string()))
            });
            let _ = dar.send(resultado.is_err());
        });

        let fallo = recibir.recv_timeout(Duration::from_secs(10));
        drop(soltar);
        assert_eq!(
            fallo,
            Ok(true),
            "la descarga callada tiene que fallar, no colgarse"
        );
    }

    #[test]
    fn por_http_desde_el_principio_no_se_manda_range() {
        let (url, hilo) = servidor(true);
        let apertura = http(url).abrir(0).unwrap();
        assert_eq!(leer_todo(apertura), CONTENIDO);
        assert_eq!(hilo.join().unwrap(), None);
    }
}
