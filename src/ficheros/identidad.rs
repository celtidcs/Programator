//! Lo que el disco dice de un fichero, para saber si dos rutas llevan al mismo contenido: puede haber
//! un enlace por medio, y borrar uno dejaría sin él al otro. No dice cómo se llama ([`super::mayusculas`]).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

/// Un fichero con otro enlace duro tiene en el disco dos nombres o más.
const NOMBRES_CON_OTRO_ENLACE_DURO: u64 = 2;

/// Cuántos enlaces simbólicos se siguen, uno tras otro. Linux deja de seguirlos a los 40
/// (`MAXSYMLINKS`, https://man7.org/linux/man-pages/man7/path_resolution.7.html) y Windows a los 63
/// (https://learn.microsoft.com/windows/win32/fileio/reparse-points): una cadena más larga no se abre.
const ENLACES_SEGUIDOS_MAXIMO: usize = 64;

/// Lo que distingue a un fichero de los demás del equipo mientras existe: el volumen en que está y
/// su número dentro de él. Hay discos que no lo dan bien ([`Identidad::distingue`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identidad {
    pub volumen: u64,
    pub numero: u64,
}

impl Identidad {
    /// Si es la de un fichero concreto. Algunas unidades de red, como las WebDAV de Windows, dan el
    /// número 0 a todos.
    pub fn distingue(&self) -> bool {
        self.numero != 0
    }
}

/// Lo que el disco dice del fichero que se abre con una ruta, siguiendo los enlaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ficha {
    pub identidad: Identidad,
    pub bytes: u64,
    /// Cuántos nombres tiene en el disco, por enlaces duros.
    pub nombres: u64,
}

/// Lo que dice el disco del fichero o la carpeta de una ruta.
pub type Fichas<'f> = &'f dyn Fn(&Path) -> io::Result<Ficha>;

/// La del fichero que se abre con `ruta`.
pub(super) fn identidad(ruta: &Path) -> io::Result<Identidad> {
    Ok(ficha(ruta)?.identidad)
}

/// Si se sabe que las dos rutas llevan a ficheros distintos. Si el disco da el mismo número a todos, o
/// una no se deja mirar, no se sabe.
pub fn son_dos_ficheros(una: &Path, otra: &Path) -> bool {
    matches!((identidad(una), identidad(otra)), (Ok(una), Ok(otra)) if una != otra)
}

/// El dispositivo y el inodo.
#[cfg(unix)]
pub fn ficha(ruta: &Path) -> io::Result<Ficha> {
    use std::os::unix::fs::MetadataExt;
    let datos = std::fs::metadata(ruta)?;
    Ok(Ficha {
        identidad: Identidad {
            volumen: datos.dev(),
            numero: datos.ino(),
        },
        bytes: datos.len(),
        nombres: datos.nlink(),
    })
}

/// El número de serie del volumen y el índice del fichero, que puede ser una carpeta, como en Linux.
#[cfg(windows)]
pub fn ficha(ruta: &Path) -> io::Result<Ficha> {
    ficha_del_abierto(winapi_util::Handle::from_path_any(ruta)?)
}

#[cfg(windows)]
fn ficha_del_abierto(fichero: impl winapi_util::AsHandleRef) -> io::Result<Ficha> {
    let datos = winapi_util::file::information(fichero)?;
    Ok(Ficha {
        identidad: Identidad {
            volumen: datos.volume_serial_number(),
            numero: datos.file_index(),
        },
        bytes: datos.file_size(),
        nombres: datos.number_of_links(),
    })
}

#[cfg(windows)]
pub(super) fn identidad_del_abierto(fichero: &std::fs::File) -> io::Result<Identidad> {
    Ok(ficha_del_abierto(fichero)?.identidad)
}

