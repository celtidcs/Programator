//! Crear un proceso dentro de un AppContainer: el ayudante se relanza a sí mismo, con la misma
//! línea de órdenes, dentro del contenedor y con dos capacidades, la de las herramientas y la de
//! su carpeta, y espera a que termine.
//!
//! La biblioteca estándar no deja pasar atributos a `CreateProcessW`, así que este es el único
//! proceso que se crea a mano. El que nace dentro ya lanza la orden con `std::process::Command`,
//! que resuelve el programa, pone las comillas y trata los `.bat` como siempre.
//!
//! Hereda solo la entrada y las salidas estándar del ayudante, con
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`: ninguna otra asa que el ayudante tenga abierta llega al
//! código del modelo. Nace en el mismo Job que el ayudante, que es el de la orden.
//!
//! Fuentes:
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute>:
//!   con `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`, «the new process will be created as an
//!   AppContainer process»; con `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, las asas «must be created as
//!   inheritable handles», hay que pasar `TRUE` en `bInheritHandles`, y el valor «must persist
//!   until the attribute list is destroyed using the DeleteProcThreadAttributeList function».
//! - <https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-security_capabilities>:
//!   el SID del contenedor y sus capacidades.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-initializeprocthreadattributelist>:
//!   la primera llamada, sin lista, dice cuánto ocupa.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw>:
//!   el bloque de entorno Unicode necesita `CREATE_UNICODE_ENVIRONMENT`.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath>:
//!   el texto devuelto se libera con `CoTaskMemFree` «whether SHGetKnownFolderPath succeeds or
//!   not».

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::ptr;

use windows_sys::core::PWSTR;
use windows_sys::Win32::Foundation::{
    SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::{SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::SystemServices::SE_GROUP_ENABLED;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, UpdateProcThreadAttribute, WaitForSingleObject,
    CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

use super::contenedor::{
    sid_de_la_capacidad, sid_de_la_capacidad_de_la_carpeta, sid_del_contenedor,
};
use super::entorno::{bloque, para_cruzar};
use super::{ancho, fallo_de, Asa};
use crate::error::{Error, Resultado};

/// Los dos atributos de la lista: el contenedor y las asas que se heredan.
const ATRIBUTOS: u32 = 2;

/// Las asas estándar de este proceso que se pueden heredar, sin repetir: si la salida y la de
/// errores son la misma, va una sola vez.
fn asas_estandar() -> Vec<HANDLE> {
    let todas = [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ];
    let mut unicas: Vec<HANDLE> = Vec::new();
    for asa in todas.map(|asa| asa as HANDLE) {
        if !asa.is_null() && asa != INVALID_HANDLE_VALUE && !unicas.contains(&asa) {
            unicas.push(asa);
        }
    }
    unicas
}

/// Una lista de atributos de proceso, que se destruye al soltarla.
struct ListaDeAtributos {
    /// El búfer, de palabras de `u64` para que quede alineado como pide la lista.
    bufer: Vec<u64>,
}

impl ListaDeAtributos {
    fn nueva(cuantos: u32) -> Resultado<Self> {
        let mut bytes = 0usize;
        // SEGURIDAD: sin lista, la llamada solo dice en `bytes` cuánto hace falta; que falle es
        // lo esperado.
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), cuantos, 0, &mut bytes) };
        if bytes == 0 {
            return Err(fallo_de("InitializeProcThreadAttributeList"));
        }
        let mut bufer = vec![0u64; bytes.div_ceil(std::mem::size_of::<u64>())];
        // SEGURIDAD: `bufer` tiene al menos `bytes` bytes, alineados a ocho, y vive lo que la
        // lista; se destruye en `Drop` con `DeleteProcThreadAttributeList`.
        let iniciada = unsafe {
            InitializeProcThreadAttributeList(bufer.as_mut_ptr().cast(), cuantos, 0, &mut bytes)
        };
        if iniciada == 0 {
            return Err(fallo_de("InitializeProcThreadAttributeList"));
        }
        Ok(Self { bufer })
    }

    fn puntero(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.bufer.as_mut_ptr().cast()
    }

    /// Pone el atributo `atributo` con el valor de `bytes` bytes de `valor`.
    ///
    /// # Seguridad
    ///
    /// `valor` tiene que apuntar a `bytes` bytes de la forma que pide `atributo` y seguir vivo
    /// hasta que se suelte la lista.
    unsafe fn poner(
        &mut self,
        atributo: u32,
        valor: *const std::ffi::c_void,
        bytes: usize,
    ) -> Resultado<()> {
        // SEGURIDAD: la lista está iniciada; lo de `valor` lo garantiza quien llama.
        let puesto = unsafe {
            UpdateProcThreadAttribute(
                self.puntero(),
                0,
                atributo as usize,
                valor,
                bytes,
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if puesto == 0 {
            return Err(fallo_de("UpdateProcThreadAttribute"));
        }
        Ok(())
    }
}

impl Drop for ListaDeAtributos {
    fn drop(&mut self) {
        // SEGURIDAD: la lista se inició en `nueva` y solo se destruye aquí.
        unsafe { DeleteProcThreadAttributeList(self.puntero()) };
    }
}

/// Por qué no se supo el código del ayudante relanzado dentro del contenedor.
#[derive(Debug)]
pub enum NoSeRelanzo {
    /// No llegó a nacer dentro: la orden no corrió, y se puede lanzar de otra manera.
    SinNacer(Error),
    /// Nació, pero no se pudo esperar a que terminara: la orden pudo correr, y no se repite.
    SinCodigo(Error),
}

impl std::fmt::Display for NoSeRelanzo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SinNacer(fallo) | Self::SinCodigo(fallo) => fallo.fmt(f),
        }
    }
}

