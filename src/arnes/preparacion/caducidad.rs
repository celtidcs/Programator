//! Cuándo sobra la copia de un `preparar:`: en la pasada
//! siguiente a que el agente diga que aceptó o rechazó la propuesta, o pasados
//! `[preparacion] dias_de_vida`. Cada copia lleva una marca con la propuesta y la fecha, escrita
//! antes de copiar nada. Solo se borra lo que lleva una marca que se entiende: lo demás no lo hizo
//! Programator, y en la carpeta de las copias puede haber de todo si alguien la configuró mal.

use crate::arnes::entregas::{EstadoDeLaPropuesta, RegistroDeEntregas};
use crate::calendario::FechaHora;
use crate::error::{Error, Resultado};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// El fichero de la marca, en la carpeta de cada copia.
pub const FICHERO_DE_LA_MARCA: &str = "preparacion.toml";

/// Lo más que se lee de una marca: la que escribe Programator lleva el nombre de la propuesta y una
/// fecha, unos cientos de bytes. Las órdenes aisladas escriben en la misma carpeta y podrían poner
/// en su lugar un fichero enorme.
const TOPE_DE_LA_MARCA: u64 = 64 * 1024;

/// El formato de [`Marca::creada`]: el del latido, con segundos.
pub const FORMATO_DE_LA_FECHA: &str = crate::protocolo::canal::FORMATO_DE_LA_HORA_DEL_LATIDO;

/// De qué propuesta es una copia y cuándo se hizo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marca {
    pub propuesta: String,
    pub creada: String,
}

/// Si la copia con esta marca sobra. Sin marca, o con una que no se entiende, no sobra: no es una
/// copia de Programator, que escribe la marca antes de copiar, y borrarla podría borrar lo que no
/// es suyo (con `[preparacion] carpeta = "."` se borraba el proyecto en cada pasada).
pub fn sobra(
    marca: Option<&Marca>,
    registro: &RegistroDeEntregas,
    ahora: FechaHora,
    dias_de_vida: u64,
) -> bool {
    let Some(marca) = marca else {
        return false;
    };
    let Ok(creada) = crate::calendario::leer(&marca.creada, FORMATO_DE_LA_FECHA) else {
        return false;
    };
    let vida =
        i64::try_from(dias_de_vida).map_or(crate::calendario::Lapso::MAX, crate::calendario::dias);
    if ahora.duration_since(creada) >= vida {
        return true;
    }
    registro
        .entregas
        .iter()
        .rev()
        .find(|entrada| entrada.propuesta == marca.propuesta)
        .is_some_and(|entrada| {
            matches!(
                entrada.estado,
                EstadoDeLaPropuesta::Aceptada | EstadoDeLaPropuesta::Rechazada
            )
        })
}

/// Escribe la marca de la copia que vive en `carpeta`.
pub fn marcar(carpeta: &Path, marca: &Marca) -> Resultado<()> {
    let texto = toml::to_string(marca).map_err(|causa| Error::Configuracion(causa.to_string()))?;
    crate::ficheros::escribir(&carpeta.join(FICHERO_DE_LA_MARCA), &texto)
}

