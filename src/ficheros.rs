//! Leer, escribir, copiar y borrar ficheros, con el error que dice qué ruta falló. Lo usan el banco,
//! el registro y la revisión de modelos.
//!
//! Capa fina sobre `std::fs`: aquí no se decide nada.

use std::path::{Path, PathBuf};

use crate::error::{Error, Resultado};

/// Cuánto se lee de una vez al calcular una huella: 1 MiB, para no cargar un modelo en memoria.
pub(crate) const TAMANO_DEL_TROZO: usize = crate::unidades::BYTES_POR_MIB_USIZE;

/// Las entradas de una carpeta, sin orden garantizado.
pub fn entradas(carpeta: &Path) -> Resultado<Vec<PathBuf>> {
    let error = |causa| Error::Lectura {
        ruta: carpeta.to_path_buf(),
        causa,
    };
    let mut rutas = Vec::new();
    for entrada in std::fs::read_dir(carpeta).map_err(error)? {
        rutas.push(entrada.map_err(error)?.path());
    }
    Ok(rutas)
}

/// El nombre de un fichero sin su carpeta, para decírselo a una persona.
pub fn nombre_de(ruta: &Path) -> String {
    ruta.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Copia el contenido de `origen` dentro de `destino`, conservando las subcarpetas.
pub fn copiar_arbol(origen: &Path, destino: &Path) -> Resultado<()> {
    crear_carpeta(destino)?;
    for ruta in entradas(origen)? {
        let Some(nombre) = ruta.file_name() else {
            continue;
        };
        let objetivo = destino.join(nombre);
        if ruta.is_dir() {
            copiar_arbol(&ruta, &objetivo)?;
        } else {
            std::fs::copy(&ruta, &objetivo).map_err(|causa| Error::Escritura {
                ruta: objetivo.clone(),
                causa,
            })?;
        }
    }
    Ok(())
}

/// Vuelve a dejar en `destino` lo que hay en `origen`, encima de lo que haya, sin seguir los
/// enlaces que pusiera alguien en `destino`: cada ruta que en `origen` es un fichero y en `destino`
/// es otra cosa (un enlace, una unión o una carpeta) se quita antes de copiar, y cada carpeta que
/// en `destino` no es una carpeta de verdad se quita y se crea. Lo que solo está en `destino` se
/// queda. Así se reponen las pruebas del banco entre una comprobación y la siguiente, aunque el
/// código de la entrega las cambiara por un enlace hacia fuera.
///
/// Cada fichero repuesto lleva la fecha de modificación del de `origen`, no la de ahora: si no,
/// cargo y las demás herramientas que miran las fechas lo daban por cambiado y volvían a compilar
/// en cada comprobación, y en Windows el enlazador fallaba a veces con LNK1104 al reescribir el
/// ejecutable de pruebas que la comprobación anterior acababa de soltar (medido el 19/12/2026 en
/// una máquina Windows 11 de pruebas: 3 de 36 comprobaciones de la referencia de E03).
pub fn reponer_arbol(origen: &Path, destino: &Path) -> Resultado<()> {
    asegurar_carpeta_propia(destino)?;
    for ruta in entradas(origen)? {
        let Some(nombre) = ruta.file_name() else {
            continue;
        };
        let objetivo = destino.join(nombre);
        if ruta.is_dir() {
            reponer_arbol(&ruta, &objetivo)?;
        } else {
            quitar_sin_seguir(&objetivo)?;
            copiar_a_uno_nuevo(&ruta, &objetivo)?;
        }
    }
    Ok(())
}

/// Copia `origen` en `destino` creándolo nuevo, sin seguir un enlace: con `create_new`, si alguien
/// puso algo en `destino` después de quitarlo (un enlace, una unión), la copia falla en lugar de
/// escribir al otro lado; en Linux se abre además con `O_NOFOLLOW` y en Windows con
/// `FILE_FLAG_OPEN_REPARSE_POINT`. El contenido, los permisos y la fecha de modificación se
/// escriben por el fichero abierto, nunca por la ruta.
fn copiar_a_uno_nuevo(origen: &Path, destino: &Path) -> Resultado<()> {
    let error = |causa| Error::Escritura {
        ruta: destino.to_path_buf(),
        causa,
    };
    let mut leido = std::fs::File::open(origen).map_err(|causa| Error::Lectura {
        ruta: origen.to_path_buf(),
        causa,
    })?;
    let datos = leido.metadata().map_err(|causa| Error::Lectura {
        ruta: origen.to_path_buf(),
        causa,
    })?;
    let permisos = datos.permissions();
    let fecha = datos.modified().map_err(|causa| Error::Lectura {
        ruta: origen.to_path_buf(),
        causa,
    })?;
    let mut opciones = std::fs::OpenOptions::new();
    opciones.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opciones
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut nuevo = opciones.open(destino).map_err(error)?;
    std::io::copy(&mut leido, &mut nuevo).map_err(error)?;
    nuevo.set_modified(fecha).map_err(error)?;
    nuevo.set_permissions(permisos).map_err(error)
}

/// Deja en `ruta` una carpeta de verdad: si hay otra cosa, la quita antes.
fn asegurar_carpeta_propia(ruta: &Path) -> Resultado<()> {
    match std::fs::symlink_metadata(ruta) {
        Ok(datos) if datos.is_dir() => return Ok(()),
        Ok(_) => quitar_sin_seguir(ruta)?,
        Err(_) => {}
    }
    crear_carpeta(ruta)
}

/// La huella SHA-256 de un fichero, en hexadecimal. Lo lee por trozos: un modelo pesa gigas.
pub fn huella_sha256(ruta: &Path) -> Resultado<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let error = |causa| Error::Lectura {
        ruta: ruta.to_path_buf(),
        causa,
    };
    let mut fichero = std::fs::File::open(ruta).map_err(error)?;
    let mut calculador = Sha256::new();
    let mut trozo = vec![0u8; TAMANO_DEL_TROZO];
    loop {
        let leidos = fichero.read(&mut trozo).map_err(error)?;
        if leidos == 0 {
            break;
        }
        calculador.update(&trozo[..leidos]);
    }
    Ok(format!("{:x}", calculador.finalize()))
}

/// La huella SHA-256 de unos bytes ya leídos, en hexadecimal: la misma que daría
/// [`huella_sha256`] con un fichero que los contuviera.
pub fn huella_sha256_de_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// La huella de unas líneas: SHA-256 de las líneas unidas con un salto de línea, sin salto al
/// final, en hexadecimal y minúsculas.
pub fn huella_de_las_lineas(lineas: &[&str]) -> String {
    huella_sha256_de_bytes(lineas.join("\n").as_bytes())
}

