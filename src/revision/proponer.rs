//! `--revision-proponer`: lee lo que hay en la carpeta de modelos, decide con `propuesta` y deja
//! `propuesta.md` y `propuesta.toml` en la carpeta del mes.

use std::path::PathBuf;

use crate::calendario::FechaHora;

use super::donde_se_cargan::DondeSeCargan;
use super::mensajes;
use super::mes;
use super::motor_del_equipo::MotorDelEquipo;
use super::propuesta::{proponer, Entrada, Propuesta};
use super::que_medir::{en_el_disco, que_medir, LoQueHay, PorMedir};
use super::redaccion::{self, NOMBRE_DE_LAS_RETIRADAS, NOMBRE_DE_LA_PROPUESTA};
use super::uso_real;
use super::FORMATO_DEL_DIA;
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::registro::modelo::Registro;

/// Lo que la orden necesita del mundo.
pub struct Entorno<'a> {
    pub registro: &'a Registro,
    /// De dónde se leyó el registro, para decirlo en la propuesta.
    pub ruta_del_registro: PathBuf,
    /// El nombre de la tarjeta de esta máquina; sin él no se sabe qué cifras valen.
    pub tarjeta: Option<String>,
    pub se_cargan: DondeSeCargan,
    pub carpeta_de_revisiones: PathBuf,
    /// El nombre, sin extensión, del modelo de `programator.toml`.
    pub modelo_en_uso: Option<String>,
    pub ahora: FechaHora,
    /// El registro de entregas del proyecto donde trabaja Programator, si se conoce la carpeta.
    pub entregas: Option<PathBuf>,
    /// El motor instalado: lo que no carga no se propone.
    pub motor: MotorDelEquipo,
    /// El banco de ahora, y dónde guarda sus tandas: para decir a quién hay que medir.
    pub carpeta_del_banco: PathBuf,
    pub carpeta_de_las_tandas: PathBuf,
}

/// Lo que dejó la propuesta.
#[derive(Debug, Clone, PartialEq)]
pub struct PropuestaHecha {
    pub ruta: PathBuf,
    pub se_quedan: usize,
    pub para_retirar: usize,
    pub sin_medir: usize,
    /// El nombre con que se apartó la propuesta anterior del mes, si la había.
    pub anterior: Option<String>,
    /// La propuesta entera, para quien tenga que aplicarla (`revisión: cerrar`).
    pub propuesta: Propuesta,
}

pub fn proponer_y_escribir(entorno: &Entorno) -> Resultado<PropuestaHecha> {
    let tarjeta = entorno
        .tarjeta
        .as_deref()
        .ok_or_else(|| Error::Revision(mensajes::sin_tarjeta_para_proponer()))?;
    let en_modelos = entorno.se_cargan.modelos_con_tamano()?;
    let lo_carga = |nombre: &str| {
        entorno
            .se_cargan
            .lo_carga(&entorno.motor, &en_modelos, nombre)
    };
    let entrada = Entrada {
        registro: entorno.registro,
        tarjeta,
        en_modelos: &en_modelos,
        modelo_en_uso: entorno.modelo_en_uso.as_deref(),
        lo_carga: &lo_carga,
    };
    let mut propuesta = proponer(&entrada);
    if !propuesta.dudas.is_empty() {
        propuesta.por_medir = los_que_hay_que_medir(&entrada, &propuesta, entorno);
    }
    let fecha = entorno.ahora.strftime(FORMATO_DEL_DIA).to_string();
    let mut texto = redaccion::componer(&propuesta, &entorno.ruta_del_registro, &fecha);
    let entregas = entorno.entregas.as_deref();
    texto += &uso_real::seccion(&uso_real::leer(entregas), entregas);
    let retiradas = redaccion::escribir_retiradas(&redaccion::retiradas(&propuesta))?;
    let carpeta = mes::carpeta_del_mes(&entorno.carpeta_de_revisiones, entorno.ahora);
    ficheros::crear_carpeta(&carpeta)?;
    let anterior = mes::apartar_lo_anterior(
        &carpeta,
        NOMBRE_DE_LA_PROPUESTA,
        &[NOMBRE_DE_LAS_RETIRADAS],
        entorno.ahora,
    )?;
    ficheros::escribir(&carpeta.join(NOMBRE_DE_LAS_RETIRADAS), &retiradas)?;
    let ruta = carpeta.join(NOMBRE_DE_LA_PROPUESTA);
    ficheros::escribir(&ruta, &texto)?;
    Ok(PropuestaHecha {
        ruta,
        se_quedan: propuesta.se_quedan.len(),
        para_retirar: propuesta.para_retirar.len(),
        sin_medir: propuesta.sin_medir.len(),
        anterior,
        propuesta,
    })
}

