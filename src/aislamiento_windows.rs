//! Las llamadas a Windows que aíslan la comprobación local: el AppContainer, la integridad baja y
//! el Job Object.
//!
//! Con sus submódulos, es uno de los tres sitios del proyecto con `unsafe`, con
//! `src/motor/hardware/dxgi.rs` y `src/motor/hardware/memoria_windows.rs`. Cada bloque dice qué
//! garantiza el código que lo rodea para que la llamada sea correcta. Lo que decide cuándo y con
//! qué se llama vive fuera, en código seguro.
//!
//! - **Integridad baja.** Un proceso de integridad baja no puede escribir en lo que tiene
//!   integridad media, que es casi todo lo del usuario. Los AppContainer corren con ella («AppContainers
//!   run with a Low Integrity Level (IL)»,
//!   <https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer>).
//! - **La carpeta marcada.** `comprobacion/` lleva una etiqueta de integridad baja heredable, para
//!   que el código del modelo pueda trabajar dentro de ella y en ningún otro sitio.
//! - **El Job.** Limita procesos y memoria, y al cerrarse mata todo el árbol.
//! - **La red.** Qué procesos hay en el Job y qué conexiones TCP tienen abiertas, para el
//!   detector de red. Decidir cuáles cuentan es de `banco::comprobacion::red`.
//! - **El árbol de una orden.** Un Job sin topes y reanudar un proceso que nació suspendido, para
//!   que al cortar una orden muera todo lo que lanzó. Cuándo se usa es de `arbol_de_procesos`.
//! - **El AppContainer.** Desde la 1.7.0 el código del modelo corre además dentro de un
//!   AppContainer, sin red y sin ver nada que no se le conceda: su perfil, su SID y la capacidad de
//!   las herramientas ([`contenedor`]), los permisos que se le dan y se le quitan
//!   ([`concesiones`]), el proceso que nace dentro (`lanzamiento`), la entrada a la estación de
//!   ventanas y el escritorio que necesita para arrancar (`escritorio`), las variables que Windows
//!   le cambia ([`entorno`]) y la carpeta preparada que lo junta todo ([`preparada`]). Sus
//!   submódulos también tienen `unsafe`, salvo `entorno` y `preparada`.
//! - **El bash de Git, fuera.** Su runtime, msys, no arranca dentro de un AppContainer (no puede
//!   crear su directorio de objetos ni su tubería de señales), y tampoco con un testigo restringido
//!   sin el SID del usuario: medido en una máquina Windows 11 de pruebas el 17/12/2026.
//!   Ese bash va solo con integridad baja ([`bajar_mi_integridad`]) y en el Job; lee lo que lee el
//!   usuario, salvo lo que oculta [`ocultar_a_la_integridad_baja`], como dicen el Manual y
//!   `docs/defectos-conocidos.md`. Para que también escriba en su
//!   carpeta, el permiso de la carpeta va a una capacidad propia de ella
//!   ([`contenedor::sid_de_la_capacidad_de_la_carpeta`]), no al SID del contenedor.

pub mod concesiones;
pub mod contenedor;
pub mod entorno;
mod escritorio;
mod lanzamiento;
pub mod preparada;
pub mod sid;

pub use contenedor::estoy_en_el_contenedor;
pub use escritorio::quitar_la_entrada_al_escritorio;
pub use lanzamiento::{relanzarme_en_el_contenedor, NoSeRelanzo};
pub use preparada::{conceder_las_herramientas, retirar_las_herramientas, CarpetaDelContenedor};

use std::ffi::{c_void, OsStr};
use std::iter::once;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::Child;
use std::ptr;

use windows_sys::Win32::Foundation::WIN32_ERROR;
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCP_STATE_LISTEN,
    TCP_TABLE_OWNER_PID_ALL,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SetEntriesInAclW,
    SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, SDDL_REVISION_1,
    SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    EqualSid, GetLengthSid, GetSecurityDescriptorSacl, GetTokenInformation, SetTokenInformation,
    TokenIntegrityLevel, TokenUser, ACL, DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION,
    NO_INHERITANCE, PROTECTED_DACL_SECURITY_INFORMATION, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetVolumeInformationByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::SystemServices::{FILE_PERSISTENT_ACLS, SE_GROUP_INTEGRITY};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, OpenThread, QueryFullProcessImageNameW,
    ResumeThread, PROCESS_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

use crate::error::{Error, Resultado};

