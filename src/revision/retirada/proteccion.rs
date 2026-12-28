//! Lo que no se borra aunque su nombre no lo delate: el modelo en uso con otro nombre, un fichero que
//! le hace falta, y uno al que lleva un enlace de otro modelo de la carpeta. Se mira el fichero del
//! disco, no cómo se llama: su número, si el disco los da bien, y su ruta real. Si no se puede saber,
//! tampoco se borra.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::error::{Error, Resultado};
use crate::ficheros::{self, Ficha, Fichas};
use crate::motor::partes::{escrito_con_el_nombre, nombre_del_modelo};
use crate::revision::mensajes;

/// Lo que no deja quitar unos ficheros de donde están.
#[derive(Debug)]
pub(in crate::revision) enum Impide {
    /// El modelo de la configuración es, o lleva, uno de ellos.
    LaConfiguracion {
        fichero: PathBuf,
        del_modelo: PathBuf,
    },
    /// Los enlaces de la carpeta que se quedan y dejarían de funcionar, y a qué lleva cada uno.
    Enlaces(Vec<(String, String)>),
    /// No se ha podido mirar `ruta`, y sin eso no se sabe.
    SinMirar {
        ruta: PathBuf,
        causa: io::Error,
    },
    /// `fichero` puede ser, visto por otro camino, el que se abre con `usado`: el modelo en uso o un enlace
    /// de la carpeta.
    PuedeSerOtro {
        fichero: PathBuf,
        usado: PathBuf,
    },
    Fallo(Error),
}

impl From<Error> for Impide {
    fn from(fallo: Error) -> Self {
        Self::Fallo(fallo)
    }
}

impl From<Impide> for Error {
    fn from(impide: Impide) -> Self {
        Error::Revision(match impide {
            Impide::LaConfiguracion {
                fichero,
                del_modelo,
            } => mensajes::retirar_un_fichero_en_uso(&fichero, &del_modelo),
            Impide::Enlaces(enlaces) => mensajes::retirar_lo_enlazado(&enlaces),
            Impide::SinMirar { ruta, causa } => {
                mensajes::retirar_sin_poder_comprobar(&ruta, &causa)
            }
            Impide::PuedeSerOtro { fichero, usado } => {
                mensajes::retirar_lo_que_puede_ser_otro(&fichero, &usado)
            }
            Impide::Fallo(fallo) => return fallo,
        })
    }
}

/// Por qué no se puede quitar de su sitio alguno de los ficheros que `se_van`, si es del modelo en uso
/// o si al quitarlo se rompe un enlace de `carpeta` que se queda.
pub(in crate::revision) fn que_les_impide_irse(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    carpeta: &Path,
    ficha: Fichas,
) -> Option<Impide> {
    mirar_segun(se_van, en_uso, carpeta, ficha).err()
}

/// Qué tiene que ver lo que se va con el modelo en uso, que se sigue cargando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoQueSeVa {
    EsDeOtroModelo,
    /// Todo está también en el modelo en uso, con otros nombres del disco: es otra entrada del mismo.
    SigueEnElQueSeUsa,
}

/// Falla con el motivo si no se pueden borrar, según lo que diga `ficha` de cada fichero.
pub(super) fn exigir_segun(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    carpeta: &Path,
    ficha: Fichas,
) -> Resultado<LoQueSeVa> {
    Ok(mirar_segun(se_van, en_uso, carpeta, ficha)?)
}

fn mirar_segun(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    carpeta: &Path,
    ficha: Fichas,
) -> Result<LoQueSeVa, Impide> {
    let lo_que_se_va = mirar_lo_que_se_sabe(se_van, en_uso, carpeta, ficha)?;
    exigir_que_no_quede_la_duda(se_van, en_uso, carpeta, ficha)?;
    Ok(lo_que_se_va)
}

/// Falla si alguno de los que `se_van` puede ser, visto por otro camino, un fichero del modelo en uso o
/// aquel al que lleva un enlace de `carpeta`.
fn exigir_que_no_quede_la_duda(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    carpeta: &Path,
    ficha: Fichas,
) -> Result<(), Impide> {
    let enlaces = ficheros::entradas(carpeta)?
        .into_iter()
        .filter(|ruta| ruta.is_symlink() && !se_van.contains(ruta));
    let se_quedan: Vec<PathBuf> = en_uso.iter().cloned().chain(enlaces).collect();
    for ruta in se_van {
        // Lo que no se deja mirar ya se ha negado, o no está.
        let Ok(la_suya) = ficha(ruta) else { continue };
        let puede_ser_el = |otro: &&PathBuf| {
            ficha(otro).is_ok_and(|la_otra| la_suya.no_se_sabe_si_es_el_mismo(&la_otra))
        };
        if let Some(otro) = se_quedan.iter().find(puede_ser_el) {
            return Err(Impide::PuedeSerOtro {
                fichero: ruta.clone(),
                usado: otro.clone(),
            });
        }
    }
    Ok(())
}

