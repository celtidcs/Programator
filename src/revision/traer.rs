//! `--descargar-modelo <repositorio> <fichero>`: traer a la carpeta de modelos un candidato de la
//! búsqueda más reciente o un fichero de la tabla de modelos.
//!
//! Solo se baja lo que está en una de las dos listas, con la huella y el tamaño de la lista, no
//! con lo que diga el servidor en ese momento: así un error al teclear no baja cualquier cosa.

use std::path::{Path, PathBuf};

use super::candidatos::FicheroCandidato;
use super::descarga::{descargar, Aviso, Descarga, Descargado, Fuente};
use super::lista::{self, NOMBRE_DE_LA_LISTA};
use super::motor_del_equipo::{MotorDelEquipo, NoLoCarga};
use super::permiso::{ante_lo_que_no_carga, es_un_si, AnteLoQueNoCarga, QuienDecide};
use super::tabla::lista::{self as lista_de_modelos, NOMBRE_DE_LA_LISTA_DE_MODELOS};
use super::tabla::CARPETA_DE_LA_TABLA;
use super::{mensajes, mes, BYTES_POR_MIB};
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::gguf;

/// Lo que la orden necesita del mundo.
pub struct Entorno<'a> {
    pub carpeta_de_revisiones: PathBuf,
    pub carpeta_de_modelos: PathBuf,
    pub margen_disco_mib: u64,
    pub avisar_cada_mib: u64,
    /// La fuente de un fichero, dado su repositorio y su nombre.
    pub fuente_de: &'a dyn Fn(&str, &str) -> Box<dyn Fuente>,
    pub espacio_libre: &'a dyn Fn(&Path) -> Resultado<u64>,
}

/// En qué quedó la orden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Traido {
    Descargado(Descargado),
    /// Ya estaba en la carpeta de modelos con la huella de la lista.
    YaEstaba(PathBuf),
}

/// Lo que se lee del principio de un fichero, antes de bajarlo, para saber su arquitectura y su
/// pre-tokenizador. En el Qwen4-35B-A3B, `tokenizer.ggml.pre` está en el byte 2778, pero la
/// cabecera entera (vocabulario, uniones y plantilla) llega a unos 10,4 MiB y el orden de las
/// claves no está garantizado; 16 MiB la cubre con margen y es nada al lado del modelo.
pub const COTA_DEL_PRINCIPIO: u64 = 16 * BYTES_POR_MIB;

/// Quién puede decir que sí a bajar lo que el motor instalado no carga, y cómo se le pregunta.
pub enum QuienDescarga<'a> {
    /// Una persona en la terminal: `preguntar` le enseña la pregunta y devuelve lo que contestó.
    Persona(&'a dyn Fn(&str) -> Resultado<String>),
    /// La entrada no es una terminal: nadie puede contestar.
    Nadie,
    /// La revisión autónoma.
    LaRevision,
}

impl QuienDescarga<'_> {
    fn quien(&self) -> QuienDecide {
        match self {
            QuienDescarga::Persona(_) => QuienDecide::Persona,
            QuienDescarga::Nadie => QuienDecide::Nadie,
            QuienDescarga::LaRevision => QuienDecide::LaRevision,
        }
    }
}

/// Con qué motor se compara lo que se baja y quién decide si no lo carga.
pub struct Permiso<'a> {
    pub motor: &'a MotorDelEquipo,
    pub quien: QuienDescarga<'a>,
}

