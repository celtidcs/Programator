//! Las órdenes de la línea de órdenes que no arrancan el ciclo del agente: la ayuda, la versión,
//! los errores de uso, el lanzador aislado, el banco y la revisión de modelos. Cada una hace lo
//! suyo y termina; las del ciclo se devuelven a `main` sin tocar.

mod banco;
mod listas_del_motor;
mod motor;
mod revision;

use crate::{CODIGO_DE_USO_INCORRECTO, VERSION};
use programator::aislamiento::Exigencia;
use programator::aislamiento_linux::procesos::ReglasDeProcesos;
use programator::aislamiento_linux::ReglasDeFicheros;
use programator::arbol_de_procesos::{self, vigia};
use programator::argumentos::{self, Orden};
use programator::arranque;
use programator::ayudante_aislado;
use std::path::Path;

/// Atiende la orden si no es del ciclo. Devuelve la orden cuando sí lo es (`--diagnostico` o el
/// ciclo normal), para que la ejecute `main`; `None` cuando ya está atendida. Las que fallan
/// terminan el proceso con su código de salida.
pub(crate) fn atender(orden: Orden) -> Option<Orden> {
    match orden {
        Orden::LanzarAislado {
            reglas,
            procesos,
            encierro,
            exigencia,
            orden,
        } => lanzar_aislado(&orden, &reglas, &procesos, encierro.as_ref(), exigencia),
        Orden::VigilarOrden {
            padre,
            aviso,
            orden,
        } => vigilar_orden(padre, aviso.as_deref(), &orden),
        Orden::LanzarLigado {
            padre,
            aviso,
            orden,
        } => lanzar_ligado(padre, aviso.as_deref(), &orden),
        Orden::Ayuda => {
            // `print!`, no `println!`: `texto_de_ayuda` ya termina en salto de línea, y
            // `println!` añadiría uno más, dejando una línea en blanco de sobra al final.
            print!("{}", argumentos::texto_de_ayuda(VERSION));
        }
        Orden::Version => println!("{}", arranque::mensaje_version(VERSION)),
        Orden::NoEntendido(cual) => {
            eprintln!("{}", arranque::mensaje_argumento_no_entendido(&cual));
            std::process::exit(CODIGO_DE_USO_INCORRECTO);
        }
        Orden::FaltaValor(cual) => {
            eprintln!("{}", arranque::mensaje_argumento_falta_valor(&cual));
            std::process::exit(CODIGO_DE_USO_INCORRECTO);
        }
        Orden::BancoInforme { resultados } => banco::rehacer_el_informe(Path::new(&resultados)),
        Orden::Banco { carpeta, modelo } => banco::ejecutar(Path::new(&carpeta), modelo.as_deref()),
        Orden::BancoComprobar { tanda } => banco::comprobar(Path::new(&tanda)),
        Orden::BancoComparar { tanda_a, tanda_b } => {
            banco::comparar(Path::new(&tanda_a), Path::new(&tanda_b))
        }
        Orden::RegistroAnotar { tanda } => banco::anotar_en_el_registro(Path::new(&tanda)),
        Orden::RevisionBuscar => revision::buscar(),
        Orden::Modelos => revision::modelos(),
        Orden::RevisionProponer => revision::proponer(),
        Orden::RetirarModelo { fichero } => revision::retirar(&fichero),
        Orden::DescargarModelo {
            repositorio,
            fichero,
        } => revision::descargar(&repositorio, &fichero),
        Orden::ComprobarMotor { binario, modelo } => {
            motor::comprobar(Path::new(&binario), Path::new(&modelo))
        }
        Orden::MotorAnterior => motor::volver_al_anterior(),
        Orden::ListasDelMotor { fuentes } => listas_del_motor::escribir(Path::new(&fuentes)),
        orden @ (Orden::Diagnostico { .. } | Orden::Ejecutar { .. }) => return Some(orden),
    }
    None
}

/// `--vigilar-orden`: hace de vigía de la orden y sale con su código. Si no pudo lanzarla, lo dice
/// en el aviso, que es lo que mira Programator, y en la salida de errores.
fn vigilar_orden(padre: u32, aviso: Option<&Path>, orden: &[String]) -> ! {
    match vigia::vigilar(padre, aviso, orden) {
        Ok(codigo) => std::process::exit(codigo),
        Err(motivo) => no_se_lanzo(aviso, &motivo),
    }
}

/// `--lanzar-ligado`: se sustituye por la orden ligada a su padre. Solo vuelve si no pudo, y
/// entonces lo dice como el vigía, para que quien la lanzó sepa que no se lanzó.
fn lanzar_ligado(padre: u32, aviso: Option<&Path>, orden: &[std::ffi::OsString]) -> ! {
    let motivo = arbol_de_procesos::ligado::lanzar_ligado(padre, orden);
    no_se_lanzo(aviso, &motivo)
}

/// El vigía o el lanzador ligado no lanzaron la orden: lo escriben en el aviso, si lo hay, y en la
/// salida de errores, y salen con [`vigia::CODIGO_SIN_LANZAR`].
fn no_se_lanzo(aviso: Option<&Path>, motivo: &str) -> ! {
    if let Some(aviso) = aviso {
        arbol_de_procesos::aviso::avisar(aviso, motivo);
    }
    eprintln!("{}", vigia::mensaje_sin_lanzar(motivo));
    std::process::exit(vigia::CODIGO_SIN_LANZAR);
}

/// `--lanzar-aislado`: lanza la orden con el aislamiento y sale con su código.
fn lanzar_aislado(
    orden: &[String],
    reglas: &ReglasDeFicheros,
    procesos: &ReglasDeProcesos,
    encierro: Option<&ayudante_aislado::EncierroDeWindows>,
    exigencia: Exigencia,
) -> ! {
    match ayudante_aislado::lanzar_aislado(orden, reglas, procesos, encierro, exigencia) {
        Ok(codigo) => std::process::exit(codigo),
        Err(motivo) => {
            eprintln!("{}", ayudante_aislado::mensaje_del_fallo(&motivo));
            std::process::exit(ayudante_aislado::CODIGO_AISLAMIENTO_FALLIDO);
        }
    }
}