fn los_que_hay_que_medir(
    entrada: &Entrada,
    propuesta: &Propuesta,
    entorno: &Entorno,
) -> Vec<PorMedir> {
    let hay = LoQueHay {
        banco: en_el_disco::lo_que_pide(&entorno.carpeta_del_banco),
        su_tanda: &|modelo| en_el_disco::su_tanda(modelo, &entorno.carpeta_de_las_tandas),
    };
    que_medir(entrada, propuesta, &hay)
}

#[cfg(test)]
mod pruebas {

    use super::*;
    use crate::motor::compatibilidad::instalado::pruebas_apoyo::modelo;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::revision::motor_del_equipo::pruebas_apoyo::motor_b1;
    use std::path::Path;

    fn a_las(hora: i8) -> FechaHora {
        crate::calendario::dia(2026, 11, 12).at(hora, 0, 0, 0)
    }

    fn entorno<'a>(registro: &'a Registro, raiz: &Path, hora: i8) -> Entorno<'a> {
        Entorno {
            registro,
            ruta_del_registro: raiz.join("registro-de-modelos.toml"),
            tarjeta: Some(entrada_de_ejemplo().tarjeta),
            se_cargan: DondeSeCargan::de_la_carpeta(raiz.join("modelos")),
            carpeta_de_revisiones: raiz.join("revisiones"),
            modelo_en_uso: None,
            ahora: a_las(hora),
            entregas: None,
            motor: MotorDelEquipo::del_binario(None),
            carpeta_del_banco: PathBuf::new(),
            carpeta_de_las_tandas: PathBuf::new(),
        }
    }

    /// El configurado está en otra carpeta y el motor lo carga; el de la carpeta de modelos con su
    /// nombre, no. Cuenta el suyo.
    #[test]
    fn del_configurado_se_mira_si_el_motor_carga_el_fichero_que_se_usa() {
        let raiz = tempfile::tempdir().unwrap();
        let mut medido = entrada_de_ejemplo();
        medido.nombre = "m".into();
        medido.retirado_el = None;
        let registro = Registro {
            modelo: vec![medido],
        };
        for (carpeta, pre) in [("modelos", "qwen4"), ("otra", "llama3")] {
            std::fs::create_dir(raiz.path().join(carpeta)).unwrap();
            let (_d, fichero) = modelo("qwen4exp", pre);
            std::fs::copy(fichero, raiz.path().join(carpeta).join("m.gguf")).unwrap();
        }
        for en_otra in [true, false] {
            let mut entorno = entorno(&registro, raiz.path(), 9);
            entorno.motor = motor_b1();
            if en_otra {
                let suyo = raiz.path().join("otra/m.gguf");
                entorno.se_cargan = entorno.se_cargan.con_el_configurado(suyo);
            }
            let hecha = proponer_y_escribir(&entorno).unwrap();
            assert_eq!(!hecha.propuesta.procedencia.is_empty(), en_otra);
        }
    }

    #[test]
    fn deja_la_propuesta_y_las_retiradas_en_la_carpeta_del_mes() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        ficheros::escribir(&modelos.join("nuevo.gguf"), "x").unwrap();
        // El modelo del registro, con su fichero: sin él no contaría (defecto (f)).
        let medido = entrada_de_ejemplo();
        ficheros::escribir(&modelos.join(format!("{}.gguf", medido.nombre)), "x").unwrap();
        let registro = Registro {
            modelo: vec![medido],
        };
        let hecha = proponer_y_escribir(&entorno(&registro, raiz.path(), 9)).unwrap();
        let mes = raiz.path().join("revisiones").join("2026-11");
        assert_eq!(hecha.ruta, mes.join(NOMBRE_DE_LA_PROPUESTA));
        assert_eq!(hecha.se_quedan, 1);
        assert_eq!(hecha.sin_medir, 1);
        let texto = ficheros::leer(&hecha.ruta).unwrap();
        assert!(
            texto.starts_with("# Propuesta de la revisión del 2026-11-12"),
            "{texto}"
        );
        assert!(texto.contains("nuevo.gguf"), "{texto}");
        assert!(texto.contains("## En uso real"), "{texto}");
        let retiradas =
            redaccion::leer_retiradas(&ficheros::leer(&mes.join(NOMBRE_DE_LAS_RETIRADAS)).unwrap())
                .unwrap();
        assert!(retiradas.retiradas.is_empty());
    }

    #[test]
    fn una_segunda_propuesta_del_mes_aparta_la_anterior() {
        let raiz = tempfile::tempdir().unwrap();
        let registro = Registro::default();
        proponer_y_escribir(&entorno(&registro, raiz.path(), 9)).unwrap();
        let hecha = proponer_y_escribir(&entorno(&registro, raiz.path(), 15)).unwrap();
        assert_eq!(hecha.anterior.as_deref(), Some("propuesta-150000.md"));
        let mes = raiz.path().join("revisiones").join("2026-11");
        assert!(mes.join("propuesta-150000.toml").is_file());
        assert!(mes.join(NOMBRE_DE_LA_PROPUESTA).is_file());
    }

    #[test]
    fn sin_tarjeta_se_niega_y_no_escribe_nada() {
        let raiz = tempfile::tempdir().unwrap();
        let registro = Registro::default();
        let mut sin_tarjeta = entorno(&registro, raiz.path(), 9);
        sin_tarjeta.tarjeta = None;
        let fallo = proponer_y_escribir(&sin_tarjeta).unwrap_err().to_string();
        assert!(fallo.contains("tarjeta"), "{fallo}");
        assert!(!raiz.path().join("revisiones").exists());
    }
}