/// La huella SHA-256 de un texto, en hexadecimal.
#[cfg(test)]
pub fn huella_sha256_del_texto(texto: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(texto.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Si alguna palabra de `texto`, en minúsculas, tiene una de las `huellas`. Sirve para vigilar
/// que un texto que se publica no nombre algo que tampoco puede nombrar la prueba que lo vigila.
#[cfg(test)]
pub fn nombra_alguna_huella(texto: &str, huellas: &[&str]) -> bool {
    texto
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|palabra| !palabra.is_empty())
        .any(|palabra| huellas.contains(&huella_sha256_del_texto(palabra).as_str()))
}

/// Borra un fichero; si no existe, no hace nada.
pub fn borrar_fichero_si_existe(ruta: &Path) -> Resultado<()> {
    match std::fs::remove_file(ruta) {
        Err(causa) if causa.kind() != std::io::ErrorKind::NotFound => Err(Error::Escritura {
            ruta: ruta.to_path_buf(),
            causa,
        }),
        _ => Ok(()),
    }
}

/// Borra una carpeta con todo lo que tenga; si no existe, no hace nada. En Unix se borra nivel a
/// nivel ([`borrado_hondo`]), con pocos descriptores abiertos a la vez, devolviendo los permisos
/// sin seguir enlaces: la biblioteca estándar no puede con una carpeta de dentro sin permisos (el
/// código aislado es dueño de lo que crea y puede dejarlo con `chmod 000`) ni con un árbol más
/// hondo que los descriptores que se pueden abrir, y en ese intento gasta todos los del proceso,
/// con lo que fallan a la vez otras partes de Programator. Así no se queda nada en el proyecto del
/// usuario. En Windows, si el borrado falla porque se niega el acceso, por ejemplo a una carpeta
/// a la que el código quitó la herencia de permisos con `icacls /inheritance:r`, Programator, que
/// es su dueño, se devuelve el control de todo, sin seguir uniones, y la borra
/// ([`borrado_windows`]).
pub fn borrar_si_existe(carpeta: &Path) -> Resultado<()> {
    if std::fs::symlink_metadata(carpeta).is_err() {
        return Ok(());
    }
    #[cfg(unix)]
    let borrado = borrado_hondo::borrar_arbol(carpeta);
    #[cfg(windows)]
    let borrado = match std::fs::remove_dir_all(carpeta) {
        Err(causa) if causa.kind() == std::io::ErrorKind::PermissionDenied => {
            borrado_windows::borrar_recuperando_el_control(carpeta)
        }
        otro => otro,
    };
    #[cfg(not(any(unix, windows)))]
    let borrado = std::fs::remove_dir_all(carpeta);
    match borrado {
        Ok(()) => Ok(()),
        Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(causa) => Err(Error::Escritura {
            ruta: carpeta.to_path_buf(),
            causa,
        }),
    }
}

#[cfg(unix)]
mod borrado_hondo;
#[cfg(windows)]
mod borrado_windows;
mod espacio;
mod identidad;
mod mayusculas;
mod sello;
mod sin_pisar;
mod vigilancia;

pub use espacio::ocupado_por;
pub use identidad::{
    ficha, se_pierde_al_borrar, se_rompe_al_borrar, son_dos_ficheros, Ficha, Fichas, Identidad,
};
#[cfg(test)]
pub use mayusculas::de_prueba;
pub use mayusculas::{el_que_se_abre_con, sin_distinguir_mayusculas, solo_cambian_en_mayusculas};
pub use sello::Sello;
pub use sin_pisar::{mover_sin_pisar, Enlazar};
pub use vigilancia::{comprobar_que_se_deja_quitar, lo_tiene_ocupado_otro, mandar_al_disco};

/// Escribe `contenido` en `ruta` como un fichero nuevo, quitando antes lo que hubiera ahí, sea un
/// fichero, un enlace (también un enlace de carpeta o una unión de Windows) o una carpeta: no sigue
/// un enlace, así que no escribe donde apunte ni borra lo de dentro. Es para
/// un fichero en una carpeta que otro puede cambiar, como el de nombres del banco en la de cachés,
/// que escribe el código del modelo.
///
/// Errores: [`Error::Escritura`] con la ruta.
pub fn reponer(ruta: &Path, contenido: &str) -> Resultado<()> {
    use std::io::Write;
    quitar_sin_seguir(ruta)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ruta)
        .and_then(|mut fichero| fichero.write_all(contenido.as_bytes()))
        .map_err(|causa| Error::Escritura {
            ruta: ruta.to_path_buf(),
            causa,
        })
}

/// Deja en `ruta` una carpeta nueva y vacía, quitando antes lo que hubiera ahí como [`reponer`]:
/// sin seguir un enlace ni una unión, aunque no apunte a nada. Es para una carpeta en otra que
/// puede cambiar el código del modelo, como la de una entrega o sus cachés en la del banco.
///
/// Errores: [`Error::Escritura`] con la ruta.
pub fn carpeta_nueva(ruta: &Path) -> Resultado<()> {
    quitar_sin_seguir(ruta)?;
    crear_carpeta(ruta)
}

/// Quita lo que haya en `ruta`, sea un fichero, un enlace o una carpeta, sin seguir un enlace. Si
/// no hay nada, no hace nada.
fn quitar_sin_seguir(ruta: &Path) -> Resultado<()> {
    let error = |causa| Error::Escritura {
        ruta: ruta.to_path_buf(),
        causa,
    };
    match std::fs::symlink_metadata(ruta) {
        Ok(datos) if datos.is_dir() => std::fs::remove_dir_all(ruta).map_err(error)?,
        // En Windows, una unión (`mklink /J`) o un enlace de carpeta no se quitan como un fichero:
        // `remove_file` da «Acceso denegado» (medido en una máquina Windows de pruebas,
        // 18/12/2026). Se quitan como una carpeta vacía, que quita el enlace y no lo de dentro.
        Ok(datos) if datos.is_symlink() => std::fs::remove_file(ruta)
            .or_else(|_| std::fs::remove_dir(ruta))
            .map_err(error)?,
        Ok(_) => std::fs::remove_file(ruta).map_err(error)?,
        Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => {}
        Err(causa) => return Err(error(causa)),
    }
    Ok(())
}

/// Crea `carpeta` con las que le falten por encima; si ya existe, no hace nada.
///
/// Errores: [`Error::Escritura`] con la ruta de `carpeta`.
///
/// Si la ruta pasa por `.gestor`, la carpeta de Programator en el proyecto, ningún tramo desde
/// `.gestor` hasta `carpeta` puede ser un enlace, una unión o un fichero: es un error, y no se crea
/// nada al otro lado ([`crear_carpetas_sin_enlaces`]). Así, con `.gestor/programator` enlazada a
/// otra carpeta, lo que Programator escribe de una vez (`entregas.toml`, las fichas de los
/// encargos, el canal) no sustituye nada fuera del proyecto. Lo de antes de `.gestor` no se mira:
/// el proyecto puede estar donde el usuario quiera.
///
/// Errores: [`Error::Escritura`] con la ruta.
pub fn crear_carpeta(carpeta: &Path) -> Resultado<()> {
    crear_carpeta_o_su_fallo(carpeta).map_err(|causa| Error::Escritura {
        ruta: carpeta.to_path_buf(),
        causa,
    })
}

/// Lo de [`crear_carpeta`], con el error de entrada y salida tal cual, para quien decide según su
/// clase (como la herramienta de proponer, que lo cuenta al modelo).
pub fn crear_carpeta_o_su_fallo(carpeta: &Path) -> std::io::Result<()> {
    match desde_la_carpeta_del_gestor(carpeta) {
        // Lo de encima del `.gestor` es la carpeta de trabajo, que elige quien la usa; de ahí abajo,
        // sin enlaces.
        Some(raiz) => {
            if !raiz.as_os_str().is_empty() {
                std::fs::create_dir_all(&raiz)?;
            }
            crear_carpetas_sin_enlaces(&raiz, carpeta)
        }
        None => std::fs::create_dir_all(carpeta),
    }
}

/// La carpeta que contiene el primer `.gestor` de `carpeta`, si pasa por uno.
fn desde_la_carpeta_del_gestor(carpeta: &Path) -> Option<PathBuf> {
    let mut raiz = PathBuf::new();
    for parte in carpeta.components() {
        if parte.as_os_str() == crate::protocolo::carpetas::CARPETA_DEL_GESTOR {
            return Some(raiz);
        }
        raiz.push(parte);
    }
    None
}

/// Escribe `contenido` en `ruta`, entero, en lugar de lo que hubiera. No crea la carpeta.
///
/// Errores: [`Error::Escritura`] con la ruta.
pub fn escribir(ruta: &Path, contenido: &str) -> Resultado<()> {
    std::fs::write(ruta, contenido).map_err(|causa| Error::Escritura {
        ruta: ruta.to_path_buf(),
        causa,
    })
}

/// Los permisos de un fichero que solo debe leer su dueño, en Unix: lectura y escritura para él y
/// nada para el grupo ni los demás.
#[cfg(unix)]
const PERMISOS_SOLO_DEL_DUENO: u32 = 0o600;