/// Lo que se sabe que impide quitarlos, sin contar lo dudoso.
fn mirar_lo_que_se_sabe(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    carpeta: &Path,
    ficha: Fichas,
) -> Result<LoQueSeVa, Impide> {
    if se_van.is_empty() {
        return Ok(LoQueSeVa::EsDeOtroModelo);
    }
    let numera_bien = numera_bien_los_ficheros(carpeta, ficha)?;
    let lo_que_se_va = exigir_que_no_le_hagan_falta(se_van, en_uso, numera_bien, ficha)?;
    let enlaces = enlaces_que_se_rompen(se_van, carpeta, numera_bien, ficha)?;
    if !enlaces.is_empty() {
        return Err(Impide::Enlaces(enlaces));
    }
    Ok(lo_que_se_va)
}

/// Falla si alguno de los ficheros que `se_van` se llama como el modelo pedido solo porque al sistema le
/// dan igual las mayúsculas, y el disco no confirma que ese nombre abra ese fichero. Que lleven al
/// mismo contenido no elige qué se borra: solo sirve para no borrar otro.
pub(super) fn exigir_que_los_abra_el_nombre(
    pedido: &str,
    se_van: &[String],
    carpeta: &Path,
    ficha: Fichas,
) -> Resultado<()> {
    let nombre = nombre_del_modelo(pedido).unwrap_or_default();
    let con_el_pedido: Vec<(&String, String)> = se_van
        .iter()
        .filter_map(|fichero| Some((fichero, escrito_con_el_nombre(fichero, nombre)?)))
        .collect();
    if con_el_pedido.is_empty() {
        return Ok(());
    }
    let numera_bien = numera_bien_los_ficheros(carpeta, ficha)?;
    let es_el_mismo = |fichero: &str, escrito: &str| {
        let fichas = (ficha(&carpeta.join(fichero)), ficha(&carpeta.join(escrito)));
        numera_bien && matches!(fichas, (Ok(una), Ok(otra)) if una.es_el_mismo_contenido(&otra))
    };
    match con_el_pedido
        .iter()
        .find(|(fichero, escrito)| !es_el_mismo(fichero, escrito))
    {
        Some((fichero, _)) => Err(Error::Revision(mensajes::retirar_sin_confirmar_el_nombre(
            pedido, fichero,
        ))),
        None => Ok(()),
    }
}

/// Falla si no es seguro que el modelo en uso se siga cargando sin alguno de los que se van, o si lo que
/// se va es un enlace simbólico a él.
fn exigir_que_no_le_hagan_falta(
    se_van: &[PathBuf],
    en_uso: &[PathBuf],
    numera_bien: bool,
    ficha: Fichas,
) -> Result<LoQueSeVa, Impide> {
    let mut protegidos = Vec::new();
    for ruta in en_uso {
        match ficha(ruta) {
            Ok(la_suya) => protegidos.push((la_suya, ruta)),
            // El que no está no se puede borrar.
            Err(causa) if causa.kind() == ErrorKind::NotFound => {}
            Err(causa) => return Err(sin_mirar(ruta, causa)),
        }
    }
    let mut del_modelo = Vec::new();
    let mut es_otro_modelo = false;
    for ruta in se_van {
        let la_suya = ficha(ruta).map_err(|causa| sin_mirar(ruta, causa))?;
        let antes = del_modelo.len();
        let suyos = protegidos.iter().filter(|(otra, suyo)| {
            (numera_bien && la_suya.es_el_mismo_contenido(otra)) || misma_ruta_real(ruta, suyo)
        });
        del_modelo.extend(suyos.map(|(_, suyo)| (ruta.as_path(), suyo.as_path())));
        es_otro_modelo |= del_modelo.len() == antes;
    }
    // Dos modelos pueden compartir partes, o todas, por enlaces duros: así las deja la descarga. Al
    // borrar un nombre, el otro sigue.
    for (ruta, suyo) in del_modelo {
        let es_solo_un_enlace_a_el = !es_otro_modelo && ruta.is_symlink();
        if es_solo_un_enlace_a_el
            || ficheros::se_pierde_al_borrar(suyo, ruta, ficha)
                .map_err(|causa| sin_mirar(ruta, causa))?
        {
            return Err(Impide::LaConfiguracion {
                fichero: ruta.to_path_buf(),
                del_modelo: suyo.to_path_buf(),
            });
        }
    }
    Ok(if es_otro_modelo {
        LoQueSeVa::EsDeOtroModelo
    } else {
        LoQueSeVa::SigueEnElQueSeUsa
    })
}