/// En otro sistema no se sabe.
#[cfg(not(any(unix, windows)))]
pub fn ficha(_ruta: &Path) -> io::Result<Ficha> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Ficha {
    /// Si dos rutas con estas fichas llevan al mismo contenido, en un disco que numera bien.
    pub fn es_el_mismo_contenido(&self, otra: &Ficha) -> bool {
        self.identidad.distingue() && self.identidad == otra.identidad && self.bytes == otra.bytes
    }

    /// Si no se puede descartar que lleven al mismo contenido, vistos por dos caminos: uno no da el número
    /// del fichero, como WebDAV, o los dos dan el mismo y solo cambia el volumen, como un disco visto por
    /// la red. Un tamaño distinto sí lo descarta.
    ///
    /// También duda de dos copias en dos discos locales si les tocó el mismo número, que en ext4 y FAT32
    /// pasa cuando los dos se llenaron en el mismo orden: se prefiere negarse a borrar el que se usa.
    ///
    /// No lo ve todo: en un overlayfs con la capa de abajo en otro disco, la unión da a sus ficheros otro
    /// número, y el de la capa pasa por distinto.
    pub fn no_se_sabe_si_es_el_mismo(&self, otra: &Ficha) -> bool {
        let (una, otra_identidad) = (self.identidad, otra.identidad);
        let sin_numero = !una.distingue() || !otra_identidad.distingue();
        let solo_cambia_el_volumen =
            una.numero == otra_identidad.numero && una.volumen != otra_identidad.volumen;
        self.bytes == otra.bytes && (sin_numero || solo_cambia_el_volumen)
    }

    /// Si dos nombres distintos de una carpeta tienen el mismo número sin ser enlaces duros: el disco
    /// no distingue un fichero de otro.
    pub fn comparte_el_numero_sin_enlace(&self, otra: &Ficha) -> bool {
        self.identidad == otra.identidad && self.nombres < NOMBRES_CON_OTRO_ENLACE_DURO
    }
}

/// Lo que desaparece al borrar un fichero: un nombre de una carpeta. La carpeta se conoce por lo que
/// dice de ella el disco, porque a la misma se puede llegar por rutas distintas: otro montaje, otra
/// letra de unidad o la red.
#[derive(PartialEq, Eq)]
struct NombreEnSuCarpeta {
    carpeta: Identidad,
    nombre: OsString,
}

/// El de `ruta`, sin seguirla si es un enlace. Ninguno si no es seguro que sea ese: el disco no numera
/// la carpeta, o en ella no está ese nombre, escrito así, para ese fichero.
fn nombre_en_su_carpeta(ruta: &Path, ficha: Fichas) -> io::Result<Option<NombreEnSuCarpeta>> {
    let Some(nombre) = ruta.file_name() else {
        return Ok(None);
    };
    let carpeta = ficha(carpeta_de(ruta))?.identidad;
    let es_seguro = carpeta.distingue() && la_carpeta_lo_tiene(ruta, nombre)?;
    Ok(es_seguro.then(|| NombreEnSuCarpeta {
        carpeta,
        nombre: nombre.to_os_string(),
    }))
}

/// Si la carpeta de `ruta` tiene ese nombre escrito así, y para el fichero que se abre con él. Un
/// fichero montado sobre otro se abre con un nombre que en el disco es de otro inodo.
#[cfg(unix)]
fn la_carpeta_lo_tiene(ruta: &Path, nombre: &OsStr) -> io::Result<bool> {
    use std::os::unix::fs::{DirEntryExt, MetadataExt};
    let carpeta = carpeta_de(ruta);
    let abierto = std::fs::symlink_metadata(ruta)?;
    for hallado in std::fs::read_dir(carpeta)? {
        let hallado = hallado?;
        if hallado.file_name() == nombre {
            let mismo_disco = std::fs::metadata(carpeta)?.dev() == abierto.dev();
            return Ok(mismo_disco && hallado.ino() == abierto.ino());
        }
    }
    Ok(false)
}