/// Como [`escribir`], pero el fichero queda solo para su dueño aunque ya existiera con otros
/// permisos: es para secretos, como la clave del motor. En Unix, con permisos 0600; en Windows,
/// con una lista de control de acceso propia, sin heredar la de su carpeta, que solo le deja
/// entrar a él ([`crate::aislamiento_windows::dejar_solo_para_mi`]). En los dos, el fichero se
/// vacía y se protege antes de escribir el secreto.
pub fn escribir_solo_para_el_dueno(ruta: &Path, contenido: &str) -> Resultado<()> {
    let error = |causa| Error::Escritura {
        ruta: ruta.to_path_buf(),
        causa,
    };
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut fichero = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(PERMISOS_SOLO_DEL_DUENO)
            .open(ruta)
            .map_err(error)?;
        // `mode` solo vale al crearlo: si ya existía, sus permisos se ponen aquí.
        fichero
            .set_permissions(std::fs::Permissions::from_mode(PERMISOS_SOLO_DEL_DUENO))
            .map_err(error)?;
        fichero.write_all(contenido.as_bytes()).map_err(error)
    }
    #[cfg(windows)]
    {
        std::fs::write(ruta, "").map_err(error)?;
        crate::aislamiento_windows::dejar_solo_para_mi(ruta)?;
        std::fs::write(ruta, contenido).map_err(error)
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::fs::write(ruta, contenido).map_err(error)
    }
}

/// Lo que se añade al nombre de un fichero para escribirlo antes de renombrarlo con
/// [`escribir_de_una_vez`]: si el programa se corta a mitad, queda a medias el temporal y no el
/// fichero.
pub const SUFIJO_DEL_TEMPORAL: &str = ".escribiendo";

/// Escribe el fichero entero de una vez: primero en un temporal al lado y luego, con un cambio de
/// nombre, con el suyo. Crea la carpeta si falta. Si el cambio de nombre falla, el temporal se
/// borra y se devuelve ese fallo, que es el que importa.
///
/// Ni el temporal ni el fichero siguen un enlace: el temporal se crea nuevo (si quedaba uno, o un
/// enlace con su nombre, se quita antes), y el cambio de nombre sustituye la entrada del
/// directorio, sea un fichero o un enlace, sin escribir a través de ella.
pub fn escribir_de_una_vez(ruta: &Path, contenido: &str) -> Resultado<()> {
    if let Some(carpeta) = ruta.parent() {
        crear_carpeta(carpeta)?;
    }
    let temporal = escribir_el_temporal(ruta, contenido)?;
    renombrar(&temporal, ruta).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporal);
    })
}

/// Como [`escribir_de_una_vez`], y además pide al sistema que lo guarde en el disco antes de
/// seguir: primero el contenido y, tras el cambio de nombre, en Unix, la carpeta
/// (<https://man7.org/linux/man-pages/man2/fsync.2.html>, «Calling fsync() does not necessarily
/// ensure that the entry in the directory containing the file has also reached disk»). Es para una
/// marca que tiene que estar antes que lo que se hace después, también si se va la luz.
///
/// Errores: los de [`escribir_de_una_vez`]. No poder asegurarlo no es uno: hay sistemas de ficheros
/// que no lo admiten, y sin ello el fichero solo queda expuesto a un corte de luz, no a que muera el
/// proceso.
pub fn escribir_de_una_vez_en_el_disco(ruta: &Path, contenido: &str) -> Resultado<()> {
    if let Some(carpeta) = ruta.parent() {
        crear_carpeta(carpeta)?;
    }
    let temporal = escribir_el_temporal(ruta, contenido)?;
    // Con permiso de escritura: en Windows, `FlushFileBuffers` lo pide.
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .open(&temporal)
        .and_then(|fichero| fichero.sync_all());
    renombrar(&temporal, ruta).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporal);
    })?;
    #[cfg(unix)]
    if let Some(carpeta) = ruta.parent() {
        let _ = std::fs::File::open(carpeta).and_then(|carpeta| carpeta.sync_all());
    }
    Ok(())
}

/// Escribe `contenido` en el temporal de `ruta`, creado nuevo, y devuelve su ruta. Lo que hubiera
/// con ese nombre (un temporal de una escritura cortada, o un enlace) se borra antes: `create_new`
/// no sigue enlaces, así que nada se escribe fuera de la carpeta de `ruta`.
fn escribir_el_temporal(ruta: &Path, contenido: &str) -> Resultado<PathBuf> {
    use std::io::Write;
    let temporal = ruta_del_temporal(ruta);
    borrar_fichero_si_existe(&temporal)?;
    let error = |causa| Error::Escritura {
        ruta: temporal.clone(),
        causa,
    };
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporal)
        .and_then(|mut fichero| fichero.write_all(contenido.as_bytes()))
        .map_err(error)?;
    Ok(temporal)
}

/// Cuántas veces se intenta [`actualizar_de_una_vez`] antes de rendirse: cinco vueltas de leer,
/// cambiar y escribir. Dos agentes que escriben a la vez el mismo fichero chocan una vez; cinco
/// seguidas es que algo lo está reescribiendo sin parar.
pub const INTENTOS_DE_ACTUALIZAR: u32 = 5;

/// Lo que se espera entre dos intentos de [`actualizar_de_una_vez`]: lo bastante para que el otro
/// termine de escribir y lo bastante poco para que nadie lo note.
pub const PAUSA_ENTRE_INTENTOS: std::time::Duration = std::time::Duration::from_millis(20);

/// Lee, cambia y escribe de una vez un fichero que también escriben otros, como `estado.md`, sin
/// perder lo que otro escribió entre la lectura y la escritura.
///
/// `cambiar` recibe lo que hay (`None` si no existe) y devuelve lo que tiene que quedar, o `None`
/// si no hay nada que cambiar. Lo nuevo se escribe en un temporal y, justo antes de ponerlo en su
/// sitio con un cambio de nombre, se vuelve a leer el fichero: si ya no es lo que se leyó, el
/// temporal se tira y se empieza otra vez desde lo nuevo, así que el cambio del otro se conserva y
/// `cambiar` se aplica encima. Un lector nunca ve el fichero a medias ni vacío. Queda una ventana
/// entre esa última lectura y el cambio de nombre, de microsegundos; cerrarla del todo pediría un
/// bloqueo que los demás agentes del canal no respetan.
///
/// Devuelve si escribió. Errores: los de leer y escribir, con la ruta; y, si el fichero cambió en
/// cada uno de los [`INTENTOS_DE_ACTUALIZAR`] o el cambio de nombre falló en todos, el último
/// fallo, con la ruta.
pub fn actualizar_de_una_vez(
    ruta: &Path,
    mut cambiar: impl FnMut(Option<&str>) -> Resultado<Option<String>>,
) -> Resultado<bool> {
    let mut ultimo_fallo = None;
    for intento in 0..INTENTOS_DE_ACTUALIZAR {
        if intento > 0 {
            std::thread::sleep(PAUSA_ENTRE_INTENTOS);
        }
        let leido = leer_si_hay(ruta)?;
        let Some(nuevo) = cambiar(leido.as_deref())? else {
            return Ok(false);
        };
        if let Some(carpeta) = ruta.parent() {
            crear_carpeta(carpeta)?;
        }
        let temporal = escribir_el_temporal(ruta, &nuevo)?;
        if leer_si_hay(ruta)? != leido {
            let _ = std::fs::remove_file(&temporal);
            ultimo_fallo = Some(cambio_a_la_vez(ruta));
            continue;
        }
        match renombrar(&temporal, ruta) {
            Ok(()) => return Ok(true),
            Err(fallo) => {
                let _ = std::fs::remove_file(&temporal);
                ultimo_fallo = Some(fallo);
            }
        }
    }
    Err(ultimo_fallo.unwrap_or_else(|| cambio_a_la_vez(ruta)))
}