#[cfg(test)]
mod pruebas_del_uso_real {
    use super::*;
    use crate::registro::modelo::Registro;

    /// La propuesta cuenta lo del registro de entregas del proyecto que se le da.
    #[test]
    fn la_propuesta_lleva_las_cuentas_del_registro_de_entregas() {
        let raiz = tempfile::tempdir().unwrap();
        let entregas = raiz.path().join("entregas.toml");
        ficheros::escribir(
            &entregas,
            "[[entrega]]\npropuesta = \"a.rs\"\nencargo = \"1\"\nnombre_del_encargo = \"n\"\nde = \"c.md\"\nmodelo = \"devstral\"\nfecha = \"f\"\nveredicto = \"pasa\"\nhuella = \"h\"\nestado = \"aceptada\"\nestado_lo_dio = \"programator\"\n",
        )
        .unwrap();
        let registro = Registro { modelo: vec![] };
        let entorno = Entorno {
            registro: &registro,
            ruta_del_registro: raiz.path().join("registro-de-modelos.toml"),
            tarjeta: Some("RTX".to_string()),
            se_cargan: DondeSeCargan::de_la_carpeta(raiz.path().join("modelos")),
            carpeta_de_revisiones: raiz.path().join("revisiones"),
            modelo_en_uso: None,
            ahora: crate::calendario::dia(2026, 11, 25).at(9, 0, 0, 0),
            entregas: Some(entregas),
            motor: MotorDelEquipo::del_binario(None),
            carpeta_del_banco: PathBuf::new(),
            carpeta_de_las_tandas: PathBuf::new(),
        };

        let hecha = proponer_y_escribir(&entorno).unwrap();

        let texto = ficheros::leer(&hecha.ruta).unwrap();
        assert!(texto.contains("| `devstral` | 1 | 1 | 0 |"), "{texto}");
    }
}