/// Relanza este mismo programa, con la misma línea de órdenes, dentro del AppContainer `nombre`,
/// con la capacidad de las herramientas y la de su carpeta; espera a que termine y devuelve su
/// código de salida.
pub fn relanzarme_en_el_contenedor(nombre: &str) -> Result<u32, NoSeRelanzo> {
    let hijo = nacer_en_el_contenedor(nombre).map_err(NoSeRelanzo::SinNacer)?;
    esperar_y_leer_el_codigo(&hijo).map_err(NoSeRelanzo::SinCodigo)
}

/// Lo de [`relanzarme_en_el_contenedor`] hasta que el proceso nace dentro: su asa.
fn nacer_en_el_contenedor(nombre: &str) -> Resultado<Asa> {
    super::escritorio::dar_entrada_al_escritorio()?;
    let contenedor = sid_del_contenedor(nombre)?;
    let herramientas = sid_de_la_capacidad()?;
    let carpeta = sid_de_la_capacidad_de_la_carpeta(nombre)?;
    let mut capacidades = [&herramientas, &carpeta].map(|capacidad| SID_AND_ATTRIBUTES {
        Sid: capacidad.puntero(),
        Attributes: SE_GROUP_ENABLED as u32,
    });
    let seguridad = SECURITY_CAPABILITIES {
        AppContainerSid: contenedor.puntero(),
        Capabilities: capacidades.as_mut_ptr(),
        CapabilityCount: capacidades.len() as u32,
        Reserved: 0,
    };
    let asas = asas_estandar();
    for &asa in &asas {
        // SEGURIDAD: `asa` es una de las asas estándar de este proceso, válida.
        if unsafe { SetHandleInformation(asa, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(fallo_de("SetHandleInformation"));
        }
    }

    let mut lista = ListaDeAtributos::nueva(ATRIBUTOS)?;
    // SEGURIDAD: `seguridad` es un `SECURITY_CAPABILITIES` cuyos SID (`contenedor`,
    // `herramientas`, `carpeta`) y lista de capacidades viven hasta el final de esta función,
    // después de soltar `lista`.
    unsafe {
        lista.poner(
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            ptr::from_ref(&seguridad).cast(),
            std::mem::size_of::<SECURITY_CAPABILITIES>(),
        )?
    };
    if !asas.is_empty() {
        // SEGURIDAD: `asas` es una lista de asas heredables, que vive hasta el final de esta
        // función; se pasa su tamaño en bytes.
        unsafe {
            lista.poner(
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                asas.as_ptr().cast(),
                std::mem::size_of_val(asas.as_slice()),
            )?
        };
    }

    let ejecutable = std::env::current_exe()
        .map_err(|causa| Error::Aislamiento(mensaje_sin_ejecutable(&causa)))?;
    let ejecutable = ancho(ejecutable.as_os_str());
    let mut linea = mi_linea_de_ordenes();
    let entorno = bloque(&para_cruzar(
        std::env::vars_os().collect(),
        carpeta_local_del_usuario()?,
    ));
    let (entrada, salida, errores) = asignar_las_estandar(&asas);
    let mut arranque = STARTUPINFOEXW::default();
    arranque.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    arranque.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    arranque.StartupInfo.hStdInput = entrada;
    arranque.StartupInfo.hStdOutput = salida;
    arranque.StartupInfo.hStdError = errores;
    arranque.lpAttributeList = lista.puntero();
    let mut proceso = PROCESS_INFORMATION::default();
    // SEGURIDAD: `ejecutable` termina en cero; `linea` es un búfer propio y modificable,
    // terminado en cero, como pide `lpCommandLine`; sin atributos de seguridad de proceso ni de
    // hilo; `entorno` es un bloque UTF-16 terminado en dos ceros, como pide
    // `CREATE_UNICODE_ENVIRONMENT`, que vive durante la llamada; la carpeta, nula, es la de este
    // proceso; `arranque` es un
    // `STARTUPINFOEXW` con su tamaño y su lista, que viven durante la llamada; `proceso` es una
    // variable local donde Windows deja dos asas que se cierran al soltar `Asa`.
    let creado = unsafe {
        CreateProcessW(
            ejecutable.as_ptr(),
            linea.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            i32::from(!asas.is_empty()),
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            entorno.as_ptr().cast(),
            ptr::null(),
            ptr::from_ref(&arranque.StartupInfo),
            &mut proceso,
        )
    };
    if creado == 0 {
        return Err(fallo_de("CreateProcessW (AppContainer)"));
    }
    let _hilo = Asa(proceso.hThread);
    let hijo = Asa(proceso.hProcess);
    drop(lista);
    Ok(hijo)
}

/// La carpeta local de datos de este usuario (`FOLDERID_LocalAppData`), que `CreateProcessW` pide
/// en `LOCALAPPDATA` para crear el proceso del contenedor aunque el entorno de la orden no la
/// lleve. Se pregunta a Windows y no al entorno, que es el de la orden.
pub(super) fn carpeta_local_del_usuario() -> Resultado<OsString> {
    let mut ruta: PWSTR = ptr::null_mut();
    // SEGURIDAD: el GUID es una constante de `windows-sys`; sin banderas ni asa de usuario (el
    // de este proceso); `ruta` es una variable local donde Windows deja un texto que se libera
    // con `CoTaskMemFree`, también si falla.
    let resultado =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, ptr::null_mut(), &mut ruta) };
    let liberar = MemoriaDeCom(ruta.cast());
    if resultado < 0 || ruta.is_null() {
        return Err(Error::Aislamiento(mensaje_sin_carpeta_local(resultado)));
    }
    // SEGURIDAD: `ruta` es un texto de Windows terminado en cero; se lee hasta el cero.
    let largo = (0..)
        .take_while(|&indice| unsafe { *ruta.add(indice) } != 0)
        .count();
    // SEGURIDAD: los `largo` caracteres anteriores al cero son de la ruta, viva hasta soltar
    // `liberar`, que va después.
    let carpeta = OsString::from_wide(unsafe { std::slice::from_raw_parts(ruta, largo) });
    drop(liberar);
    Ok(carpeta)
}

