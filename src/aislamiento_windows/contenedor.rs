//! El AppContainer del código del modelo: su perfil, con nombre propio de Programator, su SID y la
//! capacidad propia con que lee las herramientas.
//!
//! Un proceso de un AppContainer corre con integridad baja, no llega a la red sin una capacidad de
//! red y solo abre lo que su SID, una de sus capacidades o «todos los paquetes de aplicaciones»
//! tienen concedido en la DACL. Fuentes:
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer>:
//!   «AppContainers run with a Low Integrity Level (IL)», «without the network capability, an
//!   AppContainer cannot access the network» y «the DACL grants access through to the AppContainer
//!   (through a Package SID or Capability SID)».
//! - <https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-createappcontainerprofile>:
//!   el nombre, «up to 64 characters» y con el patrón «[-_. A-Za-z0-9]+»; el SID devuelto «must be
//!   freed using the FreeSid function»; si ya existe, `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-deriveappcontainersidfromappcontainername>:
//!   el SID de un nombre, que también se libera con `FreeSid`.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-deleteappcontainerprofile>:
//!   «Deleting a non-existent profile returns success».
//! - <https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-derivecapabilitysidsfromname>:
//!   «The caller is expected to free the individual SIDs returned in each array by calling
//!   LocalFree, as well as memory allocated for the array itself».
//! - <https://learn.microsoft.com/en-us/windows/win32/api/winnt/ne-winnt-token_information_class>:
//!   `TokenIsAppContainer` («nonzero if the token is an app container token») y
//!   `TokenAppContainerSid`.

use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::hash::{BuildHasher, Hasher};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::core::HRESULT;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, S_OK};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, FreeSid, GetTokenInformation, TokenAppContainerSid,
    TokenIsAppContainer, PSID, TOKEN_APPCONTAINER_INFORMATION, TOKEN_QUERY,
};

use super::sid::SidPropio;
use super::{abrir_mi_testigo, ancho, fallo_de, Local};
use crate::error::{Error, Resultado};

/// Lo que empieza el nombre de todos los AppContainer de Programator: así se reconocen como suyos
/// en `%LOCALAPPDATA%\Packages` y en el registro, y se pueden borrar.
pub const PREFIJO_DE_LOS_CONTENEDORES: &str = "Programator.Codigo";
/// El nombre que se enseña del perfil.
const NOMBRE_VISIBLE: &str = "Programator: código del modelo";
/// La descripción del perfil.
const DESCRIPCION: &str =
    "Contenedor en que Programator ejecuta el código del modelo, sin red y sin la carpeta personal";
