//! Qué hay que hacer para que cada fichero de un modelo quede en la carpeta de modelos: nada, moverlo
//! de donde lo dejaban las versiones anteriores, enlazarlo o copiarlo de otro igual, o bajarlo.
//!
//! Aquí se mira el disco y se decide todo antes de empezar. Lo que ya hay no se cambia, y lo que usa
//! la configuración o a lo que lleva un enlace de la carpeta tampoco se mueve.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use super::super::descarga::{
    comprobar_que_no_es_un_enlace, huella_con_sello, ruta_parcial, sello, Aviso,
};
use super::super::mensajes;
use super::piezas::{ModeloPedido, Pieza};
use super::se_queda::{quien_lo_usa, PorQueSeQueda, SeQueda, SiLoTienenAbierto};
use super::{Entorno, NoTraido};
use crate::error::{Error, Resultado};
use crate::ficheros::{self, Enlazar, Sello};
use crate::motor::carpeta_de_modelos::{
    como_los_abre, ficheros_con_tamano, ordenar, texto_de_incompleto, texto_de_repetido,
    CarpetaDeModelos,
};
use crate::motor::fichero_de_modelo::es_gguf;

/// Lo que se añade al nombre del fichero para probar si el disco admite enlaces duros.
const SUFIJO_DE_PRUEBA_DE_ENLACE: &str = ".prueba-de-enlace";

/// De dónde sale un fichero del modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DeDonde {
    /// Ya está en su sitio, con su huella.
    YaEsta,
    /// De la subcarpeta donde lo dejaban las versiones anteriores a la 1.8.0.
    Mover(PathBuf),
    /// De otro fichero con el mismo contenido, sin ocupar más disco.
    Enlazar(PathBuf),
    /// Del mismo, en un disco que no admite enlaces.
    Copiar(PathBuf),
    /// De Hugging Face.
    Bajar,
}

/// Un fichero del modelo y lo que hay que hacer para tenerlo.
#[derive(Debug, Clone)]
pub(super) struct Colocacion {
    pub pieza: Pieza,
    pub destino: PathBuf,
    pub de_donde: DeDonde,
    /// El del fichero que ya se ha comprobado, sea el del destino o aquel del que sale. De lo que se
    /// baja no hay.
    pub sello: Option<Sello>,
}

impl Colocacion {
    /// Si `origen` es el suyo de la subcarpeta de su repositorio, y no el de otro modelo.
    pub fn es_el_de_la_subcarpeta(&self, origen: &Path, carpeta_de_modelos: &Path) -> bool {
        self.pieza.va_en_subcarpeta() && carpeta_de_modelos.join(&self.pieza.en_el_sitio) == origen
    }

    /// Los bytes que va a ocupar en el disco además de lo que ya ocupa.
    fn ocupara(&self) -> u64 {
        match self.de_donde {
            DeDonde::YaEsta | DeDonde::Mover(_) | DeDonde::Enlazar(_) => 0,
            DeDonde::Copiar(_) | DeDonde::Bajar => self.le_falta_al_parcial(),
        }
    }

    /// Los bytes que hay que pedirle a Hugging Face.
    pub fn por_bajar(&self) -> u64 {
        match self.de_donde {
            DeDonde::Bajar => self.le_falta_al_parcial(),
            _ => 0,
        }
    }

    fn le_falta_al_parcial(&self) -> u64 {
        let ya = std::fs::metadata(ruta_parcial(&self.destino)).map_or(0, |d| d.len());
        // Un parcial que pasa del tamaño no vale: se borra y se empieza de cero.
        self.pieza
            .tamano
            .checked_sub(ya)
            .unwrap_or(self.pieza.tamano)
    }
}

/// Qué hay que hacer para tener un modelo.
#[derive(Debug)]
pub(super) enum Plan {
    /// Está entero en la subcarpeta donde lo dejaban las versiones anteriores y no se puede mover.
    SeQuedaDondeEsta(SeQueda),
    /// Lo que hay que hacer con cada fichero, por orden.
    Colocar(Vec<Colocacion>),
}

