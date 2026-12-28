//! Qué fallos quieren decir que un ejecutable, o una de sus bibliotecas, está dañado o falta, y
//! cómo se cuenta. Solo mira los códigos y lo que escribió el cargador: no abre ningún fichero.

use std::path::Path;

/// Por qué no se lanzó un programa. Lo que dice Windows de un ejecutable dañado no lo entiende
/// quien lo lee («%1 no es una aplicación Win32 válida»): se dice qué pasa y se deja solo el número.
pub fn motivo_de_no_lanzarse(causa: &std::io::Error) -> String {
    match causa.raw_os_error() {
        Some(codigo) if es_de_un_ejecutable_danado(codigo) => format!(
            "el fichero está dañado o incompleto, o es de otro tipo de procesador (error \
             {codigo}){SI_ES_UN_GUION}"
        ),
        _ => causa.to_string(),
    }
}

/// Lo que se añade en Linux: un guion propio puesto como motor da el mismo error si no dice qué
/// intérprete lo ejecuta.
#[cfg(not(windows))]
const SI_ES_UN_GUION: &str = "; si es un guion, tiene que empezar por «#!»";
/// En Windows un guion se reconoce por su extensión.
#[cfg(windows)]
const SI_ES_UN_GUION: &str = "";

/// Los dos errores con que Windows no lanza un fichero que no entiende como ejecutable:
/// `ERROR_BAD_EXE_FORMAT` y `ERROR_EXE_MACHINE_TYPE_MISMATCH`
/// (<https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes--0-499->).
#[cfg(windows)]
fn es_de_un_ejecutable_danado(codigo: i32) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_BAD_EXE_FORMAT, ERROR_EXE_MACHINE_TYPE_MISMATCH};
    [ERROR_BAD_EXE_FORMAT, ERROR_EXE_MACHINE_TYPE_MISMATCH]
        .iter()
        .any(|error| u32::try_from(codigo) == Ok(*error))
}

/// `ENOEXEC`, «Exec format error»
/// (<https://man7.org/linux/man-pages/man3/errno.3.html>).
#[cfg(not(windows))]
fn es_de_un_ejecutable_danado(codigo: i32) -> bool {
    codigo == nix::errno::Errno::ENOEXEC as i32
}

/// Si `codigo` es de un programa que no llegó a empezar porque le falta una biblioteca, o porque
/// una está dañada o no es la suya. En Windows son los códigos con que lo termina el cargador: los de
/// la lista de Microsoft que dicen que una imagen no se encuentra, no es válida o está dañada
/// (<https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/596a1078-e883-4972-9bbc-49e60bebca55>).
/// Entra también el de una biblioteca vacía, `STATUS_INVALID_FILE_FOR_SECTION` («{Bad File} The
/// attributes of the specified mapping file for a section of memory cannot be read.», en esa lista).
/// No entra `STATUS_DLL_INIT_FAILED`: la biblioteca está bien y lo que falla es su arranque.
#[cfg(windows)]
pub fn le_faltan_bibliotecas(codigo: Option<i32>) -> bool {
    use windows_sys::Win32::Foundation::{
        STATUS_DLL_NOT_FOUND, STATUS_ENTRYPOINT_NOT_FOUND, STATUS_IMAGE_CHECKSUM_MISMATCH,
        STATUS_INVALID_FILE_FOR_SECTION, STATUS_INVALID_IMAGE_FORMAT, STATUS_INVALID_IMAGE_HASH,
        STATUS_INVALID_IMAGE_LE_FORMAT, STATUS_INVALID_IMAGE_NE_FORMAT,
        STATUS_INVALID_IMAGE_NOT_MZ, STATUS_INVALID_IMAGE_PROTECT, STATUS_INVALID_IMAGE_WIN_16,
        STATUS_INVALID_IMAGE_WIN_32, STATUS_INVALID_IMAGE_WIN_64, STATUS_INVALID_IMPORT_OF_NON_DLL,
        STATUS_ORDINAL_NOT_FOUND,
    };
    codigo.is_some_and(|codigo| {
        [
            STATUS_DLL_NOT_FOUND,
            STATUS_ENTRYPOINT_NOT_FOUND,
            STATUS_ORDINAL_NOT_FOUND,
            STATUS_INVALID_FILE_FOR_SECTION,
            STATUS_INVALID_IMAGE_FORMAT,
            STATUS_INVALID_IMAGE_NOT_MZ,
            STATUS_INVALID_IMAGE_PROTECT,
            STATUS_INVALID_IMAGE_NE_FORMAT,
            STATUS_INVALID_IMAGE_LE_FORMAT,
            STATUS_INVALID_IMAGE_WIN_16,
            STATUS_INVALID_IMAGE_WIN_32,
            STATUS_INVALID_IMAGE_WIN_64,
            STATUS_IMAGE_CHECKSUM_MISMATCH,
            STATUS_INVALID_IMAGE_HASH,
            STATUS_INVALID_IMPORT_OF_NON_DLL,
        ]
        .contains(&codigo)
    })
}