/// La etiqueta de la carpeta, en SDDL: obligatoria (`ML`), heredada por ficheros y carpetas
/// (`OICI`), que impide escribir a quien esté por debajo (`NW`) del nivel bajo (`LW`). Con ella,
/// un proceso de integridad baja puede escribir dentro.
const ETIQUETA_DE_INTEGRIDAD_BAJA: &str = "S:(ML;OICI;NW;;;LW)";
/// La etiqueta de integridad media, en SDDL, solo para la carpeta (sin `OICI`): un proceso de
/// integridad baja no puede borrarla, renombrarla ni crear o sacar nada de ella (`NW`), y lo que
/// se cree dentro no la hereda.
const ETIQUETA_DE_INTEGRIDAD_MEDIA_SOLO_ELLA: &str = "S:(ML;;NW;;;ME)";
/// La etiqueta de integridad media que además impide leer, en SDDL, heredada por ficheros y
/// carpetas (`OICI`): un proceso de integridad baja no puede escribir (`NW`) ni leer (`NR`) nada de
/// dentro. Es `SYSTEM_MANDATORY_LABEL_NO_READ_UP`, «A principal with a lower mandatory level than
/// the object cannot read the object»
/// (<https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-system_mandatory_label_ace>).
const ETIQUETA_DE_INTEGRIDAD_MEDIA_SIN_LEER: &str = "S:(ML;OICI;NWNR;;;ME)";
/// El SID del nivel de integridad bajo: `ML_LOW`, «A low integrity level»
/// (<https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-dtyp/81d92bba-d22b-4a8c-908a-554ab29148ab>),
/// con el RID `SECURITY_MANDATORY_LOW_RID`, 0x00001000
/// (<https://learn.microsoft.com/en-us/windows/win32/secauthz/well-known-sids>).
const SID_DE_INTEGRIDAD_BAJA: &str = "S-1-16-4096";
/// El código de salida con que terminan los procesos del Job al cortarlo. Cualquiera distinto de
/// cero: lo que importa es que no parezca un éxito.
const CODIGO_AL_CORTAR: u32 = 1;
/// Cuántas veces se intenta leer la tabla de conexiones. Entre preguntar su tamaño y leerla pueden
/// abrirse otras; tres veces seguidas creciendo ya no es mala suerte, y se deja para la siguiente
/// vuelta.
const INTENTOS_DE_LEER_LA_TABLA: usize = 3;
/// Caracteres del búfer para la ruta de un ejecutable: el máximo de una ruta larga de Windows.
const LARGO_MAXIMO_DE_RUTA: usize = 32_767;
/// Bytes de cada palabra del búfer de la tabla: las filas son de `u32` y bytes sueltos.
const BYTES_POR_PALABRA: usize = std::mem::size_of::<u32>();
/// El permiso de cambiar el propietario de un objeto, que es el que pide Windows para ponerle una
/// etiqueta obligatoria: `WRITE_OWNER` de `winnt.h`. Se nombra aquí para no traer la característica
/// `Win32_Storage_FileSystem` de `windows-sys` solo por esta constante.
const PERMISO_DE_CAMBIAR_EL_PROPIETARIO: u32 = 0x0008_0000;
/// Todo el acceso a un fichero: `FILE_ALL_ACCESS` de `winnt.h`, «STANDARD_RIGHTS_REQUIRED |
/// SYNCHRONIZE | 0x1FF»
/// (<https://learn.microsoft.com/en-us/windows/win32/fileio/file-security-and-access-rights>).
const TODO_EL_ACCESO_A_UN_FICHERO: u32 = 0x001F_01FF;
/// Bytes de cada palabra del búfer de `TOKEN_USER`: de `u64` para que quede alineado como un
/// puntero, que es su primer campo.
const BYTES_POR_PALABRA_DEL_USUARIO: usize = std::mem::size_of::<u64>();

/// El fallo de la última llamada a Windows, con su nombre.
fn fallo_de(llamada: &str) -> Error {
    Error::Aislamiento(mensaje_fallo_de_llamada(
        llamada,
        &std::io::Error::last_os_error(),
    ))
}

/// Un texto en UTF-16 terminado en cero, como lo piden las funciones `…W`.
fn ancho(texto: &OsStr) -> Vec<u16> {
    texto.encode_wide().chain(once(0)).collect()
}

/// Un asa de Windows que se cierra al soltarla.
struct Asa(HANDLE);

impl Drop for Asa {
    fn drop(&mut self) {
        // SAFETY: `Asa` solo se construye con un asa válida recién devuelta por Windows, y nadie
        // más la cierra.
        unsafe { CloseHandle(self.0) };
    }
}

/// Memoria que Windows reservó con `LocalAlloc` y que hay que devolver con `LocalFree`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: el puntero lo devolvió una función de Windows que pide liberarlo con
        // `LocalFree`, y solo se libera aquí.
        unsafe { LocalFree(self.0) };
    }
}

/// El código que devuelven las funciones de seguridad sobre una carpeta, como resultado.
fn sobre_la_carpeta(codigo: WIN32_ERROR, llamada: &str, carpeta: &Path) -> Resultado<()> {
    if codigo == ERROR_SUCCESS {
        return Ok(());
    }
    Err(Error::Aislamiento(mensaje_fallo_sobre_la_carpeta(
        llamada,
        carpeta,
        &std::io::Error::from_raw_os_error(codigo as i32),
    )))
}

/// El testigo de este proceso, abierto con `acceso`.
fn abrir_mi_testigo(acceso: u32) -> Resultado<Asa> {
    let mut testigo: HANDLE = ptr::null_mut();
    // SAFETY: `GetCurrentProcess` da una pseudoasa que siempre vale; `testigo` es una variable
    // local donde Windows deja el asa, que `Asa` cierra.
    if unsafe { OpenProcessToken(GetCurrentProcess(), acceso, &mut testigo) } == 0 {
        return Err(fallo_de("OpenProcessToken"));
    }
    Ok(Asa(testigo))
}

/// El usuario de este proceso: un `TOKEN_USER` en un búfer alineado, del que sale su SID.
struct MiUsuario(Vec<u64>);

impl MiUsuario {
    fn leer() -> Resultado<Self> {
        let testigo = abrir_mi_testigo(TOKEN_QUERY)?;
        Self::leer_de(testigo.0)
    }

    /// El usuario del testigo `testigo`, abierto con `TOKEN_QUERY`.
    fn leer_de(testigo: HANDLE) -> Resultado<Self> {
        let mut largo = 0;
        // SAFETY: sin búfer, la llamada solo dice en `largo` cuánto ocupa; que falle es lo
        // esperado.
        unsafe { GetTokenInformation(testigo, TokenUser, ptr::null_mut(), 0, &mut largo) };
        if largo == 0 {
            return Err(fallo_de("GetTokenInformation"));
        }
        let mut bufer = vec![0u64; (largo as usize).div_ceil(BYTES_POR_PALABRA_DEL_USUARIO)];
        // SAFETY: `bufer` tiene al menos `largo` bytes, vive durante la llamada y está alineado
        // a ocho, lo que pide `TOKEN_USER`.
        let leido = unsafe {
            GetTokenInformation(
                testigo,
                TokenUser,
                bufer.as_mut_ptr().cast(),
                largo,
                &mut largo,
            )
        };
        if leido == 0 {
            return Err(fallo_de("GetTokenInformation"));
        }
        Ok(Self(bufer))
    }