/// Si los números que da el disco de `carpeta` distinguen un fichero de otro. No, si dos
/// nombres comparten el suyo sin ser enlaces duros. Un fichero que no se deja mirar no
/// dice nada.
fn numera_bien_los_ficheros(carpeta: &Path, ficha: Fichas) -> Resultado<bool> {
    let fichas: Vec<Ficha> = ficheros::entradas(carpeta)?
        .iter()
        .filter(|ruta| !ruta.is_symlink() && ruta.is_file())
        .filter_map(|ruta| ficha(ruta).ok())
        .collect();
    let se_confunde = |(i, una): (usize, &Ficha)| {
        fichas[i + 1..]
            .iter()
            .any(|otra| una.comparte_el_numero_sin_enlace(otra))
    };
    Ok(!fichas.iter().enumerate().any(se_confunde))
}

/// Si las dos rutas acaban en el mismo sitio, siguiendo los enlaces. En Windows no cuentan las
/// mayúsculas: por WebDAV, el sistema devuelve el nombre como se le pide.
fn misma_ruta_real(una: &Path, otra: &Path) -> bool {
    let real = |ruta: &Path| std::fs::canonicalize(ruta).or_else(|_| std::path::absolute(ruta));
    let (Ok(una), Ok(otra)) = (real(una), real(otra)) else {
        return false;
    };
    let en_windows_es_la_misma =
        || ficheros::solo_cambian_en_mayusculas(&una.to_string_lossy(), &otra.to_string_lossy());
    una == otra || (cfg!(windows) && en_windows_es_la_misma())
}

/// Los enlaces de `carpeta` que se quedan y pasan por un fichero que se va, con ese fichero.
fn enlaces_que_se_rompen(
    se_van: &[PathBuf],
    carpeta: &Path,
    numera_bien: bool,
    ficha: Fichas,
) -> Result<Vec<(String, String)>, Impide> {
    let mut se_rompen = Vec::new();
    for enlace in ficheros::entradas(carpeta)? {
        if se_van.contains(&enlace) || !enlace.is_symlink() {
            continue;
        }
        for ruta in se_van {
            if se_rompe(&enlace, ruta, numera_bien, ficha)
                .map_err(|causa| sin_mirar(&enlace, causa))?
            {
                se_rompen.push((ficheros::nombre_de(&enlace), ficheros::nombre_de(ruta)));
                break;
            }
        }
    }
    se_rompen.sort();
    Ok(se_rompen)
}

/// Si `enlace`, que se queda, puede dejar de abrirse al borrar `ruta`. Si el disco no numera los
/// ficheros o el enlace no se abre, se miran solo las rutas por las que pasa.
fn se_rompe(enlace: &Path, ruta: &Path, numera_bien: bool, ficha: Fichas) -> io::Result<bool> {
    match (ficha(enlace), ficha(ruta)) {
        (Ok(suya), Ok(la_que_se_va)) if numera_bien && la_que_se_va.identidad.distingue() => {
            Ok(suya.es_el_mismo_contenido(&la_que_se_va)
                && ficheros::se_pierde_al_borrar(enlace, ruta, ficha)?)
        }
        _ => ficheros::se_rompe_al_borrar(enlace, ruta),
    }
}

fn sin_mirar(ruta: &Path, causa: io::Error) -> Impide {
    Impide::SinMirar {
        ruta: ruta.to_path_buf(),
        causa,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Hay discos de red que devuelven el nombre como se les pide, y solo Windows abre el mismo fichero
    /// con los dos. Aquí el fichero no está, así que las rutas se comparan como se escriben.
    #[test]
    fn dos_rutas_que_solo_cambian_en_las_mayusculas_son_la_misma_en_windows() {
        let carpeta = tempfile::tempdir().unwrap();
        let en = |nombre: &str| carpeta.path().join(nombre);
        assert!(misma_ruta_real(&en("ñu.gguf"), &en("ñu.gguf")));
        assert_eq!(
            misma_ruta_real(&en("ñu.gguf"), &en("ÑU.gguf")),
            cfg!(windows)
        );
        assert!(!misma_ruta_real(&en("ñu.gguf"), &en("nu.gguf")));
    }
}