/// El fallo de un fichero que otro cambió en todos los intentos de [`actualizar_de_una_vez`].
fn cambio_a_la_vez(ruta: &Path) -> Error {
    Error::Escritura {
        ruta: ruta.to_path_buf(),
        causa: std::io::Error::other(format!(
            "otro programa lo cambió mientras se escribía, {INTENTOS_DE_ACTUALIZAR} veces \
             seguidas; no se ha tocado"
        )),
    }
}

/// El contenido de `ruta`, o `None` si no existe. Otro fallo de lectura es un error.
fn leer_si_hay(ruta: &Path) -> Resultado<Option<String>> {
    match std::fs::read_to_string(ruta) {
        Ok(texto) => Ok(Some(texto)),
        Err(causa) if causa.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(causa) => Err(Error::Lectura {
            ruta: ruta.to_path_buf(),
            causa,
        }),
    }
}

/// El temporal con que [`escribir_de_una_vez`] escribe `ruta`.
pub fn ruta_del_temporal(ruta: &Path) -> PathBuf {
    let mut nombre = ruta.as_os_str().to_owned();
    nombre.push(SUFIJO_DEL_TEMPORAL);
    PathBuf::from(nombre)
}

/// Cambia de nombre un fichero o una carpeta; el error nombra el destino.
pub fn renombrar(origen: &Path, destino: &Path) -> Resultado<()> {
    std::fs::rename(origen, destino).map_err(|causa| Error::Escritura {
        ruta: destino.to_path_buf(),
        causa,
    })
}

/// El contenido entero de `ruta`, como texto UTF-8.
///
/// Errores: [`Error::Lectura`] con la ruta, también si no existe o no es UTF-8.
pub fn leer(ruta: &Path) -> Resultado<String> {
    std::fs::read_to_string(ruta).map_err(|causa| Error::Lectura {
        ruta: ruta.to_path_buf(),
        causa,
    })
}

/// Lo que sale de leer un fichero que pudo cambiar alguien que no es Programator, como el código del
/// modelo en la copia de `preparar:` ([`leer_sin_seguir_enlaces`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LecturaAcotada {
    /// El fichero, entero.
    Texto(String),
    /// En la ruta hay un enlace, una carpeta, una FIFO o un dispositivo: no se lee.
    NoEsUnFicheroNormal,
    /// El fichero pasa de `tope` bytes: no se lee entero.
    PasaDelTope { tope: u64 },
}

/// Lee `ruta` como texto UTF-8 sin seguir un enlace, solo si es un fichero normal y hasta `tope`
/// bytes. Es para los ficheros que pudo cambiar el código del modelo o el propio modelo: con
/// [`leer`], un enlace puesto en su lugar haría leer, fuera del aislamiento, un fichero que el
/// código no podía leer; una FIFO colgaría la lectura y `/dev/zero` agotaría la memoria.
///
/// En Linux se abre con `O_NOFOLLOW`, que hace fallar la apertura si la ruta es un enlace
/// simbólico, y con `O_NONBLOCK`, con el que abrir una FIFO para leer no espera a quien escriba
/// (open(2), <https://man7.org/linux/man-pages/man2/open.2.html>); en Windows, con
/// `FILE_FLAG_OPEN_REPARSE_POINT`, que abre el punto de reanálisis y no aquello a lo que apunta
/// (<https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew>). Lo que
/// se abrió se mira sobre el propio descriptor, así que no se puede cambiar entre mirar y leer.
///
/// Errores: [`Error::Lectura`] con la ruta, si no existe, no se puede abrir o no es UTF-8.
pub fn leer_sin_seguir_enlaces(ruta: &Path, tope: u64) -> Resultado<LecturaAcotada> {
    use std::io::Read;
    let error = |causa| Error::Lectura {
        ruta: ruta.to_path_buf(),
        causa,
    };
    let fichero = match abrir_sin_seguir_enlaces(ruta) {
        Ok(fichero) => fichero,
        Err(causa) => {
            // Con `O_NOFOLLOW`, un enlace no se abre (ELOOP); en Windows, una unión no se abre como
            // fichero. Si hay algo en la ruta y no es un fichero normal, eso es lo que se cuenta.
            return match std::fs::symlink_metadata(ruta) {
                Ok(datos) if !datos.is_file() => Ok(LecturaAcotada::NoEsUnFicheroNormal),
                _ => Err(error(causa)),
            };
        }
    };
    if !fichero.metadata().map_err(error)?.is_file() {
        return Ok(LecturaAcotada::NoEsUnFicheroNormal);
    }
    let mut bytes = Vec::new();
    fichero
        .take(tope.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() as u64 > tope {
        return Ok(LecturaAcotada::PasaDelTope { tope });
    }
    String::from_utf8(bytes)
        .map(LecturaAcotada::Texto)
        .map_err(|fallo| error(std::io::Error::new(std::io::ErrorKind::InvalidData, fallo)))
}

/// Abre `ruta` para leer, sin seguir un enlace, sin esperar a quien escriba en una FIFO y solo si es
/// un fichero normal, mirado sobre lo abierto ([`leer_sin_seguir_enlaces`]). Para las herramientas
/// del modelo que leen por trozos: una FIFO que dejara en el proyecto una orden aislada colgaría el
/// ciclo.
pub fn abrir_fichero_normal(ruta: &Path) -> std::io::Result<std::fs::File> {
    let fichero = abrir_sin_seguir_enlaces(ruta)?;
    if fichero.metadata()?.is_file() {
        Ok(fichero)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            mensaje_no_es_un_fichero_normal(),
        ))
    }
}

/// Deja `carpeta`, dentro de `raiz`, con todos sus tramos desde `raiz` como carpetas de verdad: un
/// tramo que es un enlace (o una unión de Windows) o un fichero es un error; uno que falta se crea
/// con [`std::fs::create_dir`], que no sigue un enlace puesto en su lugar. `raiz` no se mira: es
/// la carpeta de trabajo, que el usuario puede tener donde quiera.
fn crear_carpetas_sin_enlaces(raiz: &Path, carpeta: &Path) -> std::io::Result<()> {
    let relativa = carpeta.strip_prefix(raiz).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            mensaje_fuera_de_la_raiz(raiz, carpeta),
        )
    })?;
    let mut tramo = raiz.to_path_buf();
    if tramo.as_os_str().is_empty() {
        tramo.push(".");
    }
    for parte in relativa.components() {
        tramo.push(parte);
        match std::fs::symlink_metadata(&tramo) {
            Ok(datos) if datos.file_type().is_symlink() || !datos.is_dir() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    mensaje_tramo_que_no_es_carpeta(&tramo),
                ));
            }
            Ok(_) => {}
            Err(fallo) if fallo.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&tramo)?;
            }
            Err(fallo) => return Err(fallo),
        }
    }
    Ok(())
}

/// Un tramo del camino de lo que se escribe no es una carpeta de verdad.
fn mensaje_tramo_que_no_es_carpeta(tramo: &Path) -> String {
    format!(
        "«{}» no es una carpeta de verdad (es un enlace, una unión o un fichero): no se escribe \
         nada a través de él, para no escribir fuera del proyecto",
        tramo.display()
    )
}

/// La carpeta de lo que se escribe no está dentro de la carpeta de trabajo.
fn mensaje_fuera_de_la_raiz(raiz: &Path, carpeta: &Path) -> String {
    format!(
        "«{}» no está dentro de la carpeta de trabajo «{}»",
        carpeta.display(),
        raiz.display()
    )
}

/// Lo que se dice de una ruta que no es un fichero normal.
fn mensaje_no_es_un_fichero_normal() -> &'static str {
    "no es un fichero normal (es una carpeta, un enlace, una FIFO o un dispositivo)"
}