    /// Su SID. Apunta dentro del búfer: vale mientras viva `self`.
    fn sid(&self) -> *mut c_void {
        // SAFETY: `GetTokenInformation` llenó el búfer con un `TOKEN_USER`, y está alineado.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

/// Deja `fichero` solo para el usuario de este proceso: una DACL protegida, que no hereda nada de
/// su carpeta, con una sola entrada que le da a él todo el acceso. Es para secretos, como la
/// clave del motor: en una carpeta que otros usuarios pueden leer, como `C:\X`, el fichero
/// heredaría ese permiso. `PROTECTED_DACL_SECURITY_INFORMATION` corta la herencia
/// (<https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setnamedsecurityinfow>),
/// y `SetEntriesInAclW` sin ACL anterior crea una nueva solo con la entrada dada
/// (<https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-setentriesinaclw>).
pub fn dejar_solo_para_mi(fichero: &Path) -> Resultado<()> {
    solo_para_mi(fichero, NO_INHERITANCE)
}

/// Devuelve al usuario de este proceso el control de `ruta`, que es suyo, para poder borrarla:
/// como [`dejar_solo_para_mi`], pero la entrada se hereda en todo lo de dentro. Al cambiar la DACL
/// de una carpeta, Windows quita a lo de dentro lo que heredaba de ella y le pone lo heredable de
/// la nueva (<https://learn.microsoft.com/en-us/windows/win32/secauthz/automatic-propagation-of-inheritable-aces>):
/// sin heredar, una unión de dentro, que no se toca para no seguirla, se quedaba sin ninguna
/// entrada y ya no se podía borrar.
pub fn devolverme_el_control(ruta: &Path) -> Resultado<()> {
    solo_para_mi(ruta, SUB_CONTAINERS_AND_OBJECTS_INHERIT)
}

/// Deja `fichero` con una DACL protegida con una sola entrada, todo el acceso para el usuario de
/// este proceso, heredada según `herencia`.
fn solo_para_mi(fichero: &Path, herencia: u32) -> Resultado<()> {
    let usuario = MiUsuario::leer()?;
    let acceso = EXPLICIT_ACCESS_W {
        grfAccessPermissions: TODO_EL_ACCESO_A_UN_FICHERO,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: herencia,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            ptstrName: usuario.sid().cast(),
        },
    };
    let mut nueva: *mut ACL = ptr::null_mut();
    // SAFETY: `acceso` y el SID al que apunta viven durante la llamada; sin ACL anterior (nula),
    // Windows crea una nueva en `nueva`, una variable local que se libera con `LocalFree`.
    let codigo = unsafe { SetEntriesInAclW(1, &acceso, ptr::null(), &mut nueva) };
    sobre_la_carpeta(codigo, "SetEntriesInAclW", fichero)?;
    let nueva = Local(nueva.cast());
    let ruta = ancho(fichero.as_os_str());
    // SAFETY: `ruta` termina en cero y `nueva` es la ACL válida que acaba de crear Windows; las
    // dos viven durante la llamada. Solo se cambia la DACL, y se protege de la herencia.
    let codigo = unsafe {
        SetNamedSecurityInfoW(
            ruta.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            nueva.0.cast(),
            ptr::null(),
        )
    };
    sobre_la_carpeta(codigo, "SetNamedSecurityInfoW (solo para mí)", fichero)
}

/// Da al usuario de este proceso el permiso de cambiar el propietario de `carpeta`, que es el
/// que pide Windows para etiquetarla.
///
/// Hace falta donde el usuario solo tiene «Modificar»: en una unidad que lo hereda de
/// «Usuarios autentificados», la etiqueta fallaba con «Acceso denegado» (visto en uso
/// real el 13/11/2026). Quien crea la carpeta es su propietario, y el propietario siempre puede cambiar la
/// DACL. Solo para esta carpeta, sin herencia: lo que se cree dentro hereda la etiqueta, no esto.
fn darme_permiso_de_etiquetar(carpeta: &Path, ruta: &[u16]) -> Resultado<()> {
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SAFETY: `ruta` termina en cero y vive durante la llamada; `dacl` y `descriptor` son
    // variables locales. `dacl` apunta dentro del descriptor, que se libera con `LocalFree`.
    let codigo = unsafe {
        GetNamedSecurityInfoW(
            ruta.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    sobre_la_carpeta(codigo, "GetNamedSecurityInfoW", carpeta)?;
    let _descriptor = Local(descriptor);
    if dacl.is_null() {
        // Sin DACL todo el mundo puede todo; una con una sola entrada lo restringiría.
        return Ok(());
    }

    let usuario = MiUsuario::leer()?;
    let acceso = EXPLICIT_ACCESS_W {
        grfAccessPermissions: PERMISO_DE_CAMBIAR_EL_PROPIETARIO,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            ptstrName: usuario.sid().cast(),
        },
    };
    let mut nueva: *mut ACL = ptr::null_mut();
    // SAFETY: `acceso` y el SID al que apunta viven durante la llamada; `dacl` sigue dentro del
    // descriptor vivo; `nueva` es una variable local que se libera con `LocalFree`.
    let codigo = unsafe { SetEntriesInAclW(1, &acceso, dacl, &mut nueva) };
    sobre_la_carpeta(codigo, "SetEntriesInAclW", carpeta)?;
    let nueva = Local(nueva.cast());

    // SAFETY: `ruta` termina en cero y `nueva` es la ACL válida que acaba de crear Windows; las
    // dos viven durante la llamada. Solo se cambia la DACL.
    let codigo = unsafe {
        SetNamedSecurityInfoW(
            ruta.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            nueva.0.cast(),
            ptr::null(),
        )
    };
    sobre_la_carpeta(codigo, "SetNamedSecurityInfoW (permiso)", carpeta)
}

/// Pone a `carpeta` la etiqueta de integridad baja, heredable: lo que haya dentro y lo que se cree
/// después también la llevan.
pub fn marcar_carpeta_de_integridad_baja(carpeta: &Path) -> Resultado<()> {
    etiquetar(carpeta, ETIQUETA_DE_INTEGRIDAD_BAJA)
}

/// Pone a `carpeta` la etiqueta de integridad media, solo a ella: el código del modelo, con
/// integridad baja, no puede borrarla, renombrarla ni sacar nada de ella, aunque la carpeta que la
/// contiene lleve la baja. Lo que se cree dentro después ya no hereda la baja de arriba: lo que
/// tenga que escribir el código se marca aparte con [`marcar_carpeta_de_integridad_baja`].
///
/// Medido el 18/12/2026 en una máquina Windows 11 de pruebas, con un usuario estándar y con la
/// sesión elevada: el bash de Git del banco no renombró las carpetas de integridad media ni borró
/// el fichero de funciones de dentro, y escribió en las de integridad baja de su entrega. Una
/// entrada de denegar para el SID de la integridad baja (`S-1-16-4096`) en la DACL, en cambio, no
/// lo impidió: con ella y la etiqueta baja, el bash renombró igual la carpeta de cachés.
pub fn marcar_carpeta_de_integridad_media(carpeta: &Path) -> Resultado<()> {
    etiquetar(carpeta, ETIQUETA_DE_INTEGRIDAD_MEDIA_SOLO_ELLA)
}

/// Pone a `carpeta` la etiqueta de integridad media que impide leer, heredable: el código del
/// modelo, con integridad baja, no puede leer nada de dentro, tampoco lo que ya había. Es para las
/// fichas del banco, con lo que esperan sus pruebas y sus referencias: el bash de Git, que va fuera
/// del AppContainer, leía todo lo que lee el usuario, y una entrega sacaba la nota entera copiando
/// la «esperada» de su ficha (medido el 19/12/2026 en una máquina Windows 11 de pruebas).
/// Programator, con integridad media, y el usuario las siguen leyendo.
pub fn ocultar_a_la_integridad_baja(carpeta: &Path) -> Resultado<()> {
    etiquetar(carpeta, ETIQUETA_DE_INTEGRIDAD_MEDIA_SIN_LEER)
}

/// Pone a `carpeta` la etiqueta obligatoria de `etiqueta`, en SDDL. Solo cambia la etiqueta.
fn etiquetar(carpeta: &Path, etiqueta: &str) -> Resultado<()> {
    let sddl = ancho(OsStr::new(etiqueta));
    let mut descriptor = ptr::null_mut();
    // SAFETY: `sddl` termina en cero y vive durante la llamada; `descriptor` es una variable local
    // donde Windows deja un puntero que luego se libera con `LocalFree`. El tamaño no se pide.
    let convertido = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        )
    };
    if convertido == 0 {
        return Err(fallo_de(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW",
        ));
    }
    let descriptor = Local(descriptor);

