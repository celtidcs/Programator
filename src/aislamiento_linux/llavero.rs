//! El llavero de sesión del código aislado en Linux: uno nuevo, anónimo y vacío.
//!
//! **Por qué.** El núcleo guarda claves (de Kerberos, de cifs y nfs, de ecryptfs) en llaveros que
//! no dependen del espacio de nombres: «A process's session keyring is inherited across clone(2),
//! fork(2), and vfork(2).» y «The session keyring is preserved across execve(2)»
//! (session-keyring(7), <https://man7.org/linux/man-pages/man7/session-keyring.7.html>). Ni el
//! espacio de usuarios ni Landlock lo cortan: el código del modelo encontraba y leía una clave del
//! llavero de sesión de quien usa Programator (medido en una máquina Linux de pruebas, 17/12/2026).
//!
//! **Cómo.** Antes del `exec`, el ayudante se une a un llavero de sesión nuevo: «If desc is NULL,
//! an anonymous keyring with the description "_ses" is created and the process is subscribed to
//! that keyring as its session keyring, displacing the previous session keyring.»
//! (KEYCTL_JOIN_SESSION_KEYRING(2const),
//! <https://man7.org/linux/man-pages/man2/KEYCTL_JOIN_SESSION_KEYRING.2const.html>). La orden lo
//! hereda. Medido en la máquina Linux de pruebas (17/12/2026): dentro, la búsqueda de la clave da
//! ENOKEY, y leerla por su número, EACCES, porque deja de poseerla. El llavero de usuario ya es
//! otro dentro del espacio de usuarios del envoltorio (EACCES y ENOKEY, medido igual).
//!
//! La llamada la hace `keyutils_raw::keyctl_join_session_keyring`, una función segura del crate:
//! aquí no hay `unsafe`. Si no se puede unir a uno nuevo, el ayudante no lanza la orden, salvo en
//! un núcleo sin llaveros, donde no hay nada que heredar.

use super::FalloDelAislamiento;

/// Lo que dijo el núcleo al pedirle un llavero de sesión nuevo, ya sin los tipos del crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Union {
    /// La orden tendrá uno nuevo y vacío.
    Unido,
    /// El núcleo no tiene llaveros (ENOSYS, «Function not implemented (POSIX.1-2001).», errno(3),
    /// <https://man7.org/linux/man-pages/man3/errno.3.html>): no hay
    /// ninguno que heredar.
    NucleoSinLlaveros,
    /// No se pudo, por esta causa.
    Fallida(String),
}

/// Si con lo que dijo el núcleo la orden queda sin el llavero de fuera.
pub fn veredicto(union: Union) -> Result<(), FalloDelAislamiento> {
    match union {
        Union::Unido | Union::NucleoSinLlaveros => Ok(()),
        Union::Fallida(causa) => Err(FalloDelAislamiento::SinLlaveroPropio(causa)),
    }
}

/// Lo que dijo el núcleo, con el número de error si falló: solo `ENOSYS` es un núcleo sin
/// llaveros; cualquier otro error es un fallo.
pub fn union_de(resultado: Result<(), i32>) -> Union {
    match resultado {
        Ok(()) => Union::Unido,
        Err(codigo) if codigo == nix::errno::Errno::ENOSYS as i32 => Union::NucleoSinLlaveros,
        Err(codigo) => Union::Fallida(nix::errno::Errno::from_raw(codigo).to_string()),
    }
}

/// Une al proceso que llama a un llavero de sesión nuevo, anónimo y vacío, que heredará la orden.
pub fn unirse_a_uno_nuevo() -> Result<(), FalloDelAislamiento> {
    let resultado = keyutils_raw::keyctl_join_session_keyring(None)
        .map(|_| ())
        .map_err(|errno| errno.0);
    veredicto(union_de(resultado))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_un_llavero_nuevo_o_un_nucleo_sin_ellos_dejan_lanzar() {
        assert_eq!(veredicto(Union::Unido), Ok(()));
        assert_eq!(veredicto(Union::NucleoSinLlaveros), Ok(()));
        assert_eq!(
            veredicto(Union::Fallida("EDQUOT".into())),
            Err(FalloDelAislamiento::SinLlaveroPropio("EDQUOT".into()))
        );
    }

    /// Solo `ENOSYS` deja lanzar sin llavero nuevo; otro error, como `EDQUOT`, es un fallo que
    /// lo nombra.
    #[test]
    fn solo_un_nucleo_sin_llaveros_deja_lanzar_sin_unirse() {
        use nix::errno::Errno;
        assert_eq!(union_de(Ok(())), Union::Unido);
        assert_eq!(
            union_de(Err(Errno::ENOSYS as i32)),
            Union::NucleoSinLlaveros
        );
        let Union::Fallida(causa) = union_de(Err(Errno::EDQUOT as i32)) else {
            panic!("EDQUOT tiene que ser un fallo");
        };
        assert!(causa.contains("EDQUOT"), "{causa}");
    }
}
