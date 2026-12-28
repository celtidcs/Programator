//! La frontera con el disco y el motor: pregunta su compilación al motor instalado, lee la
//! cabecera del modelo y la lista incluida, y deja decidir a `compatibilidad`.

use std::path::Path;

use super::{aviso_antes_de_cargar, aviso_tras_la_carga, ModeloMasNuevo};
use crate::motor::compilacion::{lista_incluida, NumeroDeCompilacion};
use crate::motor::gguf;
use crate::motor::version_del_motor::compilacion_instalada;

/// El aviso antes de cargar `modelo` en el motor `binario`, si el motor no lo reconoce; `None` si
/// lo reconoce o si no se sabe (el motor no dice su compilación, la lista no la trae o la cabecera
/// no se puede leer).
pub fn aviso_antes_de_lanzar(binario: &Path, modelo: &Path) -> Option<String> {
    aviso_para_la_compilacion(|| compilacion_instalada(binario), modelo)
}

/// Como [`aviso_antes_de_lanzar`], con la compilación que dé `preguntar`, para quien ya la sabe.
pub fn aviso_para_la_compilacion(
    preguntar: impl FnOnce() -> Option<NumeroDeCompilacion>,
    modelo: &Path,
) -> Option<String> {
    // La cabecera primero: sin modelo que leer no hace falta preguntar nada al motor.
    let metadatos = gguf::leer_metadatos(modelo).ok()?;
    let lista = lista_incluida()?;
    let instalada = preguntar()?;
    aviso_antes_de_cargar(
        &lista,
        instalada,
        metadatos.arquitectura.as_deref(),
        metadatos.pre_tokenizador.as_deref(),
    )
}

/// El aviso cuando el motor `binario` ya dijo al cargar que no reconoce algo del modelo.
pub fn aviso_tras_lanzar(binario: Option<&Path>, falta: &ModeloMasNuevo) -> String {
    let instalada = binario.and_then(compilacion_instalada);
    aviso_tras_la_carga(lista_incluida().as_ref(), instalada, falta)
}

/// Un motor y un modelo de mentira, también para las pruebas del diagnóstico.
#[cfg(test)]
pub(crate) mod pruebas_apoyo {
    use crate::motor::gguf::tensores::pruebas_apoyo::{
        cabecera_valida, escribir_temporal, ValorPrueba,
    };
    use std::path::Path;

    /// Un motor de mentira que contesta a `--version` como la b10993, el de fábrica hasta la
    /// 1.5.0: una compilación anterior a Qwen4, que no reconoce su pre-tokenizador `qwen4`. Sigue
    /// en `motor/compatibles.toml`, y por eso se sabe lo que reconoce.
    pub(crate) fn motor_anterior_a_qwen4(carpeta: &Path) -> std::path::PathBuf {
        let linea = "version: 0.4.1-dev (build 10993, commit 583926e3a)";
        #[cfg(windows)]
        let (ruta, guion) = (carpeta.join("motor.cmd"), format!("@echo {linea}\r\n"));
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!("#!/bin/sh\necho '{linea}'\n"),
        );
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// La alineación de fábrica del bloque de datos de un GGUF.
    const ALINEACION: usize = 32;

    /// Un GGUF de juguete entero, con el relleno tras la cabecera, de esa arquitectura y ese
    /// pre-tokenizador.
    pub(crate) fn modelo(arquitectura: &str, pre: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let mut contenido = cabecera_valida(&[
            (
                "general.architecture",
                ValorPrueba::Cadena(arquitectura.into()),
            ),
            ("tokenizer.ggml.pre", ValorPrueba::Cadena(pre.into())),
        ]);
        contenido.resize(contenido.len().next_multiple_of(ALINEACION), 0);
        escribir_temporal(&contenido)
    }
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_apoyo::{modelo, motor_anterior_a_qwen4};
    use super::*;

    /// Con un motor anterior a Qwen4, un modelo de pre-tokenizador `qwen4` se avisa sin lanzarlo, y
    /// uno que reconoce no.
    #[test]
    fn un_motor_anterior_a_qwen4_no_carga_su_pre_tokenizador() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_anterior_a_qwen4(carpeta.path());
        let (_d1, nuevo) = modelo("qwen4exp", "qwen4");
        let aviso = aviso_antes_de_lanzar(&motor, &nuevo).unwrap_or_default();
        assert!(aviso.contains("(b10993)"), "{aviso}");
        assert!(aviso.contains("«qwen4»"), "{aviso}");
        let (_d2, conocido) = modelo("llama", "llama3");
        assert_eq!(aviso_antes_de_lanzar(&motor, &conocido), None);
    }

    /// Sin motor que conteste no se sabe su compilación, y no se avisa.
    #[test]
    fn sin_compilacion_conocida_no_se_avisa() {
        let carpeta = tempfile::tempdir().unwrap();
        let (_d, nuevo) = modelo("qwen4exp", "qwen4");
        assert_eq!(
            aviso_antes_de_lanzar(&carpeta.path().join("no-existe"), &nuevo),
            None
        );
    }
}
