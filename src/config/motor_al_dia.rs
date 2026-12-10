//! Si Programator pone al día su motor: `[actualizaciones] motor`.
//!
//! Un valor que no se conoce es un error de configuración que nombra los que valen: decide si
//! Programator cambia el motor, y no se adivina.

/// Qué hace Programator cuando hay una compilación de llama.cpp comprobada más nueva que la suya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoDelMotor {
    /// La descarga en segundo plano y la usa al arrancar la siguiente vez, si pasa la comprobación
    /// del motor en este equipo.
    #[default]
    Automatico,
    /// Solo dice que la hay y cómo ponerla.
    Avisar,
    /// No consulta nada.
    Nunca,
}

impl ModoDelMotor {
    /// Los tres, con la palabra con que se escriben en el TOML.
    const TODOS: [(ModoDelMotor, &'static str); 3] = [
        (ModoDelMotor::Automatico, "automatico"),
        (ModoDelMotor::Avisar, "avisar"),
        (ModoDelMotor::Nunca, "nunca"),
    ];

    /// La palabra con que se escribe en el TOML.
    pub fn palabra(self) -> &'static str {
        ModoDelMotor::TODOS
            .iter()
            .find(|(modo, _)| *modo == self)
            .map_or("", |(_, palabra)| palabra)
    }

    /// Las palabras que valen, separadas por comas, para el aviso.
    pub(super) fn palabras() -> String {
        ModoDelMotor::TODOS
            .iter()
            .map(|(_, palabra)| format!("«{palabra}»"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// El modo que dice `escrito`, el valor de la clave si está, sin distinguir mayúsculas; el de
/// fábrica si no está. Un valor que no se conoce es un error, con el texto escrito: no se adivina
/// qué quiso decir la persona con algo que decide si se cambia el motor.
pub(super) fn leer(escrito: Option<&str>) -> Result<ModoDelMotor, String> {
    let Some(escrito) = escrito else {
        return Ok(ModoDelMotor::default());
    };
    let palabra = escrito.trim().to_lowercase();
    ModoDelMotor::TODOS
        .iter()
        .find(|(_, conocida)| *conocida == palabra)
        .map(|(modo, _)| *modo)
        .ok_or_else(|| escrito.to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sin_la_clave_es_automatico() {
        assert_eq!(leer(None), Ok(ModoDelMotor::Automatico));
    }

    #[test]
    fn las_tres_palabras_se_leen_sin_distinguir_mayusculas() {
        assert_eq!(leer(Some("automatico")), Ok(ModoDelMotor::Automatico));
        assert_eq!(leer(Some("Avisar")), Ok(ModoDelMotor::Avisar));
        assert_eq!(leer(Some(" NUNCA ")), Ok(ModoDelMotor::Nunca));
        for (modo, palabra) in ModoDelMotor::TODOS {
            assert_eq!(modo.palabra(), palabra);
        }
    }

    #[test]
    fn una_palabra_desconocida_es_un_error_con_lo_escrito() {
        assert_eq!(leer(Some("siempre")), Err("siempre".to_string()));
        assert_eq!(leer(Some("")), Err(String::new()));
        assert_eq!(ModoDelMotor::palabras(), "«automatico», «avisar», «nunca»");
    }
}
