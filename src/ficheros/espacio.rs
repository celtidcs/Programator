//! Cuánto espacio deja libre borrar unos ficheros. Un fichero con otro nombre en el disco (un enlace
//! duro) sigue ocupando lo mismo aunque se borre este.

use std::path::{Path, PathBuf};

use super::identidad::ficha;
use crate::error::{Error, Resultado};

/// Lo que ocupan unos ficheros, en bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ocupado {
    /// Lo que queda libre al borrarlos.
    pub solo_suyo: u64,
    /// Lo que no se puede dar por libre: otro nombre lleva al mismo contenido, o no se ha podido
    /// saber si lo hay.
    pub sin_liberar: u64,
}

pub fn ocupado_por(rutas: &[PathBuf]) -> Resultado<Ocupado> {
    let mut ocupado = Ocupado::default();
    for ruta in rutas {
        let bytes = std::fs::metadata(ruta)
            .map_err(|causa| Error::Lectura {
                ruta: ruta.clone(),
                causa,
            })?
            .len();
        if quedara_libre(&cuantos_nombres(ruta)) {
            ocupado.solo_suyo += bytes;
        } else {
            ocupado.sin_liberar += bytes;
        }
    }
    Ok(ocupado)
}

/// Si borrar un fichero con tantos nombres deja libre su espacio. Si no se sabe cuántos tiene, no se
/// promete.
fn quedara_libre(nombres: &std::io::Result<u64>) -> bool {
    matches!(nombres, Ok(1))
}

/// Cuántos nombres llevan al contenido de `ruta`. De un enlace simbólico se borra el enlace y el
/// contenido se queda, así que cuenta como uno más.
fn cuantos_nombres(ruta: &Path) -> std::io::Result<u64> {
    let del_enlace = u64::from(std::fs::symlink_metadata(ruta)?.is_symlink());
    Ok(ficha(ruta)?.nombres + del_enlace)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lo_que_tiene_otro_nombre_no_queda_libre() {
        let raiz = tempfile::tempdir().unwrap();
        let [suelto, enlazado, otro] = ["suelto", "enlazado", "otro"].map(|n| raiz.path().join(n));
        std::fs::write(&suelto, "abc").unwrap();
        std::fs::write(&enlazado, "abcde").unwrap();
        std::fs::hard_link(&enlazado, &otro).unwrap();
        let rutas = [suelto, enlazado.clone()];
        let esperado = Ocupado {
            solo_suyo: 3,
            sin_liberar: 5,
        };
        assert_eq!(ocupado_por(&rutas).unwrap(), esperado);
        // Sin el otro nombre, vuelve a ser solo suyo.
        std::fs::remove_file(&otro).unwrap();
        assert_eq!(ocupado_por(&[enlazado]).unwrap().solo_suyo, 5);
    }

    #[cfg(unix)]
    #[test]
    fn de_un_enlace_simbolico_no_queda_nada_libre() {
        let raiz = tempfile::tempdir().unwrap();
        let [de_verdad, enlace] = ["de-verdad", "enlace"].map(|n| raiz.path().join(n));
        std::fs::write(&de_verdad, "abc").unwrap();
        std::os::unix::fs::symlink(&de_verdad, &enlace).unwrap();
        let ocupado = ocupado_por(&[enlace]).unwrap();
        assert_eq!((ocupado.solo_suyo, ocupado.sin_liberar), (0, 3));
    }

    /// Un sistema de ficheros puede no contestar, o contestar que no hay ningún nombre.
    #[test]
    fn si_no_se_sabe_cuantos_nombres_tiene_no_se_promete_espacio() {
        assert!(quedara_libre(&Ok(1)));
        assert!(!quedara_libre(&Ok(2)));
        assert!(!quedara_libre(&Ok(0)));
        assert!(!quedara_libre(&Err(std::io::Error::other("no contesta"))));
    }

    #[test]
    fn si_un_fichero_no_esta_se_dice_cual() {
        let raiz = tempfile::tempdir().unwrap();
        let fallo = ocupado_por(&[raiz.path().join("perdido")]).unwrap_err();
        assert!(fallo.to_string().contains("perdido"), "{fallo}");
    }
}