/// Decide de dónde sale cada fichero de `pedido`. Falla sin haber cambiado nada si alguno no se
/// puede dejar en su sitio, si el modelo no se podría usar o si no cabe en el disco.
pub(super) fn planear(
    pedido: &ModeloPedido,
    entorno: &Entorno,
    si_lo_tienen_abierto: SiLoTienenAbierto,
    avisar: &mut dyn FnMut(Aviso),
) -> Result<Plan, NoTraido> {
    let carpeta = &entorno.carpeta_de_modelos;
    let en_la_carpeta = ficheros_con_tamano(carpeta)?;
    for pieza in pedido.piezas() {
        let destino = carpeta.join(&pieza.nombre);
        comprobar_que_no_es_un_enlace(&ruta_parcial(&destino))?;
        if !tiene_ese_tamano_o_no_esta(&destino, pieza.tamano) {
            return Err(NoTraido::HayOtro(destino));
        }
    }
    let mut busqueda = Busqueda {
        entorno,
        en_la_carpeta: &en_la_carpeta,
        huellas: BTreeMap::new(),
        sin_leer: BTreeMap::new(),
        sin_enlazar: None,
        avisar,
    };
    let se_queda = busqueda.donde_se_tiene_que_quedar(pedido);
    if let Some(queda) = busqueda.en_firme(se_queda, si_lo_tienen_abierto) {
        return Ok(Plan::SeQuedaDondeEsta(queda));
    }
    if let Some(motivo) = lo_que_estorba(pedido, carpeta, &en_la_carpeta) {
        return Err(Error::Revision(motivo).into());
    }
    let plan = pedido
        .piezas()
        .map(|pieza| busqueda.de_donde_sale(pieza))
        .collect::<Result<Vec<Colocacion>, NoTraido>>()?;
    // Leer un modelo tarda: han podido abrirlo entre medias, y entero vale donde está.
    let se_queda = busqueda.donde_se_tiene_que_quedar(pedido);
    if let Some(queda) = busqueda.en_firme(se_queda, si_lo_tienen_abierto) {
        return Ok(Plan::SeQuedaDondeEsta(queda));
    }
    comprobar_que_cabe(&plan, entorno)?;
    busqueda.decir_las_copias_que_sobran(&plan);
    Ok(Plan::Colocar(plan))
}

/// Si en `destino` no hay nada o hay un fichero que pesa eso. Lo demás es de otro.
fn tiene_ese_tamano_o_no_esta(destino: &Path, tamano: u64) -> bool {
    !hay_algo_en(destino)
        || std::fs::metadata(destino).is_ok_and(|datos| datos.is_file() && datos.len() == tamano)
}

/// Si el nombre está ocupado, también por un enlace que no lleva a ninguna parte.
fn hay_algo_en(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok()
}

/// Por qué no serviría bajar el modelo con lo que ya hay en la carpeta: no se usaría, o dejaría sin
/// usar otro que ahora se usa. Dos modelos con el mismo nombre comparten las cifras del registro.
fn lo_que_estorba(
    pedido: &ModeloPedido,
    carpeta: &Path,
    en_la_carpeta: &[(String, u64)],
) -> Option<String> {
    let nombres: Vec<&str> = pedido.piezas().map(|pieza| pieza.nombre.as_str()).collect();
    let antes = con_los_nombres_pedidos(&nombres, carpeta, en_la_carpeta);
    let mut despues = antes.clone();
    for pieza in pedido.piezas() {
        if !antes.iter().any(|(nombre, _)| *nombre == pieza.nombre) {
            despues.push((pieza.nombre.clone(), pieza.tamano));
        }
    }
    let antes = ordenar(&antes, &como_los_abre(carpeta, &antes));
    let despues = ordenar(&despues, &como_los_abre(carpeta, &despues));
    let se_usaria = |fichero: &str| {
        despues
            .modelos
            .iter()
            .any(|(usado, _)| usado.as_str() == fichero)
    };
    let primera = pedido.primera().nombre.as_str();
    let sin_usar = std::iter::once(primera)
        .chain(antes.modelos.iter().map(|(fichero, _)| fichero.as_str()))
        .find(|fichero| !se_usaria(fichero))?;
    Some(mensajes::no_se_usaria(
        primera,
        &por_que_no_se_usa(&despues, sin_usar),
    ))
}