/// El código con que termina en Linux un programa al que el cargador no le encuentra una
/// biblioteca. Medido el 28/12/2026 en Ubuntu con un programa sin una de las suyas («error while
/// loading shared libraries»).
#[cfg(not(windows))]
const CODIGO_DEL_CARGADOR: i32 = 127;

/// Si `codigo` es de un programa que no llegó a empezar porque le falta una biblioteca, o porque
/// una está dañada o no es la suya.
#[cfg(not(windows))]
pub fn le_faltan_bibliotecas(codigo: Option<i32>) -> bool {
    codigo == Some(CODIGO_DEL_CARGADOR)
}

/// De aquí en adelante, el código que dan el vigía o una shell es de una señal: es este más su número
/// (`arbol_de_procesos::vigia::codigo_de_salida`).
#[cfg(not(windows))]
const BASE_DEL_CODIGO_POR_SENAL: i32 = 128;

/// Si `codigo` es de un programa que murió al leer un trozo que falta de un fichero que tenía asignado
/// en memoria: `SIGBUS`, «accessing a portion of a memory mapping that lies beyond the end of the file»
/// (<https://man7.org/linux/man-pages/man2/mmap.2.html>). Así muere en Linux un `llama-server` con una
/// de sus bibliotecas cortada, si queda lo bastante para que el cargador la acepte. **Solo dice que es
/// de sus bibliotecas si aún no abrió ningún modelo**, que también se asigna en memoria.
#[cfg(not(windows))]
pub fn le_falta_un_trozo_de_un_fichero(codigo: Option<i32>) -> bool {
    codigo == Some(BASE_DEL_CODIGO_POR_SENAL + nix::sys::signal::Signal::SIGBUS as i32)
}

/// En Windows no se distingue: una biblioteca cortada la rechaza el cargador
/// ([`le_faltan_bibliotecas`]).
#[cfg(windows)]
pub fn le_falta_un_trozo_de_un_fichero(_codigo: Option<i32>) -> bool {
    false
}

/// Cómo dice el cargador de Linux que una biblioteca del sistema es más antigua de lo que pide el
/// programa: «version `%s' not found (required by %s)»
/// (<https://github.com/bminor/glibc/blob/master/elf/dl-version.c>). Delante van el programa y la
/// biblioteca, cada uno con su «: ». Sale con el código 1, que no dice nada por sí solo.
const PRINCIPIO_DE_LA_VERSION_QUE_FALTA: &str = ": version `";
const FINAL_DE_LA_VERSION_QUE_FALTA: &str = "' not found (required by ";
const DETRAS_DE_CADA_NOMBRE: &str = ": ";
const PRINCIPIO_DE_UNA_RUTA_ENTERA: char = '/';

