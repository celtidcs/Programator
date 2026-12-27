//! La estación de ventanas y el escritorio de la sesión, que un proceso de AppContainer necesita
//! poder abrir para arrancar: `user32.dll` se conecta a ellos al cargarse, y si no puede, el
//! proceso muere antes de empezar con `STATUS_DLL_INIT_FAILED` (0xC0000142). Pasa, por ejemplo,
//! en una sesión de SSH, cuya estación de ventanas no deja entrar a ningún contenedor (medido en
//! una máquina Windows de pruebas el 17/12/2026).
//!
//! Se da a la capacidad de Programator lo justo para conectarse, en la estación y el escritorio de
//! este proceso, que son los de la sesión. No se retira al acabar cada orden: dos órdenes a la vez
//! escriben la misma entrada, y retirarla al acabar una dejaría sin arrancar a la otra. Son
//! objetos de la sesión: desaparecen con ella, y se pueden retirar antes con
//! [`quitar_la_entrada_al_escritorio`].
//!
//! Fuentes:
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getprocesswindowstation>:
//!   «Do not close the handle returned by this function»; y
//!   <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getthreaddesktop>:
//!   «You do not need to call the CloseDesktop function to close the returned handle».
//! - <https://learn.microsoft.com/en-us/windows/win32/winstation/window-station-security-and-access-rights>
//!   y <https://learn.microsoft.com/en-us/windows/win32/winstation/desktop-security-and-access-rights>:
//!   los derechos.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setsecurityinfo>:
//!   cambiar la DACL de un objeto por su asa, aquí `SE_WINDOW_OBJECT`.

use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE, WIN32_ERROR};
use windows_sys::Win32::Security::Authorization::{
    GetSecurityInfo, SetSecurityInfo, GRANT_ACCESS, REVOKE_ACCESS, SE_WINDOW_OBJECT,
};
use windows_sys::Win32::Security::{ACL, DACL_SECURITY_INFORMATION};
use windows_sys::Win32::System::StationsAndDesktops::{GetProcessWindowStation, GetThreadDesktop};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

use super::concesiones::{entradas, mezclada, ya_concedido, Alcance, DaclLeida};
use super::contenedor::sid_de_la_capacidad;
use super::sid::SidPropio;
use super::{fallo_de, mensaje_fallo_de_llamada};
use crate::error::{Error, Resultado};

/// `READ_CONTROL` de `winnt.h`: leer el descriptor de seguridad.
const LEER_EL_DESCRIPTOR: u32 = 0x0002_0000;
/// De la estación de ventanas: `WINSTA_ENUMDESKTOPS` (0x1), `WINSTA_READATTRIBUTES` (0x2),
/// `WINSTA_ACCESSGLOBALATOMS` (0x20) y `WINSTA_ENUMERATE` (0x100), de `winuser.h`, y leer el
/// descriptor. Sin leer la pantalla ni el portapapeles, ni cambiar nada.
const DE_LA_ESTACION: u32 = 0x0001 | 0x0002 | 0x0020 | 0x0100 | LEER_EL_DESCRIPTOR;
/// Del escritorio: `DESKTOP_READOBJECTS` (0x1), `DESKTOP_CREATEWINDOW` (0x2),
/// `DESKTOP_CREATEMENU` (0x4) y `DESKTOP_ENUMERATE` (0x40), de `winuser.h`, y leer el
/// descriptor. Sin ganchos, sin grabar ni reproducir teclas y sin cambiar de escritorio.
const DEL_ESCRITORIO: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0040 | LEER_EL_DESCRIPTOR;

/// Da a la capacidad de Programator lo justo para que sus contenedores arranquen en la estación
/// de ventanas y el escritorio de este proceso. Si ya lo tiene, no toca nada.
pub fn dar_entrada_al_escritorio() -> Resultado<()> {
    let capacidad = sid_de_la_capacidad()?;
    let (estacion, escritorio) = estacion_y_escritorio()?;
    cambiar_en(
        estacion,
        &capacidad,
        Some(DE_LA_ESTACION),
        "la estación de ventanas",
    )?;
    cambiar_en(
        escritorio,
        &capacidad,
        Some(DEL_ESCRITORIO),
        "el escritorio",
    )
}