/// Abre `ruta` para leer sin seguir un enlace y sin esperar a quien escriba en una FIFO
/// ([`leer_sin_seguir_enlaces`]).
fn abrir_sin_seguir_enlaces(ruta: &Path) -> std::io::Result<std::fs::File> {
    let mut opciones = std::fs::OpenOptions::new();
    opciones.read(true);
    #[cfg(unix)]
    {
        use nix::fcntl::OFlag;
        use std::os::unix::fs::OpenOptionsExt;
        opciones.custom_flags((OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK).bits());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opciones
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    opciones.open(ruta)
}

/// Cómo se abre un registro para escribir ([`abrir_registro`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModoDelRegistro {
    /// Vacío: se empieza de cero.
    Vaciar,
    /// Se escribe al final de lo que haya.
    Anadir,
}

/// Abre para escribir el registro de `ruta`, dentro del proyecto `raiz`, sin seguir un enlace en
/// ningún tramo del camino.
///
/// Las carpetas entre `raiz` y el fichero (`.gestor`, `.gestor/programator`) tienen que ser
/// carpetas de verdad: si una es un enlace o una unión (un repositorio clonado puede traerla), es
/// un error y no se escribe nada, ni aquí ni al otro lado; las que faltan se crean una a una, sin
/// seguir enlaces. Si en la ruta del fichero hay un enlace, se quita el enlace, nunca lo que hay al
/// otro lado, y se crea un fichero propio: con [`std::fs::File::create`], un enlace hacia un
/// fichero del usuario lo dejaría vacío. Si hay una carpeta, es un error.
///
/// En Linux se abre además con `O_NOFOLLOW` y en Windows con `FILE_FLAG_OPEN_REPARSE_POINT`
/// ([`leer_sin_seguir_enlaces`]): un enlace puesto entre quitar y abrir tampoco se sigue.
pub fn abrir_registro(
    raiz: &Path,
    ruta: &Path,
    modo: ModoDelRegistro,
) -> std::io::Result<std::fs::File> {
    crear_carpetas_sin_enlaces(raiz, ruta.parent().unwrap_or(raiz))?;
    if let Ok(datos) = std::fs::symlink_metadata(ruta) {
        if datos.file_type().is_symlink() {
            // En Windows un enlace a una carpeta, o una unión, se quita como carpeta.
            std::fs::remove_file(ruta).or_else(|_| std::fs::remove_dir(ruta))?;
        } else if !datos.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                mensaje_no_es_un_fichero_normal(),
            ));
        }
    }
    let mut opciones = std::fs::OpenOptions::new();
    opciones.create(true);
    match modo {
        ModoDelRegistro::Vaciar => opciones.write(true).truncate(true),
        ModoDelRegistro::Anadir => opciones.append(true),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opciones
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    opciones.open(ruta)
}

/// Como [`leer`], pero un fichero que no existe es un texto vacío.
pub fn leer_si_existe(ruta: &Path) -> Resultado<String> {
    if ruta.exists() {
        leer(ruta)
    } else {
        Ok(String::new())
    }
}

#[cfg(test)]
mod pruebas_de_la_escritura_de_una_vez;

/// Lo que comparten las pruebas de los registros que no siguen enlaces.
#[cfg(test)]
pub(crate) mod para_pruebas {
    use std::path::Path;