    let mut presente = 0;
    let mut sacl: *mut ACL = ptr::null_mut();
    let mut por_defecto = 0;
    // SAFETY: `descriptor.0` es el descriptor válido que acaba de crear Windows; las tres salidas
    // son variables locales. `sacl` apunta dentro del descriptor, que vive hasta el final.
    let leido = unsafe {
        GetSecurityDescriptorSacl(descriptor.0, &mut presente, &mut sacl, &mut por_defecto)
    };
    if leido == 0 || presente == 0 {
        return Err(fallo_de("GetSecurityDescriptorSacl"));
    }

    ante_el_volumen(carpeta, guarda_etiquetas(carpeta))?;
    let ruta = ancho(carpeta.as_os_str());
    darme_permiso_de_etiquetar(carpeta, &ruta)?;
    // SAFETY: `ruta` termina en cero y vive durante la llamada; `sacl` apunta dentro de
    // `descriptor`, que sigue vivo. Solo se cambia la etiqueta: propietario, grupo y DACL van nulos
    // y `LABEL_SECURITY_INFORMATION` dice que no se tocan.
    let codigo = unsafe {
        SetNamedSecurityInfoW(
            ruta.as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
            sacl,
        )
    };
    sobre_la_carpeta(codigo, "SetNamedSecurityInfoW", carpeta)
}

/// Lo que se hace según `guarda`, si el sistema de ficheros de `carpeta` guarda las etiquetas
/// ([`guarda_etiquetas`]): si se sabe que no, el error que lo explica; si guarda o no se sabe, se
/// intenta etiquetar.
fn ante_el_volumen(carpeta: &Path, guarda: Option<bool>) -> Resultado<()> {
    if guarda == Some(false) {
        return Err(Error::Aislamiento(mensaje_sin_etiquetas_en_el_volumen(
            carpeta,
        )));
    }
    Ok(())
}

/// Si el sistema de ficheros de `carpeta` guarda los permisos y las etiquetas de integridad, o
/// `None` si no se pudo saber (SMB, por ejemplo, no lo dice). En FAT32, `SetNamedSecurityInfoW`
/// no falla, pero la etiqueta no queda: un proceso de integridad baja no crea ficheros dentro
/// (medido en una máquina Windows 11 de pruebas el 19/12/2026).
/// `FILE_PERSISTENT_ACLS`: «The specified volume preserves and enforces access control lists
/// (ACL). For example, the NTFS file system preserves and enforces ACLs, and the FAT file system
/// does not»
/// (<https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumeinformationbyhandlew>).
fn guarda_etiquetas(carpeta: &Path) -> Option<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    // Sin permisos de lectura ni de escritura: solo hace falta un asa del volumen. Una carpeta se
    // abre con `FILE_FLAG_BACKUP_SEMANTICS`.
    let abierta = std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(carpeta)
        .ok()?;
    let mut opciones = 0u32;
    // SAFETY: el asa es la del fichero abierto, que vive hasta el final de la función; los
    // búferes de nombres van nulos con tamaño cero y las demás salidas opcionales, nulas, como
    // permite la documentación. `opciones` es una variable local.
    let leido = unsafe {
        GetVolumeInformationByHandleW(
            abierta.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut opciones,
            ptr::null_mut(),
            0,
        )
    };
    (leido != 0).then_some(opciones & FILE_PERSISTENT_ACLS != 0)
}

