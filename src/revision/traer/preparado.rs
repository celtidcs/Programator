//! Traer un modelo entero: primero se prepara, sin cambiar nada de lo que hay, y después se completa
//! fichero a fichero.
//!
//! Cada fichero toma su nombre solo cuando está entero y comprobado. Si se corta a mitad, faltan
//! nombres, así que el modelo queda incompleto y nadie lo usa; repetir la orden sigue donde estaba.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::super::descarga::{
    al_colocar, descargar_con_sello, exigir_la_huella, lo_que_ha_quedado, poner_en_su_sitio,
    ruta_parcial, sello, Aviso, Comprobado, Descarga, Descargado, Fuente, FuenteDeFichero,
};
use super::super::mensajes;
use super::colocacion::{planear, Colocacion, DeDonde, Plan};
use super::piezas::{ModeloPedido, Pieza};
use super::se_queda::{quien_lo_usa, SeQueda, SiLoTienenAbierto};
use super::{Entorno, Traido};
use crate::cerrojo::{CerrojoDeCarpeta, FalloDelCerrojo};
use crate::error::{Error, Resultado};
use crate::ficheros::{self, Sello};
use crate::motor::carpeta_de_modelos::{que_le_falta, texto_de_incompleto};

/// El fichero de la carpeta de modelos sobre el que se toma el cerrojo en Windows.
const FICHERO_DEL_CERROJO: &str = ".cerrojo-de-descarga";

/// Por qué no se trajo un modelo.
#[derive(Debug)]
pub(crate) enum NoTraido {
    /// Ya hay otro fichero con ese nombre, y no se pisa.
    HayOtro(PathBuf),
    Fallo(Error),
}

impl From<Error> for NoTraido {
    fn from(fallo: Error) -> Self {
        Self::Fallo(fallo)
    }
}

impl From<NoTraido> for Error {
    fn from(no_traido: NoTraido) -> Self {
        match no_traido {
            NoTraido::HayOtro(destino) => Error::Revision(mensajes::ya_hay_otro(&destino)),
            NoTraido::Fallo(fallo) => fallo,
        }
    }
}

/// Un modelo que se puede traer, con lo que hay que hacer con cada fichero. Mientras existe, ningún
/// otro Programator descarga en la misma carpeta, si el disco admite cerrojos.
#[derive(Debug)]
pub(crate) struct Preparado<'a> {
    pedido: &'a ModeloPedido,
    plan: Plan,
    /// Si no se pudo tomar y tampoco se sabe que lo tenga otro, el porqué: algunas unidades de red y
    /// algunos USB no admiten cerrojos.
    turno: Result<CerrojoDeCarpeta, String>,
}

/// Toma el turno de la carpeta de modelos y decide qué hay que hacer.
pub(crate) fn preparar<'a>(
    pedido: &'a ModeloPedido,
    entorno: &Entorno,
    si_lo_tienen_abierto: SiLoTienenAbierto,
    avisar: &mut dyn FnMut(Aviso),
) -> Result<Preparado<'a>, NoTraido> {
    ficheros::crear_carpeta(&entorno.carpeta_de_modelos)?;
    let turno = el_turno(entorno)?;
    Ok(Preparado {
        pedido,
        plan: planear(pedido, entorno, si_lo_tienen_abierto, avisar)?,
        turno,
    })
}

/// El cerrojo de verdad de la carpeta de modelos.
pub(crate) fn tomar_el_turno(carpeta: &Path) -> Result<CerrojoDeCarpeta, FalloDelCerrojo> {
    CerrojoDeCarpeta::tomar(carpeta, FICHERO_DEL_CERROJO)
}

/// Solo falla si lo tiene otro Programator.
fn el_turno(entorno: &Entorno) -> Resultado<Result<CerrojoDeCarpeta, String>> {
    let carpeta = &entorno.carpeta_de_modelos;
    match (entorno.tomar_el_turno)(carpeta) {
        Ok(cerrojo) => Ok(Ok(cerrojo)),
        Err(FalloDelCerrojo::Ocupado { .. }) => {
            Err(Error::Revision(mensajes::otra_descarga_en_marcha(carpeta)))
        }
        Err(FalloDelCerrojo::NoSePudo(causa)) => Ok(Err(causa.to_string())),
    }
}