/// Lo que escribió el cargador en `errores` si `programa`, tal como se lanzó, no empezó porque una
/// biblioteca del sistema es más antigua de lo que pide. No cuenta la línea en que un programa que sí
/// empezó dice, con esas mismas palabras, que no pudo cargar un módulo del que prescinde: `llama-server`
/// la puede escribir también al leer sus opciones, antes de rechazar una.
pub fn lo_que_falta_en_el_sistema<'a>(errores: &'a str, programa: &Path) -> Option<&'a str> {
    errores.lines().map(str::trim).find(|linea| {
        linea
            .split_once(PRINCIPIO_DE_LA_VERSION_QUE_FALTA)
            .is_some_and(|(delante, resto)| {
                resto.contains(FINAL_DE_LA_VERSION_QUE_FALTA)
                    && delante
                        .split_once(DETRAS_DE_CADA_NOMBRE)
                        .is_some_and(|(_, biblioteca)| {
                            la_firma_un_programa(linea, programa)
                                || !biblioteca.contains(DETRAS_DE_CADA_NOMBRE)
                        })
            })
    })
}

/// Si `linea` empieza por una ruta entera, que puede ser la del motor que lanza un guion puesto en su
/// lugar, o por la de `programa`. Las del registro del motor empiezan por la hora o por una función. Una
/// que no empieza por ninguna de las dos vale si delante solo lleva dos nombres.
fn la_firma_un_programa(linea: &str, programa: &Path) -> bool {
    linea.starts_with(PRINCIPIO_DE_UNA_RUTA_ENTERA)
        || linea
            .strip_prefix(programa.to_string_lossy().as_ref())
            .is_some_and(|resto| resto.starts_with(DETRAS_DE_CADA_NOMBRE))
}

/// Si `codigo` es de un programa que Windows cortó por un error, como un acceso no permitido a la
/// memoria, y no uno que eligió él: un `NTSTATUS` con la gravedad `STATUS_SEVERITY_ERROR` y los
/// bits C y N a cero, que son los cuatro bits altos
/// (<https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/87fba13e-bf06-450e-83b1-9241dc81e781>).
/// Así no cuenta un `exit(-1)`, que los tiene todos a uno.
#[cfg(windows)]
pub fn murio_de_golpe(codigo: Option<i32>) -> bool {
    /// Los bits que quedan debajo de la gravedad, C y N.
    const BITS_DE_LO_DEMAS: u32 = 28;
    /// La gravedad de error, con C y N a cero.
    const ERROR_DE_MICROSOFT: u32 = 0b1100;
    codigo.is_some_and(|codigo| {
        u32::from_ne_bytes(codigo.to_ne_bytes()) >> BITS_DE_LO_DEMAS == ERROR_DE_MICROSOFT
    })
}

/// Si `codigo` es de un programa que murió por una señal, como un acceso no permitido a la memoria:
/// sin código o, si lo dice el vigía o una shell, 128 más el número de la señal
/// (`arbol_de_procesos::vigia::codigo_de_salida`).
#[cfg(not(windows))]
pub fn murio_de_golpe(codigo: Option<i32>) -> bool {
    codigo.is_none_or(|codigo| codigo > BASE_DEL_CODIGO_POR_SENAL)
}