/// Memoria que reservó Windows para devolver algo y se libera con `CoTaskMemFree`.
struct MemoriaDeCom(*mut std::ffi::c_void);

impl Drop for MemoriaDeCom {
    fn drop(&mut self) {
        // SEGURIDAD: es memoria de `CoTaskMemAlloc` o nula, que `CoTaskMemFree` acepta; solo se
        // libera aquí.
        unsafe { CoTaskMemFree(self.0) };
    }
}

/// No se supo cuál es la carpeta local de datos del usuario.
fn mensaje_sin_carpeta_local(resultado: i32) -> String {
    format!(
        "no se supo cuál es la carpeta local de datos del usuario, que Windows necesita para \
         crear el AppContainer (SHGetKnownFolderPath devolvió {resultado:#010x})"
    )
}

/// Las tres asas estándar que se dan al hijo: las de este proceso que se heredan, o nula si no
/// había. Repetida, la misma asa vale para dos.
fn asignar_las_estandar(heredables: &[HANDLE]) -> (HANDLE, HANDLE, HANDLE) {
    let propia = |asa: HANDLE| {
        if heredables.contains(&asa) {
            asa
        } else {
            ptr::null_mut()
        }
    };
    (
        propia(std::io::stdin().as_raw_handle() as HANDLE),
        propia(std::io::stdout().as_raw_handle() as HANDLE),
        propia(std::io::stderr().as_raw_handle() as HANDLE),
    )
}

/// La línea de órdenes con que se lanzó este proceso, en un búfer propio terminado en cero.
fn mi_linea_de_ordenes() -> Vec<u16> {
    // SEGURIDAD: `GetCommandLineW` devuelve un texto del proceso, terminado en cero, que vive lo
    // que el proceso; se cuenta hasta el cero y se copia.
    let linea = unsafe { GetCommandLineW() };
    if linea.is_null() {
        return ancho(OsStr::new(""));
    }
    // SEGURIDAD: lo mismo: se lee hasta el cero, sin pasar de él.
    let largo = (0..)
        .take_while(|&indice| unsafe { *linea.add(indice) } != 0)
        .count();
    // SEGURIDAD: los `largo` caracteres anteriores al cero son de la línea.
    let mut copia = unsafe { std::slice::from_raw_parts(linea, largo) }.to_vec();
    copia.push(0);
    copia
}

/// Espera a que termine el proceso y lee su código de salida.
fn esperar_y_leer_el_codigo(proceso: &Asa) -> Resultado<u32> {
    // SEGURIDAD: el asa del proceso es válida mientras viva `proceso`.
    if unsafe { WaitForSingleObject(proceso.0, INFINITE) } != WAIT_OBJECT_0 {
        return Err(fallo_de("WaitForSingleObject"));
    }
    let mut codigo = 0u32;
    // SEGURIDAD: el asa es válida; `codigo` es una variable local.
    if unsafe { GetExitCodeProcess(proceso.0, &mut codigo) } == 0 {
        return Err(fallo_de("GetExitCodeProcess"));
    }
    Ok(codigo)
}

/// No se supo qué ejecutable es este proceso.
fn mensaje_sin_ejecutable(causa: &std::io::Error) -> String {
    format!("no se supo qué ejecutable es Programator para relanzarlo en su AppContainer: {causa}")
}