/// Quita a la capacidad de Programator la entrada a la estación de ventanas y el escritorio de
/// este proceso. Es para retirarlo a mano y para las pruebas: con una orden en marcha, la que
/// arranque a la vez no podría.
pub fn quitar_la_entrada_al_escritorio() -> Resultado<()> {
    let capacidad = sid_de_la_capacidad()?;
    let (estacion, escritorio) = estacion_y_escritorio()?;
    cambiar_en(estacion, &capacidad, None, "la estación de ventanas")?;
    cambiar_en(escritorio, &capacidad, None, "el escritorio")
}

/// La estación de ventanas de este proceso y el escritorio de este hilo, que son los de la
/// sesión. Sus asas no se cierran.
fn estacion_y_escritorio() -> Resultado<(HANDLE, HANDLE)> {
    // SEGURIDAD: sin argumentos; devuelve un asa que no se cierra, o nula si falla.
    let estacion = unsafe { GetProcessWindowStation() };
    if estacion.is_null() {
        return Err(fallo_de("GetProcessWindowStation"));
    }
    // SEGURIDAD: el hilo es el actual; devuelve un asa que no se cierra, o nula si falla.
    let escritorio = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    if escritorio.is_null() {
        return Err(fallo_de("GetThreadDesktop"));
    }
    Ok((estacion, escritorio))
}

/// Con `Some(mascara)`, da a `sid` esos derechos sobre el objeto de ventanas `asa`, si no los
/// tiene; con `None`, le quita los que tenga.
fn cambiar_en(asa: HANDLE, sid: &SidPropio, mascara: Option<u32>, que: &str) -> Resultado<()> {
    let Some(dacl) = leer(asa, que)? else {
        return Ok(());
    };
    let suyas = entradas(&dacl, sid);
    let (modo, mascara) = match mascara {
        Some(mascara) if ya_concedido(&suyas, mascara, Alcance::SoloEsto) => return Ok(()),
        Some(mascara) => (GRANT_ACCESS, mascara),
        None if !suyas.iter().any(|entrada| entrada.del_sid) => return Ok(()),
        None => (REVOKE_ACCESS, 0),
    };
    let nueva = mezclada(&dacl, sid, modo, mascara, Alcance::SoloEsto)
        .map_err(|codigo| fallo_con_codigo("SetEntriesInAclW", que, codigo))?;
    // SEGURIDAD: `asa` es la de la estación o el escritorio de este proceso, válida; `nueva` es
    // la ACL que acaba de crear Windows, viva durante la llamada. Solo se cambia la DACL.
    let codigo = unsafe {
        SetSecurityInfo(
            asa,
            SE_WINDOW_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            nueva.0.cast(),
            ptr::null(),
        )
    };
    if codigo != ERROR_SUCCESS {
        return Err(fallo_con_codigo("SetSecurityInfo", que, codigo));
    }
    Ok(())
}

/// La DACL del objeto de ventanas `asa`; `None` si no tiene.
fn leer(asa: HANDLE, que: &str) -> Resultado<Option<DaclLeida>> {
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SEGURIDAD: `asa` es válida; `dacl` y `descriptor` son variables locales.
    let codigo = unsafe {
        GetSecurityInfo(
            asa,
            SE_WINDOW_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if codigo != ERROR_SUCCESS {
        return Err(fallo_con_codigo("GetSecurityInfo", que, codigo));
    }
    // SEGURIDAD: la función terminó bien: `dacl` es nula o apunta dentro de `descriptor`, que pide
    // liberarse con `LocalFree`.
    Ok(unsafe { DaclLeida::de_windows(dacl, descriptor) })
}

/// El fallo de una función de seguridad sobre `que`, con el código que devolvió.
fn fallo_con_codigo(llamada: &str, que: &str, codigo: WIN32_ERROR) -> Error {
    Error::Aislamiento(mensaje_fallo_sobre_el_escritorio(
        &mensaje_fallo_de_llamada(llamada, &std::io::Error::from_raw_os_error(codigo as i32)),
        que,
    ))
}

/// No se pudo dar entrada a los contenedores en la estación de ventanas o el escritorio.
fn mensaje_fallo_sobre_el_escritorio(fallo: &str, que: &str) -> String {
    format!(
        "no se pudo dejar que el AppContainer arranque en {que} de esta sesión ({fallo}); sin \
         eso, el código del modelo no arranca"
    )
}
