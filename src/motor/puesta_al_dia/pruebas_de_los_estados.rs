//! La puesta al día del motor en disco, de punta a punta: el hilo ([`atender`]) con la lista y,
//! después, el arranque siguiente ([`adoptar_y_limpiar`]), sobre cada estado en que pueden quedar
//! las carpetas de las descargas (completas, sin el motor, sin la ficha, de otra variante) y con
//! cada cosa que puede fallar (la bajada, el borrado, la escritura de la ficha).
//!
//! La tabla de decisiones, sin disco, la recorre `lo_que_dice_decidir_es_lo_que_hace_la_adopcion`;
//! aquí lo que se compara es el texto que lee la persona con lo que pasa en su equipo.

use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, SystemTime};

use super::adopcion::{adoptar_y_limpiar, Adopcion, LimpiezaDeDescargas};
use super::carpetas::{
    borrar_la_descarga, carpeta_de_la_descarga, descargas_pendientes,
    nombre_del_motor_en_este_sistema, Quietud,
};
use super::descarga::pruebas_apoyo::{desempaquetar_de_mentira, FuenteFija};
use super::descarga::Herramientas;
use super::rechazadas;
use super::segundo_plano::pruebas_apoyo::{como_la_api, instalacion};
use super::segundo_plano::{atender, encargo, variante_del_sistema};
use crate::config::Config;
use crate::error::{Error, Resultado};
use crate::ficheros::ruta_del_temporal;
use crate::motor::compilacion::{NumeroDeCompilacion, Variante, VersionDeProgramator};
use crate::motor::comprobacion::{Comprobacion, Estado, Punto};
use crate::motor::ficha::pruebas_apoyo::como_la_lee_la_160;
use crate::motor::ficha::{ruta_de_la_ficha, FichaDelMotor};
use crate::revision::descarga::Fuente;
use crate::revision::pruebas_comunes::sobra_espacio;

/// Cómo está la carpeta de una compilación antes de leer la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carpeta {
    NoEsta,
    Completa { programator: &'static str },
    SinMotor,
    SinFicha,
    DeOtraVariante,
}
use Carpeta::{Completa, DeOtraVariante, NoEsta, SinFicha, SinMotor};

/// Lo que falla en un caso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fallo {
    Ninguno,
    Bajada,
    Borrado,
    Ficha,
}

