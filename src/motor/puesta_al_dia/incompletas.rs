//! Las descargas que dejó incompletas la 1.6.0: con su ficha y con el motor en la raíz, pero con
//! parte del paquete todavía en la subcarpeta en que viene.
//!
//! La 1.6.0 subía los ficheros en el orden del sistema de ficheros y pasaba por alto los enlaces
//! cuyo destino ya había subido. En Linux, donde las bibliotecas traen enlaces en cadena
//! (`libggml.so` → `libggml.so.1` → `libggml.so.1.3.0`), los dejaba en la subcarpeta, y sin ellos
//! `llama-server` no arranca. Además, si una bajada se cortaba al subir los ficheros, la siguiente
//! veía el motor en la raíz y no subía lo que faltaba: el paquete se quedaba entero en la
//! subcarpeta, también con su motor. Y solo subía la carpeta del motor: el paquete de las bibliotecas
//! de CUDA para Linux trae la suya (`cudart-llama-b13368-…/`, con `libcudart.so.12` y otras dos), y
//! se quedaban abajo. `libggml-cuda.so` las busca a su lado, así que, si el sistema no las tiene, el
//! motor funciona sin la tarjeta.
//!
//! Por eso, lo que delata a una incompleta es una subcarpeta con un enlace roto, con el motor o con
//! una biblioteca `.so`: el motor vive suelto en su carpeta, y al adoptarlo no se mueven las
//! subcarpetas. Otro fichero en una subcarpeta no la delata: un paquete puede traer los suyos. Una
//! descarga nueva no deja nada de eso ([`subir_las_bibliotecas`] y [`quitar_los_restos`]). Los
//! paquetes de Windows no traen subcarpetas.

use std::path::{Path, PathBuf};

use super::carpetas::{
    carpeta_de_la_descarga, es_una_carpeta_de_verdad, nombre_del_motor_en_este_sistema,
};
use super::descarga::PROFUNDIDAD_DE_LA_BUSQUEDA;
use super::ficheros_del_motor::{subir, DiscoDeVerdad};
use super::sin_arrancar;
use crate::error::Resultado;
use crate::ficheros;
use crate::motor::compilacion::NumeroDeCompilacion;
use crate::motor::ficha::ruta_de_la_ficha;

/// Si `ruta` es un enlace que no lleva a ninguna parte.
fn es_un_enlace_roto(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok_and(|datos| datos.is_symlink()) && !ruta.exists()
}

/// Si `nombre` es el de una biblioteca compartida de Linux, con versión o sin ella: `libggml.so`,
/// `libcudart.so.12`.
fn es_el_de_una_biblioteca(nombre: &str) -> bool {
    nombre.ends_with(".so") || nombre.contains(".so.")
}

/// Si `ruta`, dentro de una subcarpeta, es un resto del paquete: un enlace roto, el motor o una
/// biblioteca.
fn es_un_resto(ruta: &Path) -> bool {
    let nombre = ruta.file_name().unwrap_or_default().to_string_lossy();
    es_un_enlace_roto(ruta)
        || (ruta.is_file()
            && (nombre == nombre_del_motor_en_este_sistema().as_str()
                || es_el_de_una_biblioteca(&nombre)))
}

/// Las subcarpetas de `carpeta` con restos del paquete, hasta la profundidad en que se busca el
/// motor. No se sigue ningún enlace a otra carpeta.
fn subcarpetas_con_restos(carpeta: &Path) -> Vec<PathBuf> {
    let mut con_restos = Vec::new();
    let mut nivel = vec![carpeta.to_path_buf()];
    for _ in 0..PROFUNDIDAD_DE_LA_BUSQUEDA {
        nivel = nivel
            .iter()
            .flat_map(|una| ficheros::entradas(una).unwrap_or_default())
            .filter(|entrada| es_una_carpeta_de_verdad(entrada))
            .collect();
        con_restos.extend(nivel.iter().filter(|sub| !restos(sub).is_empty()).cloned());
    }
    con_restos
}

/// Los restos que hay directamente en `subcarpeta`.
fn restos(subcarpeta: &Path) -> Vec<PathBuf> {
    ficheros::entradas(subcarpeta)
        .unwrap_or_default()
        .into_iter()
        .filter(|entrada| es_un_resto(entrada))
        .collect()
}

/// Si a la descarga de `carpeta`, con su ficha y su motor, le quedó parte del paquete por subir.
pub(super) fn le_falta_subir(carpeta: &Path) -> bool {
    !subcarpetas_con_restos(carpeta).is_empty()
}

