//! Pruebas de [`super::actualizar_de_una_vez`] y de que [`super::escribir_de_una_vez`] no sigue
//! enlaces. Viven aparte del código que vigilan.

use super::*;

/// El cambio que otro escribe entre la lectura y la escritura no se pierde: se vuelve a leer y lo
/// propio se aplica encima.
#[test]
fn un_cambio_ajeno_entre_leer_y_escribir_se_conserva() {
    let carpeta = tempfile::tempdir().unwrap();
    let ruta = carpeta.path().join("estado.md");
    std::fs::write(&ruta, "inicio\n").unwrap();
    let mut vueltas = 0;

    let escrito = actualizar_de_una_vez(&ruta, |actual| {
        vueltas += 1;
        if vueltas == 1 {
            // Otro agente escribe justo después de que se leyera.
            std::fs::write(&ruta, "inicio\najeno\n").unwrap();
        }
        Ok(Some(format!("{}propio\n", actual.unwrap_or_default())))
    })
    .unwrap();

    assert!(escrito);
    assert_eq!(vueltas, 2);
    assert_eq!(
        std::fs::read_to_string(&ruta).unwrap(),
        "inicio\najeno\npropio\n"
    );
    assert!(!ruta_del_temporal(&ruta).exists());
}

/// Sin nada que cambiar no se escribe, y un fichero que no existe llega como `None`.
#[test]
fn sin_cambio_no_se_escribe_y_sin_fichero_llega_none() {
    let carpeta = tempfile::tempdir().unwrap();
    let ruta = carpeta.path().join("sub").join("nuevo.md");

    assert!(!actualizar_de_una_vez(&ruta, |_| Ok(None)).unwrap());
    assert!(!ruta.exists());

    let escrito = actualizar_de_una_vez(&ruta, |actual| {
        assert_eq!(actual, None);
        Ok(Some("hola".to_string()))
    })
    .unwrap();
    assert!(escrito);
    assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "hola");
}

/// Si el fichero cambia en cada intento, no se escribe lo propio encima de lo ajeno: se rinde con
/// un error que nombra la ruta y deja lo último del otro.
#[test]
fn si_cambia_en_cada_intento_se_rinde_sin_pisar_nada() {
    let carpeta = tempfile::tempdir().unwrap();
    let ruta = carpeta.path().join("estado.md");
    std::fs::write(&ruta, "0").unwrap();
    let mut vueltas = 0u32;

    let fallo = actualizar_de_una_vez(&ruta, |_| {
        vueltas += 1;
        std::fs::write(&ruta, vueltas.to_string()).unwrap();
        Ok(Some("propio".to_string()))
    })
    .unwrap_err();

    assert_eq!(vueltas, INTENTOS_DE_ACTUALIZAR);
    assert!(
        matches!(&fallo, Error::Escritura { ruta: r, .. } if *r == ruta),
        "{fallo}"
    );
    assert_eq!(
        std::fs::read_to_string(&ruta).unwrap(),
        INTENTOS_DE_ACTUALIZAR.to_string()
    );
    assert!(!ruta_del_temporal(&ruta).exists());
}

/// Un enlace con el nombre del temporal no lleva la escritura fuera: se quita y el temporal se
/// crea nuevo; el fichero de fuera no cambia.
#[cfg(unix)]
#[test]
fn el_temporal_no_sigue_un_enlace() {
    let carpeta = tempfile::tempdir().unwrap();
    let fuera = tempfile::tempdir().unwrap();
    let ajeno = fuera.path().join("ajeno.txt");
    std::fs::write(&ajeno, "de otro").unwrap();
    let ruta = carpeta.path().join("latido.json");
    std::os::unix::fs::symlink(&ajeno, ruta_del_temporal(&ruta)).unwrap();

    escribir_de_una_vez(&ruta, "{}").unwrap();

    assert_eq!(std::fs::read_to_string(&ajeno).unwrap(), "de otro");
    assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "{}");
}

/// Un enlace en el sitio del fichero se sustituye por el fichero; lo de fuera no se toca.
#[cfg(unix)]
#[test]
fn el_fichero_que_es_un_enlace_se_sustituye_sin_seguirlo() {
    let carpeta = tempfile::tempdir().unwrap();
    let fuera = tempfile::tempdir().unwrap();
    let ajeno = fuera.path().join("ajeno.txt");
    std::fs::write(&ajeno, "de otro").unwrap();
    let ruta = carpeta.path().join("estado.md");
    std::os::unix::fs::symlink(&ajeno, &ruta).unwrap();

    escribir_de_una_vez(&ruta, "nuevo").unwrap();

    assert_eq!(std::fs::read_to_string(&ajeno).unwrap(), "de otro");
    assert!(!std::fs::symlink_metadata(&ruta)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "nuevo");
}
