//! Los ficheros JSON propios del agente (el latido y el registro de lectura): cómo se cargan y
//! cómo se guardan, en un solo sitio.
//!
//! Capa fina sobre `ficheros` y `serde_json`: aquí no se decide nada del protocolo.

use crate::error::{Error, Resultado};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;

/// Lo que hay en el fichero JSON `ruta`, o `None` si no existe: un fichero que falta no es un error.
///
/// Errores: [`Error::Lectura`] si existe y no se puede leer, y el de
/// [`super::lectura::fichero_corrupto`] si no es el JSON que se esperaba.
pub fn cargar<T: DeserializeOwned>(ruta: &Path) -> Resultado<Option<T>> {
    if !ruta.exists() {
        return Ok(None);
    }
    let texto = crate::ficheros::leer(ruta)?;
    serde_json::from_str(&texto)
        .map(Some)
        .map_err(|e| super::lectura::fichero_corrupto(ruta, &e))
}

/// Guarda `valor` en `ruta` como JSON con sangría, creando la carpeta si falta. `sin_serializar`
/// compone el motivo si `valor` no se puede pasar a JSON. Se escribe de una vez
/// ([`crate::ficheros::escribir_de_una_vez`]): quien lea el latido mientras tanto ve el anterior o
/// el nuevo, nunca uno a medias o vacío.
///
/// Errores: [`Error::Configuracion`] con ese motivo, y [`Error::Escritura`] si no se puede crear
/// la carpeta o escribir el fichero.
pub fn guardar<T: Serialize>(
    valor: &T,
    ruta: &Path,
    sin_serializar: fn(&serde_json::Error) -> String,
) -> Resultado<()> {
    let texto = serde_json::to_string_pretty(valor)
        .map_err(|e| Error::Configuracion(sin_serializar(&e)))?;
    crate::ficheros::escribir_de_una_vez(ruta, &texto)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn sin_serializar(e: &serde_json::Error) -> String {
        format!("no se pudo: {e}")
    }

    /// Lo guardado se vuelve a cargar igual, con la carpeta creada al guardar; lo que no existe
    /// carga como nada.
    #[test]
    fn lo_guardado_se_carga_igual_y_lo_que_falta_no_es_un_error() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("dentro").join("valor.json");
        assert_eq!(cargar::<Vec<u32>>(&ruta).unwrap(), None);

        guardar(&vec![1u32, 2, 3], &ruta, sin_serializar).unwrap();

        assert_eq!(cargar::<Vec<u32>>(&ruta).unwrap(), Some(vec![1, 2, 3]));
        assert!(std::fs::read_to_string(&ruta).unwrap().contains('\n'));
    }

    /// Se guarda de una vez, con temporal y cambio de nombre: un `latido.json` que sea un enlace
    /// se sustituye y lo de fuera no se reescribe (con la escritura directa se truncaba y se
    /// escribía a través del enlace).
    #[cfg(unix)]
    #[test]
    fn se_guarda_de_una_vez_sin_escribir_a_traves_de_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let ajeno = fuera.path().join("ajeno.json");
        std::fs::write(&ajeno, "[9]").unwrap();
        let ruta = carpeta.path().join("latido.json");
        std::os::unix::fs::symlink(&ajeno, &ruta).unwrap();

        guardar(&vec![1u32], &ruta, sin_serializar).unwrap();

        assert_eq!(std::fs::read_to_string(&ajeno).unwrap(), "[9]");
        assert_eq!(cargar::<Vec<u32>>(&ruta).unwrap(), Some(vec![1]));
        assert!(!crate::ficheros::ruta_del_temporal(&ruta).exists());
    }

    /// Un fichero que no es el JSON esperado es un error que nombra la ruta.
    #[test]
    fn un_json_roto_es_un_error_que_nombra_la_ruta() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("roto.json");
        std::fs::write(&ruta, "{ esto no").unwrap();

        let fallo = cargar::<Vec<u32>>(&ruta).unwrap_err();

        assert!(fallo.to_string().contains("roto.json"), "{fallo}");
    }
}