/// Baja la integridad de este proceso al nivel bajo. Todo lo que lance después la hereda.
///
/// Es el encierro del bash de Git del banco, que no arranca dentro de un AppContainer
/// (`ayudante_aislado`): con integridad baja no escribe donde no hay una etiqueta baja, pero lee lo
/// que lee el usuario. Lo dice el Manual. Fuente:
/// <https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control>.
pub fn bajar_mi_integridad() -> Resultado<()> {
    let sid = sid::SidPropio::de_texto(SID_DE_INTEGRIDAD_BAJA)?;
    let testigo = abrir_mi_testigo(TOKEN_ADJUST_DEFAULT | TOKEN_QUERY)?;
    let etiqueta = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid.puntero(),
            Attributes: SE_GROUP_INTEGRITY as u32,
        },
    };
    // SEGURIDAD: `sid` es un SID válido mientras viva; `GetLengthSid` solo lo lee.
    let largo_del_sid = unsafe { GetLengthSid(sid.puntero()) };
    let largo = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + largo_del_sid;
    // SEGURIDAD: `testigo` está abierto con `TOKEN_ADJUST_DEFAULT`; `etiqueta` y el SID al que
    // apunta viven durante la llamada, y `largo` es el de los dos juntos, como pide
    // `TokenIntegrityLevel`.
    let cambiado = unsafe {
        SetTokenInformation(
            testigo.0,
            TokenIntegrityLevel,
            ptr::from_ref(&etiqueta).cast(),
            largo,
        )
    };
    if cambiado == 0 {
        return Err(fallo_de("SetTokenInformation (TokenIntegrityLevel)"));
    }
    Ok(())
}

/// Qué pasa con lo que quede dentro de un Job sin topes cuando se suelta el `Trabajo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlSoltarElTrabajo {
    /// Sigue vivo: solo muere si se corta el Job.
    Dejarlo,
    /// Muere entero.
    Matarlo,
}

/// Un Job Object: lo que se mete en él no puede pasar de `procesos` a la vez ni de `memoria` entre
/// todos, y muere entero cuando se suelta el `Trabajo`. Uno hecho con [`Trabajo::sin_topes`] no
/// limita nada y solo sirve para cortar el árbol entero de una vez.
pub struct Trabajo {
    asa: Asa,
    /// El tope de procesos, que es también cuántos caben como mucho en la lista del Job.
    procesos_maximos: u32,
}

impl Trabajo {
    pub fn nuevo(procesos_maximos: u32, memoria_maxima_mib: u64) -> Resultado<Self> {
        let memoria = usize::try_from(memoria_maxima_mib)
            .ok()
            .and_then(|mib| mib.checked_mul(crate::unidades::BYTES_POR_MIB_USIZE))
            .ok_or_else(|| Error::Aislamiento(mensaje_memoria_que_no_cabe(memoria_maxima_mib)))?;
        let trabajo = Self::vacio(procesos_maximos)?;
        let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        limites.BasicLimitInformation.ActiveProcessLimit = procesos_maximos;
        limites.JobMemoryLimit = memoria;
        trabajo.limitar(&limites)?;
        Ok(trabajo)
    }

    /// Un Job que no limita nada, para cortar de una vez todo lo que nazca en él. No lista sus
    /// procesos: [`Trabajo::procesos`] es de los Jobs con tope.
    pub fn sin_topes(al_soltar: AlSoltarElTrabajo) -> Resultado<Self> {
        let trabajo = Self::vacio(0)?;
        if al_soltar == AlSoltarElTrabajo::Matarlo {
            let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            trabajo.limitar(&limites)?;
        }
        Ok(trabajo)
    }

    /// Un Job recién creado, sin ningún límite puesto.
    fn vacio(procesos_maximos: u32) -> Resultado<Self> {
        // SAFETY: sin atributos ni nombre, los dos nulos, como permite la función.
        let asa = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if asa.is_null() {
            return Err(fallo_de("CreateJobObjectW"));
        }
        Ok(Self {
            asa: Asa(asa),
            procesos_maximos,
        })
    }

    /// Le pone al Job los límites de `limites`.
    fn limitar(&self, limites: &JOBOBJECT_EXTENDED_LIMIT_INFORMATION) -> Resultado<()> {
        // SAFETY: el asa es la del Job, válida mientras viva `self`; `limites` vive durante la
        // llamada y el tamaño es el de su tipo, el que corresponde a
        // `JobObjectExtendedLimitInformation`.
        let puesto = unsafe {
            SetInformationJobObject(
                self.asa.0,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(limites).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if puesto == 0 {
            return Err(fallo_de("SetInformationJobObject"));
        }
        Ok(())
    }

    /// Mete al proceso en el Job. Lo que él lance a partir de ahora nace dentro.
    ///
    /// Si Windows no lo deja, el error dice por qué y qué lo suele provocar. Desde Windows 8 un
    /// proceso puede estar en varios Jobs anidados, así que Programator dentro de otro Job no basta
    /// para fallar; falla si ese Job tiene límites de interfaz (`JobObjectBasicUIRestrictions`), si
    /// está terminando o si se pasaría de su tope de procesos
    /// (<https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject>,
    /// <https://learn.microsoft.com/en-us/windows/win32/procthread/nested-jobs>). No hay camino sin
    /// Job: sin él no se puede cortar lo que la orden lance, que es lo que se promete.
    pub fn meter(&self, hijo: &Child) -> Resultado<()> {
        // SAFETY: las dos asas son válidas: la del Job la tiene `self`, y la del proceso, `hijo`,
        // que no ha sido esperado todavía.
        let metido =
            unsafe { AssignProcessToJobObject(self.asa.0, hijo.as_raw_handle() as HANDLE) };
        if metido == 0 {
            return Err(Error::Aislamiento(mensaje_sin_meter_en_el_trabajo(
                &std::io::Error::last_os_error(),
            )));
        }
        Ok(())
    }

    /// Mata todo lo que haya en el Job. Si no queda nada, no hace nada.
    pub fn cortar(&self) {
        // SAFETY: el asa del Job es válida mientras viva `self`.
        unsafe { TerminateJobObject(self.asa.0, CODIGO_AL_CORTAR) };
    }

    /// Los identificadores de los procesos que hay ahora mismo en el Job.
    pub fn procesos(&self) -> Resultado<Vec<u32>> {
        let palabra = std::mem::size_of::<usize>();
        let cabecera =
            std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList).div_ceil(palabra);
        let huecos = cabecera + self.procesos_maximos as usize;
        let mut lista = vec![0usize; huecos];
        // SAFETY: el asa del Job es válida mientras viva `self`; `lista` es un búfer de `huecos`
        // palabras, alineado como `usize`, que es lo que pide la estructura, y se pasa su tamaño
        // exacto en bytes. La longitud devuelta no se pide.
        let leida = unsafe {
            QueryInformationJobObject(
                self.asa.0,
                JobObjectBasicProcessIdList,
                lista.as_mut_ptr().cast(),
                bytes_para_windows(huecos, palabra)?,
                ptr::null_mut(),
            )
        };
        // Con más procesos de los que caben, Windows llena los que caben y avisa: valen igual.
        let llena = std::io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA as i32);
        if leida == 0 && !llena {
            return Err(fallo_de("QueryInformationJobObject"));
        }
        // SAFETY: Windows escribió la cabecera al principio de `lista`, que tiene al menos ese
        // tamaño y la alineación de la estructura.
        let en_la_lista = unsafe {
            (*lista.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()).NumberOfProcessIdsInList
        };
        Ok(lista[cabecera..]
            .iter()
            .take(en_la_lista as usize)
            .map(|&id| id as u32)
            .collect())
    }
}