/// El nombre de la capacidad propia de Programator: la llevan todos sus contenedores, y las
/// carpetas de las herramientas se conceden a ella, no a cada contenedor.
pub const NOMBRE_DE_LA_CAPACIDAD: &str = "programatorLecturaDeHerramientas";
/// El largo máximo del nombre de un AppContainer: «up to 64 characters» (`CreateAppContainerProfile`).
const LARGO_MAXIMO_DEL_NOMBRE: usize = 64;
/// El código de Windows que devuelve `CreateAppContainerProfile` si el perfil ya existe:
/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`, que es `0x80070000 | 183` (`winerror.h`).
const YA_EXISTE: HRESULT = (0x8007_0000_u32 | ERROR_ALREADY_EXISTS) as HRESULT;

/// Cuántos nombres lleva pedidos este proceso: entra en el azar de cada nombre, para que dos
/// pedidos en el mismo instante no salgan iguales.
static NOMBRES_PEDIDOS: AtomicU64 = AtomicU64::new(0);

/// Un nombre de AppContainer nuevo para este proceso: el prefijo, el pid de Programator y un azar
/// de 64 bits, en hexadecimal. El azar es de `RandomState`, que la biblioteca estándar siembra con
/// el generador del sistema; con él, el SID que sale del nombre no se puede adivinar.
pub fn nombre_nuevo() -> String {
    let mut azar = RandomState::new().build_hasher();
    azar.write_u64(NOMBRES_PEDIDOS.fetch_add(1, Ordering::Relaxed));
    componer_el_nombre(std::process::id(), azar.finish())
}

/// El nombre de un contenedor con el pid `proceso` y el azar `azar`.
pub fn componer_el_nombre(proceso: u32, azar: u64) -> String {
    format!("{PREFIJO_DE_LOS_CONTENEDORES}.{proceso}.{azar:016x}")
}

/// El nombre del contenedor de Programator y el pid de quien lo creó, leídos del nombre de su
/// carpeta de perfil, que Windows escribe en minúsculas (`programator.codigo.7580.c2042d49…`,
/// medido en una máquina Windows de pruebas, 17/12/2026). El nombre se devuelve como lo compone
/// [`componer_el_nombre`], con el prefijo en su forma, porque de él salen el SID y la capacidad de la
/// carpeta. `None` si no es de Programator o no lleva un pid.
pub fn nombre_y_proceso_del_perfil(carpeta: &str) -> Option<(String, u32)> {
    let prefijo = carpeta.get(..PREFIJO_DE_LOS_CONTENEDORES.len())?;
    if !prefijo.eq_ignore_ascii_case(PREFIJO_DE_LOS_CONTENEDORES) {
        return None;
    }
    let resto = carpeta[PREFIJO_DE_LOS_CONTENEDORES.len()..].strip_prefix('.')?;
    let (proceso, azar) = resto.split_once('.')?;
    let proceso = proceso.parse().ok()?;
    let nombre = format!("{PREFIJO_DE_LOS_CONTENEDORES}.{proceso}.{azar}");
    es_un_nombre_valido(&nombre).then_some((nombre, proceso))
}

/// Si `nombre` lo admite Windows como nombre de AppContainer: de 1 a 64 caracteres de
/// `[-_. A-Za-z0-9]`.
pub fn es_un_nombre_valido(nombre: &str) -> bool {
    !nombre.is_empty()
        && nombre.len() <= LARGO_MAXIMO_DEL_NOMBRE
        && nombre
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
}

/// Un SID que Windows reservó y que hay que liberar con `FreeSid`.
struct SidDeFreeSid(PSID);

impl Drop for SidDeFreeSid {
    fn drop(&mut self) {
        // SEGURIDAD: el puntero lo devolvió `CreateAppContainerProfile` o
        // `DeriveAppContainerSidFromAppContainerName`, que piden liberarlo con `FreeSid`, y solo
        // se libera aquí.
        unsafe { FreeSid(self.0) };
    }
}

/// El nombre, comprobado y en UTF-16 terminado en cero.
fn nombre_para_windows(nombre: &str) -> Resultado<Vec<u16>> {
    if !es_un_nombre_valido(nombre) {
        return Err(Error::Aislamiento(mensaje_nombre_no_valido(nombre)));
    }
    Ok(ancho(OsStr::new(nombre)))
}

/// El fallo de una función de AppContainer, que devuelve un `HRESULT`.
fn fallo_hresult(llamada: &str, codigo: HRESULT) -> Error {
    Error::Aislamiento(mensaje_fallo_hresult(llamada, codigo))
}

/// El SID del AppContainer `nombre`, exista o no su perfil: sale del nombre.
pub fn sid_del_contenedor(nombre: &str) -> Resultado<SidPropio> {
    let ancho = nombre_para_windows(nombre)?;
    let mut sid: PSID = ptr::null_mut();
    // SEGURIDAD: `ancho` termina en cero y vive durante la llamada; `sid` es una variable local
    // donde Windows deja un SID que se libera con `FreeSid` al soltar `SidDeFreeSid`.
    let codigo = unsafe { DeriveAppContainerSidFromAppContainerName(ancho.as_ptr(), &mut sid) };
    if codigo != S_OK {
        return Err(fallo_hresult(
            "DeriveAppContainerSidFromAppContainerName",
            codigo,
        ));
    }
    let sid = SidDeFreeSid(sid);
    // SEGURIDAD: `sid.0` es el SID que acaba de devolver Windows, vivo hasta el final.
    unsafe { SidPropio::copiar(sid.0) }
}

/// El SID de la capacidad propia de Programator ([`NOMBRE_DE_LA_CAPACIDAD`]). Siempre es el mismo:
/// sale del nombre.
pub fn sid_de_la_capacidad() -> Resultado<SidPropio> {
    sid_de_la_capacidad_llamada(NOMBRE_DE_LA_CAPACIDAD)
}

/// El SID de la capacidad de la carpeta del AppContainer `nombre`: la que tiene permiso de
/// modificar sobre su carpeta preparada, y que solo lleva ese contenedor. Sale del nombre del
/// contenedor, así que el ayudante la calcula igual que quien preparó la carpeta.
///
/// La carpeta se concede a esta capacidad y no al SID del contenedor (`S-1-15-2-…`) porque una
/// entrada de un SID de paquete en la DACL deja fuera a un proceso de integridad baja que no es de
/// un contenedor, aunque el usuario tenga permiso: el bash de Git del banco, que corre así, no
/// podría trabajar en ella (medido en una máquina Windows de pruebas el 17/12/2026; con una
/// entrada de capacidad, `S-1-15-3-…`, sí entra). Un contenedor llega igual a lo que se concede a
/// una de sus capacidades.
pub fn sid_de_la_capacidad_de_la_carpeta(nombre: &str) -> Resultado<SidPropio> {
    nombre_para_windows(nombre)?;
    sid_de_la_capacidad_llamada(nombre)
}

/// El SID de la capacidad que Windows deriva del nombre `nombre`.
fn sid_de_la_capacidad_llamada(nombre_de_la_capacidad: &str) -> Resultado<SidPropio> {
    let nombre = ancho(OsStr::new(nombre_de_la_capacidad));
    let mut grupos: *mut PSID = ptr::null_mut();
    let mut cuantos_grupos = 0u32;
    let mut capacidades: *mut PSID = ptr::null_mut();
    let mut cuantas_capacidades = 0u32;
    // SEGURIDAD: `nombre` termina en cero y vive durante la llamada; las cuatro salidas son
    // variables locales. Lo que deja Windows se libera abajo con `LocalFree`, cada SID y cada
    // lista, como pide la función.
    let derivado = unsafe {
        DeriveCapabilitySidsFromName(
            nombre.as_ptr(),
            &mut grupos,
            &mut cuantos_grupos,
            &mut capacidades,
            &mut cuantas_capacidades,
        )
    };
    if derivado == 0 {
        return Err(fallo_de("DeriveCapabilitySidsFromName"));
    }
    // Windows dejó en cada lista tantos SID como dice su cuenta, reservados con `LocalAlloc`:
    // `ListaDeSid` los libera al soltarse.
    let _grupos = ListaDeSid {
        lista: NonNull::new(grupos),
        cuantos: cuantos_grupos,
    };
    let lista = ListaDeSid {
        lista: NonNull::new(capacidades),
        cuantos: cuantas_capacidades,
    };
    let primera = lista
        .primera()
        .ok_or_else(|| Error::Aislamiento(mensaje_capacidad_sin_sid(nombre_de_la_capacidad)))?;
    // SEGURIDAD: `primera` es un SID de la lista, que sigue viva hasta que se suelte `lista`.
    unsafe { SidPropio::copiar(primera) }
}

/// Una lista de SID de `DeriveCapabilitySidsFromName`: al soltarse libera cada SID y la lista.
/// `lista`, si la hay, tiene `cuantos` SID reservados por Windows con `LocalAlloc`.
struct ListaDeSid {
    lista: Option<NonNull<PSID>>,
    cuantos: u32,
}

impl ListaDeSid {
    /// Los SID de la lista; ninguno si no hay lista.
    fn sids(&self) -> &[PSID] {
        self.lista.map_or(&[], |lista| {
            // SEGURIDAD: la lista tiene `cuantos` SID seguidos y vive lo que `self`.
            unsafe { std::slice::from_raw_parts(lista.as_ptr(), self.cuantos as usize) }
        })
    }

    /// El primer SID, si hay alguno.
    fn primera(&self) -> Option<PSID> {
        self.sids().first().copied()
    }
}

impl Drop for ListaDeSid {
    fn drop(&mut self) {
        // Cada SID se reservó con `LocalAlloc`, igual que la lista, y se libera una sola vez, aquí.
        for sid in self.sids() {
            drop(Local(*sid));
        }
        if let Some(lista) = self.lista {
            drop(Local(lista.as_ptr().cast()));
        }
    }
}

/// Si este proceso corre dentro del AppContainer `nombre`. Si corre en otro, es un error: el
/// ayudante no sabría qué tiene concedido.
pub fn estoy_en_el_contenedor(nombre: &str) -> Resultado<bool> {
    let testigo = abrir_mi_testigo(TOKEN_QUERY)?;
    let mut es_contenedor = 0u32;
    let mut largo = 0u32;
    // SEGURIDAD: `es_contenedor` es un `u32`, el `DWORD` que pide `TokenIsAppContainer`, y se
    // pasa su tamaño exacto.
    let leido = unsafe {
        GetTokenInformation(
            testigo.0,
            TokenIsAppContainer,
            ptr::from_mut(&mut es_contenedor).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut largo,
        )
    };
    if leido == 0 {
        return Err(fallo_de("GetTokenInformation (TokenIsAppContainer)"));
    }
    if es_contenedor == 0 {
        return Ok(false);
    }
    let esperado = sid_del_contenedor(nombre)?;
    let propio = sid_de_mi_contenedor(&testigo)?;
    if propio == esperado {
        return Ok(true);
    }
    Err(Error::Aislamiento(mensaje_en_otro_contenedor(nombre)))
}

/// El SID del AppContainer del testigo, que es de un contenedor.
fn sid_de_mi_contenedor(testigo: &super::Asa) -> Resultado<SidPropio> {
    let mut largo = 0u32;
    // SEGURIDAD: sin búfer, la llamada solo dice en `largo` cuánto ocupa; que falle es lo
    // esperado.
    unsafe {
        GetTokenInformation(
            testigo.0,
            TokenAppContainerSid,
            ptr::null_mut(),
            0,
            &mut largo,
        )
    };
    if largo == 0 {
        return Err(fallo_de("GetTokenInformation (TokenAppContainerSid)"));
    }
    let mut bufer = vec![0u64; (largo as usize).div_ceil(std::mem::size_of::<u64>())];
    // SEGURIDAD: `bufer` tiene al menos `largo` bytes y está alineado a ocho, como el puntero con
    // que empieza `TOKEN_APPCONTAINER_INFORMATION`.
    let leido = unsafe {
        GetTokenInformation(
            testigo.0,
            TokenAppContainerSid,
            bufer.as_mut_ptr().cast(),
            largo,
            &mut largo,
        )
    };
    if leido == 0 {
        return Err(fallo_de("GetTokenInformation (TokenAppContainerSid)"));
    }
    // SEGURIDAD: Windows llenó el búfer con un `TOKEN_APPCONTAINER_INFORMATION`, cuyo SID apunta
    // dentro del mismo búfer, vivo durante la copia.
    let sid =
        unsafe { (*bufer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
    if sid.is_null() {
        return Err(Error::Aislamiento(mensaje_contenedor_sin_sid()));
    }
    // SEGURIDAD: `sid` no es nulo y apunta dentro de `bufer`, que sigue vivo.
    unsafe { SidPropio::copiar(sid) }
}

/// El perfil de un AppContainer de Programator. Mientras vive, el contenedor existe; al soltarse,
/// se borra su perfil (la carpeta en `%LOCALAPPDATA%\Packages` y su entrada en el registro).
pub struct Contenedor {
    nombre: String,
    sid: SidPropio,
    borrado: bool,
}

impl Contenedor {
    /// Crea el perfil de un contenedor nuevo, con un nombre que no se repite. Si Windows no lo deja
    /// (un Windows sin AppContainer, o un perfil que ya existe), es un error: la orden va sin
    /// contenedor, o no se lanza si se exige el aislamiento completo (`banco::comprobacion::lanzador`).
    pub fn crear() -> Resultado<Self> {
        Self::crear_con_nombre(&nombre_nuevo())
    }

    /// Crea el perfil del contenedor `nombre`, que no puede existir ya: uno que ya existe pudo
    /// recibir antes permisos sobre carpetas que la orden nueva no debe ver.
    pub fn crear_con_nombre(nombre: &str) -> Resultado<Self> {
        let ancho_nombre = nombre_para_windows(nombre)?;
        let visible = ancho(OsStr::new(NOMBRE_VISIBLE));
        let descripcion = ancho(OsStr::new(DESCRIPCION));
        let mut sid: PSID = ptr::null_mut();
        // SEGURIDAD: los tres textos terminan en cero y viven durante la llamada; sin capacidades
        // en el perfil (puntero nulo y cero), que se dan al lanzar; `sid` es una variable local
        // donde Windows deja un SID que se libera con `FreeSid`.
        let codigo = unsafe {
            CreateAppContainerProfile(
                ancho_nombre.as_ptr(),
                visible.as_ptr(),
                descripcion.as_ptr(),
                ptr::null(),
                0,
                &mut sid,
            )
        };
        if codigo == YA_EXISTE {
            return Err(Error::Aislamiento(mensaje_contenedor_que_ya_existe(nombre)));
        }
        if codigo != S_OK {
            return Err(fallo_hresult("CreateAppContainerProfile", codigo));
        }
        let sid = SidDeFreeSid(sid);
        // SEGURIDAD: `sid.0` es el SID que acaba de devolver Windows, vivo hasta el final.
        let copia = unsafe { SidPropio::copiar(sid.0) };
        let sid = match copia {
            Ok(sid) => sid,
            Err(fallo) => {
                // El perfil recién creado no se queda sin dueño.
                let _ = borrar_el_perfil(nombre);
                return Err(fallo);
            }
        };
        Ok(Self {
            nombre: nombre.to_string(),
            sid,
            borrado: false,
        })
    }

    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    pub fn sid(&self) -> &SidPropio {
        &self.sid
    }

    /// Borra el perfil y dice si pudo.
    pub fn borrar(mut self) -> Resultado<()> {
        self.borrado = true;
        borrar_el_perfil(&self.nombre)
    }
}

impl Drop for Contenedor {
    fn drop(&mut self) {
        if !self.borrado {
            let _ = borrar_el_perfil(&self.nombre);
        }
    }
}

/// Borra el perfil del AppContainer `nombre`. Si no existe, no hace nada.
pub fn borrar_el_perfil(nombre: &str) -> Resultado<()> {
    let ancho = nombre_para_windows(nombre)?;
    // SEGURIDAD: `ancho` termina en cero y vive durante la llamada.
    let codigo = unsafe { DeleteAppContainerProfile(ancho.as_ptr()) };
    if codigo != S_OK {
        return Err(fallo_hresult("DeleteAppContainerProfile", codigo));
    }
    Ok(())
}

/// El nombre no lo admite Windows para un AppContainer.
fn mensaje_nombre_no_valido(nombre: &str) -> String {
    format!(
        "«{nombre}» no vale como nombre de AppContainer: de 1 a {LARGO_MAXIMO_DEL_NOMBRE} \
         letras sin acentos, cifras, espacios, puntos, guiones o guiones bajos"
    )
}

/// Una función de AppContainer falló con este código.
fn mensaje_fallo_hresult(llamada: &str, codigo: HRESULT) -> String {
    format!(
        "{llamada} falló con el código 0x{:08X}; sin AppContainer, Programator no ejecuta el \
         código del modelo",
        codigo as u32
    )
}

/// Ya hay un perfil con ese nombre.
fn mensaje_contenedor_que_ya_existe(nombre: &str) -> String {
    format!(
        "ya existe un AppContainer llamado «{nombre}»; Programator solo usa contenedores recién \
         creados"
    )
}

/// `DeriveCapabilitySidsFromName` no devolvió el SID de la capacidad.
fn mensaje_capacidad_sin_sid(nombre: &str) -> String {
    format!("Windows no dio el SID de la capacidad «{nombre}»")
}

/// El testigo es de un contenedor pero no dice cuál.
fn mensaje_contenedor_sin_sid() -> String {
    "este proceso es de un AppContainer, pero Windows no dice de cuál".to_string()
}

/// El ayudante corre en un contenedor que no es el suyo.
fn mensaje_en_otro_contenedor(nombre: &str) -> String {
    format!("este proceso corre en un AppContainer que no es «{nombre}»")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_nombres_nuevos_son_validos_distintos_y_de_programator() {
        let (uno, otro) = (nombre_nuevo(), nombre_nuevo());
        assert_ne!(uno, otro);
        for nombre in [&uno, &otro] {
            assert!(es_un_nombre_valido(nombre), "{nombre}");
            assert!(nombre.starts_with(PREFIJO_DE_LOS_CONTENEDORES), "{nombre}");
        }
        assert_eq!(
            componer_el_nombre(u32::MAX, u64::MAX),
            "Programator.Codigo.4294967295.ffffffffffffffff"
        );
        assert!(es_un_nombre_valido(&componer_el_nombre(u32::MAX, u64::MAX)));
    }

    /// De la carpeta del perfil, en minúsculas, salen el nombre tal como se compuso y el pid; de
    /// otra carpeta, nada.
    #[test]
    fn el_nombre_y_el_pid_salen_de_la_carpeta_del_perfil() {
        let nombre = componer_el_nombre(7580, 0xc204_2d49_d53b_145f);
        assert_eq!(
            nombre_y_proceso_del_perfil(&nombre.to_lowercase()),
            Some((nombre.clone(), 7580))
        );
        assert_eq!(
            nombre_y_proceso_del_perfil(&nombre),
            Some((nombre.clone(), 7580))
        );
        for otra in [
            "microsoft.windowsterminal_8wekyb3d8bbwe",
            "programator.codigo",
            "programator.codigo.",
            "programator.codigo.x.a",
            "programator.codigo.12",
            "programator.codigox.12.a",
            "programator.codigo.12.a/b",
            "progr",
        ] {
            assert_eq!(nombre_y_proceso_del_perfil(otra), None, "{otra}");
        }
    }

    #[test]
    fn un_nombre_largo_vacio_o_con_otros_caracteres_no_vale() {
        assert!(es_un_nombre_valido("a-b_c. 9"));
        assert!(es_un_nombre_valido(&"a".repeat(64)));
        assert!(!es_un_nombre_valido(&"a".repeat(65)));
        assert!(!es_un_nombre_valido(""));
        for malo in ["a/b", "a\\b", "año", "a:b", "a\0b"] {
            assert!(!es_un_nombre_valido(malo), "{malo}");
        }
    }

    #[test]
    fn el_codigo_de_perfil_que_ya_existe_es_el_de_winerror() {
        assert_eq!(YA_EXISTE as u32, 0x8007_00B7);
    }

    /// El SID sale del nombre: el mismo nombre da el mismo SID, de AppContainer (`S-1-15-2-`), y
    /// otro nombre, otro. No crea nada.
    #[test]
    fn el_sid_de_un_contenedor_sale_de_su_nombre() {
        let uno = sid_del_contenedor("Programator.Codigo.prueba.1").unwrap();
        assert_eq!(
            uno,
            sid_del_contenedor("Programator.Codigo.prueba.1").unwrap()
        );
        assert_ne!(
            uno,
            sid_del_contenedor("Programator.Codigo.prueba.2").unwrap()
        );
        assert!(uno.texto().unwrap().starts_with("S-1-15-2-"), "{uno:?}");
        assert!(sid_del_contenedor("no/vale").is_err());
    }

    /// La capacidad propia es un SID de capacidad (`S-1-15-3-`), siempre el mismo.
    #[test]
    fn la_capacidad_de_programator_es_siempre_el_mismo_sid_de_capacidad() {
        let capacidad = sid_de_la_capacidad().unwrap();
        assert_eq!(capacidad, sid_de_la_capacidad().unwrap());
        // El que cita el Manual para retirarla a mano: Windows lo calcula del nombre, así que es
        // el mismo en todos los equipos (medido en una máquina Windows de pruebas, 17/12/2026).
        assert_eq!(
            capacidad.texto().unwrap(),
            "S-1-15-3-1024-1790614644-2743389171-595754893-1370706894-3869229078-2588083529-\
             745275158-3347852279"
        );
    }

    /// La capacidad de la carpeta de un contenedor es un SID de capacidad (`S-1-15-3-`), no de
    /// paquete; sale de su nombre, es otra para otro contenedor y no es la de las herramientas.
    #[test]
    fn la_capacidad_de_la_carpeta_sale_del_nombre_del_contenedor() {
        let una = sid_de_la_capacidad_de_la_carpeta("Programator.Codigo.prueba.1").unwrap();
        assert_eq!(
            una,
            sid_de_la_capacidad_de_la_carpeta("Programator.Codigo.prueba.1").unwrap()
        );
        assert_ne!(
            una,
            sid_de_la_capacidad_de_la_carpeta("Programator.Codigo.prueba.2").unwrap()
        );
        assert_ne!(una, sid_de_la_capacidad().unwrap());
        assert_ne!(
            una,
            sid_del_contenedor("Programator.Codigo.prueba.1").unwrap()
        );
        assert!(una.texto().unwrap().starts_with("S-1-15-3-"), "{una:?}");
        assert!(sid_de_la_capacidad_de_la_carpeta("no/vale").is_err());
    }

    /// Estas pruebas no corren en un contenedor.
    #[test]
    fn fuera_de_un_contenedor_no_se_esta_en_ninguno() {
        assert!(!estoy_en_el_contenedor("Programator.Codigo.prueba.1").unwrap());
    }
}