pub fn traer(
    repositorio: &str,
    fichero: &str,
    entorno: &Entorno,
    permiso: &Permiso,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    let candidato = de_las_listas(&entorno.carpeta_de_revisiones, repositorio, fichero)?;
    // Las listas son ficheros que se pueden editar: el nombre se vuelve a comprobar aquí, donde se
    // une a la carpeta de los modelos.
    crate::plataforma::nombres::comprobar_ruta_relativa(&candidato.fichero).map_err(|motivo| {
        Error::Revision(mensajes::nombre_de_fichero_no_valido(
            &candidato.fichero,
            &motivo,
        ))
    })?;
    let (Some(huella), Some(tamano)) = (&candidato.huella_sha256, candidato.tamano) else {
        return Err(Error::Revision(mensajes::sin_huella_o_tamano(
            repositorio,
            fichero,
        )));
    };
    let pedido = FicheroPedido {
        repositorio,
        fichero_en_el_sitio: &candidato.fichero,
        destino: &entorno.carpeta_de_modelos.join(&candidato.fichero),
        huella,
        tamano,
    };
    let en_el_destino = que_hay_en(pedido.destino, huella)?;
    if en_el_destino != EnElDestino::Nada {
        return traer_segun(&pedido, en_el_destino, entorno, avisar);
    }
    let fuente = (entorno.fuente_de)(repositorio, &candidato.fichero);
    let arquitectura = arquitectura_de_la_tabla(&entorno.carpeta_de_revisiones, repositorio);
    if let Some(no_carga) =
        lo_que_no_carga_antes_de_bajar(permiso.motor, arquitectura.as_deref(), fuente.as_ref())
    {
        consentir(&candidato.fichero, &no_carga, &permiso.quien)?;
    }
    bajar(&pedido, fuente.as_ref(), entorno, avisar)
}

/// Lo que el motor instalado no carga del fichero de `fuente`: primero por la arquitectura que da
/// Hugging Face, sin pedir nada; si esa la carga, por el principio del fichero, que trae la
/// arquitectura de verdad y el pre-tokenizador. Si no se sabe el motor, no se pide nada.
fn lo_que_no_carga_antes_de_bajar(
    motor: &MotorDelEquipo,
    arquitectura: Option<&str>,
    fuente: &dyn Fuente,
) -> Option<NoLoCarga> {
    motor.instalada()?;
    if let Some(no_carga) = motor.lo_que_no_carga(arquitectura, None) {
        return Some(no_carga);
    }
    // Sin el principio no se sabe más: lo dirá el motor al cargarlo.
    let principio = fuente.principio(COTA_DEL_PRINCIPIO).ok()?;
    motor.lo_que_no_carga_de(&gguf::leer_el_principio(principio))
}

/// Pregunta o se niega, según quién decide; `Ok` solo si una persona contestó que sí.
fn consentir(fichero: &str, no_carga: &NoLoCarga, quien: &QuienDescarga) -> Resultado<()> {
    match ante_lo_que_no_carga(fichero, no_carga, quien.quien()) {
        AnteLoQueNoCarga::Negarse(motivo) => Err(Error::ModeloQueElMotorNoCarga(motivo)),
        AnteLoQueNoCarga::Preguntar(pregunta) => {
            let QuienDescarga::Persona(preguntar) = quien else {
                return Err(Error::ModeloQueElMotorNoCarga(
                    mensajes::no_se_baja_sin_un_si(fichero),
                ));
            };
            if es_un_si(&preguntar(&pregunta)?) {
                Ok(())
            } else {
                Err(Error::ModeloQueElMotorNoCarga(
                    mensajes::no_se_baja_sin_un_si(fichero),
                ))
            }
        }
    }
}

/// La arquitectura que da Hugging Face del repositorio, si está en la tabla de modelos guardada.
fn arquitectura_de_la_tabla(carpeta_de_revisiones: &Path, repositorio: &str) -> Option<String> {
    let tabla = carpeta_de_revisiones
        .join(CARPETA_DE_LA_TABLA)
        .join(NOMBRE_DE_LA_LISTA_DE_MODELOS);
    let leida = lista_de_modelos::leer(&ficheros::leer(&tabla).ok()?).ok()?;
    leida.modelo(repositorio)?.arquitectura.clone()
}

/// Un fichero que se trae con la huella y el tamaño que ya se saben.
pub(crate) struct FicheroPedido<'a> {
    pub repositorio: &'a str,
    /// Su nombre en el repositorio.
    pub fichero_en_el_sitio: &'a str,
    /// Dónde se deja.
    pub destino: &'a Path,
    pub huella: &'a str,
    pub tamano: u64,
}

