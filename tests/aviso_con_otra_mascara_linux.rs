//! En Linux, la carpeta de cada aviso de las órdenes (`arbol_de_procesos::aviso`) se comprueba de
//! verdad después de crearla: con una máscara de usuario que le deja otros permisos, no se usa.
//!
//! La máscara es del proceso entero y cambiarla aquí afectaría a las demás pruebas, así que hace de
//! Programator otro proceso de esta misma prueba (`hace_de_programator_con_otra_mascara`, con la
//! variable [`VARIABLE_DEL_PAPEL`]), como `avisos_por_senal_linux.rs`: solo ese proceso cambia su
//! máscara, pide un aviso y dice qué le dieron.

#![cfg(target_os = "linux")]

use std::process::Command;

/// La variable que convierte a este proceso de prueba en el Programator de mentira; su valor es la
/// máscara, en octal.
const VARIABLE_DEL_PAPEL: &str = "PROGRAMATOR_PRUEBA_AVISO_MASCARA";

/// Lo que escribe el Programator de mentira delante de lo que le dieron.
const MARCA: &str = "AVISO_CON_LA_MASCARA=";

/// El papel de Programator: solo hace algo cuando lo lanza otra prueba.
#[test]
fn hace_de_programator_con_otra_mascara() {
    let Some(valor) = std::env::var_os(VARIABLE_DEL_PAPEL) else {
        return;
    };
    let mascara = u32::from_str_radix(valor.to_str().unwrap(), 8).unwrap();
    nix::sys::stat::umask(nix::sys::stat::Mode::from_bits_truncate(mascara));
    match programator::arbol_de_procesos::aviso::Aviso::nuevo() {
        Ok(aviso) => println!("{MARCA}OK {}", aviso.ruta().display()),
        Err(error) => println!("{MARCA}ERR {error}"),
    }
}

/// Lo que le dieron al Programator de mentira con la máscara `mascara` (en octal).
fn con_la_mascara(mascara: &str) -> String {
    let salida = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "hace_de_programator_con_otra_mascara",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(VARIABLE_DEL_PAPEL, mascara)
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&salida.stdout).to_string();
    // Con un solo hilo, libtest escribe «test <nombre> ... » delante, en la misma línea.
    texto
        .lines()
        .find_map(|linea| linea.find(MARCA).map(|inicio| &linea[inicio..]))
        .unwrap_or("SIN_RESULTADO")
        .to_string()
}

/// Con una máscara que quita la lectura al dueño (0400), la carpeta queda 0300: el dueño puede
/// crear el fichero dentro, pero no son los permisos que pide la comprobación.
#[test]
fn con_una_mascara_que_quita_la_lectura_el_aviso_no_se_da() {
    let linea = con_la_mascara("400");
    assert!(linea.starts_with(&format!("{MARCA}ERR")), "{linea}");
}

/// Con una máscara que lo quita todo (0777), la carpeta queda 0000: el error es el de la carpeta
/// con otros permisos, no el del fichero que no se pudo crear dentro.
#[test]
fn con_una_mascara_que_lo_quita_todo_el_error_es_el_de_la_carpeta() {
    let linea = con_la_mascara("777");
    assert!(linea.starts_with(&format!("{MARCA}ERR")), "{linea}");
    assert!(linea.contains("permisos"), "{linea}");
}