/// Lo que hay en la carpeta, con el nombre pedido en los ficheros que el sistema abre con él aunque
/// se llamen de otra manera: en Windows, con otras mayúsculas. Sin esto, cada uno contaría dos veces.
/// Si no se sabe cuál abre, se quedan los dos: de lo que hay en el destino decide después la huella.
fn con_los_nombres_pedidos(
    pedidos: &[&str],
    carpeta: &Path,
    en_la_carpeta: &[(String, u64)],
) -> Vec<(String, u64)> {
    let lo_abre = como_los_abre(carpeta, en_la_carpeta);
    let mut con_nombres = en_la_carpeta.to_vec();
    for pedido in pedidos {
        let cual = en_la_carpeta
            .iter()
            .position(|(nombre, _)| lo_abre(pedido, nombre));
        if let Some(cual) = cual {
            con_nombres[cual].0 = pedido.to_string();
        }
    }
    con_nombres
}

fn por_que_no_se_usa(carpeta: &CarpetaDeModelos, fichero: &str) -> String {
    let repetido = carpeta
        .repetidos
        .iter()
        .find(|repetido| repetido.no_se_usa == fichero)
        .map(texto_de_repetido);
    let incompleto = carpeta
        .incompletos
        .iter()
        .find(|juego| juego.primera_parte == fichero)
        .map(texto_de_incompleto);
    repetido.or(incompleto).unwrap_or_default()
}

struct Busqueda<'a, 'b> {
    entorno: &'a Entorno<'a>,
    en_la_carpeta: &'a [(String, u64)],
    /// Las que ya se han calculado, con el sello de antes: varias partes pueden pesar lo mismo.
    huellas: BTreeMap<PathBuf, Option<(String, Sello)>>,
    /// Los que pesan lo mismo que una pieza y no se han podido leer enteros.
    sin_leer: BTreeMap<PathBuf, SinLeer>,
    /// El primero que no se puede compartir con un enlace, y por qué.
    sin_enlazar: Option<(PathBuf, String)>,
    avisar: &'b mut dyn FnMut(Aviso),
}

struct SinLeer {
    causa: String,
    /// Si es porque otro programa lo tiene abierto y no lo permite.
    ocupado: bool,
    /// Si ya se ha dicho que no se aprovecha.
    dicho: bool,
}

impl Busqueda<'_, '_> {
    fn de_donde_sale(&mut self, pieza: &Pieza) -> Result<Colocacion, NoTraido> {
        let destino = self.entorno.carpeta_de_modelos.join(&pieza.nombre);
        let (de_donde, sello) = if self.ya_se_sabe_que_es(&destino, pieza) {
            (DeDonde::YaEsta, self.sello_de(&destino))
        } else if hay_algo_en(&destino) {
            (self.avisar)(Aviso::MiraLoQueHay {
                fichero: destino.clone(),
            });
            let (que_hay, antes) = que_hay_en(&destino, &pieza.huella)?;
            match que_hay {
                EnElDestino::ElMismo => {
                    // Otra parte que pese lo mismo se compara con esta.
                    let vista = antes.clone().map(|antes| (pieza.huella.clone(), antes));
                    self.huellas.insert(destino.clone(), vista);
                    (DeDonde::YaEsta, antes)
                }
                EnElDestino::Otro => return Err(NoTraido::HayOtro(destino)),
                EnElDestino::Nada => (DeDonde::Bajar, None),
            }
        } else if let Some(origen) = self.en_la_subcarpeta(pieza)? {
            if self.se_puede_mover(&origen) {
                let sello = self.sello_de(&origen);
                (DeDonde::Mover(origen), sello)
            } else {
                self.compartir(origen, &destino)
            }
        } else if let Some(igual) = self.uno_igual(pieza) {
            self.compartir(igual, &destino)
        } else {
            self.decir_lo_que_no_se_aprovecha();
            (DeDonde::Bajar, None)
        };
        Ok(Colocacion {
            pieza: pieza.clone(),
            destino,
            de_donde,
            sello,
        })
    }