/// Si en el destino ya está el fichero con su huella, no se baja; si hay otro con ese nombre, no
/// se pisa; si no, se descarga.
pub(crate) fn traer_fichero(
    pedido: &FicheroPedido,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    let en_el_destino = que_hay_en(pedido.destino, pedido.huella)?;
    traer_segun(pedido, en_el_destino, entorno, avisar)
}

/// Con lo que ya hay en el destino mirado: si está el mismo, nada; si hay otro, no se pisa; si
/// no hay nada, se descarga.
fn traer_segun(
    pedido: &FicheroPedido,
    en_el_destino: EnElDestino,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    let destino = pedido.destino;
    match en_el_destino {
        EnElDestino::ElMismo => return Ok(Traido::YaEstaba(destino.to_path_buf())),
        EnElDestino::Otro => return Err(Error::Revision(mensajes::ya_hay_otro(destino))),
        EnElDestino::Nada => {}
    }
    let fuente = (entorno.fuente_de)(pedido.repositorio, pedido.fichero_en_el_sitio);
    bajar(pedido, fuente.as_ref(), entorno, avisar)
}

/// Descarga el fichero de `fuente` al destino, con su huella y su tamaño.
fn bajar(
    pedido: &FicheroPedido,
    fuente: &dyn Fuente,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(Aviso),
) -> Resultado<Traido> {
    let destino = pedido.destino;
    let descarga = Descarga {
        fuente,
        destino,
        huella_sha256: pedido.huella,
        tamano: pedido.tamano,
        margen_disco: entorno.margen_disco_mib.saturating_mul(BYTES_POR_MIB),
        avisar_cada: entorno.avisar_cada_mib.saturating_mul(BYTES_POR_MIB),
        espacio_libre: entorno.espacio_libre,
    };
    descargar(&descarga, avisar).map(Traido::Descargado)
}

/// Lo que hay ya en el destino de una descarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnElDestino {
    Nada,
    /// Un fichero con la huella pedida.
    ElMismo,
    /// Un fichero con otra huella: no se pisa.
    Otro,
}

pub(crate) fn que_hay_en(destino: &Path, huella: &str) -> Resultado<EnElDestino> {
    if !destino.exists() {
        return Ok(EnElDestino::Nada);
    }
    let que_hay = ficheros::huella_sha256(destino)?;
    Ok(if que_hay.eq_ignore_ascii_case(huella) {
        EnElDestino::ElMismo
    } else {
        EnElDestino::Otro
    })
}

/// El fichero pedido, de la lista de la búsqueda más reciente o, si no está, de la tabla de
/// modelos. Si no está en ninguna, el motivo de la
/// lista del mes y dónde está la tabla.
fn de_las_listas(
    carpeta_de_revisiones: &Path,
    repositorio: &str,
    fichero: &str,
) -> Resultado<FicheroCandidato> {
    let fallo = match de_la_lista(carpeta_de_revisiones, repositorio, fichero) {
        Ok(candidato) => return Ok(candidato),
        Err(fallo) => fallo,
    };
    let tabla = carpeta_de_revisiones
        .join(CARPETA_DE_LA_TABLA)
        .join(NOMBRE_DE_LA_LISTA_DE_MODELOS);
    if let Some(candidato) = de_la_tabla(&tabla, repositorio, fichero)? {
        return Ok(candidato);
    }
    Err(Error::Revision(mensajes::tampoco_en_la_tabla(
        &causa_de(&fallo),
        &tabla,
    )))
}

fn causa_de(fallo: &Error) -> String {
    match fallo {
        Error::Revision(causa) => causa.clone(),
        otro => otro.to_string(),
    }
}

