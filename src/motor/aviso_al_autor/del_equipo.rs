//! La frontera del aviso con el equipo: pregunta su compilación al motor, lee su ficha y mide la
//! tarjeta, y deja componer a [`super::enlace`].

use std::path::Path;

use super::{enlace, DatosDelAviso};
use crate::motor::comprobacion::{CausaDelFallo, Comprobacion};
use crate::motor::ficha::ficha_junto_a;
use crate::motor::hardware;
use crate::motor::version_del_motor::compilacion_instalada;
use crate::registro_tecnico::eventos::Identificador;

/// El enlace del aviso por `causa` con el motor `binario` de este equipo y la tarjeta `tarjeta`
/// (su nombre, como lo da [`tarjeta_del_equipo`]); `None` si no se puede componer.
pub fn enlace_del_equipo(
    repositorio: &str,
    binario: Option<&Path>,
    tarjeta: Option<&str>,
    causa: CausaDelFallo,
    comprobacion: Option<&Comprobacion>,
) -> Option<String> {
    let tarjeta = tarjeta.map(Identificador::de);
    let datos = DatosDelAviso {
        programator: env!("CARGO_PKG_VERSION"),
        compilacion: binario.and_then(compilacion_instalada),
        variante: binario
            .and_then(ficha_junto_a)
            .map(|ficha| ficha.variante()),
        tarjeta: tarjeta.as_ref(),
        causa,
        comprobacion,
    };
    enlace(repositorio, &datos)
}

/// El nombre de la tarjeta de este equipo, si se puede medir.
pub fn tarjeta_del_equipo() -> Option<String> {
    hardware::describir_gpu().map(|gpu| gpu.nombre)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::aviso_al_autor::descodificar;
    use crate::motor::compatibilidad::instalado::pruebas_apoyo::motor_anterior_a_qwen4;
    use crate::motor::compilacion::{NumeroDeCompilacion, Variante};
    use crate::motor::comprobacion::{Estado, Punto};
    use crate::motor::ficha::{ruta_de_la_ficha, FichaDelMotor};

    /// Lo que no puede salir nunca en el aviso: la carpeta y el usuario del equipo, el nombre del
    /// fichero del modelo y lo que hay en el canal.
    const CENTINELAS: [&str; 4] = [
        "CENTINELA-RUTA",
        "CENTINELA-USUARIO",
        "CENTINELA-MODELO",
        "CENTINELA-ENCARGO-7f3a",
    ];

    /// Un equipo con todo lo que el aviso no puede contar a mano: un motor (el de mentira que
    /// contesta como la b10993) en una carpeta con la ruta y el usuario marcados, con su ficha, un
    /// modelo de nombre marcado y un buzón con un encargo marcado. Ni la ruta del motor ni nada de lo demás sale en el enlace.
    #[test]
    fn ningun_dato_del_usuario_sale_en_el_enlace() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("CENTINELA-USUARIO").join("CENTINELA-RUTA");
        std::fs::create_dir_all(&carpeta).unwrap();
        let motor = motor_anterior_a_qwen4(&carpeta);
        let ficha = FichaDelMotor::nueva(
            NumeroDeCompilacion::desde_texto("b10993").unwrap(),
            Variante::LinuxCuda128X64,
        );
        std::fs::write(ruta_de_la_ficha(&carpeta), ficha.componer()).unwrap();
        std::fs::write(carpeta.join("CENTINELA-MODELO.gguf"), b"GGUF").unwrap();
        std::fs::write(
            carpeta.join("codex.md"),
            "Para Programator: CENTINELA-ENCARGO-7f3a\n",
        )
        .unwrap();
        let comprobacion = Comprobacion {
            puntos: vec![
                (Punto::Opciones, Estado::Bien),
                (Punto::Salud, Estado::Falla(CausaDelFallo::NoArranca)),
            ],
        };

        let direccion = enlace_del_equipo(
            "celtidcs/Programator",
            Some(&motor),
            Some("NVIDIA GeForce RTX 3060"),
            CausaDelFallo::NoArranca,
            Some(&comprobacion),
        )
        .unwrap();

        let leida = descodificar(&direccion);
        for centinela in CENTINELAS {
            assert!(!direccion.contains(centinela), "{centinela}: {direccion}");
            assert!(!leida.contains(centinela), "{centinela}: {leida}");
        }
        assert!(
            leida.contains("Motor: b10993 (linux-cuda-12.8-x64)"),
            "{leida}"
        );
        assert!(
            leida.contains("Tarjeta: NVIDIA GeForce RTX 3060"),
            "{leida}"
        );
    }

    /// Una tarjeta con un nombre que parece una ruta solo deja su último componente, sin
    /// carpetas.
    #[test]
    fn la_tarjeta_pasa_por_el_identificador() {
        let direccion = enlace_del_equipo(
            "a/b",
            None,
            Some("C:\\Users\\CENTINELA-USUARIO\\gpu"),
            CausaDelFallo::NoArranca,
            None,
        )
        .unwrap();
        assert!(!descodificar(&direccion).contains("CENTINELA-USUARIO"));
        assert!(descodificar(&direccion).contains("Tarjeta: gpu"));
    }
}
