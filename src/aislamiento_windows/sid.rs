//! Un SID propio: la copia, en memoria de Rust, de uno que devolvió Windows.
//!
//! Cada función de Windows pide liberar sus SID a su manera (`FreeSid` los del AppContainer,
//! `LocalFree` los de las capacidades). Se copian en cuanto llegan y el original se libera allí
//! mismo, así que lo demás del aislamiento maneja un solo tipo que se libera solo.
//!
//! Fuentes:
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-copysid>,
//!   <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-getlengthsid>
//!   y <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-isvalidsid>:
//!   copiar un SID válido, con su largo.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-equalsid>:
//!   comparar dos SID.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertstringsidtosidw> y
//!   <https://learn.microsoft.com/en-us/windows/win32/api/sddl/nf-sddl-convertsidtostringsidw>:
//!   el SID en texto y al revés; lo que devuelven se libera con `LocalFree`.

use std::ffi::c_void;
use std::ptr;

use std::ffi::OsStr;

use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows_sys::Win32::Security::{CopySid, EqualSid, GetLengthSid, IsValidSid, PSID};

use super::{ancho, fallo_de, Local};
use crate::error::{Error, Resultado};

/// Bytes de cada palabra del búfer del SID: de `u32`, porque las subautoridades de un SID son
/// `u32` y piden esa alineación (`SID` en `winnt.h`).
const BYTES_POR_PALABRA_DEL_SID: usize = std::mem::size_of::<u32>();

/// Un SID válido, copiado en un búfer alineado que es solo suyo.
pub struct SidPropio(Vec<u32>);

impl SidPropio {
    /// Copia el SID al que apunta `original`. No lo libera: eso es de quien llama, que sabe con
    /// qué función.
    ///
    /// # Seguridad
    ///
    /// `original` tiene que apuntar a un SID que siga vivo durante la llamada.
    pub(super) unsafe fn copiar(original: PSID) -> Resultado<Self> {
        // SEGURIDAD: quien llama garantiza que `original` apunta a un SID vivo; `IsValidSid` solo lo
        // lee.
        if unsafe { IsValidSid(original) } == 0 {
            return Err(Error::Aislamiento(mensaje_sid_no_valido()));
        }
        // SEGURIDAD: el SID es válido, lo acaba de comprobar `IsValidSid`.
        let largo = unsafe { GetLengthSid(original) };
        let mut bufer = vec![0u32; (largo as usize).div_ceil(BYTES_POR_PALABRA_DEL_SID)];
        // SEGURIDAD: `bufer` tiene al menos `largo` bytes y está alineado a `u32`; `original` es
        // válido. `CopySid` escribe dentro de esos `largo` bytes.
        if unsafe { CopySid(largo, bufer.as_mut_ptr().cast(), original) } == 0 {
            return Err(fallo_de("CopySid"));
        }
        Ok(Self(bufer))
    }

    /// El SID escrito como `texto` (`S-1-15-2-1`).
    pub fn de_texto(texto: &str) -> Resultado<Self> {
        let ancho = ancho(OsStr::new(texto));
        let mut sid = ptr::null_mut();
        // SEGURIDAD: `ancho` termina en cero y vive durante la llamada; `sid` es una variable
        // local donde Windows deja un SID que se libera con `LocalFree` al soltar `Local`.
        if unsafe { ConvertStringSidToSidW(ancho.as_ptr(), &mut sid) } == 0 {
            return Err(fallo_de("ConvertStringSidToSidW"));
        }
        let original = Local(sid);
        // SEGURIDAD: `original.0` es el SID que acaba de crear Windows, vivo hasta el final.
        unsafe { Self::copiar(original.0) }
    }

    /// El puntero que piden las funciones de Windows. Vale mientras viva `self`; ninguna de las
    /// que lo reciben escribe en él, aunque el tipo `PSID` no sea constante.
    pub(super) fn puntero(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast::<c_void>()
    }

    /// El SID en texto, como `S-1-15-2-…`: lo que se escribe en los mensajes y lo que entiende
    /// `icacls` con un asterisco delante.
    pub fn texto(&self) -> Resultado<String> {
        let mut ancho: *mut u16 = ptr::null_mut();
        // SEGURIDAD: el SID es válido mientras viva `self`; `ancho` es una variable local donde
        // Windows deja un texto que se libera con `LocalFree`.
        if unsafe { ConvertSidToStringSidW(self.puntero(), &mut ancho) } == 0 {
            return Err(fallo_de("ConvertSidToStringSidW"));
        }
        let _liberar = Local(ancho.cast());
        // SEGURIDAD: Windows devolvió un texto terminado en cero; se cuenta hasta el cero sin pasar
        // de él.
        let largo = (0..)
            .take_while(|&indice| unsafe { *ancho.add(indice) } != 0)
            .count();
        // SEGURIDAD: los `largo` caracteres anteriores al cero son del texto, que sigue vivo hasta
        // que se suelte `_liberar`.
        let caracteres = unsafe { std::slice::from_raw_parts(ancho, largo) };
        Ok(String::from_utf16_lossy(caracteres))
    }

    /// Si es el mismo SID que el de `otro`, que tiene que apuntar a un SID válido.
    ///
    /// # Seguridad
    ///
    /// `otro` tiene que apuntar a un SID que siga vivo durante la llamada.
    pub(super) unsafe fn es(&self, otro: PSID) -> bool {
        // SEGURIDAD: los dos son SID válidos: el propio mientras viva `self`, y `otro` por lo que
        // garantiza quien llama.
        unsafe { EqualSid(self.puntero(), otro) != 0 }
    }
}

impl PartialEq for SidPropio {
    fn eq(&self, otro: &Self) -> bool {
        // SEGURIDAD: `otro` es un `SidPropio`, que siempre guarda un SID válido.
        unsafe { self.es(otro.puntero()) }
    }
}

impl std::fmt::Debug for SidPropio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.texto() {
            Ok(texto) => f.write_str(&texto),
            Err(_) => f.write_str(TEXTO_DE_UN_SID_SIN_TEXTO),
        }
    }
}

/// Lo que se escribe de un SID que Windows no supo poner en texto: no pasa con uno válido.
const TEXTO_DE_UN_SID_SIN_TEXTO: &str = "S-?";

/// Windows devolvió algo que no es un SID válido.
fn mensaje_sid_no_valido() -> String {
    "Windows devolvió un SID que no es válido".to_string()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn de_texto(texto: &str) -> SidPropio {
        SidPropio::de_texto(texto).unwrap()
    }

    #[test]
    fn un_sid_copiado_se_escribe_igual_y_se_compara_por_su_valor() {
        let usuarios = de_texto("S-1-5-32-545");
        assert_eq!(usuarios.texto().unwrap(), "S-1-5-32-545");
        assert_eq!(usuarios, de_texto("S-1-5-32-545"));
        assert_ne!(usuarios, de_texto("S-1-16-4096"));
        assert_eq!(format!("{usuarios:?}"), "S-1-5-32-545");
    }

    #[test]
    fn lo_que_no_es_un_sid_no_se_copia() {
        let basura = [0u32; 4];
        // SEGURIDAD: `basura` vive durante la llamada; `IsValidSid` solo la lee y la rechaza.
        let copia = unsafe { SidPropio::copiar(basura.as_ptr().cast_mut().cast()) };
        assert!(copia.is_err());
    }
}