/// El fichero de la tabla, si está entero, con huella y con tamaño. Sin tabla, `None`.
fn de_la_tabla(
    tabla: &Path,
    repositorio: &str,
    fichero: &str,
) -> Resultado<Option<FicheroCandidato>> {
    if !tabla.is_file() {
        return Ok(None);
    }
    let leida = lista_de_modelos::leer(&ficheros::leer(tabla)?)?;
    let modelo = leida.modelo(repositorio);
    Ok(leida
        .descargable(repositorio, fichero)
        .map(|guardado| FicheroCandidato {
            repositorio: repositorio.to_string(),
            fichero: guardado.nombre.clone(),
            cuantizacion: guardado.cuantizacion.clone(),
            tamano: guardado.tamano,
            huella_sha256: guardado.huella_sha256.clone(),
            licencia: modelo.and_then(|m| m.licencia.clone()),
            ultima_modificacion: modelo.and_then(|m| m.ultima_modificacion.clone()),
            descargas: modelo.and_then(|m| m.descargas),
        }))
}

/// El candidato con ese repositorio y ese fichero en la lista de la revisión más reciente.
fn de_la_lista(
    carpeta_de_revisiones: &Path,
    repositorio: &str,
    fichero: &str,
) -> Resultado<FicheroCandidato> {
    let ruta = mes::el_mas_reciente(carpeta_de_revisiones, NOMBRE_DE_LA_LISTA)?
        .ok_or_else(|| Error::Revision(mensajes::sin_revision(carpeta_de_revisiones)))?;
    let leida = lista::leer(&ficheros::leer(&ruta)?)?;
    leida
        .candidatos
        .into_iter()
        .map(|entrada| entrada.fichero)
        .find(|c| c.repositorio == repositorio && c.fichero == fichero)
        .ok_or_else(|| Error::Revision(mensajes::no_esta_en_la_lista(repositorio, fichero, &ruta)))
}

#[cfg(test)]
mod pruebas {
    use std::cell::Cell;

    use super::*;
    use crate::motor::gguf::pruebas_apoyo::{cabecera_valida, ValorPrueba};
    use crate::revision::lista::{EntradaDeLaLista, ListaDeCandidatos};
    use crate::revision::motor_del_equipo::pruebas_apoyo::motor_b1;
    use crate::revision::pruebas_comunes::{
        sobra_espacio, FuenteDeCabecera, FuenteFija, CONTENIDO_DE_LA_FUENTE_FIJA as CONTENIDO,
    };

    /// La cabecera de un GGUF de juguete con esa arquitectura y ese pre-tokenizador.
    fn gguf(arquitectura: &str, pre: &str) -> Vec<u8> {
        cabecera_valida(&[
            (
                "general.architecture",
                ValorPrueba::Cadena(arquitectura.into()),
            ),
            ("tokenizer.ggml.pre", ValorPrueba::Cadena(pre.into())),
        ])
    }

    fn fallo_de(traido: Resultado<Traido>) -> Error {
        match traido {
            Ok(traido) => panic!("se trajo: {traido:?}"),
            Err(fallo) => fallo,
        }
    }