    fn compartir(&mut self, igual: PathBuf, destino: &Path) -> (DeDonde, Option<Sello>) {
        // El enlace de prueba cambia en Unix la fecha del cambio: el sello bueno es el de después, si
        // justo antes nadie lo había tocado desde que se leyó.
        let antes = self.sello_de(&igual).filter(|visto| {
            sello(&igual, Sello::de).is_ok_and(|ahora| visto.sigue_igual_que(&ahora))
        });
        let probado = probar_un_enlace(self.entorno.enlazar, &igual, destino);
        let ahora = Sello::de(&igual).ok();
        let sello = antes
            .zip(ahora)
            .filter(|(antes, ahora)| antes.sigue_igual_tras_moverlo(ahora))
            .map(|(_, ahora)| ahora);
        let de_donde = match probado {
            Ok(()) => DeDonde::Enlazar(igual),
            Err(causa) => {
                self.sin_enlazar
                    .get_or_insert_with(|| (igual.clone(), causa.to_string()));
                DeDonde::Copiar(igual)
            }
        };
        (de_donde, sello)
    }

    /// Si ya se ha calculado la huella de `ruta` y es la de `pieza`.
    fn ya_se_sabe_que_es(&self, ruta: &Path, pieza: &Pieza) -> bool {
        self.huellas
            .get(ruta)
            .and_then(Option::as_ref)
            .is_some_and(|(huella, _)| huella.eq_ignore_ascii_case(&pieza.huella))
    }

    fn sello_de(&self, ruta: &Path) -> Option<Sello> {
        let (_, sello) = self.huellas.get(ruta)?.as_ref()?;
        Some(sello.clone())
    }

    /// Si se deja quitar de donde está y, sin él ahí, se seguirían cargando el modelo de la configuración
    /// y los que son un enlace de la carpeta. Si no se puede saber, no se mueve.
    fn se_puede_mover(&self, ruta: &Path) -> bool {
        ficheros::comprobar_que_se_deja_quitar(ruta).is_ok()
            && quien_lo_usa(self.entorno, ruta).is_none()
    }

    /// El modelo en la subcarpeta de su repositorio, si está ahí entero, hay algo que lo usa ahí y no
    /// está ya en la carpeta de modelos.
    fn donde_se_tiene_que_quedar(&mut self, pedido: &ModeloPedido) -> Option<SeQueda> {
        let carpeta = &self.entorno.carpeta_de_modelos;
        if pedido
            .piezas()
            .all(|pieza| hay_algo_en(&carpeta.join(&pieza.nombre)))
        {
            return None;
        }
        let ahi: Vec<PathBuf> = pedido
            .piezas()
            .map(|pieza| self.sin_enlaces_en_la_subcarpeta(pieza))
            .collect::<Option<_>>()?;
        if ahi.iter().all(|ruta| self.se_puede_mover(ruta)) {
            return None;
        }
        // Las huellas, al final, que es lo que tarda.
        let son_las_suyas = pedido
            .piezas()
            .zip(&ahi)
            .all(|(pieza, ruta)| self.es_igual(ruta, pieza));
        if !son_las_suyas {
            return None;
        }
        // De lo que se queda por la configuración o por un enlace no hay nada que cerrar.
        let lo_usan = ahi.iter().find_map(|ruta| quien_lo_usa(self.entorno, ruta));
        let por_que = lo_usan.or_else(|| {
            ahi.iter()
                .find(|ruta| ficheros::comprobar_que_se_deja_quitar(ruta).is_err())
                .map(|ruta| PorQueSeQueda::LoTieneAbiertoOtro {
                    fichero: ruta.clone(),
                })
        })?;
        let ruta = ahi.into_iter().next()?;
        Some(SeQueda { ruta, por_que })
    }

    /// Si lo que se ha visto que se queda no tiene remedio. Lo tiene si solo está abierto y se pide
    /// compartirlo, salvo que ya se sepa que el disco no admite el enlace.
    fn en_firme(
        &mut self,
        se_queda: Option<SeQueda>,
        si_lo_tienen_abierto: SiLoTienenAbierto,
    ) -> Option<SeQueda> {
        let queda = se_queda?;
        let PorQueSeQueda::LoTieneAbiertoOtro { fichero } = &queda.por_que else {
            (self.avisar)(Aviso::SeQuedaDondeEsta {
                por_que: queda.por_que.clone(),
            });
            return Some(queda);
        };
        match si_lo_tienen_abierto {
            SiLoTienenAbierto::SeQueda => {
                (self.avisar)(Aviso::NoSeMueve {
                    ruta: fichero.clone(),
                });
                Some(queda)
            }
            SiLoTienenAbierto::SeComparte => {
                let (fichero, causa) = self.sin_enlazar.clone()?;
                Some(SeQueda {
                    por_que: PorQueSeQueda::AbiertoYSinEnlaces { fichero, causa },
                    ..queda
                })
            }
        }
    }