/// Si entre `carpetas` están los destinos de todos sus enlaces: con todo en una sola carpeta,
/// ninguno quedaría roto.
fn estan_todos_los_destinos(carpetas: &[PathBuf]) -> bool {
    carpetas
        .iter()
        .flat_map(|una| ficheros::entradas(una).unwrap_or_default())
        .filter_map(|ruta| std::fs::read_link(ruta).ok())
        .all(|destino| {
            carpetas
                .iter()
                .any(|una| std::fs::symlink_metadata(una.join(&destino)).is_ok())
        })
}

/// Completa la descarga `numero`, a la que le falta subir parte del paquete, y devuelve si lo está.
/// Si a algún enlace le falta el destino, subirlo no basta: le quita la ficha, para que se vuelva a
/// bajar. Si se corta, sigue teniendo restos y la vez siguiente se termina. Antes pone a cero su
/// cuenta de veces sin arrancar, que se midió sin todas las bibliotecas.
///
/// Errores: los de borrar la cuenta o la ficha y los de mover los ficheros; sigue incompleta.
pub(super) fn completar(herramientas: &Path, numero: NumeroDeCompilacion) -> Resultado<bool> {
    if sin_arrancar::leer(herramientas).is_some_and(|cuenta| cuenta.compilacion == numero) {
        sin_arrancar::guardar(herramientas, None)?;
    }
    let carpeta = carpeta_de_la_descarga(herramientas, numero);
    let subcarpetas = subcarpetas_con_restos(&carpeta);
    let mut todas = subcarpetas.clone();
    todas.push(carpeta.clone());
    if !estan_todos_los_destinos(&todas) {
        ficheros::borrar_fichero_si_existe(&ruta_de_la_ficha(&carpeta))?;
        return Ok(false);
    }
    for subcarpeta in subcarpetas {
        subir(&DiscoDeVerdad, &subcarpeta, &carpeta).map_err(|fallo| fallo.causa)?;
    }
    Ok(true)
}

/// Sube a la raíz de la descarga de `carpeta`, que ya tiene su motor, las subcarpetas de los paquetes
/// que solo traen bibliotecas. Una con otro motor no: se mezclarían los dos.
///
/// Errores: los de mover los ficheros.
pub(super) fn subir_las_bibliotecas(carpeta: &Path) -> Resultado<()> {
    let motor = nombre_del_motor_en_este_sistema();
    for subcarpeta in subcarpetas_con_restos(carpeta) {
        if !subcarpeta.join(&motor).is_file() {
            subir(&DiscoDeVerdad, &subcarpeta, carpeta).map_err(|fallo| fallo.causa)?;
        }
    }
    Ok(())
}

/// Quita de las subcarpetas de una descarga recién subida lo que la haría parecer incompleta: un
/// enlace roto que ya venía así, u otro motor aparte del que se subió, con sus bibliotecas. Sin esto, se volvería a bajar
/// en cada arranque.
///
/// Errores: el de borrar el fichero.
pub(super) fn quitar_los_restos(carpeta: &Path) -> Resultado<()> {
    subcarpetas_con_restos(carpeta)
        .iter()
        .flat_map(|sub| restos(sub))
        .try_for_each(|resto| ficheros::borrar_fichero_si_existe(&resto))
}

/// Lo que comparten las pruebas de las descargas incompletas.
#[cfg(all(test, unix))]
pub(super) mod pruebas_apoyo {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Una biblioteca con sus dos enlaces, como las del paquete de Linux de la b13368.
    pub(in crate::motor::puesta_al_dia) const BIBLIOTECA: &str = "libggml.so.1.3.0";
    /// Cada enlace con su destino.
    pub(in crate::motor::puesta_al_dia) const ENLACES: [(&str, &str); 2] =
        [("libggml.so", "libggml.so.1"), ("libggml.so.1", BIBLIOTECA)];

    /// Deja en `carpeta`, que ya tiene el motor y su ficha, lo que dejaba la 1.6.0: la biblioteca en
    /// la raíz y los enlaces en la subcarpeta del paquete.
    pub(in crate::motor::puesta_al_dia) fn como_la_deja_la_160(carpeta: &Path) {
        let dentro = carpeta.join("llama-b200");
        std::fs::create_dir_all(&dentro).unwrap();
        std::fs::write(carpeta.join(BIBLIOTECA), "biblioteca").unwrap();
        for (enlace, destino) in ENLACES {
            symlink(destino, dentro.join(enlace)).unwrap();
        }
    }