/// Reanuda los hilos del proceso `identificador`, que nació suspendido (`CREATE_SUSPENDED`). La
/// biblioteca estándar no da el asa del hilo principal, así que se buscan los hilos del proceso en
/// una instantánea del sistema, como en el ejemplo «Traversing the Thread List» de Microsoft.
pub fn reanudar_proceso_suspendido(identificador: u32) -> Resultado<()> {
    // SAFETY: sin punteros; con `TH32CS_SNAPTHREAD` el segundo argumento se ignora.
    let instantanea = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if instantanea == INVALID_HANDLE_VALUE {
        return Err(fallo_de("CreateToolhelp32Snapshot"));
    }
    let instantanea = Asa(instantanea);
    let mut hilo = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut reanudados = 0usize;
    // SAFETY: el asa de la instantánea es válida mientras viva `instantanea`, y `hilo` es un
    // `THREADENTRY32` con `dwSize` puesto, como piden las dos funciones.
    let mut hay = unsafe { Thread32First(instantanea.0, &mut hilo) };
    while hay != 0 {
        if hilo.th32OwnerProcessID == identificador {
            reanudar_hilo(hilo.th32ThreadID)?;
            reanudados += 1;
        }
        // SAFETY: lo mismo que en `Thread32First`.
        hay = unsafe { Thread32Next(instantanea.0, &mut hilo) };
    }
    if reanudados == 0 {
        return Err(Error::Aislamiento(mensaje_proceso_sin_hilos(identificador)));
    }
    Ok(())
}

/// Reanuda el hilo `identificador`.
fn reanudar_hilo(identificador: u32) -> Resultado<()> {
    // SAFETY: sin punteros; el asa que devuelve se comprueba y se cierra al soltar `Asa`.
    let asa = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, identificador) };
    if asa.is_null() {
        return Err(fallo_de("OpenThread"));
    }
    let asa = Asa(asa);
    // SAFETY: el asa es válida y se abrió con `THREAD_SUSPEND_RESUME`, el permiso que pide.
    if unsafe { ResumeThread(asa.0) } == u32::MAX {
        return Err(fallo_de("ResumeThread"));
    }
    Ok(())
}

/// Los destinos de las conexiones TCP, de IPv4 y de IPv6, que tienen abiertas estos procesos.
pub fn conexiones_de(procesos: &[u32]) -> Resultado<Vec<SocketAddr>> {
    Ok(tabla_de_conexiones()?
        .into_iter()
        .filter(|(_, proceso)| procesos.contains(proceso))
        .map(|(remota, _)| remota)
        .collect())
}

/// Todas las conexiones TCP del equipo, de IPv4 y de IPv6: su destino y el proceso que la tiene.
pub fn tabla_de_conexiones() -> Resultado<Vec<(SocketAddr, u32)>> {
    let de_ipv4 = filas::<MIB_TCPROW_OWNER_PID>(&tabla_tcp(AF_INET)?)
        .into_iter()
        .map(|fila| {
            let ip = Ipv4Addr::from(fila.dwRemoteAddr.to_ne_bytes());
            let remota = SocketAddr::new(IpAddr::V4(ip), puerto(fila.dwRemotePort));
            (remota, fila.dwOwningPid)
        });
    let mut conexiones: Vec<_> = de_ipv4.collect();
    conexiones.extend(
        filas::<MIB_TCP6ROW_OWNER_PID>(&tabla_tcp(AF_INET6)?)
            .into_iter()
            .map(|fila| {
                let ip = Ipv6Addr::from(fila.ucRemoteAddr);
                let remota = SocketAddr::new(IpAddr::V6(ip), puerto(fila.dwRemotePort));
                (remota, fila.dwOwningPid)
            }),
    );
    Ok(conexiones)
}

/// Los procesos que escuchan en `puerto` de TCP, en IPv4 o en IPv6, en cualquier dirección local.
pub fn procesos_que_escuchan_en(puerto_buscado: u16) -> Resultado<Vec<u32>> {
    let escucha = MIB_TCP_STATE_LISTEN as u32;
    let mut procesos: Vec<u32> = filas::<MIB_TCPROW_OWNER_PID>(&tabla_tcp(AF_INET)?)
        .into_iter()
        .filter(|fila| fila.dwState == escucha && puerto(fila.dwLocalPort) == puerto_buscado)
        .map(|fila| fila.dwOwningPid)
        .collect();
    procesos.extend(
        filas::<MIB_TCP6ROW_OWNER_PID>(&tabla_tcp(AF_INET6)?)
            .into_iter()
            .filter(|fila| fila.dwState == escucha && puerto(fila.dwLocalPort) == puerto_buscado)
            .map(|fila| fila.dwOwningPid),
    );
    Ok(procesos)
}

