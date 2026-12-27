//! Los permisos que Programator da en la DACL de una carpeta o un fichero a un SID de
//! AppContainer o de capacidad, y su retirada.
//!
//! Fuentes:
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setentriesinaclw>:
//!   «creates a new access control list (ACL) by merging new access control or audit control
//!   information into an existing ACL structure»; la nueva se libera con `LocalFree`.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/accctrl/ne-accctrl-access_mode>:
//!   `GRANT_ACCESS` «combines the specified rights with any existing allowed or denied rights of
//!   the trustee»; `REVOKE_ACCESS`: «all existing ACCESS_ALLOWED_ACE or SYSTEM_AUDIT_ACE
//!   structures for the specified trustee are removed».
//! - <https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setnamedsecurityinfow>:
//!   «the system automatically propagates any inheritable access control entries (ACEs) to
//!   existing child objects». Por eso conceder sobre una carpeta llena recorre todo lo de dentro.

use std::ffi::c_void;
use std::mem::offset_of;
use std::path::Path;
use std::ptr::{self, NonNull};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::Security::Authorization::{
    GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW, ACCESS_MODE, EXPLICIT_ACCESS_W,
    GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID,
    TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    GetAce, ACCESS_ALLOWED_ACE, ACE_FLAGS, ACE_HEADER, ACL, CONTAINER_INHERIT_ACE,
    DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE, NO_INHERITANCE, OBJECT_INHERIT_ACE,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

use super::sid::SidPropio;
use super::{ancho, sobre_la_carpeta, Local};
use crate::error::Resultado;

/// Leer y ejecutar, lo que `icacls` llama `RX`: `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE` de
/// `winnt.h` (`0x120089 | 0x1200A0`).
const LEER_Y_EJECUTAR: u32 = 0x0012_00A9;
/// Modificar, lo que `icacls` llama `M`: leer, ejecutar, escribir y borrar (`FILE_GENERIC_READ |
/// FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE` de `winnt.h`), sin cambiar permisos ni
/// propietario.
const MODIFICAR: u32 = 0x0013_01BF;

/// Lo que se concede.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permiso {
    /// Leer y ejecutar: las herramientas.
    LeerYEjecutar,
    /// Leer, ejecutar, escribir y borrar: la carpeta de trabajo y sus cachés.
    Modificar,
}

impl Permiso {
    /// Los derechos de Windows del permiso.
    pub fn mascara(self) -> u32 {
        match self {
            Self::LeerYEjecutar => LEER_Y_EJECUTAR,
            Self::Modificar => MODIFICAR,
        }
    }
}

/// A qué alcanza un permiso: solo a esa ruta (un fichero) o también a todo lo que hay y habrá
/// dentro (una carpeta).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alcance {
    SoloEsto,
    TodoLoDeDentro,
}

impl Alcance {
    /// El de `ruta`: todo lo de dentro si es una carpeta.
    pub fn de(ruta: &Path) -> Self {
        if ruta.is_dir() {
            Self::TodoLoDeDentro
        } else {
            Self::SoloEsto
        }
    }

    /// La herencia que se pide a `SetEntriesInAclW`.
    fn herencia(self) -> ACE_FLAGS {
        match self {
            Self::SoloEsto => NO_INHERITANCE,
            Self::TodoLoDeDentro => SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        }
    }
}

/// Lo que dice una ACE, leído de la DACL, para decidir si ya concede un permiso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntradaLeida {
    pub de_permitir: bool,
    pub del_sid: bool,
    pub mascara: u32,
    pub banderas: u32,
}

/// Si alguna de las `entradas` ya da los derechos de `mascara` con `alcance`: una ACE que permite, del SID, que
/// no es solo para heredar, con todos los derechos y, para una carpeta, heredable a ficheros y
/// carpetas. Así no se reescribe la DACL de lo que ya está concedido.
pub fn ya_concedido(entradas: &[EntradaLeida], mascara: u32, alcance: Alcance) -> bool {
    let herencia = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
    entradas.iter().any(|entrada| {
        entrada.de_permitir
            && entrada.del_sid
            && entrada.banderas & INHERIT_ONLY_ACE == 0
            && entrada.mascara & mascara == mascara
            && (alcance == Alcance::SoloEsto || entrada.banderas & herencia == herencia)
    })
}