impl Preparado<'_> {
    /// Si ya está todo en su sitio.
    pub fn ya_estaba(&self) -> bool {
        match &self.plan {
            Plan::SeQuedaDondeEsta(_) => true,
            Plan::Colocar(plan) => plan.iter().all(|c| c.de_donde == DeDonde::YaEsta),
        }
    }

    /// Dónde está el modelo, si no es en la carpeta de modelos y no se puede mover, y por qué.
    pub fn donde_se_queda(&self) -> Option<&SeQueda> {
        match &self.plan {
            Plan::SeQuedaDondeEsta(queda) => Some(queda),
            Plan::Colocar(_) => None,
        }
    }

    /// Los bytes que hay que pedirle a Hugging Face; 0 si no hay que pedirle nada.
    pub fn por_bajar(&self) -> u64 {
        match &self.plan {
            Plan::SeQuedaDondeEsta(_) => 0,
            Plan::Colocar(plan) => plan
                .iter()
                .fold(0, |suma, c| suma.saturating_add(c.por_bajar())),
        }
    }

    /// Si falta algún fichero que no está en este equipo. Puede faltar aunque no quede nada por
    /// bajar: el `.parcial` está entero y sin comprobar.
    pub fn hay_que_bajar(&self) -> bool {
        match &self.plan {
            Plan::SeQuedaDondeEsta(_) => false,
            Plan::Colocar(plan) => plan.iter().any(|c| c.de_donde == DeDonde::Bajar),
        }
    }

    /// Hace lo que falta. La ruta que da es la que se le pasa al motor.
    pub fn completar(self, entorno: &Entorno, avisar: &mut dyn FnMut(Aviso)) -> Resultado<Traido> {
        let plan = match &self.plan {
            Plan::SeQuedaDondeEsta(queda) => return Ok(Traido::YaEstaba(queda.ruta.clone())),
            Plan::Colocar(plan) => plan,
        };
        let ruta = entorno
            .carpeta_de_modelos
            .join(&self.pedido.primera().nombre);
        if self.ya_estaba() {
            comprobar_que_esta_completo(&ruta)?;
            return Ok(Traido::YaEstaba(ruta));
        }
        if let Err(causa) = &self.turno {
            avisar(Aviso::SinCerrojo {
                causa: causa.clone(),
            });
        }
        for parcial in self.parciales_antiguos(entorno) {
            avisar(Aviso::ParcialAntiguo { parcial });
        }
        let mut bajados = 0u64;
        let mut puestos = Vec::new();
        for (puesto, colocacion) in por_donde_se_empieza(plan) {
            if self.pedido.cuantas() > 1 && colocacion.de_donde != DeDonde::YaEsta {
                avisar(Aviso::Parte {
                    nombre: colocacion.pieza.nombre.clone(),
                    puesto,
                    de: self.pedido.cuantas(),
                });
            }
            let (de_este, sello) = colocar(colocacion, self.pedido, entorno, avisar)?;
            bajados = bajados.saturating_add(de_este);
            puestos.push((colocacion, sello));
        }
        comprobar_que_esta_completo(&ruta)?;
        // Traer un modelo puede durar horas: lo primero que se puso ha podido cambiar.
        for (colocacion, sello) in &puestos {
            comprobado_ahora(
                &colocacion.destino,
                &colocacion.pieza,
                sello.as_ref(),
                avisar,
            )?;
        }
        Ok(Traido::Descargado(Descargado { ruta, bajados }))
    }

    /// Las descargas a medias que dejó una versión anterior en la subcarpeta del repositorio. Ni se
    /// aprovechan ni se borran.
    fn parciales_antiguos(&self, entorno: &Entorno) -> Vec<PathBuf> {
        self.pedido
            .piezas()
            .filter(|pieza| pieza.en_el_sitio != pieza.nombre)
            .map(|pieza| ruta_parcial(&entorno.carpeta_de_modelos.join(&pieza.en_el_sitio)))
            .filter(|parcial| parcial.is_file())
            .collect()
    }
}

/// Las partes con el puesto que ocupan, en el orden en que se traen: primero lo que se baja, que puede
/// durar horas, y al final lo que se mueve o se enlaza, para que nadie tenga ocasión de cambiarlo entre
/// que se pone y que se termina.
fn por_donde_se_empieza(plan: &[Colocacion]) -> Vec<(usize, &Colocacion)> {
    let mut en_orden: Vec<(usize, &Colocacion)> = (1..).zip(plan).collect();
    en_orden.sort_by_key(|(_, colocacion)| match colocacion.de_donde {
        DeDonde::YaEsta | DeDonde::Bajar => 0,
        DeDonde::Copiar(_) => 1,
        DeDonde::Mover(_) | DeDonde::Enlazar(_) => 2,
    });
    en_orden
}