/// Si el proceso `proceso` es de este mismo usuario: `Some(true)` si su testigo lleva el SID del
/// usuario de este proceso, `Some(false)` si lleva otro, y `None` si Windows no deja abrir el
/// proceso o su testigo, como pasa con los de otro usuario cuando no se es administrador.
pub fn es_de_este_usuario(proceso: u32) -> Option<bool> {
    // SAFETY: `OpenProcess` no lee memoria nuestra; si falla devuelve un asa nula, que se mira
    // antes de envolverla.
    let asa = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, proceso) };
    if asa.is_null() {
        return None;
    }
    let asa = Asa(asa);
    let mut testigo: HANDLE = ptr::null_mut();
    // SAFETY: el asa del proceso es válida mientras viva `asa`; `testigo` es una variable local
    // donde Windows deja el asa del testigo, que `Asa` cierra.
    if unsafe { OpenProcessToken(asa.0, TOKEN_QUERY, &mut testigo) } == 0 {
        return None;
    }
    let testigo = Asa(testigo);
    let suyo = MiUsuario::leer_de(testigo.0).ok()?;
    let mio = MiUsuario::leer().ok()?;
    // SAFETY: los dos SID apuntan dentro de búferes con un `TOKEN_USER` que viven hasta el final
    // de la función; `EqualSid` solo los lee.
    Some(unsafe { EqualSid(suyo.sid(), mio.sid()) } != 0)
}

/// El nombre del ejecutable de un proceso, como `rustc.exe`, o `None` si ya no existe o Windows no
/// deja preguntarlo. Basta el derecho de consulta limitada, que se tiene sobre los procesos de
/// integridad baja que lanza este.
pub fn nombre_del_proceso(proceso: u32) -> Option<String> {
    // SAFETY: `OpenProcess` no lee memoria nuestra; si falla devuelve un asa nula, que se mira
    // antes de envolverla.
    let asa = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, proceso) };
    if asa.is_null() {
        return None;
    }
    let asa = Asa(asa);
    let mut ruta = vec![0u16; LARGO_MAXIMO_DE_RUTA];
    let mut largo = LARGO_MAXIMO_DE_RUTA as u32;
    // SAFETY: el asa es válida mientras viva `asa`; `ruta` tiene `largo` caracteres y Windows
    // escribe dentro de ellos y deja en `largo` cuántos usó, sin contar el cero final.
    let leida = unsafe { QueryFullProcessImageNameW(asa.0, 0, ruta.as_mut_ptr(), &mut largo) };
    if leida == 0 {
        return None;
    }
    let ruta = String::from_utf16_lossy(ruta.get(..largo as usize)?);
    Path::new(&ruta)
        .file_name()
        .map(|nombre| nombre.to_string_lossy().into_owned())
}

/// El tamaño en bytes de `palabras` palabras de `bytes_por_palabra`, como lo piden las funciones
/// de Windows.
fn bytes_para_windows(palabras: usize, bytes_por_palabra: usize) -> Resultado<u32> {
    palabras
        .checked_mul(bytes_por_palabra)
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or_else(|| Error::Aislamiento(mensaje_de_tamano_excesivo(palabras)))
}

/// Lo que se dice si un búfer no se puede describir a Windows.
fn mensaje_de_tamano_excesivo(palabras: usize) -> String {
    format!("un búfer de {palabras} palabras no cabe en el tamaño que admite Windows")
}

/// El puerto de una fila de la tabla: los dos primeros bytes, en el orden de la red.
fn puerto(campo: u32) -> u16 {
    let [alto, bajo, _, _] = campo.to_ne_bytes();
    u16::from_be_bytes([alto, bajo])
}