    /// Sin terminal, una arquitectura que el motor instalado no carga, según la tabla, no se
    /// baja: se dice por qué y qué hacer, sin pedir ni el principio.
    #[test]
    fn sin_terminal_lo_que_el_motor_no_carga_no_se_baja() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("qwen5", "llama3");
        tabla_con(raiz.path(), "qwen5", &contenido);
        let fuente = FuenteDeCabecera::nueva(contenido);
        let fallo = fallo_de(traer_con_motor(raiz.path(), &fuente, QuienDescarga::Nadie));
        let Error::ModeloQueElMotorNoCarga(motivo) = &fallo else {
            panic!("{fallo:?}");
        };
        assert!(motivo.contains("«qwen5»"), "{motivo}");
        assert!(motivo.contains("no es una terminal"), "{motivo}");
        assert_eq!((fuente.principios.get(), fuente.aperturas.get()), (0, 0));
        assert!(!raiz.path().join("modelos").join("t.gguf").exists());
    }

    /// A una persona se le pregunta: con «sí» se baja y con cualquier otra cosa no.
    #[test]
    fn a_una_persona_se_le_pregunta_y_solo_un_si_lo_baja() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("qwen5", "llama3");
        tabla_con(raiz.path(), "qwen5", &contenido);
        let fuente = FuenteDeCabecera::nueva(contenido.clone());
        let preguntas = std::cell::RefCell::new(Vec::new());
        let contesta = |respuesta: &'static str| {
            let preguntas = &preguntas;
            move |pregunta: &str| -> Resultado<String> {
                preguntas.borrow_mut().push(pregunta.to_string());
                Ok(respuesta.to_string())
            }
        };
        let no = contesta("no\n");
        let fallo = fallo_de(traer_con_motor(
            raiz.path(),
            &fuente,
            QuienDescarga::Persona(&no),
        ));
        assert!(fallo.to_string().contains("no contestaste «sí»"), "{fallo}");
        assert_eq!(fuente.aperturas.get(), 0);
        let si = contesta("sí\n");
        let traido = traer_con_motor(raiz.path(), &fuente, QuienDescarga::Persona(&si)).unwrap();
        assert!(matches!(traido, Traido::Descargado(_)), "{traido:?}");
        assert_eq!(fuente.aperturas.get(), 1);
        let preguntas = preguntas.borrow();
        assert_eq!(preguntas.len(), 2);
        assert!(preguntas[0].contains("«t.gguf»") && preguntas[0].contains("«qwen5»"));
    }

    /// La revisión autónoma no lo baja y lo anota como no evaluado.
    #[test]
    fn la_revision_no_baja_lo_que_el_motor_no_carga() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("qwen5", "llama3");
        tabla_con(raiz.path(), "qwen5", &contenido);
        let fuente = FuenteDeCabecera::nueva(contenido);
        let fallo = fallo_de(traer_con_motor(
            raiz.path(),
            &fuente,
            QuienDescarga::LaRevision,
        ));
        assert!(
            matches!(&fallo, Error::ModeloQueElMotorNoCarga(m) if m.contains("no evaluado")),
            "{fallo:?}"
        );
        assert_eq!(fuente.aperturas.get(), 0);
    }

    /// Con una arquitectura que carga, se mira el principio del fichero: un pre-tokenizador que
    /// el motor no conoce también se dice antes de bajar.
    #[test]
    fn el_pre_tokenizador_se_mira_en_el_principio_antes_de_bajar() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("qwen4exp", "qwen4");
        tabla_con(raiz.path(), "qwen4exp", &contenido);
        let fuente = FuenteDeCabecera::nueva(contenido);
        let fallo = fallo_de(traer_con_motor(raiz.path(), &fuente, QuienDescarga::Nadie));
        assert!(fallo.to_string().contains("«qwen4»"), "{fallo}");
        assert_eq!((fuente.principios.get(), fuente.aperturas.get()), (1, 0));
    }

    /// Lo que el motor carga se baja sin preguntar, tras mirar su principio.
    #[test]
    fn lo_que_el_motor_carga_se_baja_sin_preguntar() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("llama", "llama3");
        tabla_con(raiz.path(), "llama", &contenido);
        let fuente = FuenteDeCabecera::nueva(contenido);
        let traido = traer_con_motor(raiz.path(), &fuente, QuienDescarga::Nadie).unwrap();
        assert!(matches!(traido, Traido::Descargado(_)), "{traido:?}");
        assert_eq!((fuente.principios.get(), fuente.aperturas.get()), (1, 1));
    }

    /// Lo que ya está con su huella no se pregunta ni se mira: no hay nada que bajar.
    #[test]
    fn lo_que_ya_esta_no_se_pregunta() {
        let raiz = tempfile::tempdir().unwrap();
        let contenido = gguf("qwen5", "llama3");
        tabla_con(raiz.path(), "qwen5", &contenido);
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        std::fs::write(modelos.join("t.gguf"), &contenido).unwrap();
        let fuente = FuenteDeCabecera::nueva(contenido);
        let traido = traer_con_motor(raiz.path(), &fuente, QuienDescarga::Nadie).unwrap();
        assert_eq!(traido, Traido::YaEstaba(modelos.join("t.gguf")));
        assert_eq!(fuente.principios.get(), 0);
    }

    /// Sin motor que preguntar no se mira nada antes de bajar.
    #[test]
    fn sin_motor_no_se_mira_el_principio() {
        let fuente = FuenteDeCabecera::nueva(gguf("qwen5", "qwen4"));
        let sin_motor = MotorDelEquipo::del_binario(None);
        assert_eq!(
            lo_que_no_carga_antes_de_bajar(&sin_motor, Some("qwen5"), &fuente),
            None
        );
        assert_eq!(fuente.principios.get(), 0);
    }

    fn huella(bytes: &[u8]) -> String {
        crate::ficheros::huella_sha256_de_bytes(bytes)
    }

    /// Escribe una lista con un candidato en `revisiones/<mes>`.
    fn escribir_lista(raiz: &Path, mes: &str, fichero: &str) {
        let carpeta = raiz.join("revisiones").join(mes);
        ficheros::crear_carpeta(&carpeta).unwrap();
        let candidato = FicheroCandidato {
            repositorio: "a/b".into(),
            fichero: fichero.into(),
            cuantizacion: "Q4_K_M".into(),
            tamano: Some(CONTENIDO.len() as u64),
            huella_sha256: Some(huella(CONTENIDO)),
            licencia: None,
            ultima_modificacion: None,
            descargas: None,
        };
        let lista = ListaDeCandidatos {
            fecha: format!("{mes}-01"),
            tarjeta: "t".into(),
            vram_mib: 1,
            cabe_mib: 1,
            candidatos: vec![EntradaDeLaLista::nueva(candidato, "https://x")],
            ya_descargados: vec![],
        };
        ficheros::escribir(
            &carpeta.join(NOMBRE_DE_LA_LISTA),
            &lista::escribir(&lista).unwrap(),
        )
        .unwrap();
    }

    fn traer_en(raiz: &Path, fichero: &str, pedidas: &Cell<u32>) -> Resultado<Traido> {
        let fuente_de = |_: &str, _: &str| -> Box<dyn Fuente> {
            pedidas.set(pedidas.get() + 1);
            Box::new(FuenteFija)
        };
        let entorno = Entorno {
            carpeta_de_revisiones: raiz.join("revisiones"),
            carpeta_de_modelos: raiz.join("modelos"),
            margen_disco_mib: 0,
            avisar_cada_mib: 512,
            fuente_de: &fuente_de,
            espacio_libre: &sobra_espacio,
        };
        let sin_motor = MotorDelEquipo::del_binario(None);
        let permiso = Permiso {
            motor: &sin_motor,
            quien: QuienDescarga::Nadie,
        };
        traer("a/b", fichero, &entorno, &permiso, &mut |_| {})
    }

    /// Una tabla de modelos con `t.gguf` en `a/b`, de esa arquitectura y con la huella y el
    /// tamaño de `contenido`.
    fn tabla_con(raiz: &Path, arquitectura: &str, contenido: &[u8]) {
        use crate::revision::tabla::lista::pruebas::{fichero as guardado, modelo};
        use crate::revision::tabla::lista::ListaDeModelos;
        let carpeta = raiz.join("revisiones").join(CARPETA_DE_LA_TABLA);
        ficheros::crear_carpeta(&carpeta).unwrap();
        let mut repositorio = modelo(
            "a/b",
            vec![guardado(
                "t.gguf",
                Some(&huella(contenido)),
                Some(contenido.len() as u64),
            )],
        );
        repositorio.arquitectura = Some(arquitectura.into());
        let tabla = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![repositorio],
        };
        ficheros::escribir(
            &carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
            &lista_de_modelos::escribir(&tabla).unwrap(),
        )
        .unwrap();
    }

    /// Trae `t.gguf` de `fuente` con el motor de la b1 y quien decide.
    fn traer_con_motor(
        raiz: &Path,
        fuente: &FuenteDeCabecera,
        quien: QuienDescarga,
    ) -> Resultado<Traido> {
        let fuente_de = |_: &str, _: &str| -> Box<dyn Fuente> { Box::new(fuente.clone()) };
        let entorno = Entorno {
            carpeta_de_revisiones: raiz.join("revisiones"),
            carpeta_de_modelos: raiz.join("modelos"),
            margen_disco_mib: 0,
            avisar_cada_mib: 512,
            fuente_de: &fuente_de,
            espacio_libre: &sobra_espacio,
        };
        let motor = motor_b1();
        let permiso = Permiso {
            motor: &motor,
            quien,
        };
        traer("a/b", "t.gguf", &entorno, &permiso, &mut |_| {})
    }

    #[test]
    fn lo_que_esta_en_la_lista_mas_reciente_se_descarga_a_modelos() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-10", "viejo.gguf");
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        let pedidas = Cell::new(0);
        let traido = traer_en(raiz.path(), "m.gguf", &pedidas).unwrap();
        let destino = raiz.path().join("modelos").join("m.gguf");
        assert!(matches!(traido, Traido::Descargado(ref d) if d.ruta == destino));
        assert_eq!(std::fs::read(destino).unwrap(), CONTENIDO);
    }

    /// Un nombre de la lista que sale de la carpeta de los modelos (la lista es un fichero que se
    /// puede editar) no se descarga: ni se pide nada ni se escribe fuera.
    #[test]
    fn un_nombre_de_la_lista_que_saldria_de_modelos_no_se_descarga() {
        for fichero in [
            "../fuera.gguf",
            "sub/../../fuera.gguf",
            "NUL.gguf",
            "m.gguf:flujo",
        ] {
            let raiz = tempfile::tempdir().unwrap();
            escribir_lista(raiz.path(), "2026-11", fichero);
            let pedidas = Cell::new(0);
            let fallo = traer_en(raiz.path(), fichero, &pedidas)
                .unwrap_err()
                .to_string();
            assert!(fallo.contains("no se descarga"), "«{fichero}»: {fallo}");
            assert_eq!(pedidas.get(), 0, "«{fichero}»");
            assert!(!raiz.path().join("fuera.gguf").exists());
            assert!(!raiz.path().join("fuera.gguf.parcial").exists());
        }
    }

    #[test]
    fn lo_que_no_esta_en_la_lista_mas_reciente_se_niega_y_dice_donde_mirar() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-10", "viejo.gguf");
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        let pedidas = Cell::new(0);
        let fallo = traer_en(raiz.path(), "viejo.gguf", &pedidas)
            .unwrap_err()
            .to_string();
        assert!(
            fallo.contains("2026-11") && fallo.contains("candidatos.md"),
            "{fallo}"
        );
        assert_eq!(pedidas.get(), 0);
    }

    #[test]
    fn sin_ninguna_revision_se_niega_y_dice_que_hay_que_buscar() {
        let raiz = tempfile::tempdir().unwrap();
        let pedidas = Cell::new(0);
        let fallo = traer_en(raiz.path(), "m.gguf", &pedidas)
            .unwrap_err()
            .to_string();
        assert!(fallo.contains("--revision-buscar"), "{fallo}");
        assert_eq!(pedidas.get(), 0);
    }

    /// Escribe una tabla de modelos con `fichero` en `a/b`, entero o partido.
    fn escribir_tabla(raiz: &Path, fichero: &str, partes: Option<usize>) {
        use crate::revision::tabla::lista::pruebas::{fichero as guardado, modelo};
        use crate::revision::tabla::lista::ListaDeModelos;
        let carpeta = raiz.join("revisiones").join(CARPETA_DE_LA_TABLA);
        ficheros::crear_carpeta(&carpeta).unwrap();
        let mut entrada = guardado(
            fichero,
            Some(&huella(CONTENIDO)),
            Some(CONTENIDO.len() as u64),
        );
        entrada.partes = partes;
        let tabla = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo("a/b", vec![entrada])],
        };
        ficheros::escribir(
            &carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
            &lista_de_modelos::escribir(&tabla).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn t10_un_fichero_de_la_tabla_se_descarga_aunque_no_haya_busqueda() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_tabla(raiz.path(), "t.gguf", None);
        let pedidas = Cell::new(0);
        let traido = traer_en(raiz.path(), "t.gguf", &pedidas).unwrap();
        let destino = raiz.path().join("modelos").join("t.gguf");
        assert!(matches!(traido, Traido::Descargado(ref d) if d.ruta == destino));
        assert_eq!(std::fs::read(destino).unwrap(), CONTENIDO);
    }

    #[test]
    fn t10_un_fichero_de_la_tabla_se_descarga_aunque_la_busqueda_no_lo_tenga() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        escribir_tabla(raiz.path(), "t.gguf", None);
        let pedidas = Cell::new(0);
        assert!(traer_en(raiz.path(), "t.gguf", &pedidas).is_ok());
        assert_eq!(pedidas.get(), 1);
    }

    #[test]
    fn t10_lo_que_no_esta_en_ninguna_lista_se_niega_y_nombra_las_dos() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        escribir_tabla(raiz.path(), "partido.gguf", Some(2));
        let pedidas = Cell::new(0);
        for pedido in ["otro.gguf", "partido.gguf"] {
            let fallo = traer_en(raiz.path(), pedido, &pedidas)
                .unwrap_err()
                .to_string();
            assert!(
                fallo.contains("candidatos.md") && fallo.contains("modelos.toml"),
                "{fallo}"
            );
            assert!(fallo.contains("--modelos"), "{fallo}");
        }
        assert_eq!(pedidas.get(), 0);
    }

    #[test]
    fn el_que_ya_esta_con_su_huella_no_se_descarga() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        std::fs::write(modelos.join("m.gguf"), CONTENIDO).unwrap();
        let pedidas = Cell::new(0);
        let traido = traer_en(raiz.path(), "m.gguf", &pedidas).unwrap();
        assert_eq!(traido, Traido::YaEstaba(modelos.join("m.gguf")));
        assert_eq!(pedidas.get(), 0);
    }

    #[test]
    fn otro_fichero_con_el_mismo_nombre_no_se_pisa() {
        let raiz = tempfile::tempdir().unwrap();
        escribir_lista(raiz.path(), "2026-11", "m.gguf");
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        std::fs::write(modelos.join("m.gguf"), b"otra cosa").unwrap();
        let pedidas = Cell::new(0);
        let fallo = traer_en(raiz.path(), "m.gguf", &pedidas)
            .unwrap_err()
            .to_string();
        assert!(fallo.contains("m.gguf"), "{fallo}");
        assert_eq!(std::fs::read(modelos.join("m.gguf")).unwrap(), b"otra cosa");
        assert_eq!(pedidas.get(), 0);
    }

    #[test]
    fn que_hay_en_compara_la_huella_sin_distinguir_mayusculas() {
        let raiz = tempfile::tempdir().unwrap();
        let destino = raiz.path().join("m.gguf");
        assert_eq!(que_hay_en(&destino, "ab").unwrap(), EnElDestino::Nada);
        std::fs::write(&destino, b"un modelo").unwrap();
        let en_mayusculas = huella(b"un modelo").to_uppercase();
        assert_eq!(
            que_hay_en(&destino, &en_mayusculas).unwrap(),
            EnElDestino::ElMismo
        );
        assert_eq!(
            que_hay_en(&destino, &huella(b"otra cosa")).unwrap(),
            EnElDestino::Otro
        );
    }
}