/// Una compilación de la lista: su número y las versiones con que se comprobó.
type EnLaLista = (&'static str, &'static [&'static str]);

const LAS_LISTAS: [&[EnLaLista]; 5] = [
    &[("b200", &["1.6.0", "1.7.0"])],
    &[("b200", &["1.6.0"])],
    &[("b200", &["1.7.0"])],
    &[("b200", &["1.7.0", "1.6.0"]), ("b300", &["1.7.0"])],
    &[],
];

/// Cómo está la carpeta de la b200.
const LA_B200: [Carpeta; 6] = [
    NoEsta,
    Completa {
        programator: "1.6.0",
    },
    Completa {
        programator: "1.7.0",
    },
    SinMotor,
    SinFicha,
    DeOtraVariante,
];

/// Cómo están las carpetas de la b150, más vieja, y de la b300, más nueva.
const LAS_DEMAS: [(Carpeta, Carpeta); 5] = [
    (NoEsta, NoEsta),
    (
        Completa {
            programator: "1.7.0",
        },
        NoEsta,
    ),
    (
        NoEsta,
        Completa {
            programator: "1.7.0",
        },
    ),
    (SinFicha, SinMotor),
    (SinMotor, SinFicha),
];

fn b(texto: &str) -> NumeroDeCompilacion {
    NumeroDeCompilacion::desde_texto(texto).unwrap()
}

fn otra_variante() -> Variante {
    Variante::TODAS
        .into_iter()
        .find(|variante| *variante != variante_del_sistema())
        .unwrap()
}

/// Lo que dejan los paquetes de la lista: el motor y una biblioteca, con el mismo contenido.
fn paquete() -> Vec<u8> {
    format!(
        "{}=bajado\nggml.dll=bajado\n",
        nombre_del_motor_en_este_sistema()
    )
    .into_bytes()
}

/// La lista con la b100 de fábrica, que ninguna versión de la prueba usa, y `compilaciones`.
fn la_lista(compilaciones: &[EnLaLista]) -> String {
    let huella = crate::ficheros::huella_sha256_de_bytes(&paquete());
    let mut texto = String::from("fabrica = \"b100\"\n");
    let de_fabrica: EnLaLista = ("b100", &["1.5.0"]);
    for (numero, series) in std::iter::once(&de_fabrica).chain(compilaciones) {
        let tambien: Vec<String> = series[1..].iter().map(|v| format!("\"{v}\"")).collect();
        texto.push_str(&format!(
            "[[compilacion]]\nversion = \"{numero}\"\nfecha = \"2026-12-01\"\n\
             programator = \"{}\"\ntambien_comprobada_con = [{}]\narquitecturas = [\"llama\"]\n\
             pre_tokenizadores = [\"qwen2\"]\n[[compilacion.paquete]]\nvariante = \"{}\"\n\
             nombre = \"motor.zip\"\nsha256 = \"{huella}\"\nbytes = {}\n",
            series[0],
            tambien.join(", "),
            variante_del_sistema().nombre(),
            paquete().len(),
        ));
    }
    como_la_api(&texto)
}

/// Pone la carpeta de `numero` como dice `carpeta`, con una biblioteca y el motor que diga.
fn poner(herramientas: &Path, numero: &str, carpeta: Carpeta) {
    let (motor, ficha) = match carpeta {
        NoEsta => return,
        Completa { programator } => (true, Some((variante_del_sistema(), programator))),
        SinMotor => (false, Some((variante_del_sistema(), "1.7.0"))),
        SinFicha => (true, None),
        DeOtraVariante => (true, Some((otra_variante(), "1.7.0"))),
    };
    let donde = carpeta_de_la_descarga(herramientas, b(numero));
    std::fs::create_dir_all(&donde).unwrap();
    std::fs::write(donde.join("ggml.dll"), numero).unwrap();
    if motor {
        std::fs::write(donde.join(nombre_del_motor_en_este_sistema()), numero).unwrap();
    }
    if let Some((variante, programator)) = ficha {
        let ficha = FichaDelMotor::nueva(b(numero), variante).para_programator(programator);
        std::fs::write(ruta_de_la_ficha(&donde), ficha.componer()).unwrap();
    }
}

/// Las compilaciones que nombra `texto`, en orden.
fn compilaciones_de(texto: &str) -> Vec<NumeroDeCompilacion> {
    texto
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(NumeroDeCompilacion::desde_texto)
        .collect()
}

/// Lo que `texto` dice del motor que usará el arranque siguiente: esa compilación, que seguirá el
/// de ahora (`Some(None)`) o nada (`None`).
fn lo_que_dice(texto: &str) -> Option<Option<NumeroDeCompilacion>> {
    if let Some((_, detras)) = texto.split_once("se usará la ") {
        return Some(compilaciones_de(detras).first().copied());
    }
    if texto.contains("al próximo arranque no se usará") || texto.contains("se reintentará") {
        return Some(None);
    }
    let (delante, _) = texto.split_once("se usará al próximo arranque")?;
    Some(compilaciones_de(delante).last().copied())
}

fn en_uso(_: &Path) -> Resultado<()> {
    Err(Error::PuestaAlDiaDelMotor("en uso".into()))
}

fn bien() -> Option<Comprobacion> {
    Some(Comprobacion {
        puntos: Punto::TODOS.iter().map(|p| (*p, Estado::Bien)).collect(),
    })
}

/// Los textos del hilo con `respuesta` en la versión `programator`: la línea y los avisos, en el
/// orden en que se dicen.
fn textos_del_hilo(
    config: &Config,
    programator: &'static str,
    respuesta: &str,
    fallo: Fallo,
) -> Vec<String> {
    let contenido = if fallo == Fallo::Bajada {
        b"otra cosa".to_vec()
    } else {
        paquete()
    };
    let fuente_de = |_: &str| -> Box<dyn Fuente> { Box::new(FuenteFija(contenido.clone())) };
    let externos = Herramientas {
        fuente_de: &fuente_de,
        desempaquetar: &desempaquetar_de_mentira,
        espacio_libre: &sobra_espacio,
        borrar: como_borrar(fallo),
    };
    let (enviar, recibir) = mpsc::channel();
    let avisos = Mutex::new(Vec::new());
    atender(
        &encargo(config, programator).unwrap(),
        Ok(respuesta.to_string()),
        &externos,
        &enviar,
        &|texto: &dyn std::fmt::Display| avisos.lock().unwrap().push(texto.to_string()),
    );
    drop(enviar);
    recibir.iter().chain(avisos.into_inner().unwrap()).collect()
}

fn como_borrar(fallo: Fallo) -> &'static dyn Fn(&Path) -> Resultado<()> {
    if fallo == Fallo::Borrado {
        &en_uso
    } else {
        &borrar_la_descarga
    }
}

/// Con cada estado de las carpetas, cada lista, cada versión y cada fallo, lo último que se dice
/// del motor que usará el arranque siguiente es lo que hace ese arranque, y ningún aviso anterior
/// dice de una descarga que se usará si no es esa. Al adoptar, el motor queda entero (el binario y
/// su biblioteca, de la misma compilación), aunque no se pueda borrar nada, y no queda ninguna
/// descarga que ya no haga falta, completa o a medias, sin decirlo. Y la que se adopta la adoptaría
/// también una 1.6.0 publicada si la lista la da a esta versión y a la 1.6.
#[test]
fn lo_que_se_dice_es_lo_que_pasa_con_cualquier_estado_de_las_carpetas() {
    let mut casos = 0;
    let mut adoptadas = 0;
    let mut con_restos = 0;
    let automaticos = [Fallo::Ninguno, Fallo::Bajada, Fallo::Borrado, Fallo::Ficha]
        .map(|fallo| ("automatico", false, fallo));
    let otros = [
        ("automatico", true, Fallo::Ninguno),
        ("automatico", true, Fallo::Borrado),
        ("avisar", false, Fallo::Borrado),
    ];
    for (modo, rechazada, fallo) in automaticos.into_iter().chain(otros) {
        for lista in LAS_LISTAS {
            let respuesta = la_lista(lista);
            for la_b200 in LA_B200 {
                for (la_b150, la_b300) in LAS_DEMAS {
                    for programator in ["1.6.1", "1.7.0"] {
                        let caso = format!(
                            "{modo}, b200 rechazada {rechazada}, falla {fallo:?}, lista {lista:?}, \
                             b200 {la_b200:?}, b150 {la_b150:?}, b300 {la_b300:?}, {programator}"
                        );
                        let (raiz, config) = instalacion(modo);
                        let herramientas = raiz.path().join("herramientas");
                        std::fs::write(herramientas.join("ggml.dll"), "b100").unwrap();
                        std::fs::write(raiz.path().join("m.gguf"), "un modelo").unwrap();
                        for (numero, carpeta) in
                            [("b150", la_b150), ("b200", la_b200), ("b300", la_b300)]
                        {
                            poner(&herramientas, numero, carpeta);
                            if fallo == Fallo::Ficha && carpeta != NoEsta {
                                // Una carpeta con el nombre del temporal: no se puede escribir.
                                let donde = carpeta_de_la_descarga(&herramientas, b(numero));
                                let temporal = ruta_del_temporal(&ruta_de_la_ficha(&donde));
                                std::fs::create_dir_all(temporal.join("dentro")).unwrap();
                            }
                        }
                        if rechazada {
                            rechazadas::anotar(&herramientas, b("b200")).unwrap();
                        }

                        let textos = textos_del_hilo(&config, programator, &respuesta, fallo);
                        let dichos: Vec<Option<NumeroDeCompilacion>> = textos
                            .iter()
                            .filter_map(|texto| lo_que_dice(texto))
                            .collect();
                        let caso = format!("{caso}: {textos:#?}");
                        let pendientes = descargas_pendientes(&herramientas);

                        let limpieza = LimpiezaDeDescargas {
                            borrar: como_borrar(fallo),
                            quietud: Quietud {
                                ahora: SystemTime::now() + Duration::from_secs(24 * 60 * 60),
                                margen: Duration::from_secs(60),
                            },
                        };
                        let mut avisos = Vec::new();
                        let adopcion = adoptar_y_limpiar(
                            &config,
                            VersionDeProgramator::desde_texto(programator).unwrap(),
                            None,
                            &mut |_| bien(),
                            &mut |aviso| avisos.push(aviso),
                            &limpieza,
                        )
                        .unwrap_or_else(|error| panic!("{caso}: {error}"));
                        let hace = match adopcion {
                            Some(Adopcion::Adoptada { nueva, .. }) => Some(nueva),
                            None => None,
                            otra => panic!("{caso}: {otra:?}"),
                        };
                        casos += 1;

                        assert_eq!(dichos.last().copied().flatten(), hace, "{caso}");
                        for texto in &textos {
                            if texto.contains("Mientras siga ahí") {
                                assert_eq!(lo_que_dice(texto), Some(hace), "{caso}");
                            }
                        }
                        let leido = |fichero: &str| {
                            std::fs::read_to_string(herramientas.join(fichero)).unwrap()
                        };
                        let motor = leido(&nombre_del_motor_en_este_sistema());
                        assert_eq!(motor, leido("ggml.dll"), "el motor, a trozos: {caso}");
                        let Some(nueva) = hace else {
                            assert_eq!(motor, "b100", "{caso}");
                            continue;
                        };
                        adoptadas += 1;
                        assert_ne!(motor, "b100", "{caso}");

                        let ficha = pendientes
                            .iter()
                            .find(|ficha| ficha.compilacion() == nueva)
                            .unwrap();
                        // La que la lista ya no da a esta versión y no se pudo borrar se queda con
                        // su ficha.
                        let esta_serie = VersionDeProgramator::desde_texto(programator)
                            .unwrap()
                            .primera_de_la_serie();
                        let con_la_1_6 = lista.iter().any(|(numero, series)| {
                            b(numero) == nueva
                                && series.contains(&"1.6.0")
                                && series.contains(&esta_serie.as_str())
                        });
                        if con_la_1_6 && fallo != Fallo::Ficha {
                            assert_eq!(
                                como_la_lee_la_160(&ficha.componer()).2.as_deref(),
                                Some("1.6.0"),
                                "{caso}"
                            );
                        }

                        for (numero, estado) in
                            [("b150", la_b150), ("b200", la_b200), ("b300", la_b300)]
                        {
                            let numero = b(numero);
                            let queda = carpeta_de_la_descarga(&herramientas, numero).exists();
                            if numero > nueva || estado == DeOtraVariante && numero != nueva {
                                continue;
                            }
                            let se_dice = avisos.iter().any(|aviso| {
                                aviso.to_lowercase().contains("no se pudo borrar")
                                    && compilaciones_de(aviso).contains(&numero)
                            });
                            assert_eq!(queda, se_dice, "{numero}, {avisos:?}: {caso}");
                            con_restos += usize::from(queda);
                            assert!(!queda || fallo == Fallo::Borrado, "{numero}: {caso}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(
        casos,
        7 * LAS_LISTAS.len() * LA_B200.len() * LAS_DEMAS.len() * 2
    );
    assert!(adoptadas > 100, "{adoptadas}");
    assert!(con_restos > 50, "{con_restos}");
}