/// La tabla TCP de una familia, con el proceso de cada conexión, en palabras de `u32`.
fn tabla_tcp(familia: u16) -> Resultado<Vec<u32>> {
    let mut bytes: u32 = 0;
    for _ in 0..INTENTOS_DE_LEER_LA_TABLA {
        let mut palabras = vec![0u32; (bytes as usize).div_ceil(BYTES_POR_PALABRA).max(1)];
        let mut disponibles = bytes_para_windows(palabras.len(), BYTES_POR_PALABRA)?;
        // SAFETY: `palabras` tiene `disponibles` bytes, alineados a `u32` como las filas; la
        // función escribe dentro de ellos o dice cuántos hacen falta en `disponibles`.
        let codigo = unsafe {
            GetExtendedTcpTable(
                palabras.as_mut_ptr().cast(),
                &mut disponibles,
                0,
                u32::from(familia),
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        match codigo {
            ERROR_SUCCESS => return Ok(palabras),
            ERROR_INSUFFICIENT_BUFFER => bytes = disponibles,
            otro => {
                return Err(Error::Aislamiento(mensaje_fallo_de_llamada(
                    "GetExtendedTcpTable",
                    &std::io::Error::from_raw_os_error(otro as i32),
                )))
            }
        }
    }
    Err(Error::Aislamiento(mensaje_tabla_que_no_para_de_crecer()))
}

/// Las filas de una tabla TCP: la primera palabra dice cuántas hay, y van detrás.
///
/// Solo se usa con `MIB_TCPROW_OWNER_PID` y `MIB_TCP6ROW_OWNER_PID`, que son de `u32` y bytes
/// sueltos: cualquier contenido es un valor válido y su alineación es la de `u32`.
fn filas<T: Copy>(tabla: &[u32]) -> Vec<T> {
    let Some((&cuantas, resto)) = tabla.split_first() else {
        return Vec::new();
    };
    let caben = resto.len() * BYTES_POR_PALABRA / std::mem::size_of::<T>();
    let primera = resto.as_ptr().cast::<T>();
    (0..(cuantas as usize).min(caben))
        // SAFETY: `indice` es menor que las filas que caben en `resto`, así que la lectura queda
        // dentro del búfer; por lo dicho arriba, cualquier contenido es un `T` válido.
        .map(|indice| unsafe { primera.add(indice).read_unaligned() })
        .collect()
}

/// La tabla de conexiones creció en cada intento de leerla entera.
fn mensaje_tabla_que_no_para_de_crecer() -> String {
    "la tabla de conexiones no paró de crecer mientras se leía".to_string()
}

/// El sistema de ficheros de `carpeta` no guarda etiquetas de integridad, como FAT32.
fn mensaje_sin_etiquetas_en_el_volumen(carpeta: &Path) -> String {
    format!(
        "el sistema de ficheros de «{}» no guarda permisos ni etiquetas de integridad, como FAT32: \
         el código del modelo, con integridad baja, no podría escribir en su carpeta. \
         Pon la carpeta de Programator en una unidad NTFS",
        carpeta.display()
    )
}

/// El fallo de una llamada a Windows: su nombre y lo que dijo el sistema.
fn mensaje_fallo_de_llamada(llamada: &str, causa: &std::io::Error) -> String {
    format!("{llamada}: {causa}")
}

/// El fallo de una función de seguridad sobre una carpeta: cuál, sobre qué carpeta y por qué.
fn mensaje_fallo_sobre_la_carpeta(llamada: &str, carpeta: &Path, causa: &std::io::Error) -> String {
    format!("{llamada} sobre «{}»: {causa}", carpeta.display())
}

/// Windows no dejó meter el proceso en su Job: lo que dijo y lo que lo suele provocar.
fn mensaje_sin_meter_en_el_trabajo(causa: &std::io::Error) -> String {
    format!(
        "no se pudo meter la orden en su Job de Windows (AssignProcessToJobObject: {causa}). Pasa \
         si Programator corre dentro de otro Job que lo impide: uno con límites de interfaz, uno \
         que está terminando o uno que ya tiene todos los procesos que admite. Lanza Programator \
         fuera de ese Job"
    )
}

/// No se encontró ningún hilo del proceso que había que reanudar.
fn mensaje_proceso_sin_hilos(identificador: u32) -> String {
    format!("el proceso {identificador} no tiene ningún hilo que reanudar")
}

/// El tope de memoria del Job no cabe en el tamaño de este sistema.
fn mensaje_memoria_que_no_cabe(memoria_maxima_mib: u64) -> String {
    format!("memoria_maxima_mib = {memoria_maxima_mib} no cabe en este sistema")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una carpeta de NTFS guarda las etiquetas; de una que no existe no se sabe. Que FAT32 no
    /// las guarda solo se ve en una unidad FAT32: lo midió el banco en la máquina de pruebas.
    #[test]
    fn una_carpeta_de_ntfs_guarda_etiquetas() {
        let carpeta = tempfile::tempdir().unwrap();
        assert_eq!(guarda_etiquetas(carpeta.path()), Some(true));
        assert_eq!(guarda_etiquetas(&carpeta.path().join("no-existe")), None);
    }

    /// De un dispositivo que se abre pero no es un volumen, como `NUL`, la consulta falla y no se
    /// sabe nada: no se puede dar por un volumen que no guarda etiquetas.
    #[test]
    fn de_un_dispositivo_que_no_es_un_volumen_no_se_sabe() {
        assert_eq!(guarda_etiquetas(Path::new("NUL")), None);
    }

    /// Solo un volumen que se sabe que no guarda etiquetas es un error, y el error lo dice.
    #[test]
    fn un_volumen_sin_etiquetas_es_un_error_que_lo_explica() {
        let carpeta = Path::new(r"Q:\tanda");
        let error = ante_el_volumen(carpeta, Some(false))
            .unwrap_err()
            .to_string();
        assert!(error.contains("FAT32"), "{error}");
        assert!(error.contains(r"Q:\tanda"), "{error}");
        assert!(ante_el_volumen(carpeta, Some(true)).is_ok());
        assert!(ante_el_volumen(carpeta, None).is_ok());
    }

    /// El tamaño en bytes que se pasa a Windows no se trunca con `as u32` si no cabe: es un
    /// error.
    #[test]
    fn un_tamano_que_no_cabe_en_u32_es_un_error_y_no_se_trunca() {
        assert_eq!(bytes_para_windows(3, 4).unwrap(), 12);
        assert!(bytes_para_windows(usize::MAX, 2).is_err());
        assert!(bytes_para_windows(u32::MAX as usize + 1, 1).is_err());
    }

    #[test]
    fn el_nombre_de_un_proceso_es_el_de_su_ejecutable() {
        let propio = std::env::current_exe().unwrap();
        let esperado = propio.file_name().unwrap().to_string_lossy().into_owned();

        assert_eq!(nombre_del_proceso(std::process::id()), Some(esperado));
    }

    /// Si Windows no deja meter un proceso en el Job, el error lo dice con su causa y con lo que
    /// lo suele provocar. Se provoca con un Job de un solo proceso que ya tiene uno: Windows
    /// rechaza el segundo y lo termina.
    #[test]
    fn si_un_proceso_no_entra_en_el_job_el_error_lo_explica() {
        let lento = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let lanzar = || {
            std::process::Command::new(&lento[0])
                .args(&lento[1..])
                .spawn()
                .unwrap()
        };
        let trabajo = Trabajo::nuevo(1, 512).unwrap();
        let mut primero = lanzar();
        let mut segundo = lanzar();
        let dentro = trabajo.meter(&primero);
        let fuera = trabajo.meter(&segundo);
        trabajo.cortar();
        for hijo in [&mut primero, &mut segundo] {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }

        assert!(dentro.is_ok(), "{dentro:?}");
        let texto = fuera.unwrap_err().to_string();
        assert!(texto.contains("AssignProcessToJobObject"), "{texto}");
        assert!(texto.contains("dentro de otro Job"), "{texto}");
    }

    /// El 0 es el proceso inactivo del sistema, que no deja abrirse.
    #[test]
    fn de_un_proceso_que_no_se_deja_preguntar_no_hay_nombre() {
        assert_eq!(nombre_del_proceso(0), None);
    }

    /// El puerto 443 en una fila: `0x01BB` en el orden de la red, en los dos primeros bytes.
    #[test]
    fn el_puerto_de_una_fila_se_lee_en_el_orden_de_la_red() {
        assert_eq!(puerto(u32::from_ne_bytes([0x01, 0xBB, 0, 0])), 443);
    }

    #[test]
    fn las_filas_no_pasan_de_las_que_caben_aunque_la_cabecera_diga_mas() {
        let fila = [1u32, 2, 3, 4, 5, 6];
        let mut tabla = vec![9u32];
        tabla.extend(fila);

        let leidas = filas::<MIB_TCPROW_OWNER_PID>(&tabla);

        assert_eq!(leidas.len(), 1);
        assert_eq!(leidas[0].dwOwningPid, 6);
        assert!(filas::<MIB_TCPROW_OWNER_PID>(&[]).is_empty());
    }
}