    /// De lo que ya está en su sitio, lo que además sigue en la subcarpeta como otro fichero igual que
    /// nada usa. No, si son dos nombres del mismo contenido: borrarlo no libera nada.
    fn decir_las_copias_que_sobran(&mut self, plan: &[Colocacion]) {
        for puesta in plan.iter().filter(|c| c.de_donde == DeDonde::YaEsta) {
            let Some(copia) = self.sin_enlaces_en_la_subcarpeta(&puesta.pieza) else {
                continue;
            };
            if ficheros::son_dos_ficheros(&copia, &puesta.destino)
                && quien_lo_usa(self.entorno, &copia).is_none()
                && self.es_igual(&copia, &puesta.pieza)
            {
                (self.avisar)(Aviso::CopiaSobrante { copia });
            }
        }
    }

    /// El mismo fichero en la subcarpeta de su repositorio, si se llega a él sin pasar por ningún
    /// enlace: lo que hay detrás de uno es de otra carpeta y no se mueve. Falla si otro programa no deja
    /// comprobarlo, porque bajarlo dejaría dos copias.
    fn en_la_subcarpeta(&mut self, pieza: &Pieza) -> Resultado<Option<PathBuf>> {
        let Some(ruta) = self.sin_enlaces_en_la_subcarpeta(pieza) else {
            return Ok(None);
        };
        if self.es_igual(&ruta, pieza) {
            return Ok(Some(ruta));
        }
        if self.sin_leer.get(&ruta).is_some_and(|s| s.ocupado) {
            return Err(Error::Revision(mensajes::lo_tiene_abierto_otro(&ruta)));
        }
        Ok(None)
    }

    fn decir_lo_que_no_se_aprovecha(&mut self) {
        for (fichero, sin_leer) in self.sin_leer.iter_mut().filter(|(_, s)| !s.dicho) {
            sin_leer.dicho = true;
            (self.avisar)(Aviso::NoSeAprovecha {
                fichero: fichero.clone(),
                causa: sin_leer.causa.clone(),
            });
        }
    }

    fn sin_enlaces_en_la_subcarpeta(&self, pieza: &Pieza) -> Option<PathBuf> {
        // Sin subcarpeta, ese nombre es el de un modelo de la carpeta: se comparte, no se mueve.
        if !pieza.va_en_subcarpeta() {
            return None;
        }
        let mut ruta = self.entorno.carpeta_de_modelos.clone();
        for tramo in pieza.en_el_sitio.split('/') {
            ruta.push(tramo);
            if std::fs::symlink_metadata(&ruta).ok()?.is_symlink() {
                return None;
            }
        }
        Some(ruta)
    }

    /// Otro modelo, o parte de otro, de la carpeta con el mismo contenido.
    fn uno_igual(&mut self, pieza: &Pieza) -> Option<PathBuf> {
        self.en_la_carpeta
            .iter()
            .filter(|(nombre, bytes)| *bytes == pieza.tamano && es_gguf(nombre))
            .map(|(nombre, _)| self.entorno.carpeta_de_modelos.join(nombre))
            .find(|ruta| self.es_igual(ruta, pieza))
    }