    /// Si las dos bibliotecas enlazadas se leen desde la raíz de `carpeta`.
    pub(in crate::motor::puesta_al_dia) fn tiene_sus_enlaces(carpeta: &Path) -> bool {
        ENLACES
            .iter()
            .all(|(enlace, _)| carpeta.join(enlace).is_file())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::compilacion::Variante;
    use crate::motor::ficha::FichaDelMotor;
    use crate::motor::puesta_al_dia::carpetas::{contenido, Contenido};
    use crate::motor::puesta_al_dia::SinArrancar;

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// Unas herramientas con la b200 descargada: el motor, una biblioteca y la ficha.
    fn con_la_b200() -> (tempfile::TempDir, PathBuf) {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = carpeta_de_la_descarga(raiz.path(), b("b200"));
        std::fs::create_dir_all(&carpeta).unwrap();
        std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), "motor").unwrap();
        std::fs::write(carpeta.join("ggml.dll"), "vieja").unwrap();
        let ficha = FichaDelMotor::nueva(b("b200"), Variante::LinuxCuda128X64);
        std::fs::write(ruta_de_la_ficha(&carpeta), ficha.componer()).unwrap();
        (raiz, carpeta)
    }

    fn esta_completa(carpeta: &Path) -> bool {
        matches!(contenido(carpeta, b("b200")), Contenido::Completa(_))
    }

    /// Una descarga entera sigue completa con subcarpetas de ficheros corrientes.
    #[test]
    fn una_subcarpeta_corriente_no_la_hace_incompleta() {
        let (_raiz, carpeta) = con_la_b200();
        assert!(esta_completa(&carpeta));
        std::fs::create_dir_all(carpeta.join("docs/a")).unwrap();
        std::fs::write(carpeta.join("docs/a/LICENSE"), "texto").unwrap();
        // Una carpeta no es una biblioteca, aunque se llame como si lo fuera.
        std::fs::create_dir(carpeta.join("docs/algo.so")).unwrap();
        assert!(esta_completa(&carpeta));
    }

    /// Con el paquete entero otra vez en la subcarpeta, como lo dejaba una bajada cortada de la
    /// 1.6.0, sube todo, también encima de lo que hubiera, con el motor el último.
    #[test]
    fn con_el_paquete_en_la_subcarpeta_se_completa() {
        let (raiz, carpeta) = con_la_b200();
        let dentro = carpeta.join("build/bin");
        std::fs::create_dir_all(&dentro).unwrap();
        for nombre in ["ggml.dll", "zz.dll", &nombre_del_motor_en_este_sistema()] {
            std::fs::write(dentro.join(nombre), "nueva").unwrap();
        }
        assert!(!esta_completa(&carpeta));
        // Uno no se puede subir: sigue incompleta, y la vez siguiente se termina.
        std::fs::create_dir_all(carpeta.join("zz.dll/dentro")).unwrap();
        assert!(completar(raiz.path(), b("b200")).is_err());
        assert!(!esta_completa(&carpeta));
        std::fs::remove_dir_all(carpeta.join("zz.dll")).unwrap();
        assert!(completar(raiz.path(), b("b200")).unwrap());
        assert!(esta_completa(&carpeta));
        for nombre in ["ggml.dll", "zz.dll"] {
            let leido = std::fs::read_to_string(carpeta.join(nombre)).unwrap();
            assert_eq!(leido, "nueva", "{nombre}");
        }
    }

    /// Las bibliotecas de CUDA se quedaban en la carpeta de su paquete: suben con el motor.
    #[test]
    fn las_bibliotecas_de_otro_paquete_suben() {
        let (raiz, carpeta) = con_la_b200();
        let de_cuda = carpeta.join("cudart-llama-b200");
        std::fs::create_dir(&de_cuda).unwrap();
        for nombre in ["libcudart.so.12", "libotra.so"] {
            std::fs::write(de_cuda.join(nombre), "de CUDA").unwrap();
            assert!(!esta_completa(&carpeta), "{nombre}");
            assert!(completar(raiz.path(), b("b200")).unwrap());
            assert!(carpeta.join(nombre).is_file(), "{nombre}");
            assert!(esta_completa(&carpeta), "{nombre}");
        }
    }

    /// En una recién subida se suben las bibliotecas de los demás paquetes, pero no las que van con
    /// otro motor, que se quitan con él.
    #[test]
    fn de_una_recien_subida_no_se_mezclan_dos_motores() {
        let (_raiz, carpeta) = con_la_b200();
        let motor = nombre_del_motor_en_este_sistema();
        for (dentro, nombre) in [
            ("cudart", "libcudart.so.12"),
            ("otro", "libggml.so"),
            ("otro", motor.as_str()),
        ] {
            std::fs::create_dir_all(carpeta.join(dentro)).unwrap();
            std::fs::write(carpeta.join(dentro).join(nombre), "de abajo").unwrap();
        }
        subir_las_bibliotecas(&carpeta).unwrap();
        quitar_los_restos(&carpeta).unwrap();
        assert!(esta_completa(&carpeta));
        assert!(carpeta.join("libcudart.so.12").is_file());
        assert!(!carpeta.join("libggml.so").exists());
        let el_suyo = std::fs::read_to_string(carpeta.join(&motor)).unwrap();
        assert_eq!(el_suyo, "motor");
    }

    /// La cuenta de la que se completa vuelve a cero; la de otra se queda.
    #[test]
    fn la_cuenta_sin_arrancar_de_la_incompleta_vuelve_a_cero() {
        for (de, queda) in [("b200", false), ("b300", true)] {
            let (raiz, carpeta) = con_la_b200();
            std::fs::create_dir(carpeta.join("dentro")).unwrap();
            let motor = nombre_del_motor_en_este_sistema();
            std::fs::write(carpeta.join("dentro").join(motor), "nuevo").unwrap();
            let cuenta = SinArrancar {
                compilacion: b(de),
                veces: 2,
            };
            sin_arrancar::guardar(raiz.path(), Some(cuenta)).unwrap();
            assert!(completar(raiz.path(), b("b200")).unwrap());
            assert_eq!(sin_arrancar::leer(raiz.path()).is_some(), queda, "{de}");
        }
    }

    /// Lo que dejaba la 1.6.0 en Linux se reconoce y se completa, también si se cortó con parte de
    /// los enlaces ya arriba.
    #[cfg(unix)]
    #[test]
    fn los_enlaces_que_dejaba_la_160_suben() {
        for ya_arriba in [None, Some("libggml.so"), Some("libggml.so.1")] {
            let (raiz, carpeta) = con_la_b200();
            pruebas_apoyo::como_la_deja_la_160(&carpeta);
            if let Some(enlace) = ya_arriba {
                let dentro = carpeta.join("llama-b200");
                std::fs::rename(dentro.join(enlace), carpeta.join(enlace)).unwrap();
            }
            assert!(!esta_completa(&carpeta), "{ya_arriba:?}");
            assert!(completar(raiz.path(), b("b200")).unwrap());
            assert!(pruebas_apoyo::tiene_sus_enlaces(&carpeta), "{ya_arriba:?}");
            assert!(esta_completa(&carpeta), "{ya_arriba:?}");
        }
    }

    /// Sin el destino de un enlace en ninguna parte, subirlos no basta: no se mueve nada y se queda
    /// sin ficha, a medias, para volver a bajarla.
    #[cfg(unix)]
    #[test]
    fn si_falta_la_biblioteca_se_queda_sin_ficha() {
        let (raiz, carpeta) = con_la_b200();
        pruebas_apoyo::como_la_deja_la_160(&carpeta);
        std::fs::remove_file(carpeta.join(pruebas_apoyo::BIBLIOTECA)).unwrap();
        assert!(!completar(raiz.path(), b("b200")).unwrap());
        assert_eq!(contenido(&carpeta, b("b200")), Contenido::SinFicha);
        let enlace = carpeta.join("llama-b200/libggml.so");
        assert!(std::fs::symlink_metadata(enlace).is_ok());
    }

    /// Un enlace a otra carpeta no se sigue: lo que haya al otro lado no es de esta descarga.
    #[test]
    fn un_enlace_a_otra_carpeta_no_se_mira() {
        let (_raiz, carpeta) = con_la_b200();
        let fuera = tempfile::tempdir().unwrap();
        std::fs::write(fuera.path().join(nombre_del_motor_en_este_sistema()), "x").unwrap();
        ficheros::para_pruebas::enlazar_carpeta(fuera.path(), &carpeta.join("enlace"));
        assert!(esta_completa(&carpeta));
    }
}
