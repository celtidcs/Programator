//! La RAM del sistema en Windows, con `GlobalMemoryStatusEx`.
//!
//! Fuentes: https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-globalmemorystatusex
//! (devuelve distinto de cero si sale bien) y
//! https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/ns-sysinfoapi-memorystatusex
//! (`dwLength` hay que ponerlo antes de llamar; `ullTotalPhys` es la memoria física y
//! `ullAvailPhys` la disponible ahora, las dos en bytes). En `windows-sys` 0.61 la función y la
//! estructura están tras la característica `Win32_System_SystemInformation`.

use super::Ram;

/// La RAM del sistema, o `None` si Windows no la da.
pub fn describir_ram() -> Option<Ram> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let largo = u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?;
    // SEGURIDAD: `MEMORYSTATUSEX` es una estructura `repr(C)` de enteros, así que todo ceros es un
    // valor válido. `estado` es local, vive hasta el final de la función y se pasa como un puntero
    // exclusivo a ella; `GlobalMemoryStatusEx` solo escribe dentro de los `dwLength` bytes que le
    // decimos, que son exactamente los de la estructura. Es una consulta: no reserva ni libera
    // nada.
    let estado = unsafe {
        let mut estado: MEMORYSTATUSEX = std::mem::zeroed();
        estado.dwLength = largo;
        if GlobalMemoryStatusEx(&mut estado) == 0 {
            return None;
        }
        estado
    };
    let ram = Ram {
        total: estado.ullTotalPhys,
        disponible: estado.ullAvailPhys,
    };
    (ram.total > 0 && ram.disponible <= ram.total).then_some(ram)
}
