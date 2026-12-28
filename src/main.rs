//! Programator: arnés que convierte un modelo local en un agente del canal.
//!
//! El ejecutable solo reparte: las órdenes que no arrancan el ciclo las atiende
//! [`ordenes_sin_ciclo`], y el ciclo del agente (arranque, preparación de la carpeta y vigilancia
//! del canal) lo lleva [`ciclo_del_agente`]. Sus módulos son del ejecutable, no de la biblioteca:
//! cuentan en la terminal lo que deciden los módulos de `programator`.

mod ciclo_del_agente;
mod ordenes_sin_ciclo;

use programator::argumentos;
use programator::arranque;
use programator::config::NOMBRE_DEL_FICHERO_DE_CONFIGURACION;
use std::path::PathBuf;

/// La versión del paquete, para no escribirla a mano en dos sitios.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// El código de salida de una orden mal escrita: el 2 que usan las herramientas de línea de
/// órdenes para «uso incorrecto», distinto del 1 de un fallo al ejecutar.
const CODIGO_DE_USO_INCORRECTO: i32 = 2;

/// El código de salida de una orden que falló al ejecutarse: el 1 de fallo general, la convención
/// de las herramientas de línea de órdenes que acompaña al 2 de arriba.
const CODIGO_DE_FALLO: i32 = 1;

/// El propio ejecutable, tal como lo ve el sistema aunque se haya movido o sustituido mientras
/// corre: «this file is a symbolic link containing the actual pathname of the executed command»
/// (<https://man7.org/linux/man-pages/man5/proc_pid_exe.5.html>). Lanzado desde el hijo recién
/// creado, `/proc/self` es él, que todavía es Programator. Es el vigía de las órdenes en Linux.
#[cfg(target_os = "linux")]
const ESTE_EJECUTABLE: &str = "/proc/self/exe";

fn main() {
    // Antes de lanzar nada: un ejecutable dañado no puede dejar el programa parado tras un cuadro
    // de Windows. Lo heredan los procesos que lance, también el ayudante del aislamiento.
    programator::plataforma::cuadros_de_error::quitar();
    // En Linux, cada orden que lance Programator va con su vigía (`arbol_de_procesos::vigia`): no
    // sobrevive a Programator y nada de lo que lance escapa del corte.
    #[cfg(target_os = "linux")]
    programator::arbol_de_procesos::vigilar_las_ordenes_con(PathBuf::from(ESTE_EJECUTABLE));
    // Tal como los da el sistema: el lanzador ligado recibe así la ruta del motor, que en Linux
    // puede no ser UTF-8 (`argumentos::interpretar_crudos`).
    let crudos = std::env::args_os().skip(1).collect();
    let Some(orden) = ordenes_sin_ciclo::atender(argumentos::interpretar_crudos(crudos)) else {
        return;
    };
    if let Err(fallo) = ciclo_del_agente::ejecutar(orden) {
        eprintln!("{}", arranque::mensaje_fallo_arranque(&fallo));
        std::process::exit(CODIGO_DE_FALLO);
    }
}

/// `programator.toml`, junto al ejecutable: el único sitio donde se busca.
fn ruta_de_la_configuracion() -> PathBuf {
    directorio_del_ejecutable().join(NOMBRE_DEL_FICHERO_DE_CONFIGURACION)
}

fn directorio_del_ejecutable() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}
