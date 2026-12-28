//! Cambiar de nombre un fichero sin pisar nunca lo que haya en el destino. `std::fs::rename` lo
//! sobrescribe, y mirar antes no basta: puede aparecer entre medias.

use std::io;
use std::path::Path;

/// Pone a un fichero otro nombre sin copiarlo, y falla si ese nombre ya está ocupado.
pub type Enlazar<'f> = &'f dyn Fn(&Path, &Path) -> io::Result<()>;

/// Le quita a un fichero el nombre `origen` y le pone `destino`. Si `destino` ya existe, falla con
/// [`io::ErrorKind::AlreadyExists`] y no toca ninguno de los dos.
pub fn mover_sin_pisar(origen: &Path, destino: &Path, enlazar: Enlazar) -> io::Result<()> {
    match enlazar(origen, destino) {
        Ok(()) => std::fs::remove_file(origen).inspect_err(|_| {
            // El contenido sigue en `origen`: se deja como estaba.
            let _ = std::fs::remove_file(destino);
        }),
        Err(causa) if causa.kind() == io::ErrorKind::AlreadyExists => Err(causa),
        Err(_) => reservar_y_renombrar(origen, destino),
    }
}

/// Para los discos que no admiten enlaces duros, como exFAT. Crear el destino solo si no existe es
/// una sola operación, así que lo que ya esté no se pisa, y lo que se sustituye al renombrar es ese
/// fichero vacío. Queda un hueco, entre las dos llamadas, para quien abra justo entonces el vacío y
/// escriba en él, o ponga otro en su lugar; cerrarlo pide funciones distintas en cada sistema, y en
/// Linux no todos los discos las tienen.
fn reservar_y_renombrar(origen: &Path, destino: &Path) -> io::Result<()> {
    std::fs::File::create_new(destino)?;
    std::fs::rename(origen, destino).inspect_err(|_| {
        if std::fs::metadata(destino).is_ok_and(|datos| datos.len() == 0) {
            let _ = std::fs::remove_file(destino);
        }
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn con_enlaces(origen: &Path, destino: &Path) -> io::Result<()> {
        std::fs::hard_link(origen, destino)
    }

    fn sin_enlaces(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[test]
    fn mueve_y_no_pisa_admita_el_disco_enlaces_o_no() {
        for enlazar in [con_enlaces, sin_enlaces] {
            let raiz = tempfile::tempdir().unwrap();
            let [origen, destino] = ["origen", "destino"].map(|n| raiz.path().join(n));
            std::fs::write(&origen, "mío").unwrap();
            std::fs::write(&destino, "del usuario").unwrap();
            let fallo = mover_sin_pisar(&origen, &destino, &enlazar).unwrap_err();
            assert_eq!(fallo.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read_to_string(&destino).unwrap(), "del usuario");
            assert_eq!(std::fs::read_to_string(&origen).unwrap(), "mío");

            std::fs::remove_file(&destino).unwrap();
            mover_sin_pisar(&origen, &destino, &enlazar).unwrap();
            assert_eq!(std::fs::read_to_string(&destino).unwrap(), "mío");
            assert!(!origen.exists());
        }
    }

    /// Si no se puede renombrar, no queda el fichero vacío con que se reservó el nombre.
    #[test]
    fn si_no_se_puede_mover_no_deja_nada_en_el_destino() {
        for enlazar in [con_enlaces, sin_enlaces] {
            let raiz = tempfile::tempdir().unwrap();
            let destino = raiz.path().join("destino");
            assert!(mover_sin_pisar(&raiz.path().join("no-esta"), &destino, &enlazar).is_err());
            assert!(!destino.exists());
        }
    }
}