    /// Si `ruta` es un fichero, y no un enlace, con el tamaño y la huella de `pieza`. Uno que no se
    /// deja leer no lo es: entonces se baja.
    fn es_igual(&mut self, ruta: &Path, pieza: &Pieza) -> bool {
        let pesa_igual = std::fs::symlink_metadata(ruta)
            .is_ok_and(|datos| datos.is_file() && datos.len() == pieza.tamano);
        if !pesa_igual {
            return false;
        }
        if !self.huellas.contains_key(ruta) {
            (self.avisar)(Aviso::MiraLoQueHay {
                fichero: ruta.to_path_buf(),
            });
            // Con este sello puesto, si se pudo tomar, ya nadie lo ocupa mientras se lee.
            let puesto = Sello::de(ruta);
            let vista = huella_con_sello(ruta, Sello::de, ficheros::huella_sha256)
                .map_err(|fallo| {
                    let ocupado = puesto.as_ref().is_err_and(ficheros::lo_tiene_ocupado_otro);
                    let causa = if ocupado {
                        mensajes::lo_tienen_abierto()
                    } else {
                        fallo.to_string()
                    };
                    let sin_leer = SinLeer {
                        causa,
                        ocupado,
                        dicho: false,
                    };
                    self.sin_leer.insert(ruta.to_path_buf(), sin_leer);
                })
                .ok();
            self.huellas.insert(ruta.to_path_buf(), vista);
        }
        self.ya_se_sabe_que_es(ruta, pieza)
    }
}

/// Si se puede dejar en `destino` un enlace duro a `igual`: se hace uno de prueba y se quita. Hay que
/// saberlo antes de empezar, porque de eso depende lo que se va a ocupar.
fn probar_un_enlace(enlazar: Enlazar, igual: &Path, destino: &Path) -> io::Result<()> {
    let mut nombre = destino.as_os_str().to_owned();
    nombre.push(SUFIJO_DE_PRUEBA_DE_ENLACE);
    let prueba = PathBuf::from(nombre);
    enlazar(igual, &prueba)?;
    std::fs::remove_file(&prueba)
}

/// Todo lo que se va a escribir más el margen tiene que caber en el disco; si no, no se empieza.
fn comprobar_que_cabe(plan: &[Colocacion], entorno: &Entorno) -> Resultado<()> {
    let ocupara = plan
        .iter()
        .fold(0u64, |suma, c| suma.saturating_add(c.ocupara()));
    if ocupara == 0 {
        return Ok(());
    }
    let necesita = ocupara.saturating_add(entorno.margen_de_disco());
    let carpeta = &entorno.carpeta_de_modelos;
    let libre = (entorno.espacio_libre)(carpeta)?;
    if libre < necesita {
        return Err(Error::Revision(mensajes::sin_espacio(
            necesita, libre, carpeta,
        )));
    }
    Ok(())
}

/// Lo que hay ya en el destino de una descarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnElDestino {
    Nada,
    /// Un fichero con la huella pedida.
    ElMismo,
    /// Un fichero con otra huella, u otra cosa: no se pisa.
    Otro,
}

/// Con el sello de antes de leerlo, si se ha leído.
pub(super) fn que_hay_en(destino: &Path, huella: &str) -> Resultado<(EnElDestino, Option<Sello>)> {
    if !hay_algo_en(destino) {
        return Ok((EnElDestino::Nada, None));
    }
    if !destino.is_file() {
        return Ok((EnElDestino::Otro, None));
    }
    let (que_hay, sello) = huella_con_sello(destino, Sello::de, ficheros::huella_sha256)?;
    let cual = if que_hay.eq_ignore_ascii_case(huella) {
        EnElDestino::ElMismo
    } else {
        EnElDestino::Otro
    };
    Ok((cual, Some(sello)))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// «ẞ» es la mayúscula de «ß», pero casi ningún disco abre la una con la otra: el que está con el
    /// nombre pedido y no se vio al leer la carpeta es otro fichero. En uno de Linux que no distingue
    /// las mayúsculas es el mismo, y se cuenta con el nombre pedido.
    #[test]
    fn un_nombre_parecido_que_abre_otro_fichero_no_se_toma_por_el_pedido() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("ß.gguf"), "uno").unwrap();
        let es_el_mismo = carpeta.path().join("ẞ.gguf").is_file();
        std::fs::write(carpeta.path().join("ẞ.gguf"), "otro").unwrap();
        let vistos = [("ß.gguf".to_string(), 3)];
        let con = |pedido| con_los_nombres_pedidos(&[pedido], carpeta.path(), &vistos);
        let contado = if es_el_mismo { "ẞ.gguf" } else { "ß.gguf" };
        assert_eq!(con("ẞ.gguf"), [(contado.to_string(), 3)]);
        assert_eq!(con("ß.gguf"), vistos);
        assert_eq!(con("otro.gguf"), vistos);
    }
}