#[cfg(not(unix))]
fn la_carpeta_lo_tiene(ruta: &Path, nombre: &OsStr) -> io::Result<bool> {
    for hallado in std::fs::read_dir(carpeta_de(ruta))? {
        if hallado?.file_name() == nombre {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Si al borrar `borrada` el fichero puede dejar de abrirse con `ruta`, que ahora abre el mismo. No se
/// pierde si se comprueba que ninguno de los nombres por los que pasa `ruta`, enlace a enlace, es el que
/// se borra: el fichero tiene otro enlace duro, o `borrada` es solo un enlace. Lo que no se puede
/// comprobar cuenta como perdido.
pub fn se_pierde_al_borrar(ruta: &Path, borrada: &Path, ficha: Fichas) -> io::Result<bool> {
    let contenido = ficha(borrada)?;
    let borrada_es_un_enlace = std::fs::symlink_metadata(borrada)?.is_symlink();
    // Con un solo nombre en el disco, las dos rutas son ese nombre aunque se escriban de otra manera.
    if !borrada_es_un_enlace && contenido.nombres < NOMBRES_CON_OTRO_ENLACE_DURO {
        return Ok(true);
    }
    let Some(el_que_se_borra) = nombre_en_su_carpeta(borrada, ficha)? else {
        return Ok(true);
    };
    let mut paso = ruta.to_path_buf();
    for _ in 0..ENLACES_SEGUIDOS_MAXIMO {
        if !ficha(&paso)?.es_el_mismo_contenido(&contenido) {
            return Ok(true);
        }
        let es_un_enlace = std::fs::symlink_metadata(&paso)?.is_symlink();
        if !es_un_enlace {
            // Con el nombre que tiene en el disco, y no como se haya escrito.
            paso = std::fs::canonicalize(ruta)?;
        }
        match nombre_en_su_carpeta(&paso, ficha)? {
            Some(suyo) if suyo != el_que_se_borra => {}
            _ => return Ok(true),
        }
        if !es_un_enlace {
            return Ok(false);
        }
        paso = destino_del_enlace(&paso)?;
    }
    Ok(true)
}

/// A dónde lleva un enlace. Un destino relativo se cuenta desde la carpeta del enlace; uno absoluto la
/// sustituye.
fn destino_del_enlace(enlace: &Path) -> io::Result<PathBuf> {
    Ok(carpeta_de(enlace).join(std::fs::read_link(enlace)?))
}

/// Si `enlace` es un enlace simbólico que, siguiéndolo paso a paso, pasa por `ruta`: al borrar
/// `ruta`, dejaría de llevar a ningún sitio. Compara rutas: es para cuando el disco no numera bien los
/// ficheros, y no ve que dos llevan a la misma carpeta.
pub fn se_rompe_al_borrar(enlace: &Path, ruta: &Path) -> io::Result<bool> {
    let buscada = entrada(ruta)?;
    let mut actual = enlace.to_path_buf();
    for _ in 0..ENLACES_SEGUIDOS_MAXIMO {
        if !std::fs::symlink_metadata(&actual)?.is_symlink() {
            return Ok(false);
        }
        actual = destino_del_enlace(&actual)?;
        match entrada(&actual) {
            Ok(hallada) if hallada == buscada => return Ok(true),
            Ok(_) => {}
            // Ya estaba roto: no lo rompe este borrado.
            Err(causa) if causa.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(causa) => return Err(causa),
        }
    }
    Ok(false)
}

/// La ruta completa de `ruta` sin seguirla si ella misma es un enlace, para distinguir el enlace de
/// aquello a lo que lleva.
fn entrada(ruta: &Path) -> io::Result<PathBuf> {
    match ruta.file_name() {
        Some(nombre) if std::fs::symlink_metadata(ruta)?.is_symlink() => {
            Ok(std::fs::canonicalize(carpeta_de(ruta))?.join(nombre))
        }
        _ => std::fs::canonicalize(ruta),
    }
}

fn carpeta_de(ruta: &Path) -> &Path {
    match ruta.parent() {
        Some(carpeta) if !carpeta.as_os_str().is_empty() => carpeta,
        _ => Path::new("."),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn con_el_numero_cero_no_distingue_un_fichero_de_otro() {
        let con = |numero| Identidad { volumen: 1, numero };
        assert!(con(7).distingue());
        assert!(!con(0).distingue());
    }

    #[test]
    fn dos_nombres_del_mismo_fichero_tienen_la_misma_identidad_y_dos_copias_no() {
        let raiz = tempfile::tempdir().unwrap();
        let [uno, otro_nombre, copia] =
            ["uno", "otro-nombre", "copia"].map(|n| raiz.path().join(n));
        std::fs::write(&uno, "abc").unwrap();
        std::fs::write(&copia, "abc").unwrap();
        std::fs::hard_link(&uno, &otro_nombre).unwrap();
        let de = |ruta: &Path| ficha(ruta).unwrap();
        assert_eq!(de(&uno), de(&otro_nombre));
        assert!(de(&uno).es_el_mismo_contenido(&de(&otro_nombre)));
        assert!(!de(&uno).es_el_mismo_contenido(&de(&copia)));
        assert_eq!((de(&uno).nombres, de(&copia).nombres), (2, 1));
        assert!(ficha(&raiz.path().join("no-esta")).is_err());
    }

    #[test]
    fn son_dos_ficheros_solo_si_se_pueden_mirar_y_no_son_el_mismo() {
        let raiz = tempfile::tempdir().unwrap();
        let [uno, otro, no_esta] = ["uno", "otro", "no-esta"].map(|n| raiz.path().join(n));
        std::fs::write(&uno, "abc").unwrap();
        std::fs::write(&otro, "abc").unwrap();
        assert!(son_dos_ficheros(&uno, &otro));
        assert!(!son_dos_ficheros(&uno, &uno));
        assert!(!son_dos_ficheros(&uno, &no_esta));
    }

    /// El mismo número en otro volumen, o con otro tamaño, es otro fichero.
    #[test]
    fn el_contenido_es_el_mismo_solo_si_coincide_todo() {
        let con = |volumen, numero, bytes| Ficha {
            identidad: Identidad { volumen, numero },
            bytes,
            nombres: 1,
        };
        let una = con(1, 7, 3);
        assert!(una.es_el_mismo_contenido(&con(1, 7, 3)));
        for otra in [con(2, 7, 3), con(1, 8, 3), con(1, 7, 4)] {
            assert!(!una.es_el_mismo_contenido(&otra), "{otra:?}");
        }
        // El número 0 no es de nadie.
        for sin_numero in [con(0, 0, 3), con(1, 0, 3)] {
            assert!(!sin_numero.es_el_mismo_contenido(&sin_numero));
        }
    }

    #[test]
    fn no_se_sabe_si_es_el_mismo_sin_numero_o_si_solo_cambia_el_volumen() {
        let con = |volumen, numero, bytes| Ficha {
            identidad: Identidad { volumen, numero },
            bytes,
            nombres: 1,
        };
        let una = con(1, 7, 3);
        for dudosa in [con(0, 0, 3), con(1, 0, 3), con(2, 7, 3)] {
            assert!(una.no_se_sabe_si_es_el_mismo(&dudosa), "{dudosa:?}");
            assert!(dudosa.no_se_sabe_si_es_el_mismo(&una), "{dudosa:?}");
        }
        for sabida in [una, con(1, 8, 3), con(2, 8, 3), con(0, 0, 4), con(2, 7, 4)] {
            assert!(!una.no_se_sabe_si_es_el_mismo(&sabida), "{sabida:?}");
        }
    }

    #[test]
    fn un_fichero_con_otro_enlace_duro_no_se_pierde_al_borrar_un_nombre() {
        let raiz = tempfile::tempdir().unwrap();
        let [uno, otro_nombre] = ["uno", "otro-nombre"].map(|n| raiz.path().join(n));
        std::fs::write(&uno, "abc").unwrap();
        assert!(se_pierde_al_borrar(&uno, &uno, &ficha).unwrap());
        std::fs::hard_link(&uno, &otro_nombre).unwrap();
        assert!(!se_pierde_al_borrar(&uno, &otro_nombre, &ficha).unwrap());
        // El mismo nombre se pierde aunque el contenido tenga otro.
        assert!(se_pierde_al_borrar(&uno, &uno, &ficha).unwrap());
        // Con un solo nombre en el disco, dos rutas distintas llevan a él.
        let con_un_nombre = |ruta: &Path| {
            Ok(Ficha {
                nombres: 1,
                ..ficha(ruta)?
            })
        };
        assert!(se_pierde_al_borrar(&uno, &otro_nombre, &con_un_nombre).unwrap());
    }

    /// Dos carpetas con el mismo fichero dentro hacen de una sola vista por dos rutas, como la de otro
    /// montaje, si el disco dice de las dos lo mismo. Si no numera las carpetas, no se sabe.
    #[test]
    fn el_mismo_nombre_de_la_misma_carpeta_se_pierde_aunque_se_llegue_por_otra_ruta() {
        let raiz = tempfile::tempdir().unwrap();
        let [modelos, otra] = ["modelos", "otra"].map(|n| raiz.path().join(n));
        for carpeta in [&modelos, &otra] {
            std::fs::create_dir(carpeta).unwrap();
        }
        let [uno, visto] = [&modelos, &otra].map(|c| c.join("uno"));
        std::fs::write(&uno, "abc").unwrap();
        std::fs::hard_link(&uno, &visto).unwrap();
        std::fs::hard_link(&uno, modelos.join("duro")).unwrap();
        assert!(!se_pierde_al_borrar(&visto, &uno, &ficha).unwrap());
        let real = |ruta: &Path| std::fs::canonicalize(ruta).unwrap();
        for numero in [7, 0] {
            let con_las_carpetas_iguales = |ruta: &Path| {
                let mut suya = ficha(ruta)?;
                if [&modelos, &otra].iter().any(|c| real(c) == real(ruta)) {
                    suya.identidad.numero = numero;
                }
                Ok(suya)
            };
            let se_pierde =
                |ruta: &Path| se_pierde_al_borrar(ruta, &uno, &con_las_carpetas_iguales).unwrap();
            assert!(se_pierde(&visto), "{numero}");
            assert_eq!(se_pierde(&modelos.join("duro")), numero == 0);
        }
    }

    /// Lo que se borra es un enlace, y el fichero sigue; o es el fichero, y el enlace deja de llevar a
    /// él aunque quede otro nombre.
    #[cfg(unix)]
    #[test]
    fn borrar_un_enlace_no_pierde_el_fichero_y_borrar_el_fichero_pierde_el_enlace() {
        let raiz = tempfile::tempdir().unwrap();
        let [uno, otro_nombre, enlace] =
            ["uno", "otro-nombre", "enlace"].map(|n| raiz.path().join(n));
        std::fs::write(&uno, "abc").unwrap();
        std::os::unix::fs::symlink(&uno, &enlace).unwrap();
        assert!(!se_pierde_al_borrar(&uno, &enlace, &ficha).unwrap());
        std::fs::hard_link(&uno, &otro_nombre).unwrap();
        assert!(se_pierde_al_borrar(&enlace, &uno, &ficha).unwrap());
        assert!(!se_pierde_al_borrar(&enlace, &otro_nombre, &ficha).unwrap());
    }

    /// Lo que se abre con `/proc` está montado encima de la carpeta que tiene ese nombre en la raíz.
    #[cfg(target_os = "linux")]
    #[test]
    fn lo_montado_sobre_un_nombre_no_es_lo_que_tiene_ese_nombre_en_el_disco() {
        let es_seguro = |ruta: &Path| nombre_en_su_carpeta(ruta, &ficha).unwrap().is_some();
        assert!(!es_seguro(Path::new("/proc")));
        let raiz = tempfile::tempdir().unwrap();
        assert!(es_seguro(raiz.path()));
    }

    /// Escrito de otra manera no se sabe cuál de los de la carpeta es.
    #[cfg(windows)]
    #[test]
    fn un_nombre_que_la_carpeta_no_tiene_escrito_asi_no_es_seguro() {
        let raiz = tempfile::tempdir().unwrap();
        std::fs::write(raiz.path().join("ñandú"), "abc").unwrap();
        let es_seguro = |nombre: &str| {
            nombre_en_su_carpeta(&raiz.path().join(nombre), &ficha)
                .unwrap()
                .is_some()
        };
        assert!(es_seguro("ñandú") && !es_seguro("ÑANDÚ"));
    }

    /// Windows las trata igual aunque no sean ASCII.
    #[cfg(windows)]
    #[test]
    fn unas_mayusculas_que_no_son_ascii_llevan_al_mismo_fichero() {
        let raiz = tempfile::tempdir().unwrap();
        std::fs::write(raiz.path().join("ñandú"), "abc").unwrap();
        let con = |nombre: &str| ficha(&raiz.path().join(nombre)).unwrap();
        assert_eq!(con("ñandú"), con("ÑANDÚ"));
    }

    #[cfg(unix)]
    #[test]
    fn un_enlace_pasa_por_cada_paso_de_su_cadena_y_por_ningun_otro() {
        use std::os::unix::fs::symlink;
        let raiz = tempfile::tempdir().unwrap();
        let [de_verdad, medio, enlace, otro_nombre, roto] =
            ["de-verdad", "medio", "enlace", "otro-nombre", "roto"].map(|n| raiz.path().join(n));
        std::fs::write(&de_verdad, "abc").unwrap();
        std::fs::hard_link(&de_verdad, &otro_nombre).unwrap();
        symlink("de-verdad", &medio).unwrap();
        symlink(&medio, &enlace).unwrap();
        symlink("no-esta", &roto).unwrap();
        let pasa = |enlace: &Path, ruta: &Path| se_rompe_al_borrar(enlace, ruta).unwrap();
        assert!(pasa(&enlace, &medio) && pasa(&enlace, &de_verdad) && pasa(&medio, &de_verdad));
        assert!(!pasa(&medio, &enlace));
        assert!(!pasa(&enlace, &otro_nombre));
        assert!(!pasa(&roto, &de_verdad));
        // También se pierde si lo que se borra es un enlace de en medio.
        let se_pierde = |ruta: &Path| se_pierde_al_borrar(ruta, &medio, &ficha).unwrap();
        assert!(se_pierde(&enlace) && se_pierde(&medio));
        assert!(!se_pierde(&de_verdad) && !se_pierde(&otro_nombre));
        assert!(!pasa(&de_verdad, &de_verdad));
    }
}