/// Deja un fichero en su sitio, sin pisar lo que haya aparecido en él. Devuelve cuántos bytes se han
/// bajado y el sello de lo que ha quedado, que es lo que pide la lista.
fn colocar(
    colocacion: &Colocacion,
    pedido: &ModeloPedido,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<(u64, Option<Sello>)> {
    let destino = &colocacion.destino;
    let pieza = &colocacion.pieza;
    let visto = colocacion.sello.as_ref();
    match &colocacion.de_donde {
        DeDonde::YaEsta => Ok((0, colocacion.sello.clone())),
        DeDonde::Mover(antiguo) => {
            let comprobado = comprobado_ahora(antiguo, pieza, visto, avisar)?;
            let puesto = match poner_en_su_sitio(antiguo, destino, &comprobado, entorno.enlazar) {
                // En Windows, otro programa lo ha abierto después de decidir y no deja quitarlo de ahí.
                Err(Error::Escritura { causa, .. }) if ficheros::lo_tiene_ocupado_otro(&causa) => {
                    return enlazar_a(antiguo, colocacion, &comprobado, entorno, avisar);
                }
                puesto => puesto?,
            };
            quitar_el_parcial(destino, avisar);
            avisar(Aviso::Movido {
                desde: antiguo.clone(),
            });
            Ok((0, Some(puesto)))
        }
        DeDonde::Enlazar(igual) => {
            let comprobado = comprobado_ahora(igual, pieza, visto, avisar)?;
            enlazar_a(igual, colocacion, &comprobado, entorno, avisar)
        }
        DeDonde::Copiar(igual) => copiar_de(igual, colocacion, entorno, avisar),
        DeDonde::Bajar => {
            let fuente = (entorno.fuente_de)(pedido.repositorio(), &pieza.en_el_sitio);
            let (hecha, puesto) = traer_de(colocacion, fuente.as_ref(), entorno, avisar)?;
            Ok((hecha.bajados, Some(puesto)))
        }
    }
}

/// Deja en el destino un enlace a `igual` o, si el disco no lo admite, una copia.
fn enlazar_a(
    igual: &Path,
    colocacion: &Colocacion,
    comprobado: &Comprobado,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<(u64, Option<Sello>)> {
    let destino = &colocacion.destino;
    match (entorno.enlazar)(igual, destino) {
        Ok(()) => {}
        Err(causa) if causa.kind() == ErrorKind::AlreadyExists => {
            return Err(al_colocar(igual, destino, causa));
        }
        // No se contaba con copiar: la copia mira el disco otra vez.
        Err(_) => return copiar_de(igual, colocacion, entorno, avisar),
    }
    let puesto = lo_que_ha_quedado(destino, comprobado).inspect_err(|_| {
        // Solo se quita el nombre nuevo; el otro modelo conserva el suyo.
        let _ = std::fs::remove_file(destino);
    })?;
    quitar_el_parcial(destino, avisar);
    avisar(Aviso::Compartido {
        con: igual.to_path_buf(),
    });
    Ok((0, Some(puesto)))
}

fn copiar_de(
    igual: &Path,
    colocacion: &Colocacion,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<(u64, Option<Sello>)> {
    avisar(Aviso::Copia {
        desde: igual.to_path_buf(),
    });
    let fuente = FuenteDeFichero::nueva(igual.to_path_buf());
    let (_, puesto) = traer_de(colocacion, &fuente, entorno, avisar)?;
    if colocacion.es_el_de_la_subcarpeta(igual, &entorno.carpeta_de_modelos)
        && quien_lo_usa(entorno, igual).is_none()
    {
        avisar(Aviso::CopiaSobrante {
            copia: igual.to_path_buf(),
        });
    }
    Ok((0, Some(puesto)))
}

/// El fichero de `ruta` tal como está ahora, si sigue siendo el que pide la lista. Solo se vuelve a
/// leer entero si el sello de cuando se comprobó no lo demuestra.
fn comprobado_ahora<'p>(
    ruta: &Path,
    pieza: &'p Pieza,
    visto: Option<&Sello>,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Comprobado<'p>> {
    let ahora = sello(ruta, Sello::de)?;
    let huella = pieza.huella.as_str();
    if let Some(visto) = visto.filter(|visto| visto.sigue_igual_que(&ahora)) {
        return Ok(Comprobado {
            huella,
            sello: visto.clone(),
        });
    }
    avisar(Aviso::MiraLoQueHay {
        fichero: ruta.to_path_buf(),
    });
    let sello = exigir_la_huella(ruta, huella)?;
    Ok(Comprobado { huella, sello })
}

fn traer_de(
    colocacion: &Colocacion,
    fuente: &dyn Fuente,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<(Descargado, Sello)> {
    let descarga = Descarga {
        fuente,
        destino: &colocacion.destino,
        huella_sha256: &colocacion.pieza.huella,
        tamano: colocacion.pieza.tamano,
        margen_disco: entorno.margen_de_disco(),
        avisar_cada: entorno.avisar_cada_mib.saturating_mul(super::BYTES_POR_MIB),
        espacio_libre: entorno.espacio_libre,
        enlazar: entorno.enlazar,
    };
    descargar_con_sello(&descarga, avisar)
}

/// El de una descarga que se cortó, cuando el fichero ha llegado por otro camino. Si no se deja borrar
/// se dice y se sigue: el modelo está bien sin eso.
fn quitar_el_parcial(destino: &Path, avisar: &mut dyn FnMut(Aviso)) {
    let parcial = ruta_parcial(destino);
    if ficheros::borrar_fichero_si_existe(&parcial).is_err() {
        avisar(Aviso::ParcialSobrante { parcial });
    }
}

/// Con todos los ficheros puestos, el modelo se tiene que poder usar. En Windows puede no ser así si
/// alguno ya estaba con otras mayúsculas.
fn comprobar_que_esta_completo(ruta: &Path) -> Resultado<()> {
    match que_le_falta(ruta) {
        Some(juego) => Err(Error::Revision(texto_de_incompleto(&juego))),
        None => Ok(()),
    }
}