/// Ejecutables dañados de verdad, también para las pruebas de quien los lanza.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use std::path::{Path, PathBuf};

    /// Lo que se deja del ejecutable cortado: su cabecera entera no cabe.
    const BYTES_DEL_CORTADO: usize = 300;
    /// La cabecera de MS-DOS, que se respeta: lo que va detrás se pone a cero
    /// (<https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>).
    #[cfg(windows)]
    const CABECERA_DE_MSDOS: usize = 64;
    /// Lo que se pone a cero detrás de la cabecera de MS-DOS: cubre la firma y la cabecera PE.
    #[cfg(windows)]
    const BYTES_A_CERO: usize = 1000;

    /// Un ejecutable con la cabecera a cero.
    #[cfg(windows)]
    fn los_de_este_sistema(sano: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
        let mut a_cero = sano.to_vec();
        a_cero[CABECERA_DE_MSDOS..CABECERA_DE_MSDOS + BYTES_A_CERO].fill(0);
        vec![("a-cero", a_cero)]
    }

    /// Uno vacío, uno con solo la firma y uno entero de otro procesador: el byte bajo de
    /// `e_machine` cambiado por el de `EM_S390`
    /// (<https://man7.org/linux/man-pages/man5/elf.5.html>).
    #[cfg(not(windows))]
    fn los_de_este_sistema(sano: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
        const SITIO_DEL_PROCESADOR: usize = 18;
        const EM_S390: u8 = 22;
        let mut de_otro_procesador = sano.to_vec();
        de_otro_procesador[SITIO_DEL_PROCESADOR] = EM_S390;
        vec![
            ("vacio", Vec::new()),
            ("solo-la-firma", sano[..4].to_vec()),
            ("de-otro-procesador", de_otro_procesador),
        ]
    }

    /// Un `llama-server` cortado, uno con cuatro bytes de texto y los propios de cada sistema, cada
    /// uno en su subcarpeta de `carpeta`. Salen del propio ejecutable de las pruebas.
    pub(crate) fn ejecutables_danados(carpeta: &Path) -> Vec<PathBuf> {
        let sano = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let mut danados = los_de_este_sistema(&sano);
        danados.push(("cortado", sano[..BYTES_DEL_CORTADO].to_vec()));
        danados.push(("texto", b"b100".to_vec()));
        danados
            .into_iter()
            .map(|(nombre, contenido)| {
                let subcarpeta = carpeta.join(nombre);
                std::fs::create_dir(&subcarpeta).unwrap();
                let ruta = subcarpeta.join(format!(
                    "llama-server{}",
                    crate::plataforma::EXTENSION_DE_LOS_EJECUTABLES
                ));
                std::fs::write(&ruta, contenido).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&ruta, std::fs::Permissions::from_mode(0o755))
                        .unwrap();
                }
                ruta
            })
            .collect()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_ejecutable_danado_se_dice_sin_el_texto_del_sistema() {
        let danado = if cfg!(windows) { 193 } else { 8 };
        let dicho = motivo_de_no_lanzarse(&std::io::Error::from_raw_os_error(danado));
        assert!(dicho.contains("dañado o incompleto"), "{dicho}");
        assert!(dicho.contains(&format!("(error {danado})")), "{dicho}");
        assert_eq!(dicho.contains("empezar por «#!»"), cfg!(not(windows)));

        let sin_permiso = std::io::Error::from_raw_os_error(if cfg!(windows) { 5 } else { 13 });
        assert_eq!(
            motivo_de_no_lanzarse(&sin_permiso),
            sin_permiso.to_string(),
            "otro fallo se cuenta como lo dice el sistema"
        );
    }

    #[test]
    fn el_codigo_del_cargador_se_distingue_de_una_salida_normal() {
        #[cfg(windows)]
        let del_cargador = [
            0xC000_0135_u32,
            0xC000_0139,
            0xC000_0138,
            0xC000_007B,
            0xC000_012F,
            // Una biblioteca vacía.
            0xC000_0020,
            // Una muy cortada.
            0xC000_0130,
            0xC000_011B,
            0xC000_012E,
            0xC000_0131,
            0xC000_0359,
            0xC000_035A,
            0xC000_0221,
            0xC000_0428,
            0xC000_036F,
        ]
        .map(|codigo| i32::from_ne_bytes(codigo.to_ne_bytes()));
        #[cfg(not(windows))]
        let del_cargador = [127];
        for codigo in del_cargador {
            assert!(le_faltan_bibliotecas(Some(codigo)), "{codigo:#x}");
        }
        for otro in [None, Some(0), Some(1), Some(125)] {
            assert!(!le_faltan_bibliotecas(otro), "{otro:?}");
        }
    }

    /// SIGBUS es el 7 en Linux; las demás señales no dicen nada de un fichero.
    #[test]
    #[cfg(target_os = "linux")]
    fn el_que_muere_por_un_fichero_cortado_se_distingue_de_las_demas_senales() {
        assert!(le_falta_un_trozo_de_un_fichero(Some(128 + 7)));
        for otro in [None, Some(0), Some(7), Some(127), Some(128 + 6), Some(139)] {
            assert!(!le_falta_un_trozo_de_un_fichero(otro), "{otro:?}");
        }
    }

    #[test]
    fn se_reconoce_lo_que_el_cargador_no_encuentra_en_el_sistema() {
        let linea =
            "llama-server: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.99' not found \
                     (required by llama-server)";
        assert_eq!(
            lo_que_falta_en_el_sistema(&format!("otra\n{linea}\n"), Path::new("llama-server")),
            Some(linea)
        );
        for otra in [
            "",
            "version: 1.2.0-dev (build 13368, commit 7b923e60a)",
            "error: model version `3' not supported",
            "a: b: version `3' not supported",
            "a: version `3' not found (required by b)",
            "/opt/motor/a: version `3' not found (required by b)",
            "/opt/motor/llama-server: b: version `3' not supported",
        ] {
            assert_eq!(
                lo_que_falta_en_el_sistema(otra, Path::new("/opt/motor/llama-server")),
                None,
                "{otra}"
            );
        }
    }

    /// Con el programa en una carpeta con espacios, y también si quien pide la versión es una de sus
    /// bibliotecas, que falla igual al empezar.
    #[test]
    fn la_linea_del_cargador_se_reconoce_con_cualquier_ruta() {
        for linea in [
            "/opt/mis motores/llama-server: /opt/mis motores/libf.so: version `V1' not found \
             (required by /opt/mis motores/llama-server)",
            "/opt/m/llama-server: /lib/libc.so.6: version `GLIBC_2.99' not found (required by \
             /opt/m/libggml-base.so)",
        ] {
            assert_eq!(
                lo_que_falta_en_el_sistema(linea, Path::new("/otro/guion.sh")),
                Some(linea)
            );
        }
    }

    /// Con «: » en las rutas no se sabe dónde acaba cada nombre: la dice el programa que se lanzó.
    #[test]
    fn la_linea_del_cargador_se_reconoce_con_dos_puntos_en_las_rutas() {
        let linea =
            "mi: motor/llama-server: mi: motor/libf.so: version `V1' not found (required by \
                     mi: motor/llama-server)";
        let falta = |programa| lo_que_falta_en_el_sistema(linea, Path::new(programa));
        assert_eq!(falta("mi: motor/llama-server"), Some(linea));
        assert_eq!(falta("mi: motor/llama"), None);
        // Un guion que lanza el motor de verdad: firma el motor, no lo que se lanzó.
        let del_guion =
            "/opt/mi: motor/el-de-verdad: /opt/mi: motor/libf.so: version `V1' not found \
                         (required by /opt/mi: motor/el-de-verdad)";
        let guion = Path::new("/opt/mi: motor/llama-server");
        assert_eq!(
            lo_que_falta_en_el_sistema(del_guion, guion),
            Some(del_guion)
        );
    }

    /// Lo escribe b13368 al no poder cargar un módulo, y sigue sin él: ya había empezado.
    #[test]
    fn un_modulo_que_el_motor_no_puede_cargar_no_es_que_no_empezara() {
        let linea = "0.00.007.988 E load_backend: failed to load /opt/motor/libggml-cuda.so: \
                     /opt/motor/libf.so: version `V1' not found (required by \
                     /opt/motor/libggml-cuda.so)";
        let sin_marca = linea.split_once(" E ").map_or("", |(_, resto)| resto);
        for otra in [linea, sin_marca] {
            assert_eq!(
                lo_que_falta_en_el_sistema(otra, Path::new("/opt/motor/llama-server")),
                None,
                "{otra}"
            );
        }
    }

    #[test]
    fn el_que_muere_de_golpe_se_distingue_del_que_sale_con_un_error() {
        #[cfg(windows)]
        let de_golpe = [0xC000_0005_u32, 0xC000_0409, 0xC000_001D]
            .map(|codigo| Some(i32::from_ne_bytes(codigo.to_ne_bytes())));
        #[cfg(not(windows))]
        let de_golpe = [None, Some(128 + 11), Some(128 + 6)];
        for codigo in de_golpe {
            assert!(murio_de_golpe(codigo), "{codigo:?}");
        }
        #[cfg(windows)]
        assert!(!murio_de_golpe(Some(-1)));
        for codigo in [0, 1, 2, 3, 125] {
            assert!(!murio_de_golpe(Some(codigo)), "{codigo}");
        }
    }
}
