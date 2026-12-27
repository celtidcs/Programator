//! El entorno con que corre el comprobador: solo las variables que permite `[verificacion]
//! variables_heredadas`, nunca el entorno entero de Programator.
//!
//! **Por qué.** Lo que dice un comprobador que rechaza llega al modelo y, resumido, al canal. Con
//! el entorno heredado, una propuesta de Rust como
//! `const S: &str = env!("GH_TOKEN"); const _: () = panic!("{}", S);` hacía que `rustc` escribiera
//! el valor de la variable en su error (medido en Linux y en Windows, diciembre de 2026).
//! Aquí se decide qué variables pasan; lanzar sin heredar nada lo hace
//! `orden_acotada::ejecutar_con_tope_solo_con_este_entorno`.

use std::ffi::OsString;

/// Las variables de `padre` cuyo nombre está en `permitidas`, con su valor. En Windows los nombres
/// no distinguen mayúsculas (`Path` es `PATH`); en los demás sistemas, sí
/// (`orden_acotada::solo_las_permitidas`, que usa también el código del modelo aislado).
pub fn entorno_del_comprobador(
    padre: impl IntoIterator<Item = (OsString, OsString)>,
    permitidas: &[String],
) -> Vec<(OsString, OsString)> {
    crate::orden_acotada::solo_las_permitidas(padre, permitidas)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn par(nombre: &str, valor: &str) -> (OsString, OsString) {
        (nombre.into(), valor.into())
    }

    #[test]
    fn solo_pasan_las_variables_permitidas() {
        let padre = vec![
            par("PATH", "/usr/bin"),
            par("GH_TOKEN", "ghp_secreto"),
            par("HOME", "/home/x"),
            par("AWS_SECRET_ACCESS_KEY", "otro"),
        ];
        let permitidas = ["PATH".to_string(), "HOME".to_string()];

        let entorno = entorno_del_comprobador(padre, &permitidas);

        assert_eq!(entorno, [par("PATH", "/usr/bin"), par("HOME", "/home/x")]);
    }

    #[test]
    fn sin_permitidas_no_pasa_ninguna() {
        assert!(entorno_del_comprobador(vec![par("PATH", "/usr/bin")], &[]).is_empty());
    }

    /// En Windows `Path` y `PATH` son la misma variable; fuera de Windows, no.
    #[test]
    fn las_mayusculas_cuentan_segun_el_sistema() {
        let entorno = entorno_del_comprobador(
            vec![par("Path", "C:/Windows"), par("SYSTEMROOT", "C:/Windows")],
            &["PATH".to_string(), "SystemRoot".to_string()],
        );
        if cfg!(windows) {
            assert_eq!(entorno.len(), 2, "{entorno:?}");
        } else {
            assert!(entorno.is_empty(), "{entorno:?}");
        }
    }
}
