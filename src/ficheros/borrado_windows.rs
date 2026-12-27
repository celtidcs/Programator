//! Borrar en Windows un árbol al que su propio código le quitó los permisos.
//!
//! El código del modelo es dueño de lo que crea y puede dejar una carpeta suya sin ninguna entrada
//! en su DACL, por ejemplo con `icacls d /inheritance:r`: ya nadie la puede abrir ni listar, y
//! `std::fs::remove_dir_all` falla con «Acceso denegado» (medido el 19/12/2026 en una máquina
//! Windows 11 de pruebas, con una entrega del banco). El dueño, que es el usuario de Programator,
//! siempre puede cambiar la DACL
//! (<https://learn.microsoft.com/en-us/windows/win32/secauthz/dacls-and-aces>), así que aquí se
//! recorre el árbol devolviendo a cada carpeta y fichero una DACL con todo el acceso para el usuario,
//! heredable ([`crate::aislamiento_windows::devolverme_el_control`]), y después se borra.
//!
//! No sigue uniones ni enlaces: lo que es un punto de reanálisis (`symlink_metadata` lo da como
//! enlace) no se toca ni se recorre, y `remove_dir_all` lo borra como enlace, sin entrar. Cuando se
//! borra, la orden ya terminó y su árbol de procesos está muerto: nada cambia una carpeta por una
//! unión entre la comprobación y el cambio de permisos.

use std::io;
use std::path::{Path, PathBuf};

/// Devuelve al usuario el control de `carpeta` y de todo lo de dentro, sin seguir uniones ni
/// enlaces, y la borra.
pub(super) fn borrar_recuperando_el_control(carpeta: &Path) -> io::Result<()> {
    let mut pendientes: Vec<PathBuf> = vec![carpeta.to_path_buf()];
    while let Some(ruta) = pendientes.pop() {
        let datos = std::fs::symlink_metadata(&ruta)?;
        if datos.file_type().is_symlink() {
            continue;
        }
        crate::aislamiento_windows::devolverme_el_control(&ruta)
            .map_err(|fallo| io::Error::new(io::ErrorKind::PermissionDenied, fallo.to_string()))?;
        if datos.is_dir() {
            for entrada in std::fs::read_dir(&ruta)? {
                pendientes.push(entrada?.path());
            }
        }
    }
    std::fs::remove_dir_all(carpeta)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::process::Command;

    /// Le quita la herencia de permisos a `ruta`, como haría el código del modelo, y le niega todo
    /// a «Todos»: sin la negación, la sesión elevada de las máquinas de pruebas aún la listaba.
    fn cerrar(ruta: &Path) {
        let estado = Command::new("icacls")
            .arg(ruta)
            .args(["/inheritance:r", "/deny", "*S-1-1-0:(F)"])
            .output()
            .unwrap();
        assert!(estado.status.success(), "{estado:?}");
    }

    /// Una carpeta sin herencia, con un fichero y una subcarpeta también sin herencia, se borra
    /// entera; la biblioteca estándar no puede. Una unión de dentro hacia una carpeta de fuera se
    /// borra como unión: la de fuera queda con su fichero, y las dos con su DACL de antes.
    #[test]
    fn una_carpeta_sin_permisos_se_borra_sin_seguir_las_uniones() {
        let base = tempfile::tempdir().unwrap();
        let fuera = base.path().join("fuera");
        std::fs::create_dir(&fuera).unwrap();
        std::fs::write(fuera.join("suyo"), "DE FUERA").unwrap();
        let dacl_de_fuera = |ruta: &Path| {
            let salida = Command::new("icacls").arg(ruta).output().unwrap();
            String::from_utf8_lossy(&salida.stdout).into_owned()
        };
        let antes = dacl_de_fuera(&fuera);
        let antes_del_fichero = dacl_de_fuera(&fuera.join("suyo"));
        let carpeta = base.path().join("preparacion");
        let honda = carpeta.join("d").join("e");
        std::fs::create_dir_all(&honda).unwrap();
        std::fs::write(honda.join("f"), "x").unwrap();
        let union = carpeta.join("d").join("union");
        let creada = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&union)
            .arg(&fuera)
            .output()
            .unwrap();
        assert!(creada.status.success(), "{creada:?}");
        cerrar(&honda);
        cerrar(&carpeta.join("d"));
        assert!(std::fs::remove_dir_all(&carpeta).is_err());

        crate::ficheros::borrar_si_existe(&carpeta).unwrap();

        assert!(std::fs::symlink_metadata(&carpeta).is_err());
        assert_eq!(
            std::fs::read_to_string(fuera.join("suyo")).unwrap(),
            "DE FUERA"
        );
        assert_eq!(dacl_de_fuera(&fuera), antes);
        assert_eq!(dacl_de_fuera(&fuera.join("suyo")), antes_del_fichero);
    }
}