/// Borra de `carpeta_de_las_copias` las copias que sobran y devuelve sus nombres. Lo que no es
/// una carpeta, o no lleva una marca que se entienda, se deja.
pub fn limpiar(
    carpeta_de_las_copias: &Path,
    registro: &RegistroDeEntregas,
    ahora: FechaHora,
    dias_de_vida: u64,
) -> Resultado<Vec<String>> {
    if !carpeta_de_las_copias.is_dir() {
        return Ok(Vec::new());
    }
    let error_de_lectura = |causa| Error::Lectura {
        ruta: carpeta_de_las_copias.to_path_buf(),
        causa,
    };
    let mut borradas = Vec::new();
    for entrada in std::fs::read_dir(carpeta_de_las_copias).map_err(error_de_lectura)? {
        let ruta = entrada.map_err(error_de_lectura)?.path();
        if !ruta.is_dir() {
            continue;
        }
        // La carpeta la escriben también las órdenes aisladas: la marca se lee sin seguir enlaces
        // y con tope, y si no es un fichero normal la copia no tiene marca.
        let marca = match crate::ficheros::leer_sin_seguir_enlaces(
            &ruta.join(FICHERO_DE_LA_MARCA),
            TOPE_DE_LA_MARCA,
        ) {
            Ok(crate::ficheros::LecturaAcotada::Texto(texto)) => {
                toml::from_str::<Marca>(&texto).ok()
            }
            _ => None,
        };
        if sobra(marca.as_ref(), registro, ahora, dias_de_vida) {
            crate::ficheros::borrar_si_existe(&ruta)?;
            if let Some(nombre) = ruta.file_name() {
                borradas.push(nombre.to_string_lossy().into_owned());
            }
        }
    }
    borradas.sort();
    Ok(borradas)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::arnes::entregas::{
        huella, EntradaDeEntrega, VeredictoDeLaEntrega, LO_DIO_PROGRAMATOR,
    };

    fn hora(texto: &str) -> FechaHora {
        crate::calendario::leer(texto, FORMATO_DE_LA_FECHA).unwrap()
    }

    fn marca(propuesta: &str) -> Marca {
        Marca {
            propuesta: propuesta.into(),
            creada: "2026-11-25 10:00:00".into(),
        }
    }

    fn registro_con(estados: &[(&str, EstadoDeLaPropuesta)]) -> RegistroDeEntregas {
        RegistroDeEntregas {
            entregas: estados
                .iter()
                .map(|(propuesta, estado)| EntradaDeEntrega {
                    propuesta: propuesta.to_string(),
                    encargo: "id".to_string(),
                    nombre_del_encargo: "n".to_string(),
                    de: "claude.md".to_string(),
                    modelo: None,
                    fecha: "2026-11-25 10:00".to_string(),
                    veredicto: VeredictoDeLaEntrega::Pasa,
                    huella: huella("x"),
                    estado: *estado,
                    estado_lo_dio: LO_DIO_PROGRAMATOR.to_string(),
                    destino: None,
                    motivo: None,
                    archivada: None,
                    ya_en_el_proyecto: Vec::new(),
                })
                .collect(),
            ..RegistroDeEntregas::default()
        }
    }

    /// La copia caduca a los días de vida.
    #[test]
    fn una_copia_sobra_pasados_sus_dias() {
        let registro = RegistroDeEntregas::default();
        let m = marca("x.rs");
        assert!(!sobra(Some(&m), &registro, hora("2026-11-27 09:59:59"), 2));
        assert!(sobra(Some(&m), &registro, hora("2026-11-27 10:00:00"), 2));
    }

    /// La copia caduca también en cuanto el agente dice que aceptó o rechazó la propuesta; la última entrada con ese
    /// nombre es la que cuenta.
    #[test]
    fn una_copia_sobra_cuando_su_propuesta_se_resuelve() {
        let ahora = hora("2026-11-25 11:00:00");
        let m = marca("x.rs");
        for (estado, sobra_ya) in [
            (EstadoDeLaPropuesta::Propuesta, false),
            (EstadoDeLaPropuesta::Aceptada, true),
            (EstadoDeLaPropuesta::Rechazada, true),
            (EstadoDeLaPropuesta::Sustituida, false),
            (EstadoDeLaPropuesta::SinConfirmar, false),
        ] {
            let registro =
                registro_con(&[("otra.rs", EstadoDeLaPropuesta::Aceptada), ("x.rs", estado)]);
            assert_eq!(sobra(Some(&m), &registro, ahora, 2), sobra_ya, "{estado:?}");
        }
        let registro = registro_con(&[
            ("x.rs", EstadoDeLaPropuesta::Aceptada),
            ("x.rs", EstadoDeLaPropuesta::Propuesta),
        ]);
        assert!(!sobra(Some(&m), &registro, ahora, 2));
    }

    /// Contrato cambiado en la 1.7.0: antes sobraba, y una carpeta
    /// de las copias mal configurada borraba lo que no era de Programator.
    #[test]
    fn sin_marca_o_con_una_rota_no_sobra() {
        let registro = RegistroDeEntregas::default();
        let ahora = hora("2026-11-25 11:00:00");
        assert!(!sobra(None, &registro, ahora, 2));
        let rota = Marca {
            creada: "ayer".into(),
            ..marca("x.rs")
        };
        assert!(!sobra(Some(&rota), &registro, ahora, 2));
    }

    /// Si la carpeta de las copias fuera el
    /// proyecto, `limpiar` no borra `src` ni `.git`, que no llevan marca.
    #[test]
    fn limpiar_no_borra_las_carpetas_sin_marca_aunque_sean_el_proyecto() {
        let proyecto = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(proyecto.path().join("src")).unwrap();
        std::fs::write(proyecto.path().join("src/lib.rs"), "pub fn a() {}\n").unwrap();
        std::fs::create_dir_all(proyecto.path().join(".git")).unwrap();

        let borradas = limpiar(
            proyecto.path(),
            &RegistroDeEntregas::default(),
            hora("2026-11-25 11:00:00"),
            2,
        )
        .unwrap();

        assert!(borradas.is_empty(), "{borradas:?}");
        assert!(proyecto.path().join("src/lib.rs").is_file());
        assert!(proyecto.path().join(".git").is_dir());
    }

    #[test]
    fn limpiar_borra_solo_las_copias_que_sobran() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let carpeta = carpeta_temporal.path();
        for (nombre, propuesta) in [("viva", "x.rs"), ("resuelta", "y.rs")] {
            std::fs::create_dir_all(carpeta.join(nombre).join("proyecto")).unwrap();
            marcar(&carpeta.join(nombre), &marca(propuesta)).unwrap();
        }
        std::fs::create_dir(carpeta.join("sin-marca")).unwrap();
        std::fs::write(carpeta.join("suelto.txt"), "x").unwrap();
        let registro = registro_con(&[("y.rs", EstadoDeLaPropuesta::Rechazada)]);

        let borradas = limpiar(carpeta, &registro, hora("2026-11-25 11:00:00"), 2).unwrap();

        assert_eq!(borradas, ["resuelta"]);
        assert!(carpeta.join("sin-marca").is_dir());
        assert!(carpeta.join("viva/proyecto").is_dir());
        assert!(carpeta.join("suelto.txt").exists());
        assert!(limpiar(
            &carpeta.join("no-existe"),
            &registro,
            hora("2026-11-25 11:00:00"),
            2
        )
        .unwrap()
        .is_empty());
    }
}