/// La DACL de un objeto, con el descriptor que la contiene.
pub(super) struct DaclLeida {
    /// Apunta dentro de `_descriptor`.
    dacl: NonNull<ACL>,
    _descriptor: Local,
}

impl DaclLeida {
    /// La que dejó Windows en `dacl`, dentro de `descriptor`. `None` si es nula, que es que el objeto
    /// no tiene DACL: todo el mundo puede todo y no hay nada que conceder.
    ///
    /// # Seguridad
    ///
    /// `dacl` es nula o apunta a una DACL válida dentro de `descriptor`, que es memoria de
    /// `LocalAlloc` que nadie más libera.
    pub(super) unsafe fn de_windows(dacl: *mut ACL, descriptor: *mut c_void) -> Option<Self> {
        let _descriptor = Local(descriptor);
        Some(Self {
            dacl: NonNull::new(dacl)?,
            _descriptor,
        })
    }
}

/// La DACL de `ruta`; `None` si no tiene.
fn leer_la_dacl(ruta: &Path, ancha: &[u16]) -> Resultado<Option<DaclLeida>> {
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SEGURIDAD: `ancha` termina en cero y vive durante la llamada; `dacl` y `descriptor` son
    // variables locales.
    let codigo = unsafe {
        GetNamedSecurityInfoW(
            ancha.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    sobre_la_carpeta(codigo, "GetNamedSecurityInfoW", ruta)?;
    // SEGURIDAD: la función terminó bien: `dacl` es nula o apunta dentro de `descriptor`, que pide
    // liberarse con `LocalFree`.
    Ok(unsafe { DaclLeida::de_windows(dacl, descriptor) })
}

/// Las entradas de la DACL, vistas para `sid`.
pub(super) fn entradas(dacl: &DaclLeida, sid: &SidPropio) -> Vec<EntradaLeida> {
    // SEGURIDAD: `dacl.dacl` apunta a la DACL válida que devolvió Windows, dentro del descriptor
    // que vive lo que `dacl`.
    let cuantas = unsafe { dacl.dacl.as_ref() }.AceCount;
    (0..u32::from(cuantas))
        .filter_map(|indice| {
            let mut ace = ptr::null_mut();
            // SEGURIDAD: `indice` es menor que `AceCount`; `ace` es una variable local donde
            // Windows deja un puntero a la ACE, dentro de la DACL.
            if unsafe { GetAce(dacl.dacl.as_ptr(), indice, &mut ace) } == 0 {
                return None;
            }
            let ace = NonNull::new(ace)?;
            // SEGURIDAD: toda ACE empieza por `ACE_HEADER`, y la DACL vive lo que `dacl`.
            let cabecera = unsafe { ace.cast::<ACE_HEADER>().as_ref() };
            let de_permitir = u32::from(cabecera.AceType) == ACCESS_ALLOWED_ACE_TYPE;
            if !de_permitir {
                return Some(EntradaLeida {
                    de_permitir,
                    del_sid: false,
                    mascara: 0,
                    banderas: u32::from(cabecera.AceFlags),
                });
            }
            let permitir = ace.cast::<ACCESS_ALLOWED_ACE>();
            // SEGURIDAD: es una ACE de permitir, con la forma de `ACCESS_ALLOWED_ACE`: su máscara está
            // dentro de ella, y su SID, entero, desde `SidStart`.
            let (mascara, del_sid) = unsafe {
                let su_sid = permitir.byte_add(offset_of!(ACCESS_ALLOWED_ACE, SidStart));
                (permitir.as_ref().Mask, sid.es(su_sid.as_ptr().cast()))
            };
            Some(EntradaLeida {
                de_permitir,
                del_sid,
                mascara,
                banderas: u32::from(cabecera.AceFlags),
            })
        })
        .collect()
}

/// Si `sid` ya tiene `permiso` sobre `ruta`.
pub fn tiene(ruta: &Path, sid: &SidPropio, permiso: Permiso) -> Resultado<bool> {
    let ancha = ancho(ruta.as_os_str());
    let Some(dacl) = leer_la_dacl(ruta, &ancha)? else {
        return Ok(true);
    };
    Ok(ya_concedido(
        &entradas(&dacl, sid),
        permiso.mascara(),
        Alcance::de(ruta),
    ))
}

/// Si `sid` tiene `permiso` sobre `ruta` misma, sin mirar si se hereda a lo de dentro: para saber
/// si Windows ya deja leer una carpeta a todos los paquetes, que la tienen con una entrada para
/// ella y otra, solo para heredar, para lo de dentro.
pub fn tiene_sin_heredar(ruta: &Path, sid: &SidPropio, permiso: Permiso) -> Resultado<bool> {
    let ancha = ancho(ruta.as_os_str());
    let Some(dacl) = leer_la_dacl(ruta, &ancha)? else {
        return Ok(true);
    };
    Ok(ya_concedido(
        &entradas(&dacl, sid),
        permiso.mascara(),
        Alcance::SoloEsto,
    ))
}

/// Da a `sid` `permiso` sobre `ruta`, heredable si es una carpeta. Si ya lo tiene, no toca nada y
/// devuelve `false`; si lo da, `true`. Lo que había en la DACL se conserva.
pub fn conceder(ruta: &Path, sid: &SidPropio, permiso: Permiso) -> Resultado<bool> {
    if tiene(ruta, sid, permiso)? {
        return Ok(false);
    }
    cambiar(
        ruta,
        sid,
        GRANT_ACCESS,
        permiso.mascara(),
        Alcance::de(ruta),
    )?;
    Ok(true)
}

/// Quita de `ruta` todo lo que permite a `sid`, y de lo de dentro lo que heredó de ella.
pub fn retirar(ruta: &Path, sid: &SidPropio) -> Resultado<()> {
    cambiar(ruta, sid, REVOKE_ACCESS, 0, Alcance::SoloEsto)
}

/// Mezcla en la DACL de `ruta` una entrada de `modo` para `sid` y la escribe.
fn cambiar(
    ruta: &Path,
    sid: &SidPropio,
    modo: ACCESS_MODE,
    mascara: u32,
    alcance: Alcance,
) -> Resultado<()> {
    let ancha = ancho(ruta.as_os_str());
    let Some(dacl) = leer_la_dacl(ruta, &ancha)? else {
        // Sin DACL todo el mundo puede todo; una con una sola entrada lo restringiría.
        return Ok(());
    };
    let nueva = match mezclada(&dacl, sid, modo, mascara, alcance) {
        Ok(nueva) => nueva,
        Err(codigo) => return sobre_la_carpeta(codigo, "SetEntriesInAclW", ruta),
    };
    // SEGURIDAD: `ancha` termina en cero y `nueva` es la ACL válida que acaba de crear Windows;
    // las dos viven durante la llamada. Solo se cambia la DACL.
    let codigo = unsafe {
        SetNamedSecurityInfoW(
            ancha.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            nueva.0.cast(),
            ptr::null(),
        )
    };
    sobre_la_carpeta(codigo, "SetNamedSecurityInfoW (concesión)", ruta)
}

/// La DACL de `dacl` con una entrada de `modo` para `sid` mezclada, en memoria que se libera sola.
/// Si Windows no la crea, su código de error.
pub(super) fn mezclada(
    dacl: &DaclLeida,
    sid: &SidPropio,
    modo: ACCESS_MODE,
    mascara: u32,
    alcance: Alcance,
) -> Result<Local, WIN32_ERROR> {
    let acceso = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mascara,
        grfAccessMode: modo,
        grfInheritance: alcance.herencia(),
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.puntero().cast(),
        },
    };
    let mut nueva: *mut ACL = ptr::null_mut();
    // SEGURIDAD: `acceso` y el SID al que apunta viven durante la llamada; `dacl.dacl` sigue
    // dentro de su descriptor vivo; `nueva` es una variable local que se libera con `LocalFree`.
    let codigo = unsafe { SetEntriesInAclW(1, &acceso, dacl.dacl.as_ptr(), &mut nueva) };
    if codigo != ERROR_SUCCESS {
        return Err(codigo);
    }
    Ok(Local(nueva.cast()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn entrada(mascara: u32, banderas: u32) -> EntradaLeida {
        EntradaLeida {
            de_permitir: true,
            del_sid: true,
            mascara,
            banderas,
        }
    }

    const HEREDABLE: u32 = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;

    #[test]
    fn una_entrada_del_sid_con_los_derechos_y_la_herencia_ya_concede() {
        let buena = entrada(LEER_Y_EJECUTAR, HEREDABLE);
        assert!(ya_concedido(
            &[buena],
            LEER_Y_EJECUTAR,
            Alcance::TodoLoDeDentro
        ));
        // Más derechos de los pedidos, también.
        let mas = entrada(MODIFICAR, HEREDABLE);
        assert!(ya_concedido(
            &[mas],
            LEER_Y_EJECUTAR,
            Alcance::TodoLoDeDentro
        ));
        // Un fichero no necesita herencia.
        let sin_herencia = entrada(LEER_Y_EJECUTAR, 0);
        assert!(ya_concedido(
            &[sin_herencia],
            LEER_Y_EJECUTAR,
            Alcance::SoloEsto
        ));
    }

    #[test]
    fn sin_todos_los_derechos_sin_herencia_o_de_otro_no_concede() {
        let pocos = entrada(LEER_Y_EJECUTAR, HEREDABLE);
        assert!(!ya_concedido(&[pocos], MODIFICAR, Alcance::TodoLoDeDentro));
        let sin_herencia = entrada(LEER_Y_EJECUTAR, 0);
        assert!(!ya_concedido(
            &[sin_herencia],
            LEER_Y_EJECUTAR,
            Alcance::TodoLoDeDentro
        ));
        let solo_ficheros = entrada(LEER_Y_EJECUTAR, OBJECT_INHERIT_ACE);
        assert!(!ya_concedido(
            &[solo_ficheros],
            LEER_Y_EJECUTAR,
            Alcance::TodoLoDeDentro
        ));
        let solo_heredar = entrada(LEER_Y_EJECUTAR, HEREDABLE | INHERIT_ONLY_ACE);
        assert!(!ya_concedido(
            &[solo_heredar],
            LEER_Y_EJECUTAR,
            Alcance::SoloEsto
        ));
        let de_otro = EntradaLeida {
            del_sid: false,
            ..entrada(LEER_Y_EJECUTAR, HEREDABLE)
        };
        assert!(!ya_concedido(
            &[de_otro],
            LEER_Y_EJECUTAR,
            Alcance::SoloEsto
        ));
        let de_denegar = EntradaLeida {
            de_permitir: false,
            ..entrada(LEER_Y_EJECUTAR, HEREDABLE)
        };
        assert!(!ya_concedido(
            &[de_denegar],
            LEER_Y_EJECUTAR,
            Alcance::SoloEsto
        ));
        assert!(!ya_concedido(&[], LEER_Y_EJECUTAR, Alcance::SoloEsto));
    }

    #[test]
    fn modificar_incluye_leer_y_ejecutar() {
        assert_eq!(MODIFICAR & LEER_Y_EJECUTAR, LEER_Y_EJECUTAR);
    }

    /// Conceder, ver que se tiene, no volver a escribir lo concedido y retirar, sobre una carpeta
    /// temporal y con el SID de un contenedor que no se crea: sale de su nombre.
    #[test]
    fn se_concede_una_vez_se_ve_y_se_retira() {
        let carpeta = tempfile::tempdir().unwrap();
        let dentro = carpeta.path().join("dentro.txt");
        std::fs::write(&dentro, "x").unwrap();
        let sid =
            super::super::contenedor::sid_del_contenedor("Programator.Codigo.prueba.concesiones")
                .unwrap();

        assert!(!tiene(carpeta.path(), &sid, Permiso::Modificar).unwrap());
        assert!(conceder(carpeta.path(), &sid, Permiso::Modificar).unwrap());
        assert!(tiene(carpeta.path(), &sid, Permiso::Modificar).unwrap());
        assert!(tiene(&dentro, &sid, Permiso::Modificar).unwrap());
        assert!(!conceder(carpeta.path(), &sid, Permiso::Modificar).unwrap());

        retirar(carpeta.path(), &sid).unwrap();
        assert!(!tiene(carpeta.path(), &sid, Permiso::LeerYEjecutar).unwrap());
        assert!(!tiene(&dentro, &sid, Permiso::LeerYEjecutar).unwrap());
    }
}