    /// Pone en `enlace` un enlace simbólico al fichero `destino`. En Windows pide el privilegio de
    /// crear enlaces simbólicos (las máquinas de pruebas corren elevadas) o el modo de desarrollador.
    pub(crate) fn enlazar_fichero(destino: &Path, enlace: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destino, enlace).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(destino, enlace)
            .expect("crear un enlace simbólico pide sesión elevada o modo de desarrollador");
    }

    /// Pone en `enlace` un enlace simbólico a la carpeta `destino`, con lo mismo que
    /// [`enlazar_fichero`] en Windows.
    pub(crate) fn enlazar_carpeta(destino: &Path, enlace: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destino, enlace).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(destino, enlace)
            .expect("crear un enlace simbólico pide sesión elevada o modo de desarrollador");
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una carpeta que el código dejó sin permisos (`chmod 000`) se borra igual, devolviéndole los
    /// permisos antes; un enlace de dentro hacia una carpeta de fuera no se sigue, y la de fuera
    /// queda con sus permisos y su contenido.
    #[cfg(unix)]
    #[test]
    fn se_borra_una_carpeta_sin_permisos_sin_seguir_enlaces() {
        use std::os::unix::fs::PermissionsExt;
        let raiz = tempfile::tempdir().unwrap();
        let fuera = raiz.path().join("fuera");
        std::fs::create_dir(&fuera).unwrap();
        std::fs::write(fuera.join("suyo.txt"), "DE FUERA").unwrap();
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o500)).unwrap();
        let carpeta = raiz.path().join("preparacion");
        let cerrada = carpeta.join("d").join("e");
        std::fs::create_dir_all(&cerrada).unwrap();
        std::fs::write(cerrada.join("grande"), vec![0u8; 4096]).unwrap();
        std::os::unix::fs::symlink(&fuera, carpeta.join("d").join("enlace")).unwrap();
        std::fs::set_permissions(&cerrada, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::set_permissions(carpeta.join("d"), std::fs::Permissions::from_mode(0o000))
            .unwrap();

        let borrada = borrar_si_existe(&carpeta);
        let modo_de_fuera = std::fs::metadata(&fuera).unwrap().permissions().mode() & 0o777;
        std::fs::set_permissions(&fuera, std::fs::Permissions::from_mode(0o700)).unwrap();

        assert!(borrada.is_ok(), "{borrada:?}");
        assert!(!carpeta.exists());
        assert_eq!(modo_de_fuera, 0o500);
        assert_eq!(
            std::fs::read_to_string(fuera.join("suyo.txt")).unwrap(),
            "DE FUERA"
        );
    }

    /// En Windows, un árbol de 2100 niveles, más largo que una ruta corriente (MAX_PATH), con un
    /// fichero en cada nivel, se borra entero por [`borrar_si_existe`] y no queda nada.
    #[cfg(windows)]
    #[test]
    fn en_windows_un_arbol_de_2100_niveles_se_borra_entero() {
        let base = tempfile::tempdir().unwrap();
        let carpeta = base.path().join("preparacion");
        let mut fondo = carpeta.clone();
        for _ in 0..2100 {
            fondo.push("d");
            std::fs::create_dir_all(&fondo).unwrap();
            std::fs::write(fondo.join("f"), "x").unwrap();
        }
        assert!(fondo.as_os_str().len() > 4000);

        borrar_si_existe(&carpeta).unwrap();

        assert!(std::fs::symlink_metadata(&carpeta).is_err());
        assert_eq!(std::fs::read_dir(base.path()).unwrap().count(), 0);
    }

    /// Un enlace roto puesto en lugar de la carpeta también se borra: `exists` lo da por ausente,
    /// pero ocupa el nombre, y la carpeta nueva no se podría crear.
    #[cfg(unix)]
    #[test]
    fn se_borra_un_enlace_roto_en_lugar_de_la_carpeta() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("comprobacion");
        std::os::unix::fs::symlink(raiz.path().join("no-existe"), &carpeta).unwrap();
        assert!(!carpeta.exists());

        borrar_si_existe(&carpeta).unwrap();

        assert!(std::fs::symlink_metadata(&carpeta).is_err());
    }

    /// La copia de reponer no escribe al otro lado de un enlace que aparece en el destino entre
    /// quitar lo que había y copiar: falla, y lo de fuera queda intacto.
    #[test]
    fn la_copia_no_sigue_un_enlace_que_aparece_en_el_destino() {
        let raiz = tempfile::tempdir().unwrap();
        let origen = raiz.path().join("pruebas.py");
        std::fs::write(&origen, "ORIGINAL").unwrap();
        let fuera = raiz.path().join("fuera.txt");
        std::fs::write(&fuera, "DE FUERA").unwrap();
        let destino = raiz.path().join("destino.py");
        para_pruebas::enlazar_fichero(&fuera, &destino);

        assert!(copiar_a_uno_nuevo(&origen, &destino).is_err());
        assert_eq!(std::fs::read_to_string(&fuera).unwrap(), "DE FUERA");

        let limpio = raiz.path().join("limpio.py");
        copiar_a_uno_nuevo(&origen, &limpio).unwrap();
        assert_eq!(std::fs::read_to_string(&limpio).unwrap(), "ORIGINAL");
    }

    /// Reponer deja el contenido de origen aunque en el destino lo cambiaran, lo borraran o lo
    /// cambiaran por un enlace hacia fuera; lo de fuera queda intacto y lo nuevo del destino, en
    /// su sitio.
    #[test]
    fn reponer_deja_lo_de_origen_sin_seguir_enlaces() {
        let raiz = tempfile::tempdir().unwrap();
        let origen = raiz.path().join("origen");
        std::fs::create_dir_all(origen.join("sub")).unwrap();
        std::fs::write(origen.join("pruebas.py"), "ORIGINAL").unwrap();
        std::fs::write(origen.join("sub").join("datos.txt"), "DATOS").unwrap();
        std::fs::write(origen.join("borrado.txt"), "VUELVE").unwrap();
        let destino = raiz.path().join("destino");
        copiar_arbol(&origen, &destino).unwrap();
        let fuera = raiz.path().join("fuera.txt");
        std::fs::write(&fuera, "DE FUERA").unwrap();

        std::fs::write(destino.join("pruebas.py"), "REESCRITO").unwrap();
        std::fs::remove_file(destino.join("borrado.txt")).unwrap();
        std::fs::remove_file(destino.join("sub").join("datos.txt")).unwrap();
        para_pruebas::enlazar_fichero(&fuera, &destino.join("sub").join("datos.txt"));
        std::fs::write(destino.join("salida.bin"), "COMPILADO").unwrap();

        // Una fecha del origen que no puede ser la de ahora.
        let antigua = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        for nombre in ["pruebas.py", "borrado.txt"] {
            std::fs::File::options()
                .write(true)
                .open(origen.join(nombre))
                .unwrap()
                .set_modified(antigua)
                .unwrap();
        }

        reponer_arbol(&origen, &destino).unwrap();

        let leer = |ruta: &Path| std::fs::read_to_string(ruta).unwrap();
        assert_eq!(leer(&destino.join("pruebas.py")), "ORIGINAL");
        assert_eq!(leer(&destino.join("borrado.txt")), "VUELVE");
        assert_eq!(leer(&destino.join("sub").join("datos.txt")), "DATOS");
        assert!(
            !std::fs::symlink_metadata(destino.join("sub").join("datos.txt"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(leer(&fuera), "DE FUERA");
        assert_eq!(leer(&destino.join("salida.bin")), "COMPILADO");
        let fecha = |ruta: &Path| std::fs::metadata(ruta).unwrap().modified().unwrap();
        for nombre in ["pruebas.py", "borrado.txt"] {
            assert_eq!(fecha(&destino.join(nombre)), antigua, "{nombre}");
        }
    }

    /// Una carpeta del origen que en el destino es un enlace a otra carpeta se rehace como carpeta
    /// propia, sin escribir en la de fuera.
    #[cfg(unix)]
    #[test]
    fn reponer_no_escribe_a_traves_de_una_carpeta_enlazada() {
        let raiz = tempfile::tempdir().unwrap();
        let origen = raiz.path().join("origen");
        std::fs::create_dir_all(origen.join("sub")).unwrap();
        std::fs::write(origen.join("sub").join("datos.txt"), "DATOS").unwrap();
        let destino = raiz.path().join("destino");
        std::fs::create_dir_all(&destino).unwrap();
        let fuera = raiz.path().join("fuera");
        std::fs::create_dir_all(&fuera).unwrap();
        std::os::unix::fs::symlink(&fuera, destino.join("sub")).unwrap();

        reponer_arbol(&origen, &destino).unwrap();

        assert!(std::fs::symlink_metadata(destino.join("sub"))
            .unwrap()
            .is_dir());
        assert!(!fuera.join("datos.txt").exists());
    }

    /// Un enlace en la ruta de un registro se quita y el registro se escribe en un fichero propio:
    /// lo del otro lado queda intacto, al vaciar y al añadir.
    #[test]
    fn un_registro_no_sigue_un_enlace_y_no_toca_lo_ajeno() {
        for modo in [ModoDelRegistro::Vaciar, ModoDelRegistro::Anadir] {
            let carpeta = tempfile::tempdir().unwrap();
            let victima = carpeta.path().join("victima.txt");
            std::fs::write(&victima, "DEL USUARIO").unwrap();
            let ruta = carpeta.path().join("sesion.log");
            para_pruebas::enlazar_fichero(&victima, &ruta);

            let mut abierto = abrir_registro(carpeta.path(), &ruta, modo).unwrap();
            std::io::Write::write_all(&mut abierto, b"linea\n").unwrap();
            drop(abierto);

            assert_eq!(std::fs::read_to_string(&victima).unwrap(), "DEL USUARIO");
            let datos = std::fs::symlink_metadata(&ruta).unwrap();
            assert!(datos.is_file(), "{datos:?}");
            assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "linea\n");
        }
    }

    /// Una carpeta del camino del registro que es un enlace (`.gestor` o `.gestor/programator`)
    /// no se sigue: es un error, y el registro del otro lado queda intacto, al vaciar y al añadir.
    /// Las carpetas que faltan se crean.
    #[test]
    fn un_registro_no_sigue_un_enlace_en_ningun_tramo() {
        for (enlazada, modo) in [
            (".gestor", ModoDelRegistro::Vaciar),
            (".gestor", ModoDelRegistro::Anadir),
            (".gestor/programator", ModoDelRegistro::Vaciar),
            (".gestor/programator", ModoDelRegistro::Anadir),
        ] {
            let base = tempfile::tempdir().unwrap();
            let raiz = base.path().join("proyecto");
            let fuera = base.path().join("fuera");
            let victima = fuera.join("programator").join("sesion.log");
            std::fs::create_dir_all(victima.parent().unwrap()).unwrap();
            std::fs::write(&victima, "DEL USUARIO").unwrap();
            std::fs::write(fuera.join("sesion.log"), "DEL USUARIO").unwrap();
            let enlace = raiz.join(enlazada);
            std::fs::create_dir_all(enlace.parent().unwrap()).unwrap();
            let destino = if enlazada == ".gestor" {
                fuera.clone()
            } else {
                fuera.join("programator")
            };
            para_pruebas::enlazar_carpeta(&destino, &enlace);
            let ruta = raiz.join(".gestor").join("programator").join("sesion.log");

            let abierto = abrir_registro(&raiz, &ruta, modo);

            assert!(abierto.is_err(), "{enlazada}: {abierto:?}");
            assert_eq!(std::fs::read_to_string(&victima).unwrap(), "DEL USUARIO");
            assert_eq!(
                std::fs::read_to_string(fuera.join("sesion.log")).unwrap(),
                "DEL USUARIO"
            );
        }
        let base = tempfile::tempdir().unwrap();
        let ruta = base
            .path()
            .join(".gestor")
            .join("programator")
            .join("s.log");
        drop(abrir_registro(base.path(), &ruta, ModoDelRegistro::Vaciar).unwrap());
        assert!(ruta.is_file());
        assert!(abrir_registro(&base.path().join("otra"), &ruta, ModoDelRegistro::Vaciar).is_err());
    }

    /// Lo que se escribe de una vez bajo `.gestor` (como `entregas.toml`) no pasa por una carpeta
    /// enlazada a otra de fuera, ni al escribir ni al actualizar: es un error, y el fichero del
    /// otro lado queda intacto. Fuera de `.gestor`, las carpetas que faltan se crean como siempre.
    #[test]
    fn lo_escrito_de_una_vez_bajo_el_gestor_no_pasa_por_una_carpeta_enlazada() {
        for enlazada in [".gestor", ".gestor/programator"] {
            let base = tempfile::tempdir().unwrap();
            let raiz = base.path().join("proyecto");
            let fuera = base.path().join("fuera");
            std::fs::create_dir_all(fuera.join("programator")).unwrap();
            for victima in [
                fuera.join("entregas.toml"),
                fuera.join("programator").join("entregas.toml"),
            ] {
                std::fs::write(victima, "DEL USUARIO").unwrap();
            }
            let enlace = raiz.join(enlazada);
            std::fs::create_dir_all(enlace.parent().unwrap()).unwrap();
            let destino = if enlazada == ".gestor" {
                fuera.clone()
            } else {
                fuera.join("programator")
            };
            para_pruebas::enlazar_carpeta(&destino, &enlace);
            let ruta = raiz
                .join(".gestor")
                .join("programator")
                .join("entregas.toml");

            let escrito = escribir_de_una_vez(&ruta, "NUEVO");
            let actualizado = actualizar_de_una_vez(&ruta, |_| Ok(Some("NUEVO".into())));

            assert!(escrito.is_err(), "{enlazada}: {escrito:?}");
            assert!(actualizado.is_err(), "{enlazada}: {actualizado:?}");
            for victima in [
                fuera.join("entregas.toml"),
                fuera.join("programator").join("entregas.toml"),
            ] {
                assert_eq!(std::fs::read_to_string(victima).unwrap(), "DEL USUARIO");
            }
        }
        let base = tempfile::tempdir().unwrap();
        let bajo_el_gestor = base.path().join(".gestor").join("a").join("f.toml");
        escribir_de_una_vez(&bajo_el_gestor, "x").unwrap();
        let fuera_del_gestor = base.path().join("b").join("c").join("f.toml");
        escribir_de_una_vez(&fuera_del_gestor, "y").unwrap();
        assert_eq!(std::fs::read_to_string(bajo_el_gestor).unwrap(), "x");
        assert_eq!(std::fs::read_to_string(fuera_del_gestor).unwrap(), "y");
    }

    /// La carpeta que contiene el primer `.gestor` de una ruta, si pasa por uno.
    #[test]
    fn la_carpeta_del_gestor_es_la_del_primero() {
        assert_eq!(
            desde_la_carpeta_del_gestor(Path::new("p/.gestor/x/.gestor/y")),
            Some(PathBuf::from("p"))
        );
        assert_eq!(
            desde_la_carpeta_del_gestor(Path::new(".gestor/x")),
            Some(PathBuf::new())
        );
        assert_eq!(desde_la_carpeta_del_gestor(Path::new("p/q")), None);
    }

    /// Un registro que ya es un fichero propio se vacía o se sigue al final, según el modo; una
    /// carpeta en su ruta es un error.
    #[test]
    fn un_registro_propio_se_vacia_o_se_sigue() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("r.log");
        std::fs::write(&ruta, "uno\n").unwrap();
        let mut abierto = abrir_registro(carpeta.path(), &ruta, ModoDelRegistro::Anadir).unwrap();
        std::io::Write::write_all(&mut abierto, b"dos\n").unwrap();
        drop(abierto);
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "uno\ndos\n");
        drop(abrir_registro(carpeta.path(), &ruta, ModoDelRegistro::Vaciar).unwrap());
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "");
        assert!(abrir_registro(carpeta.path(), carpeta.path(), ModoDelRegistro::Anadir).is_err());
    }

    /// Un fichero normal se lee entero si cabe en el tope; si no, se dice que pasa de él.
    #[test]
    fn la_lectura_acotada_lee_un_fichero_normal_hasta_su_tope() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("f.rs");
        std::fs::write(&ruta, "fn a() {}\n").unwrap();

        assert_eq!(
            leer_sin_seguir_enlaces(&ruta, 10).unwrap(),
            LecturaAcotada::Texto("fn a() {}\n".into())
        );
        assert_eq!(
            leer_sin_seguir_enlaces(&ruta, 9).unwrap(),
            LecturaAcotada::PasaDelTope { tope: 9 }
        );
        assert!(leer_sin_seguir_enlaces(&carpeta.path().join("no"), 10).is_err());
    }

    /// Un enlace en lugar del fichero no se sigue: lo de fuera no se lee. En Windows, el enlace es
    /// una unión a una carpeta, que no pide privilegios; un enlace simbólico de fichero sí.
    #[test]
    fn la_lectura_acotada_no_sigue_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let secreto = carpeta.path().join("secreto.txt");
        std::fs::write(&secreto, "SECRETO").unwrap();
        let ruta = carpeta.path().join("f.rs");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secreto, &ruta).unwrap();
        #[cfg(windows)]
        {
            let dentro = carpeta.path().join("dentro");
            std::fs::create_dir(&dentro).unwrap();
            let hecho = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(&ruta)
                .arg(&dentro)
                .output()
                .unwrap();
            assert!(hecho.status.success(), "{hecho:?}");
        }

        assert_eq!(
            leer_sin_seguir_enlaces(&ruta, 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
        let carpeta_sola = carpeta.path().join("sola");
        std::fs::create_dir(&carpeta_sola).unwrap();
        assert_eq!(
            leer_sin_seguir_enlaces(&carpeta_sola, 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
    }

    /// En Windows, un enlace simbólico de fichero se abre como tal (`FILE_FLAG_OPEN_REPARSE_POINT`)
    /// y no se lee lo que apunta: el fichero abierto no es normal. Pide el privilegio de crear
    /// enlaces simbólicos, como [`para_pruebas::enlazar_fichero`].
    #[cfg(windows)]
    #[test]
    fn la_lectura_acotada_no_sigue_un_enlace_de_fichero_en_windows() {
        let carpeta = tempfile::tempdir().unwrap();
        let secreto = carpeta.path().join("secreto.txt");
        std::fs::write(&secreto, "SECRETO").unwrap();
        let ruta = carpeta.path().join("f.rs");
        para_pruebas::enlazar_fichero(&secreto, &ruta);

        assert_eq!(
            leer_sin_seguir_enlaces(&ruta, 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
    }

    /// Una FIFO no cuelga la lectura, y un enlace a `/dev/zero` no agota la memoria.
    #[cfg(unix)]
    #[test]
    fn la_lectura_acotada_no_se_cuelga_con_una_fifo_ni_con_un_dispositivo() {
        let carpeta = tempfile::tempdir().unwrap();
        let fifo = carpeta.path().join("fifo.rs");
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert_eq!(
            leer_sin_seguir_enlaces(&fifo, 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
        let cero = carpeta.path().join("cero.rs");
        std::os::unix::fs::symlink("/dev/zero", &cero).unwrap();
        assert_eq!(
            leer_sin_seguir_enlaces(&cero, 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
        assert_eq!(
            leer_sin_seguir_enlaces(Path::new("/dev/zero"), 1000).unwrap(),
            LecturaAcotada::NoEsUnFicheroNormal
        );
    }

    /// Reponer escribe el contenido en lugar de un fichero, de una carpeta o de nada.
    #[test]
    fn reponer_quita_lo_que_hubiera_y_escribe_el_contenido() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("nombres.sh");
        reponer(&ruta, "uno").unwrap();
        std::fs::write(&ruta, "cambiado por otro").unwrap();
        reponer(&ruta, "dos").unwrap();
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "dos");
        std::fs::remove_file(&ruta).unwrap();
        std::fs::create_dir(&ruta).unwrap();
        std::fs::write(ruta.join("dentro"), "x").unwrap();
        reponer(&ruta, "tres").unwrap();
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "tres");
    }

    /// Un enlace en su sitio se quita: lo que señala no se toca.
    #[cfg(unix)]
    #[test]
    fn reponer_no_escribe_donde_apunta_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let ajeno = carpeta.path().join("ajeno");
        std::fs::write(&ajeno, "mio").unwrap();
        let ruta = carpeta.path().join("nombres.sh");
        std::os::unix::fs::symlink(&ajeno, &ruta).unwrap();
        reponer(&ruta, "nuevo").unwrap();
        assert_eq!(std::fs::read_to_string(&ajeno).unwrap(), "mio");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "nuevo");
        assert!(!std::fs::symlink_metadata(&ruta).unwrap().is_symlink());
    }

    /// Una carpeta nueva queda vacía en lugar de una carpeta con algo, de un fichero o de un
    /// enlace que no apunta a nada; lo apuntado por un enlace no se toca.
    #[cfg(unix)]
    #[test]
    fn carpeta_nueva_quita_lo_que_hubiera_sin_seguir_enlaces() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("E04-semilla-42");
        std::fs::create_dir(&ruta).unwrap();
        std::fs::write(ruta.join(".npmrc"), "registry=x").unwrap();
        carpeta_nueva(&ruta).unwrap();
        assert_eq!(std::fs::read_dir(&ruta).unwrap().count(), 0);
        std::fs::remove_dir(&ruta).unwrap();
        std::os::unix::fs::symlink(carpeta.path().join("no-existe"), &ruta).unwrap();
        carpeta_nueva(&ruta).unwrap();
        assert!(std::fs::symlink_metadata(&ruta).unwrap().is_dir());
        std::fs::remove_dir(&ruta).unwrap();
        let ajena = carpeta.path().join("ajena");
        std::fs::create_dir(&ajena).unwrap();
        std::fs::write(ajena.join("dentro"), "mio").unwrap();
        std::os::unix::fs::symlink(&ajena, &ruta).unwrap();
        carpeta_nueva(&ruta).unwrap();
        assert!(!std::fs::symlink_metadata(&ruta).unwrap().is_symlink());
        assert_eq!(
            std::fs::read_to_string(ajena.join("dentro")).unwrap(),
            "mio"
        );
    }

    /// Un enlace a una carpeta en su sitio se quita sin tocar la carpeta ni lo de dentro.
    #[cfg(unix)]
    #[test]
    fn reponer_quita_un_enlace_a_una_carpeta_sin_seguirlo() {
        let carpeta = tempfile::tempdir().unwrap();
        let ajena = carpeta.path().join("ajena");
        std::fs::create_dir(&ajena).unwrap();
        std::fs::write(ajena.join("dentro"), "mio").unwrap();
        let ruta = carpeta.path().join("nombres.sh");
        std::os::unix::fs::symlink(&ajena, &ruta).unwrap();
        reponer(&ruta, "nuevo").unwrap();
        assert_eq!(
            std::fs::read_to_string(ajena.join("dentro")).unwrap(),
            "mio"
        );
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "nuevo");
    }

    /// Una unión de Windows (`mklink /J`) en su sitio se quita sin tocar la carpeta a la que
    /// apunta ni lo de dentro.
    #[cfg(windows)]
    #[test]
    fn reponer_quita_una_union_sin_seguirla() {
        let carpeta = tempfile::tempdir().unwrap();
        let ajena = carpeta.path().join("ajena");
        std::fs::create_dir(&ajena).unwrap();
        std::fs::write(ajena.join("dentro"), "mio").unwrap();
        let ruta = carpeta.path().join("nombres.sh");
        let hecho = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&ruta)
            .arg(&ajena)
            .output()
            .unwrap();
        assert!(hecho.status.success(), "{hecho:?}");
        assert!(std::fs::symlink_metadata(&ruta).unwrap().is_symlink());
        reponer(&ruta, "nuevo").unwrap();
        assert_eq!(
            std::fs::read_to_string(ajena.join("dentro")).unwrap(),
            "mio"
        );
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "nuevo");
    }

    #[test]
    fn escribir_solo_para_el_dueno_escribe_y_sobrescribe() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("secreto");
        escribir_solo_para_el_dueno(&ruta, "uno largo").unwrap();
        escribir_solo_para_el_dueno(&ruta, "dos").unwrap();
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "dos");
    }

    /// En Windows, el fichero no hereda nada de su carpeta y solo tiene una entrada: la de su
    /// dueño. `icacls` escribe una línea por entrada, con su nombre y sus permisos entre
    /// paréntesis tras los dos puntos, y marca `(I)` las heredadas.
    #[cfg(windows)]
    #[test]
    fn escribir_solo_para_el_dueno_no_hereda_la_carpeta_en_windows() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("secreto");
        std::fs::write(&ruta, "viejo").unwrap();

        escribir_solo_para_el_dueno(&ruta, "nuevo").unwrap();

        let salida = std::process::Command::new("icacls")
            .arg(&ruta)
            .output()
            .unwrap();
        let texto = String::from_utf8_lossy(&salida.stdout);
        let entradas: Vec<&str> = texto.lines().filter(|l| l.contains(":(")).collect();
        assert_eq!(entradas.len(), 1, "{texto}");
        assert!(!texto.contains("(I)"), "{texto}");
        assert!(entradas[0].contains("(F)"), "{texto}");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "nuevo");
    }

    /// También si el fichero ya existía con permisos abiertos.
    #[cfg(unix)]
    #[test]
    fn escribir_solo_para_el_dueno_deja_0600_en_unix() {
        use std::os::unix::fs::PermissionsExt;
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("secreto");
        std::fs::write(&ruta, "viejo").unwrap();
        std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o644)).unwrap();

        escribir_solo_para_el_dueno(&ruta, "nuevo").unwrap();

        let modo = std::fs::metadata(&ruta).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo, 0o600);
    }

    #[test]
    fn escribir_de_una_vez_deja_el_fichero_sin_el_temporal() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let ruta = carpeta_temporal.path().join("sub").join("f.toml");

        escribir_de_una_vez(&ruta, "hola").unwrap();

        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "hola");
        assert!(!ruta_del_temporal(&ruta).exists());
    }

    /// Lo mismo con el que se asegura en el disco: el contenido entero, sin rastro del temporal, y
    /// si no se puede poner con su nombre, el error y tampoco queda el temporal.
    #[test]
    fn lo_asegurado_en_el_disco_queda_entero_o_no_queda() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("sub").join("f.toml");
        escribir_de_una_vez_en_el_disco(&ruta, "uno").unwrap();
        escribir_de_una_vez_en_el_disco(&ruta, "otro").unwrap();
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "otro");
        assert!(!ruta_del_temporal(&ruta).exists());

        let ocupada = carpeta.path().join("g.toml");
        std::fs::create_dir_all(ocupada.join("dentro")).unwrap();
        assert!(escribir_de_una_vez_en_el_disco(&ocupada, "uno").is_err());
        assert!(!ruta_del_temporal(&ocupada).exists());
    }

    /// Una carpeta con el nombre del fichero: ningún sistema deja poner un fichero encima.
    #[test]
    fn si_no_se_puede_poner_su_nombre_no_queda_el_temporal() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("f.toml");
        std::fs::create_dir(&ruta).unwrap();
        std::fs::write(ruta.join("dentro"), "x").unwrap();

        assert!(escribir_de_una_vez(&ruta, "hola").is_err());
        assert!(!ruta_del_temporal(&ruta).exists());
    }

    #[test]
    fn la_huella_de_unos_bytes_es_la_de_un_fichero_con_ellos() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("abc.txt");
        std::fs::write(&ruta, b"abc").unwrap();

        // El vector de prueba de «abc» de FIPS 180-2.
        let esperada = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(huella_sha256_de_bytes(b"abc"), esperada);
        assert_eq!(huella_sha256(&ruta).unwrap(), esperada);
    }

    #[test]
    fn la_huella_de_un_texto_es_su_sha256_y_se_busca_por_palabras_enteras() {
        let huella = "3928d2fb50c11791fed429ae38189f8bb36c8fdcefc57328d04b1381c39de380";
        assert_eq!(huella_sha256_del_texto("encargo"), huella);
        assert!(nombra_alguna_huella("Atiende un ENCARGO.", &[huella]));
        assert!(!nombra_alguna_huella("atiende los encargos", &[huella]));
        assert!(!nombra_alguna_huella("", &[huella]));
    }

    #[test]
    fn la_huella_es_la_sha256_del_contenido() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("abc.txt");
        std::fs::write(&ruta, "abc").unwrap();

        assert_eq!(
            huella_sha256(&ruta).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
