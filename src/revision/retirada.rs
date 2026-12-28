//! `--retirar-modelo <fichero>`: anotar la retirada en el registro y borrar el modelo, que puede ser
//! un fichero o un juego de partes, completo o no.
//!
//! El registro se escribe **antes** de borrar: si el borrado falla, la retirada consta y el
//! fichero sigue, y se dice así. Al revés quedaría un modelo borrado sin constancia. Un partido se
//! borra empezando por la primera parte; si se corta, queda un juego incompleto, y repetir la orden
//! lo termina.

mod ficheros_a_retirar;
pub(super) mod proteccion;

use std::path::{Path, PathBuf};

use crate::calendario::Dia;

use self::ficheros_a_retirar::{el_que_no_se_pidio, elegir, ARetirar, Eleccion};
use self::proteccion::{exigir_que_los_abra_el_nombre, exigir_segun, LoQueSeVa};
use super::mensajes;
use super::mes;
use super::redaccion::{leer_retiradas, RetiradasPropuestas, NOMBRE_DE_LAS_RETIRADAS};
use super::FORMATO_DEL_DIA;
use crate::error::{Error, Resultado};
use crate::ficheros::{self, Ficha};
use crate::motor::carpeta_de_modelos;
use crate::motor::fichero_de_modelo::con_extension;
use crate::motor::partes::{
    escrito_con_el_nombre, leer_parte, nombre_del_modelo, se_llama, LoAbre,
};
use crate::registro::modelo::{self, EntradaDeModelo, Registro};

/// Lo que la orden necesita del mundo.
pub struct Entorno {
    pub carpeta_de_modelos: PathBuf,
    pub carpeta_de_revisiones: PathBuf,
    pub ruta_del_registro: PathBuf,
    /// El nombre, sin extensión, del modelo de `programator.toml`.
    pub modelo_en_uso: Option<String>,
    /// Todos sus ficheros. Un modelo de la carpeta puede ser alguno de ellos con otro nombre.
    pub ficheros_en_uso: Vec<PathBuf>,
    /// La huella con que se midió lo que se retira, si se decide por sus notas: a otro contenido no se
    /// le toca. `None` si lo pide una persona, que decide ella.
    pub huella_medida: Option<String>,
    pub hoy: Dia,
}

/// Una retirada hecha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retirada {
    /// El fichero con que se cargaba el modelo: en un partido, la primera parte.
    pub ruta: PathBuf,
    /// Si el modelo estaba partido en dos ficheros o más.
    pub partido: bool,
    /// Si estaban todos sus ficheros y no sobraba ninguno.
    pub completo: bool,
    /// Los ficheros que se han borrado, sin carpeta. Ninguno si ya no estaban y solo se ha anotado la
    /// retirada.
    pub borrados: Vec<String>,
    /// Cuántas entradas del registro eran del modelo y quedaron anotadas.
    pub anotadas: usize,
    pub motivo: String,
    /// El espacio que queda libre, en bytes, en cuanto ningún programa tenga abiertos los ficheros: si
    /// alguno los tiene, el sistema lo guarda hasta que los cierre.
    pub liberados: u64,
    /// El que no se puede dar por libre, en bytes: otro nombre lleva al mismo contenido, o no se sabe.
    pub sin_liberar: u64,
}

/// Si, de los ficheros de la carpeta, el primer nombre abre el que se llama como el segundo.
type LoAbreDeLaCarpeta<'d> = &'d dyn Fn(&[(String, u64)], &str, &str) -> bool;

/// Lo que la retirada le pide al disco, aparte para probar uno que falla o que contesta mal.
struct Disco<'d> {
    ficha: &'d dyn Fn(&Path) -> std::io::Result<Ficha>,
    lo_abre: LoAbreDeLaCarpeta<'d>,
    borrar: &'d mut dyn FnMut(&Path) -> std::io::Result<()>,
}

/// Lo que se dice antes de leer entero el fichero con que se carga el modelo: cuál es y cuántos bytes hay
/// que leer como mucho.
pub type Avisar<'a> = &'a mut dyn FnMut(&str, u64);

pub fn retirar(fichero: &str, entorno: &Entorno, avisar: Avisar) -> Resultado<Retirada> {
    let disco = Disco {
        ficha: &ficheros::ficha,
        lo_abre: &|hay, buscado, hallado| {
            carpeta_de_modelos::como_los_abre(&entorno.carpeta_de_modelos, hay)(buscado, hallado)
        },
        borrar: &mut |ruta| std::fs::remove_file(ruta),
    };
    retirar_del_disco(fichero, entorno, disco, avisar)
}

fn retirar_del_disco(
    pedido: &str,
    entorno: &Entorno,
    disco: Disco,
    avisar: Avisar,
) -> Resultado<Retirada> {
    if let Some(negativa) = negativa(pedido, entorno.modelo_en_uso.as_deref()) {
        return Err(Error::Revision(negativa));
    }
    let nombre = nombre_del_modelo(pedido).unwrap_or_default();
    let con_tamano = carpeta_de_modelos::ficheros_con_tamano(&entorno.carpeta_de_modelos)?;
    let en_la_carpeta: Vec<String> = con_tamano.iter().map(|(f, _)| f.clone()).collect();
    let lo_abre = |buscado: &str, hallado: &str| (disco.lo_abre)(&con_tamano, buscado, hallado);
    // El modelo en uso puede estar escrito con otras mayúsculas que lo pedido y que su fichero.
    let se_llama_como_el_en_uso = |f: &str| {
        let en_uso = entorno.modelo_en_uso.as_deref();
        en_uso.is_some_and(|en_uso| se_llama(f, en_uso, &lo_abre))
    };
    let es_de_los_dos = |f: &String| se_llama(f, nombre, &lo_abre) && se_llama_como_el_en_uso(f);
    if en_la_carpeta.iter().any(es_de_los_dos) {
        return Err(Error::Revision(mensajes::retirar_el_modelo_en_uso(pedido)));
    }
    let mut registro = modelo::leer_tal_cual(&entorno.ruta_del_registro)?;
    let elegido = que_se_retira(pedido, nombre, &en_la_carpeta, &registro, &lo_abre, &|| {
        let se_abre = |fichero: &str| {
            let ruta = entorno.carpeta_de_modelos.join(fichero);
            (disco.ficha)(&ruta).is_ok() && !ruta.is_dir()
        };
        // El nombre de un modelo puede ser el de uno partido.
        let mut como_lo_pedido = en_la_carpeta
            .iter()
            .filter_map(|fichero| escrito_con_el_nombre(fichero, nombre));
        se_abre(pedido)
            || (leer_parte(pedido).is_none() && como_lo_pedido.any(|parte| se_abre(&parte)))
    })?;
    if let Some(ajeno) = el_que_no_se_pidio(pedido, &elegido.ficheros) {
        return Err(Error::Revision(mensajes::retirar_lo_que_no_se_pidio(
            pedido, ajeno,
        )));
    }
    let propuesta = propuesta_mas_reciente(&entorno.carpeta_de_revisiones)?;
    // La propuesta lo nombra como está en la carpeta, y no como se haya escrito.
    let el_suyo = nombre_del_modelo(&elegido.se_carga_con).unwrap_or(nombre);
    let motivo = motivo(propuesta.as_ref(), el_suyo);
    let es_su_nombre = |otro: &str| {
        otro.eq_ignore_ascii_case(nombre)
            || elegido.ficheros.iter().any(|f| se_llama(f, otro, &lo_abre))
    };

    let en_modelos = |fichero: &str| entorno.carpeta_de_modelos.join(fichero);
    let rutas: Vec<PathBuf> = elegido.ficheros.iter().map(|f| en_modelos(f)).collect();
    let lo_que_se_va = exigir_segun(
        &rutas,
        &entorno.ficheros_en_uso,
        &entorno.carpeta_de_modelos,
        disco.ficha,
    )?;
    exigir_que_los_abra_el_nombre(
        pedido,
        &elegido.ficheros,
        &entorno.carpeta_de_modelos,
        disco.ficha,
    )?;
    let ocupado = ficheros::ocupado_por(&rutas)?;
    let ruta = en_modelos(&elegido.se_carga_con);
    let se_quedan: Vec<&(String, u64)> = con_tamano
        .iter()
        .filter(|(fichero, _)| !elegido.ficheros.contains(fichero))
        .collect();
    let copias = posibles_copias_con_su_nombre(&elegido, el_suyo, &con_tamano, &se_quedan);
    if elegido.completo {
        let pesan = |ficheros: &[String]| -> u64 {
            let suyos = con_tamano.iter().filter(|(f, _)| ficheros.contains(f));
            suyos.map(|(_, bytes)| bytes).sum()
        };
        avisar(
            &elegido.se_carga_con,
            pesan(&elegido.ficheros).saturating_add(pesan(&copias)),
        );
    }
    let huella = elegido
        .completo
        .then(|| carpeta_de_modelos::huella_del_modelo(&ruta))
        .transpose()?;
    let es_la_medida = |medida: &str| {
        let la_suya = huella.as_deref();
        la_suya.is_some_and(|huella| huella.eq_ignore_ascii_case(medida))
    };
    if entorno
        .huella_medida
        .as_deref()
        .is_some_and(|m| !es_la_medida(m))
    {
        return Err(Error::Revision(mensajes::retirar_uno_que_no_se_midio(
            &elegido.se_carga_con,
        )));
    }
    // Un enlace duro o una copia tienen la misma huella, y no se han retirado.
    let queda_su_copia = alguno_tiene_la_huella(&copias, huella.as_deref(), entorno)?;
    let es_de_uno_que_se_queda = |medido: &str| {
        let es_el_en_uso = |en_uso: &str| en_uso.eq_ignore_ascii_case(medido);
        // Escrito con otras mayúsculas también es el suyo, si no se queda uno que se llame así.
        let se_queda_ese = || {
            let nombres = se_quedan.iter().map(|(f, _)| nombre_del_modelo(f));
            nombres.flatten().any(|nombre| nombre == medido)
        };
        if medido == el_suyo || (medido.eq_ignore_ascii_case(el_suyo) && !se_queda_ese()) {
            return queda_su_copia;
        }
        entorno.modelo_en_uso.as_deref().is_some_and(es_el_en_uso)
            || se_quedan.iter().any(|(f, _)| se_llama(f, medido, &lo_abre))
            || (lo_que_se_va == LoQueSeVa::SigueEnElQueSeUsa && !es_su_nombre(medido))
    };
    let anotadas = anotar(
        &mut registro,
        |entrada| {
            let medido = con_extension(&entrada.nombre);
            !nombre_del_modelo(&medido).is_some_and(es_de_uno_que_se_queda)
                && es_del_retirado(
                    entrada,
                    &es_su_nombre,
                    huella.as_deref(),
                    elegido.queda_otro,
                )
        },
        &entorno.hoy.strftime(FORMATO_DEL_DIA).to_string(),
        &motivo,
    );
    if anotadas > 0 {
        modelo::escribir(&entorno.ruta_del_registro, &registro)?;
    }
    let mut borrados = Vec::new();
    for ruta in &rutas {
        (disco.borrar)(ruta).map_err(|causa| {
            Error::Revision(mensajes::retirada_sin_borrar(
                ruta,
                elegido.partido,
                &borrados,
                anotadas,
                &causa,
            ))
        })?;
        borrados.push(ficheros::nombre_de(ruta));
    }
    Ok(Retirada {
        ruta,
        partido: elegido.partido,
        completo: elegido.completo,
        borrados,
        anotadas,
        motivo,
        liberados: ocupado.solo_suyo,
        sin_liberar: ocupado.sin_liberar,
    })
}

/// Los ficheros del modelo o, si ya no están, ninguno: entonces basta con que el registro lo tenga
/// sin retirar. Si no hay ni una cosa ni la otra, o hay varios entre los que elegir, el error. También
/// si ninguno se llama así pero el disco abre uno con ese nombre (`se_abre`): sigue ahí.
fn que_se_retira(
    fichero: &str,
    nombre: &str,
    en_la_carpeta: &[String],
    registro: &Registro,
    lo_abre: LoAbre,
    se_abre: &dyn Fn() -> bool,
) -> Resultado<ARetirar> {
    let se_llama_asi = |otro: &str| otro.eq_ignore_ascii_case(nombre);
    match elegir(fichero, en_la_carpeta, lo_abre) {
        Eleccion::Hay(elegido) => Ok(elegido),
        Eleccion::Varios(primeras) => Err(Error::Revision(mensajes::retirar_uno_de_varios(
            fichero, &primeras,
        ))),
        Eleccion::NoEsta { .. } if se_abre() => Err(Error::Revision(
            mensajes::retirar_lo_que_se_llama_de_otra_manera(fichero),
        )),
        Eleccion::NoEsta { queda_otro: false }
            if registro
                .modelo
                .iter()
                .any(|e| sin_retirar(e, &se_llama_asi)) =>
        {
            Ok(ARetirar {
                se_carga_con: fichero.to_string(),
                ficheros: Vec::new(),
                completo: false,
                partido: false,
                queda_otro: false,
            })
        }
        Eleccion::NoEsta { .. } => Err(Error::Revision(mensajes::retirar_lo_que_no_esta(fichero))),
    }
}

/// Los que se quedan en la carpeta y pueden ser el mismo modelo con el mismo nombre, porque pesan lo
/// mismo: uno de un solo fichero puede estar también como «-00001-of-00001».
fn posibles_copias_con_su_nombre(
    elegido: &ARetirar,
    el_suyo: &str,
    con_tamano: &[(String, u64)],
    se_quedan: &[&(String, u64)],
) -> Vec<String> {
    let [unico] = &elegido.ficheros[..] else {
        return Vec::new();
    };
    let pesa = con_tamano
        .iter()
        .find(|(fichero, _)| fichero == unico)
        .map(|(_, bytes)| bytes);
    se_quedan
        .iter()
        .filter(|(fichero, bytes)| {
            Some(bytes) == pesa && nombre_del_modelo(fichero) == Some(el_suyo)
        })
        .map(|(fichero, _)| fichero.clone())
        .collect()
}

/// Si alguno de esos ficheros de la carpeta tiene esa huella. Sin huella con que comparar, no.
fn alguno_tiene_la_huella(
    copias: &[String],
    huella: Option<&str>,
    entorno: &Entorno,
) -> Resultado<bool> {
    let Some(huella) = huella else {
        return Ok(false);
    };
    for copia in copias {
        if ficheros::huella_sha256(&entorno.carpeta_de_modelos.join(copia))? == huella {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Si una entrada del registro es del modelo que se retira, en cualquier tarjeta. Con todos sus
/// ficheros, las de su huella, que son el mismo modelo. Si falta alguno no hay huella con que
/// compararlas, y son las de su nombre sin retirar, salvo que quede otro modelo que se llame igual.
/// Las que se midieron tomando una parte suya por el modelo entero se anotan en los dos casos.
fn es_del_retirado(
    entrada: &EntradaDeModelo,
    es_su_nombre: &dyn Fn(&str) -> bool,
    huella: Option<&str>,
    queda_otro: bool,
) -> bool {
    let por_el_nombre = sin_retirar(entrada, es_su_nombre);
    let es_de_un_trozo = por_el_nombre && entrada.modelo().is_none();
    match huella {
        Some(huella) => entrada.huella_sha256.eq_ignore_ascii_case(huella) || es_de_un_trozo,
        None => por_el_nombre && !queda_otro,
    }
}

/// Si una entrada del registro es del modelo y sigue sin retirar. `es_su_nombre` dice si el modelo se
/// puede llamar así. Hasta la 1.7.1, lo medido de un partido se guardaba con el nombre de una parte.
fn sin_retirar(entrada: &EntradaDeModelo, es_su_nombre: &dyn Fn(&str) -> bool) -> bool {
    let medido = con_extension(&entrada.nombre);
    entrada.retirado_el.is_none()
        && nombre_del_modelo(&medido).is_some_and(|otro| !otro.is_empty() && es_su_nombre(otro))
}

/// Por qué no se puede retirar algo con ese nombre, o `None` si se puede. Solo un nombre de fichero,
/// sin carpetas: así no se puede salir de la carpeta de modelos. Del modelo en uso no se retira
/// ninguna parte.
fn negativa(fichero: &str, modelo_en_uso: Option<&str>) -> Option<String> {
    if fichero.is_empty() || fichero.contains(['/', '\\']) || fichero == ".." {
        return Some(mensajes::retirar_solo_un_nombre(fichero));
    }
    let Some(nombre) = nombre_del_modelo(fichero) else {
        return Some(mensajes::retirar_solo_gguf(fichero));
    };
    modelo_en_uso
        .is_some_and(|en_uso| en_uso.eq_ignore_ascii_case(nombre))
        .then(|| mensajes::retirar_el_modelo_en_uso(fichero))
}

/// El motivo de la propuesta más reciente, si lo trae; si no, que se retiró a mano.
fn motivo(propuesta: Option<&RetiradasPropuestas>, nombre: &str) -> String {
    propuesta
        .and_then(|p| p.retiradas.iter().find(|r| r.nombre == nombre))
        .map_or(mensajes::RETIRADO_POR_ORDEN.to_string(), |r| {
            r.motivo.clone()
        })
}

fn propuesta_mas_reciente(carpeta_de_revisiones: &Path) -> Resultado<Option<RetiradasPropuestas>> {
    mes::el_mas_reciente(carpeta_de_revisiones, NOMBRE_DE_LAS_RETIRADAS)?
        .map(|ruta| leer_retiradas(&ficheros::leer(&ruta)?))
        .transpose()
}

/// Anota la retirada en cada entrada que sea del modelo. Las cifras se quedan. Devuelve cuántas
/// anotó.
fn anotar(
    registro: &mut Registro,
    es_del_modelo: impl Fn(&EntradaDeModelo) -> bool,
    dia: &str,
    motivo: &str,
) -> usize {
    let mut anotadas = 0;
    for entrada in registro.modelo.iter_mut().filter(|e| es_del_modelo(e)) {
        entrada.retirado_el = Some(dia.to_string());
        entrada.motivo_de_retirada = Some(motivo.to_string());
        anotadas += 1;
    }
    anotadas
}

#[cfg(test)]
mod pruebas {

    use super::*;
    use crate::ficheros::de_prueba::{
        carpetas_sin_choques, como_windows, con_cada_nombre, con_enye, todos_con_enye,
    };
    use crate::ficheros::para_pruebas::enlazar_fichero;
    use crate::ficheros::Identidad;
    use crate::motor::carpeta_de_modelos::que_le_falta;
    use crate::motor::partes::letra_por_letra;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::revision::redaccion::{escribir_retiradas, RetiradaPropuesta};

    const CONTENIDO: &[u8] = b"un modelo que sobra";

    /// La retirada, sin atender a lo que se dice antes de leer.
    fn retirar(fichero: &str, entorno: &Entorno) -> Resultado<Retirada> {
        super::retirar(fichero, entorno, &mut |_, _| {})
    }

    fn huella(bytes: &[u8]) -> String {
        crate::ficheros::huella_sha256_de_bytes(bytes)
    }

    /// Una carpeta con `modelos/sobra.gguf` y un registro con dos entradas de ese fichero, en dos
    /// tarjetas, y una de otro.
    fn montar(raiz: &Path) -> Entorno {
        let modelos = raiz.join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        ficheros::escribir(&modelos.join("sobra.gguf"), "un modelo que sobra").unwrap();
        let mut aqui = entrada_de_ejemplo();
        aqui.nombre = "sobra".into();
        aqui.huella_sha256 = huella(CONTENIDO);
        let mut alli = aqui.clone();
        alli.tarjeta = "Otra tarjeta".into();
        let otro = entrada_de_ejemplo();
        let ruta_del_registro = raiz.join("registro-de-modelos.toml");
        modelo::escribir(
            &ruta_del_registro,
            &Registro {
                modelo: vec![aqui, alli, otro],
            },
        )
        .unwrap();
        Entorno {
            carpeta_de_modelos: modelos,
            carpeta_de_revisiones: raiz.join("revisiones"),
            ruta_del_registro,
            modelo_en_uso: Some("en-uso".into()),
            ficheros_en_uso: Vec::new(),
            huella_medida: None,
            hoy: crate::calendario::dia(2026, 11, 13),
        }
    }

    fn escribir_propuesta(raiz: &Path, nombre: &str, motivo: &str) {
        let carpeta = raiz.join("revisiones").join("2026-11");
        ficheros::crear_carpeta(&carpeta).unwrap();
        let retiradas = RetiradasPropuestas {
            retiradas: vec![RetiradaPropuesta {
                nombre: nombre.into(),
                motivo: motivo.into(),
            }],
        };
        ficheros::escribir(
            &carpeta.join(NOMBRE_DE_LAS_RETIRADAS),
            &escribir_retiradas(&retiradas).unwrap(),
        )
        .unwrap();
    }

    /// Con la huella de lo que se midió, solo se retira eso: a otro contenido con el mismo nombre no se
    /// le borra ni se anota nada. De uno partido, la huella es la de todas sus partes.
    #[test]
    fn lo_que_se_decide_por_sus_notas_no_borra_un_fichero_que_no_se_midio() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        entorno.huella_medida = Some(huella(b"lo que se midio"));
        let antes = foto(&entorno);
        let fallo = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        assert!(fallo.contains("ha cambiado desde que se midió"), "{fallo}");
        assert_eq!(foto(&entorno), antes);
        entorno.huella_medida = Some(huella(CONTENIDO).to_uppercase());
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 2);

        let partes = ["p-00001-of-00002.gguf", "p-00002-of-00002.gguf"];
        for parte in partes {
            ficheros::escribir(&entorno.carpeta_de_modelos.join(parte), parte).unwrap();
        }
        let huellas = partes.map(|parte| huella(parte.as_bytes()));
        entorno.huella_medida = Some(huellas[0].clone());
        assert!(retirar("p.gguf", &entorno).is_err());
        assert_eq!(en_modelos(&entorno), partes);
        entorno.huella_medida = Some(crate::motor::partes::huella_del_conjunto(&huellas));
        assert_eq!(retirar("p.gguf", &entorno).unwrap().borrados, partes);
    }

    #[test]
    fn anota_cada_entrada_con_esa_huella_conserva_las_cifras_y_borra_el_fichero() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let antes = modelo::leer(&entorno.ruta_del_registro).unwrap();
        let retirada = retirar("sobra.gguf", &entorno).unwrap();
        assert_eq!(retirada.anotadas, 2);
        assert_eq!(retirada.liberados, CONTENIDO.len() as u64);
        assert_eq!(retirada.motivo, mensajes::RETIRADO_POR_ORDEN);
        assert!(!entorno.carpeta_de_modelos.join("sobra.gguf").exists());
        let despues = modelo::leer(&entorno.ruta_del_registro).unwrap();
        for (a, d) in antes.modelo.iter().zip(&despues.modelo) {
            if d.nombre == "sobra" {
                assert_eq!(d.retirado_el.as_deref(), Some("2026-11-13"));
                assert_eq!(
                    d.motivo_de_retirada.as_deref(),
                    Some(mensajes::RETIRADO_POR_ORDEN)
                );
                assert_eq!(d.clase, a.clase);
                assert_eq!(d.familias, a.familias);
            } else {
                assert_eq!(d, a);
            }
        }
    }

    #[test]
    fn el_motivo_es_el_de_la_propuesta_mas_reciente_si_lo_trae() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        escribir_propuesta(raiz.path(), "sobra", "no gana nada");
        let retirada = retirar("sobra.gguf", &entorno).unwrap();
        assert_eq!(retirada.motivo, "no gana nada");
        let registro = modelo::leer(&entorno.ruta_del_registro).unwrap();
        assert_eq!(
            registro.modelo[0].motivo_de_retirada.as_deref(),
            Some("no gana nada")
        );
    }

    /// La propuesta lo nombra como está en la carpeta.
    #[test]
    fn el_motivo_se_encuentra_aunque_se_pida_con_otras_mayusculas() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        escribir_propuesta(raiz.path(), "sobra", "no gana nada");
        let retirada = retirar("SOBRA.gguf", &entorno).unwrap();
        assert_eq!(retirada.motivo, "no gana nada");
    }

    #[test]
    fn si_la_propuesta_no_lo_nombra_es_por_orden_del_director() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        escribir_propuesta(raiz.path(), "otro", "no gana nada");
        let retirada = retirar("sobra.gguf", &entorno).unwrap();
        assert_eq!(retirada.motivo, mensajes::RETIRADO_POR_ORDEN);
    }

    #[test]
    fn cada_negativa_dice_lo_suyo_y_no_toca_nada() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let casos = [
            ("../fuera.gguf", "nombre"),
            ("carpeta\\m.gguf", "nombre"),
            ("..", "nombre"),
            ("", "nombre"),
            ("notas.txt", ".gguf"),
            ("EN-USO.gguf", "programator.toml"),
            ("en-uso-00002-of-00002.gguf", "programator.toml"),
            ("no-esta.gguf", "no está"),
        ];
        for fichero in ["notas.txt", "en-uso.gguf", "en-uso-00002-of-00002.gguf"] {
            ficheros::escribir(&entorno.carpeta_de_modelos.join(fichero), "sigue").unwrap();
        }
        let antes = foto(&entorno);
        for (fichero, clave) in casos {
            let texto = retirar(fichero, &entorno).unwrap_err().to_string();
            assert!(texto.contains(clave), "{fichero}: {texto}");
        }
        assert_eq!(foto(&entorno), antes);
    }

    /// El registro y los nombres de lo que hay en la carpeta de modelos.
    fn foto(entorno: &Entorno) -> (String, Vec<String>) {
        (
            ficheros::leer(&entorno.ruta_del_registro).unwrap(),
            en_modelos(entorno),
        )
    }

    fn en_modelos(entorno: &Entorno) -> Vec<String> {
        carpeta_de_modelos::ficheros_con_tamano(&entorno.carpeta_de_modelos)
            .unwrap()
            .into_iter()
            .map(|(fichero, _)| fichero)
            .collect()
    }

    #[test]
    fn una_negativa_no_toca_el_registro_ni_el_fichero() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        entorno.modelo_en_uso = Some("sobra".into());
        let antes = ficheros::leer(&entorno.ruta_del_registro).unwrap();
        assert!(retirar("sobra.gguf", &entorno).is_err());
        assert!(entorno.carpeta_de_modelos.join("sobra.gguf").exists());
        assert_eq!(ficheros::leer(&entorno.ruta_del_registro).unwrap(), antes);
    }

    /// En Windows, un fichero abierto sin compartir el borrado no se deja borrar: así se ve que el
    /// registro ya consta cuando el borrado falla.
    #[cfg(windows)]
    #[test]
    fn si_el_borrado_falla_la_retirada_consta_y_el_fichero_sigue() {
        use std::os::windows::fs::OpenOptionsExt;
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let ruta = entorno.carpeta_de_modelos.join("sobra.gguf");
        let bloqueo = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1) // FILE_SHARE_READ: se puede leer la huella, no borrar.
            .open(&ruta)
            .unwrap();
        let fallo = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        drop(bloqueo);
        assert!(
            fallo.contains("consta") && fallo.contains("sobra.gguf"),
            "{fallo}"
        );
        assert!(ruta.exists());
        let registro = modelo::leer(&entorno.ruta_del_registro).unwrap();
        assert_eq!(
            registro.modelo[0].retirado_el.as_deref(),
            Some("2026-11-13")
        );
    }

    #[test]
    fn un_fichero_sin_entradas_se_borra_sin_tocar_el_registro() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        ficheros::escribir(&entorno.carpeta_de_modelos.join("suelto.gguf"), "otro").unwrap();
        let antes = ficheros::leer(&entorno.ruta_del_registro).unwrap();
        let retirada = retirar("suelto.gguf", &entorno).unwrap();
        assert_eq!(retirada.anotadas, 0);
        assert_eq!(ficheros::leer(&entorno.ruta_del_registro).unwrap(), antes);
    }

    #[test]
    fn un_modelo_sin_fichero_con_entrada_se_retira_del_registro_sin_borrar_nada() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let otro = entorno.carpeta_de_modelos.join("otro.gguf");
        ficheros::escribir(&otro, "otro").unwrap();
        std::fs::remove_file(entorno.carpeta_de_modelos.join("sobra.gguf")).unwrap();
        let antes = modelo::leer(&entorno.ruta_del_registro).unwrap();

        let retirada = retirar("Sobra.gguf", &entorno).unwrap();

        assert_eq!(retirada.anotadas, 2);
        assert_eq!(retirada.liberados, 0);
        assert_eq!(retirada.borrados.len(), 0);
        assert!(otro.exists());
        let despues = modelo::leer(&entorno.ruta_del_registro).unwrap();
        for (a, d) in antes.modelo.iter().zip(&despues.modelo) {
            if d.nombre == "sobra" {
                assert_eq!(d.retirado_el.as_deref(), Some("2026-11-13"));
                assert_eq!(d.clase, a.clase);
            } else {
                assert_eq!(d, a);
            }
        }
        // Ya retirado: la segunda vez no queda nada que retirar.
        let otra_vez = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        assert!(otra_vez.contains("no está"), "{otra_vez}");
    }

    /// Retirar un modelo, con su fichero o sin él, no borra del fichero las notas que otra entrada
    /// midió con un banco anterior.
    #[test]
    fn retirar_conserva_las_notas_de_un_banco_anterior() {
        for con_fichero in [true, false] {
            let raiz = tempfile::tempdir().unwrap();
            let entorno = montar(raiz.path());
            if !con_fichero {
                std::fs::remove_file(entorno.carpeta_de_modelos.join("sobra.gguf")).unwrap();
            }
            let antigua = modelo::pruebas::anadir_una_entrada_de_un_banco_anterior(
                &entorno.ruta_del_registro,
            );

            let retirada = retirar("sobra.gguf", &entorno).unwrap();

            assert_eq!(retirada.anotadas, 2, "con fichero: {con_fichero}");
            assert!(
                modelo::pruebas::conserva(&entorno.ruta_del_registro, &antigua),
                "con fichero: {con_fichero}"
            );
        }
    }

    #[test]
    fn sin_fichero_ni_entrada_se_niega_como_siempre() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let antes = ficheros::leer(&entorno.ruta_del_registro).unwrap();
        let negativa = retirar("nunca.gguf", &entorno).unwrap_err().to_string();
        assert!(negativa.contains("no está"), "{negativa}");
        assert_eq!(ficheros::leer(&entorno.ruta_del_registro).unwrap(), antes);
    }

    #[test]
    fn el_modelo_en_uso_sin_fichero_tampoco_se_retira() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        entorno.modelo_en_uso = Some("sobra".into());
        std::fs::remove_file(entorno.carpeta_de_modelos.join("sobra.gguf")).unwrap();
        let antes = ficheros::leer(&entorno.ruta_del_registro).unwrap();
        let negativa = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        assert!(negativa.contains("programator.toml"), "{negativa}");
        assert_eq!(ficheros::leer(&entorno.ruta_del_registro).unwrap(), antes);
    }

    /// Los nombres de las `total` partes de «sobra».
    fn partes_de_sobra(total: u32) -> Vec<String> {
        (1..=total)
            .map(|n| format!("sobra-{n:05}-of-{total:05}.gguf"))
            .collect()
    }

    /// `montar` con «sobra» partido en tres, cada parte con otro contenido, y sus entradas con la
    /// huella del conjunto.
    fn montar_partido(raiz: &Path) -> (Entorno, Vec<String>) {
        let entorno = montar(raiz);
        let modelos = &entorno.carpeta_de_modelos;
        std::fs::remove_file(modelos.join("sobra.gguf")).unwrap();
        let partes = partes_de_sobra(3);
        for (i, parte) in partes.iter().enumerate() {
            ficheros::escribir(&modelos.join(parte), &"x".repeat(i + 1)).unwrap();
        }
        let del_conjunto =
            carpeta_de_modelos::huella_del_modelo(&modelos.join(&partes[0])).unwrap();
        cambiar_el_registro(&entorno, |registro| {
            for entrada in registro.modelo.iter_mut().filter(|e| e.nombre == "sobra") {
                entrada.huella_sha256 = del_conjunto.clone();
            }
        });
        (entorno, partes)
    }

    fn retiradas_el(entorno: &Entorno, dia: &str) -> usize {
        let registro = modelo::leer_tal_cual(&entorno.ruta_del_registro).unwrap();
        let del_dia = |e: &&EntradaDeModelo| e.retirado_el.as_deref() == Some(dia);
        registro.modelo.iter().filter(del_dia).count()
    }

    #[test]
    fn un_partido_se_retira_entero_por_su_nombre_o_por_cualquiera_de_sus_partes() {
        for pedido in [
            "sobra.gguf",
            "sobra-00001-of-00003.gguf",
            "sobra-00003-of-00003.gguf",
        ] {
            let raiz = tempfile::tempdir().unwrap();
            let (entorno, partes) = montar_partido(raiz.path());
            ficheros::escribir(&entorno.carpeta_de_modelos.join("otro.gguf"), "otro").unwrap();
            escribir_propuesta(raiz.path(), "sobra", "no gana nada");

            let retirada = retirar(pedido, &entorno).unwrap();

            assert_eq!(retirada.ruta, entorno.carpeta_de_modelos.join(&partes[0]));
            assert!(retirada.partido);
            assert_eq!(
                (retirada.borrados.len(), retirada.anotadas),
                (3, 2),
                "{pedido}"
            );
            assert_eq!((retirada.liberados, retirada.sin_liberar), (1 + 2 + 3, 0));
            assert_eq!(retirada.motivo, "no gana nada");
            assert_eq!(en_modelos(&entorno), ["otro.gguf"]);
            assert_eq!(retiradas_el(&entorno, "2026-11-13"), 2);
        }
    }

    /// La retirada en un disco que contesta con `ficha` y `lo_abre`.
    fn retirar_con(
        pedido: &str,
        entorno: &Entorno,
        ficha: &dyn Fn(&Path) -> std::io::Result<Ficha>,
        lo_abre: &dyn Fn(&str, &str) -> bool,
    ) -> Resultado<Retirada> {
        let disco = Disco {
            ficha,
            lo_abre: &|_, buscado, hallado| lo_abre(buscado, hallado),
            borrar: &mut |ruta| std::fs::remove_file(ruta),
        };
        retirar_del_disco(pedido, entorno, disco, &mut |_, _| {})
    }

    /// Un disco de red puede dar ceros, o el mismo número, a todos los ficheros. Ahí no se sabe por el
    /// número cuál es el del modelo en uso, y se mira la ruta: lo demás se retira como siempre. Con
    /// ceros, solo si pesa otra cosa: puede ser el mismo por otro camino.
    #[test]
    fn en_un_disco_que_no_numera_los_ficheros_se_retira_lo_que_no_esta_en_uso() {
        for (volumen, numero) in [(0, 0), (5, 9)] {
            let raiz = tempfile::tempdir().unwrap();
            let (mut entorno, partes) = montar_partido(raiz.path());
            let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
            // Del mismo tamaño que lo que se va: tampoco se distinguen por eso.
            let del_en_uso = if numero == 0 { "de otro tamaño" } else { "x" };
            for (nombre, contenido) in [("en-uso.gguf", del_en_uso), ("suelto.gguf", "x")] {
                ficheros::escribir(&en(nombre), contenido).unwrap();
            }
            let en_uso = en("en-uso.gguf");
            entorno.modelo_en_uso = None;
            entorno.ficheros_en_uso = vec![en_uso];
            let ficha = |ruta: &Path| {
                Ok(Ficha {
                    identidad: Identidad { volumen, numero },
                    nombres: 1,
                    ..ficheros::ficha(ruta)?
                })
            };
            let retirar = |pedido| retirar_con(pedido, &entorno, &ficha, &letra_por_letra);
            assert_eq!(retirar("suelto.gguf").unwrap().borrados, ["suelto.gguf"]);
            assert_eq!(retirar("sobra.gguf").unwrap().borrados, partes);
            let texto = retirar("en-uso.gguf").unwrap_err().to_string();
            assert!(texto.contains("programator.toml"), "{texto}");
            assert_eq!(en_modelos(&entorno), ["en-uso.gguf"]);
        }
    }

    /// La descarga lo pregunta antes de mover un fichero de su subcarpeta: el que se usa se queda, y sin
    /// números también otro que pese lo mismo, porque puede ser el mismo por otro camino.
    #[test]
    fn en_una_subcarpeta_sin_numeros_de_fichero_solo_se_protege_el_que_se_usa() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let subcarpeta = entorno.carpeta_de_modelos.join("autor");
        ficheros::crear_carpeta(&subcarpeta).unwrap();
        let [en_uso, otro, mas_grande] =
            ["en-uso.gguf", "otro.gguf", "mas-grande.gguf"].map(|n| subcarpeta.join(n));
        ficheros::escribir(&mas_grande, "de otro tamaño").unwrap();
        for ruta in [&en_uso, &otro] {
            ficheros::escribir(ruta, "x").unwrap();
        }
        let sin_numeros = |ruta: &Path| {
            let identidad = Identidad {
                volumen: 0,
                numero: 0,
            };
            Ok(Ficha {
                identidad,
                nombres: 1,
                ..ficheros::ficha(ruta)?
            })
        };
        let se_puede = |ruta: &PathBuf, ficha: &dyn Fn(&Path) -> std::io::Result<Ficha>| {
            let en_uso = std::slice::from_ref(&en_uso);
            exigir_segun(
                std::slice::from_ref(ruta),
                en_uso,
                &entorno.carpeta_de_modelos,
                ficha,
            )
            .is_ok()
        };
        assert!(!se_puede(&en_uso, &sin_numeros) && se_puede(&mas_grande, &sin_numeros));
        assert!(!se_puede(&otro, &sin_numeros));
        assert!(!se_puede(&en_uso, &ficheros::ficha) && se_puede(&otro, &ficheros::ficha));
    }

    /// El modelo en uso y la carpeta de modelos son el mismo sitio por dos caminos. Uno da el número 0 a
    /// todo, o los dos dan el mismo con otro volumen: si pesan lo mismo, no se borra.
    #[test]
    fn lo_que_puede_ser_el_en_uso_por_otro_camino_no_se_borra() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let en_uso = raiz.path().join("uso.gguf");
        let sobra = entorno.carpeta_de_modelos.join("sobra.gguf");
        std::fs::copy(&sobra, &en_uso).unwrap();
        entorno.ficheros_en_uso = vec![en_uso.clone()];
        let antes = foto(&entorno);
        let con = |del_en_uso: (u64, u64), de_la_carpeta: (u64, u64)| {
            let en_uso = en_uso.clone();
            move |ruta: &Path| {
                let es_el = ruta == en_uso;
                let (volumen, numero) = if es_el { del_en_uso } else { de_la_carpeta };
                Ok(Ficha {
                    identidad: Identidad { volumen, numero },
                    ..ficheros::ficha(ruta)?
                })
            }
        };
        let (por_el_disco, sin_numero, por_la_red) = ((1, 9), (0, 0), (2, 9));
        for (uso, carpeta) in [
            (sin_numero, por_el_disco),
            (por_el_disco, sin_numero),
            (sin_numero, sin_numero),
            (por_la_red, por_el_disco),
        ] {
            let ficha = con(uso, carpeta);
            let texto = retirar_con("sobra.gguf", &entorno, &ficha, &letra_por_letra)
                .unwrap_err()
                .to_string();
            assert!(texto.contains("no se puede comprobar"), "{texto}");
            assert!(texto.contains("uso.gguf"), "{texto}");
            assert_eq!(foto(&entorno), antes);
        }
        // De otro tamaño no puede ser el mismo.
        std::fs::write(&en_uso, "de otro tamaño").unwrap();
        let ficha = con(sin_numero, por_el_disco);
        let hecha = retirar_con("sobra.gguf", &entorno, &ficha, &letra_por_letra);
        assert_eq!(hecha.unwrap().borrados, ["sobra.gguf"]);
    }

    /// En un partido basta con la duda de una parte, sea la que sea, y no se borra ninguna.
    #[test]
    fn un_partido_con_una_parte_que_puede_ser_la_que_se_usa_no_se_borra() {
        for dudosa in 0..3 {
            let raiz = tempfile::tempdir().unwrap();
            let (mut entorno, partes) = montar_partido(raiz.path());
            let en_uso = raiz.path().join("uso.gguf");
            std::fs::copy(entorno.carpeta_de_modelos.join(&partes[dudosa]), &en_uso).unwrap();
            entorno.ficheros_en_uso = vec![en_uso.clone()];
            let ficha = |ruta: &Path| {
                let mut ficha = ficheros::ficha(ruta)?;
                if ruta == en_uso {
                    ficha.identidad.numero = 0;
                }
                Ok(ficha)
            };
            let antes = foto(&entorno);
            let texto = retirar_con("sobra.gguf", &entorno, &ficha, &letra_por_letra)
                .unwrap_err()
                .to_string();
            assert!(texto.contains(&partes[dudosa]), "{texto}");
            assert_eq!(foto(&entorno), antes);
        }
    }

    /// Lo mismo con el enlace de otro modelo de la carpeta, que dejaría de cargarse.
    #[test]
    fn lo_que_puede_ser_el_de_un_enlace_por_otro_camino_no_se_borra() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let fuera = raiz.path().join("fuera.gguf");
        std::fs::copy(entorno.carpeta_de_modelos.join("sobra.gguf"), &fuera).unwrap();
        let enlace = entorno.carpeta_de_modelos.join("enlace.gguf");
        enlazar_fichero(&fuera, &enlace);
        let ficha = |ruta: &Path| {
            let mut ficha = ficheros::ficha(ruta)?;
            if ruta == enlace {
                ficha.identidad.numero = 0;
            }
            Ok(ficha)
        };
        let texto = retirar_con("sobra.gguf", &entorno, &ficha, &letra_por_letra)
            .unwrap_err()
            .to_string();
        assert!(texto.contains("enlace.gguf"), "{texto}");
        assert!(entorno.carpeta_de_modelos.join("sobra.gguf").exists());
        assert!(retirar("sobra.gguf", &entorno).is_ok());
    }

    /// Leer un modelo de muchos GiB tarda: se dice antes, con lo que pesa todo lo que se va a leer.
    #[test]
    fn antes_de_leer_lo_que_se_retira_se_dice_cuanto_es() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let sobra = entorno.carpeta_de_modelos.join("sobra.gguf");
        let pesa = std::fs::metadata(&sobra).unwrap().len();
        let copia = entorno.carpeta_de_modelos.join("sobra-00001-of-00001.gguf");
        std::fs::copy(&sobra, copia).unwrap();
        let mut dicho = Vec::new();
        let mut avisar = |fichero: &str, bytes| dicho.push((fichero.to_string(), bytes));
        super::retirar("sobra-00001-of-00001.gguf", &entorno, &mut avisar).unwrap();
        super::retirar("sobra.gguf", &entorno, &mut avisar).unwrap();
        let esperado = [
            ("sobra-00001-of-00001.gguf".to_string(), 2 * pesa),
            ("sobra.gguf".to_string(), pesa),
        ];
        assert_eq!(dicho, esperado);
    }

    /// El mismo número en otro volumen puede ser otro fichero o el mismo por la red: con el mismo tamaño
    /// no se borra. Con otro número es otro fichero.
    #[test]
    fn el_mismo_numero_en_otro_volumen_puede_ser_el_modelo_en_uso() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let en_uso = raiz.path().join("en-uso.gguf");
        std::fs::copy(entorno.carpeta_de_modelos.join("sobra.gguf"), &en_uso).unwrap();
        entorno.ficheros_en_uso = vec![en_uso.clone()];
        let con_volumenes = |del_en_uso: (u64, u64)| {
            let en_uso = en_uso.clone();
            move |ruta: &Path| {
                let (volumen, numero) = if ruta == en_uso { del_en_uso } else { (1, 9) };
                let identidad = Identidad { volumen, numero };
                Ok(Ficha {
                    identidad,
                    ..ficheros::ficha(ruta)?
                })
            }
        };
        let retirar = |volumen| {
            retirar_con(
                "sobra.gguf",
                &entorno,
                &con_volumenes(volumen),
                &letra_por_letra,
            )
        };
        // En el mismo, con otra ruta y un solo nombre, sí: así se ve un disco por la red y por su letra.
        assert!(retirar((1, 9)).is_err());
        assert!(retirar((2, 9)).is_err());
        assert_eq!(retirar((2, 8)).unwrap().borrados, ["sobra.gguf"]);
    }

    /// Dijera lo que dijera el disco, no se borra un fichero que no se llama como lo pedido.
    #[test]
    fn si_se_eligiera_el_fichero_de_otro_modelo_no_se_borra_ninguno() {
        let raiz = tempfile::tempdir().unwrap();
        let (entorno, _) = montar_partido(raiz.path());
        for parte in 1..=3 {
            let otro = format!("otro-{parte:05}-of-00003.gguf");
            ficheros::escribir(&entorno.carpeta_de_modelos.join(otro), "otro").unwrap();
        }
        let antes = foto(&entorno);
        let todo_es_lo_mismo = |_: &str, _: &str| true;
        for pedido in ["sobra.gguf", "otro.gguf", "sobra-00002-of-00003.gguf"] {
            let hecha = retirar_con(pedido, &entorno, &ficheros::ficha, &todo_es_lo_mismo);
            assert!(hecha.is_err(), "{hecha:?}");
            assert_eq!(foto(&entorno), antes, "{pedido}");
        }
    }

    /// Dos modelos que comparten una parte por un enlace duro, como los deja la descarga, son dos: se
    /// retira el que se pide y el otro queda entero. Con `.GGUF`, en Windows, se juntaban en uno.
    #[test]
    fn retirar_un_modelo_no_toca_el_que_comparte_con_el_una_parte() {
        let beta = ["beta-00001-of-00002.gguf", "beta-00002-of-00002.gguf"];
        for extension in ["gguf", "GGUF"] {
            for compartida in [0, 1] {
                let raiz = tempfile::tempdir().unwrap();
                let entorno = montar(raiz.path());
                let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
                std::fs::remove_file(en("sobra.gguf")).unwrap();
                let alfa = [1, 2].map(|n| format!("alfa-0000{n}-of-00002.{extension}"));
                for nombre in beta {
                    ficheros::escribir(&en(nombre), nombre).unwrap();
                }
                std::fs::hard_link(en(beta[compartida]), en(&alfa[compartida])).unwrap();
                ficheros::escribir(&en(&alfa[1 - compartida]), "de alfa").unwrap();
                let mut borrados = retirar("alfa.gguf", &entorno).unwrap().borrados;
                borrados.sort();
                assert_eq!(borrados, alfa);
                assert_eq!(en_modelos(&entorno), beta);
                assert!(que_le_falta(&en(beta[0])).is_none());
            }
        }
    }

    /// La ficha del fichero que se abre con `ruta` en un disco que abre los de `hay` como dice
    /// `lo_abre`, sin preguntar al de verdad por los nombres que ese no abre.
    fn ficha_en(ruta: &Path, hay: &[String], lo_abre: LoAbre) -> std::io::Result<Ficha> {
        let escrito = ficheros::nombre_de(ruta);
        let hallado = hay.iter().find(|hallado| lo_abre(&escrito, hallado));
        let hallado = hallado.ok_or(std::io::ErrorKind::NotFound)?;
        ficheros::ficha(&ruta.with_file_name(hallado))
    }

    /// El nombre pedido puede abrir otro fichero, o no saberse cuál abre en un disco que no los numera:
    /// no se borra el que solo se le parece, y se dice. Con su nombre exacto, sí.
    #[test]
    fn si_el_disco_no_confirma_que_lo_pedido_abra_ese_fichero_no_se_borra() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        std::fs::write(en("ñu.gguf"), "x").unwrap();
        let antes = foto(&entorno);
        let hay = en_modelos(&entorno);
        let lo_abre = como_windows(&hay);
        let con_numero = |numero: Option<u64>| {
            let (hay, lo_abre) = (&hay, &lo_abre);
            move |ruta: &Path| {
                let mut ficha = ficha_en(ruta, hay, lo_abre)?;
                ficha.identidad.numero = numero.unwrap_or(ficha.identidad.numero);
                Ok(ficha)
            }
        };
        let abre_otro = |ruta: &Path| match ficheros::nombre_de(ruta).as_str() {
            "ÑU.gguf" => ficheros::ficha(&en("sobra.gguf")),
            _ => ficheros::ficha(ruta),
        };
        let no_se_deja = |ruta: &Path| match ficheros::nombre_de(ruta).as_str() {
            "ÑU.gguf" => Err(std::io::ErrorKind::PermissionDenied.into()),
            _ => ficheros::ficha(ruta),
        };
        let discos: [ficheros::Fichas; 4] = [
            &con_numero(Some(0)),
            &con_numero(Some(7)),
            &abre_otro,
            &no_se_deja,
        ];
        for ficha in discos {
            let texto = retirar_con("ÑU.gguf", &entorno, ficha, &lo_abre)
                .unwrap_err()
                .to_string();
            assert!(texto.contains("«ñu.gguf»"), "{texto}");
            assert!(texto.contains("No se ha borrado nada"), "{texto}");
            assert_eq!(foto(&entorno), antes);
        }
        let hecha = retirar_con("ñu.gguf", &entorno, &con_numero(Some(0)), &lo_abre);
        assert_eq!(hecha.unwrap().borrados, ["ñu.gguf"]);
        std::fs::write(en("ñu.gguf"), "x").unwrap();
        let hecha = retirar_con("ÑU.gguf", &entorno, &con_numero(None), &lo_abre);
        assert_eq!(hecha.unwrap().borrados, ["ñu.gguf"]);
    }

    /// Hay discos que abren un fichero con un nombre de otras letras, como «ss» por «ß». Ni se dice que no
    /// está ni se anota su retirada.
    #[test]
    fn lo_que_el_disco_abre_con_un_nombre_de_otras_letras_no_se_da_por_retirado() {
        for fichero in ["ß.gguf", "ß-00001-of-00002.gguf"] {
            let raiz = tempfile::tempdir().unwrap();
            let entorno = montar(raiz.path());
            std::fs::write(entorno.carpeta_de_modelos.join(fichero), "x").unwrap();
            cambiar_el_registro(&entorno, |registro| {
                registro.modelo[0].nombre = "ss".to_string();
            });
            let antes = foto(&entorno);
            let ficha = |ruta: &Path| {
                ficheros::ficha(&ruta.with_file_name(ficheros::nombre_de(ruta).replace("ss", "ß")))
            };
            let texto = retirar_con("ss.gguf", &entorno, &ficha, &letra_por_letra)
                .unwrap_err()
                .to_string();
            assert!(texto.contains("el disco abre un fichero"), "{texto}");
            assert_eq!(foto(&entorno), antes);
        }
    }

    /// Lo que pasa al retirar `pedido` de una carpeta con esos ficheros, y los que quedan. El disco abre
    /// los nombres como dice `lo_abre`.
    fn en_una_carpeta_con(
        hay: &[String],
        pedido: &str,
        en_uso: Option<&str>,
        medido: &str,
        lo_abre: LoAbre,
    ) -> (String, Vec<String>) {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        std::fs::remove_file(en("sobra.gguf")).unwrap();
        for fichero in hay {
            std::fs::write(en(fichero), "x").unwrap();
        }
        cambiar_el_registro(&entorno, |registro| {
            registro.modelo.truncate(1);
            registro.modelo[0].nombre = medido.to_string();
        });
        escribir_propuesta(raiz.path(), medido, "no gana nada");
        let ficheros_en_uso = en_uso.map(en).into_iter().collect();
        entorno.ficheros_en_uso = ficheros_en_uso;
        entorno.modelo_en_uso = en_uso.and_then(nombre_del_modelo).map(str::to_string);
        let ficha = |ruta: &Path| ficha_en(ruta, hay, lo_abre);
        let hecha = match retirar_con(pedido, &entorno, &ficha, lo_abre) {
            Ok(hecha) => format!("{:?} {} {}", hecha.borrados, hecha.anotadas, hecha.motivo),
            Err(fallo) => fallo.to_string(),
        };
        (hecha, en_modelos(&entorno))
    }

    /// La retirada entera, donde dan igual las mayúsculas: lo que contesta, lo que borra, lo que anota y
    /// si protege el modelo en uso no cambian por llevar una letra que no es ASCII.
    #[test]
    fn con_enye_se_retira_se_pregunta_y_se_protege_lo_mismo_que_con_una_letra_ascii() {
        let nombres = con_cada_nombre(&[".gguf", "-00001-of-00002.gguf", "-00001-of-00003.gguf"]);
        // Con carpetas de verdad se tarda: bastan las de uno y dos ficheros.
        let pequenas = carpetas_sin_choques(&nombres)
            .into_iter()
            .filter(|hay| hay.len() < 3);
        let mut preguntan = 0;
        for ascii in pequenas {
            let enye = todos_con_enye(&ascii);
            for pedido in ["wu.gguf", "wU.gguf", "WU-00001-of-00002.gguf"] {
                for en_uso in [None, Some(ascii[0].as_str())] {
                    let abre = como_windows(&ascii);
                    let (hecha, quedan) = en_una_carpeta_con(&ascii, pedido, en_uso, "WU", &abre);
                    preguntan += usize::from(hecha.contains("Di cuál"));
                    let en_uso_con_enye = en_uso.map(con_enye);
                    assert_eq!(
                        en_una_carpeta_con(
                            &enye,
                            &con_enye(pedido),
                            en_uso_con_enye.as_deref(),
                            "ÑU",
                            &como_windows(&enye)
                        ),
                        (con_enye(&hecha), todos_con_enye(&quedan)),
                        "{pedido} en {ascii:?}, con {en_uso:?} en uso"
                    );
                }
            }
        }
        assert!(preguntan > 0);
    }

    /// Los ficheros de un juego, del número `desde` hasta el último.
    fn juego(nombre: &str, desde: u32, total: u32, extension: &str) -> Vec<String> {
        (desde..=total)
            .map(|n| format!("{nombre}-{n:05}-of-{total:05}.{extension}"))
            .collect()
    }

    /// Lo que se borra no vuelve: entre dos que solo cambian en una «ñ» se pregunta, y si el sistema las
    /// distingue, el que se llama de otra manera no cuenta.
    #[test]
    fn entre_varios_que_solo_cambian_en_una_enye_se_pregunta_donde_dan_igual() {
        let entero = |nombre: &str| vec![format!("{nombre}.gguf")];
        for (pedido, uno, otro) in [
            (
                "ÑU.gguf",
                juego("ñu", 1, 2, "gguf"),
                juego("ñu", 1, 3, "gguf"),
            ),
            (
                "ñU.gguf",
                juego("ÑU", 1, 3, "gguf"),
                juego("ñu", 1, 2, "gguf"),
            ),
            ("ÑU.gguf", entero("ñu"), juego("ÑU", 1, 2, "gguf")),
            ("ñu.gguf", entero("Ñu"), juego("ÑU", 1, 3, "GGUF")),
            (
                "ÑU.gguf",
                juego("ñu", 2, 2, "gguf"),
                juego("Ñu", 2, 3, "gguf"),
            ),
        ] {
            let mut hay = [uno, otro].concat();
            hay.sort();
            let (texto, quedan) = en_una_carpeta_con(&hay, pedido, None, "x", &como_windows(&hay));
            assert!(texto.contains("Di cuál"), "{pedido} en {hay:?}: {texto}");
            assert_eq!(quedan, hay);
        }
        let hay = entero("ñu");
        let (texto, quedan) = en_una_carpeta_con(&hay, "ÑU.gguf", None, "x", &letra_por_letra);
        assert!(texto.contains("no está"), "{texto}");
        assert_eq!(quedan, hay);
    }

    /// Una parte es de su juego aunque haya otro modelo con su nombre, y se encuentra también con otra
    /// «Ñ» donde da igual. Un fichero que sobra se va con el juego.
    #[test]
    fn una_parte_escrita_con_otra_enye_retira_su_juego_y_no_el_otro_modelo() {
        for (pedido, otro, suyos) in [
            (
                "ÑU-00002-of-00002.gguf",
                "ÑU.gguf",
                &["ñu-00001-of-00002.gguf", "ñu-00002-of-00002.gguf"][..],
            ),
            (
                "ñU-00003-of-00003.gguf",
                "ñu.gguf",
                &["ÑU-00001-of-00003.Gguf"],
            ),
            (
                "ñu-00000-of-00002.gguf",
                "ñu.gguf",
                &[
                    "ñu-00000-of-00002.gguf",
                    "Ñu-00001-of-00002.Gguf",
                    "Ñu-00002-of-00002.Gguf",
                ],
            ),
        ] {
            let mut hay: Vec<String> = suyos.iter().map(|f| f.to_string()).collect();
            hay.push(otro.to_string());
            hay.sort();
            let (texto, quedan) = en_una_carpeta_con(&hay, pedido, None, "x", &como_windows(&hay));
            assert_eq!(quedan, [otro], "{pedido}: {texto}");
        }
    }

    /// Lo que se pide es el modelo en uso, escrito con otra «Ñ» y con otro modelo de su nombre al lado: se
    /// niega, y dice por qué.
    #[test]
    fn el_modelo_en_uso_pedido_con_otra_enye_se_niega_y_se_dice_que_esta_en_uso() {
        let hay = ["ñu-00001-of-00001.gguf", "ñu.gguf"].map(str::to_string);
        for en_uso in &hay {
            let (texto, quedan) = en_una_carpeta_con(
                &hay,
                "ÑU-00001-of-00001.gguf",
                Some(en_uso),
                "x",
                &como_windows(&hay),
            );
            assert!(
                texto.contains("es el modelo de «programator.toml»"),
                "{texto}"
            );
            assert_eq!(quedan, hay);
        }
    }

    /// El disco de verdad del sistema en que se prueba: si abre los dos nombres, se retira; si no, no está.
    #[test]
    fn la_enye_grande_encuentra_la_pequena_solo_si_la_abre_el_disco() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        std::fs::write(en("ñu.gguf"), "x").unwrap();
        let lo_abre = en("ÑU.gguf").is_file();
        let hecha = retirar("ÑU.gguf", &entorno);
        assert_eq!(hecha.is_ok(), lo_abre, "{hecha:?}");
        assert_eq!(en("ñu.gguf").exists(), !lo_abre);
    }

    /// Con otro enlace duro del mismo contenido, se retira el que abre Windows y no ese.
    #[cfg(windows)]
    #[test]
    fn se_retira_el_que_se_llama_asi_y_no_otro_con_el_mismo_contenido() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        std::fs::hard_link(en("sobra.gguf"), en("ñu.gguf")).unwrap();
        assert_eq!(retirar("ÑU.gguf", &entorno).unwrap().borrados, ["ñu.gguf"]);
        assert_eq!(en_modelos(&entorno), ["sobra.gguf"]);
    }

    /// Se corta tras cada borrado: la primera parte es la primera que se va, la retirada ya consta y
    /// repetir la misma orden otro día termina el trabajo.
    #[test]
    fn si_se_corta_tras_cualquier_borrado_repetir_la_orden_lo_termina() {
        for hechos in 0..3 {
            let raiz = tempfile::tempdir().unwrap();
            let (mut entorno, partes) = montar_partido(raiz.path());
            let mut quedan = hechos;
            let disco = Disco {
                ficha: &ficheros::ficha,
                lo_abre: &|_, buscado, hallado| buscado == hallado,
                borrar: &mut |ruta| {
                    if quedan == 0 {
                        return Err(std::io::Error::other("corte"));
                    }
                    quedan -= 1;
                    std::fs::remove_file(ruta)
                },
            };
            let corte = retirar_del_disco("sobra.gguf", &entorno, disco, &mut |_, _| {});

            let texto = corte.unwrap_err().to_string();
            assert!(
                texto.contains("consta") && texto.contains(&partes[hechos]),
                "{hechos}: {texto}"
            );
            // Los que ya se han ido, por su nombre, y ninguno más.
            for (i, parte) in partes.iter().enumerate() {
                assert_eq!(texto.contains(parte), i <= hechos, "{hechos}: {texto}");
            }
            assert_eq!(en_modelos(&entorno), partes[hechos..], "{hechos}");
            assert_eq!(retiradas_el(&entorno, "2026-11-13"), 2, "{hechos}");

            entorno.hoy = crate::calendario::dia(2026, 11, 20);
            let retirada = retirar("sobra.gguf", &entorno).unwrap();
            assert_eq!(retirada.borrados, partes[hechos..]);
            assert!(hechos == 0 || !retirada.completo);
            assert!(en_modelos(&entorno).is_empty(), "{hechos}");
            if hechos > 0 {
                // Ya constaba: ni otra fecha ni otra entrada.
                assert_eq!(retirada.anotadas, 0, "{hechos}");
                assert_eq!(retiradas_el(&entorno, "2026-11-13"), 2, "{hechos}");
            }
        }
    }

    /// Sin todas sus partes no hay huella: se anotan las entradas de su nombre.
    #[test]
    fn un_incompleto_se_borra_y_se_anota_por_su_nombre() {
        for falta in 0..3 {
            let raiz = tempfile::tempdir().unwrap();
            let (entorno, partes) = montar_partido(raiz.path());
            std::fs::remove_file(entorno.carpeta_de_modelos.join(&partes[falta])).unwrap();
            let retirada = retirar("sobra.gguf", &entorno).unwrap();
            assert_eq!(
                (retirada.borrados.len(), retirada.anotadas),
                (2, 2),
                "{falta}"
            );
            assert!(en_modelos(&entorno).is_empty());
        }
    }

    /// Las entradas pueden ser del que se queda, que se llama igual.
    #[test]
    fn un_incompleto_con_otro_modelo_de_su_nombre_no_toca_el_registro() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let parte = entorno.carpeta_de_modelos.join("sobra-00002-of-00002.gguf");
        ficheros::escribir(&parte, "parte").unwrap();
        let retirada = retirar("sobra-00002-of-00002.gguf", &entorno).unwrap();
        assert_eq!((retirada.borrados.len(), retirada.anotadas), (1, 0));
        assert_eq!(en_modelos(&entorno), ["sobra.gguf"]);
        // Otra vez: ese partido ya no está, y el entero no es lo que se pide.
        let negativa = retirar("sobra-00002-of-00002.gguf", &entorno).unwrap_err();
        assert!(negativa.to_string().contains("no está"), "{negativa}");
        assert_eq!(retiradas_el(&entorno, "2026-11-13"), 0);
        assert_eq!(en_modelos(&entorno), ["sobra.gguf"]);
    }

    #[test]
    fn con_dos_partidos_del_mismo_nombre_se_pide_decir_cual_y_no_se_toca_nada() {
        let raiz = tempfile::tempdir().unwrap();
        let (entorno, _) = montar_partido(raiz.path());
        for parte in partes_de_sobra(2) {
            ficheros::escribir(&entorno.carpeta_de_modelos.join(parte), "parte").unwrap();
        }
        let antes = foto(&entorno);
        let negativa = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        for primera in ["sobra-00001-of-00002.gguf", "sobra-00001-of-00003.gguf"] {
            assert!(negativa.contains(primera), "{negativa}");
        }
        assert_eq!(foto(&entorno), antes);
        let retirada = retirar("sobra-00001-of-00003.gguf", &entorno).unwrap();
        assert_eq!((retirada.borrados.len(), retirada.anotadas), (3, 2));
        assert_eq!(en_modelos(&entorno), partes_de_sobra(2));
    }

    /// Lo que se midió hasta la 1.7.1 tomando la primera parte por el modelo no cuenta, pero sin
    /// anotarlo el arranque seguiría pidiendo que se mida un modelo retirado.
    #[test]
    fn tambien_se_anota_lo_medido_de_una_sola_parte() {
        for con_ficheros in [true, false] {
            let raiz = tempfile::tempdir().unwrap();
            let (entorno, partes) = montar_partido(raiz.path());
            cambiar_el_registro(&entorno, |registro| {
                registro.modelo[1].nombre = "sobra-00001-of-00003".into();
                registro.modelo[1].huella_sha256 = huella(b"x");
            });
            if !con_ficheros {
                for parte in &partes {
                    std::fs::remove_file(entorno.carpeta_de_modelos.join(parte)).unwrap();
                }
            }
            assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 2);
            assert_eq!(retiradas_el(&entorno, "2026-11-13"), 2, "{con_ficheros}");
        }
    }

    /// La parte que otro modelo comparte por un enlace se quita de este, pero no deja espacio libre.
    #[test]
    fn lo_enlazado_desde_otro_modelo_no_cuenta_como_liberado() {
        let raiz = tempfile::tempdir().unwrap();
        let (entorno, partes) = montar_partido(raiz.path());
        let del_otro = entorno.carpeta_de_modelos.join("otro-00002-of-00003.gguf");
        std::fs::hard_link(entorno.carpeta_de_modelos.join(&partes[1]), &del_otro).unwrap();
        let retirada = retirar("sobra.gguf", &entorno).unwrap();
        assert_eq!((retirada.liberados, retirada.sin_liberar), (1 + 3, 2));
        assert_eq!(ficheros::leer(&del_otro).unwrap(), "xx");
    }

    /// Ninguna de las partes que usa el modelo de la configuración, se llame como se llame.
    #[test]
    fn una_parte_que_le_hace_falta_al_modelo_en_uso_no_se_borra() {
        for parte in 0..3 {
            let raiz = tempfile::tempdir().unwrap();
            let (mut entorno, partes) = montar_partido(raiz.path());
            let en_uso = raiz.path().join("en-uso.gguf");
            let de_verdad = entorno.carpeta_de_modelos.join(&partes[parte]);
            enlazar_fichero(&de_verdad, &en_uso);
            // El que no está no estorba.
            entorno.ficheros_en_uso = vec![raiz.path().join("no-esta.gguf"), en_uso];
            let antes = foto(&entorno);
            let texto = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
            assert!(
                texto.contains(&partes[parte])
                    && texto.contains("«en-uso.gguf»")
                    && texto.contains("programator.toml"),
                "{texto}"
            );
            assert_eq!(foto(&entorno), antes);
        }
    }

    /// La descarga deja con un enlace duro la parte que ya tenía otro modelo: borrar un nombre no toca
    /// el otro, tampoco si las comparte todas. Entonces la huella del registro es la de los dos, y la
    /// entrada del que se usa no se anota.
    #[test]
    fn la_parte_que_comparte_con_el_modelo_en_uso_por_un_enlace_duro_no_impide_retirarlo() {
        for compartidas in [1, 3] {
            let raiz = tempfile::tempdir().unwrap();
            let (mut entorno, partes) = montar_partido(raiz.path());
            for (i, parte) in partes.iter().take(compartidas).enumerate() {
                let en_uso = raiz.path().join(format!("en-uso-{i}.gguf"));
                std::fs::hard_link(entorno.carpeta_de_modelos.join(parte), &en_uso).unwrap();
                entorno.ficheros_en_uso.push(en_uso);
            }
            cambiar_el_registro(&entorno, |registro| {
                let mut del_que_se_usa = registro.modelo[0].clone();
                del_que_se_usa.nombre = "el-que-se-usa".into();
                registro.modelo.push(del_que_se_usa);
            });
            let hecha = retirar("sobra.gguf", &entorno).unwrap();
            assert_eq!(hecha.borrados, partes);
            assert!(en_modelos(&entorno).is_empty());
            for (i, en_uso) in entorno.ficheros_en_uso.iter().enumerate() {
                assert_eq!(ficheros::leer(en_uso).unwrap(), "x".repeat(i + 1));
            }
            let registro = modelo::leer_tal_cual(&entorno.ruta_del_registro).unwrap();
            let del_que_se_usa = registro.modelo.last().unwrap();
            assert_eq!(del_que_se_usa.retirado_el.is_none(), compartidas == 3);
            assert!(registro.modelo[0].retirado_el.is_some());
        }
    }

    /// Las entradas de `registro` anotadas como retiradas, por su nombre.
    fn anotadas(entorno: &Entorno) -> Vec<String> {
        let registro = modelo::leer_tal_cual(&entorno.ruta_del_registro).unwrap();
        let retiradas = registro.modelo.into_iter();
        retiradas
            .filter(|e| e.retirado_el.is_some())
            .map(|e| e.nombre)
            .collect()
    }

    /// Una copia tiene la misma huella. Solo se anota la entrada del que se va, y la de un nombre que ya
    /// no tiene ningún fichero.
    #[test]
    fn la_entrada_de_una_copia_que_se_queda_no_se_anota() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        for copia in ["en-uso.gguf", "otra.gguf"] {
            std::fs::copy(en("sobra.gguf"), en(copia)).unwrap();
        }
        entorno.ficheros_en_uso = vec![en("en-uso.gguf")];
        cambiar_el_registro(&entorno, |registro| {
            registro.modelo.truncate(1);
            for nombre in ["en-uso", "otra", "nombre-de-antes"] {
                let mut copia = registro.modelo[0].clone();
                copia.nombre = nombre.into();
                registro.modelo.push(copia);
            }
        });
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 2);
        assert_eq!(anotadas(&entorno), ["sobra", "nombre-de-antes"]);
    }

    /// El modelo en uso, de fuera de la carpeta, comparte una parte por un enlace duro y tiene copiadas
    /// las otras.
    #[test]
    fn la_entrada_del_que_se_usa_no_se_anota_si_mezcla_enlaces_y_copias() {
        let raiz = tempfile::tempdir().unwrap();
        let (mut entorno, partes) = montar_partido(raiz.path());
        for (i, parte) in partes.iter().enumerate() {
            let suya = entorno.carpeta_de_modelos.join(parte);
            let en_uso = raiz.path().join(parte.replace("sobra", "en-uso"));
            if i == 0 {
                std::fs::hard_link(suya, &en_uso).unwrap();
            } else {
                std::fs::copy(suya, &en_uso).unwrap();
            }
            entorno.ficheros_en_uso.push(en_uso);
        }
        cambiar_el_registro(&entorno, |registro| {
            registro.modelo[1].nombre = "en-uso".into();
        });
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 1);
        assert_eq!(anotadas(&entorno), ["sobra"]);
    }

    /// El que se queda es el mismo modelo, y sigue llamándose igual.
    #[test]
    fn si_queda_una_copia_con_el_mismo_nombre_la_entrada_no_se_anota() {
        for (contenido, anotadas) in [("un modelo que sobra", 0), ("otro que pesa igual", 2)] {
            let raiz = tempfile::tempdir().unwrap();
            let entorno = montar(raiz.path());
            let copia = entorno.carpeta_de_modelos.join("sobra-00001-of-00001.gguf");
            ficheros::escribir(&copia, contenido).unwrap();
            let hecha = retirar("sobra.gguf", &entorno).unwrap();
            assert_eq!(hecha.borrados, ["sobra.gguf"]);
            assert_eq!(hecha.anotadas, anotadas);
        }
    }

    /// Lo mismo si el registro lo guarda con otras mayúsculas. Si se queda uno que se llama así, donde el
    /// sistema los distingue, la entrada es del que se queda.
    #[test]
    fn la_entrada_con_otras_mayusculas_es_del_que_se_llama_asi() {
        for (queda, contenido, anotadas) in [
            ("sobra-00001-of-00001.gguf", "un modelo que sobra", 0),
            ("sobra-00001-of-00001.gguf", "otro que pesa igual", 2),
            ("Sobra-00001-of-00001.gguf", "un modelo que sobra", 0),
        ] {
            let raiz = tempfile::tempdir().unwrap();
            let entorno = montar(raiz.path());
            cambiar_el_registro(&entorno, |registro| {
                for entrada in &mut registro.modelo {
                    if entrada.nombre == "sobra" {
                        entrada.nombre = "Sobra".into();
                    }
                }
            });
            ficheros::escribir(&entorno.carpeta_de_modelos.join(queda), contenido).unwrap();
            let hecha = retirar("sobra.gguf", &entorno).unwrap();
            assert_eq!(hecha.anotadas, anotadas, "{queda} {contenido}");
        }
    }

    /// Un `ficha` que da a la carpeta `otra` el número de la de modelos: la misma vista por otra ruta.
    fn con_la_carpeta_por_dos_rutas(
        modelos: &Path,
        otra: &Path,
    ) -> impl Fn(&Path) -> std::io::Result<Ficha> {
        let [modelos, otra] = [modelos, otra].map(|c| std::fs::canonicalize(c).unwrap());
        move |ruta| match std::fs::canonicalize(ruta)? {
            real if real == otra => ficheros::ficha(&modelos),
            _ => ficheros::ficha(ruta),
        }
    }

    /// El modelo en uso está en la carpeta de modelos, a la que `programator.toml` llega por otro
    /// montaje, y el fichero tiene además otro nombre en el disco, que no es el que se usa.
    #[test]
    fn el_modelo_en_uso_visto_por_otra_ruta_de_la_carpeta_no_se_retira() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let otra = raiz.path().join("otra");
        ficheros::crear_carpeta(&otra).unwrap();
        let sobra = entorno.carpeta_de_modelos.join("sobra.gguf");
        for enlace in [otra.join("sobra.gguf"), raiz.path().join("duro.gguf")] {
            std::fs::hard_link(&sobra, enlace).unwrap();
        }
        let ficha = con_la_carpeta_por_dos_rutas(&entorno.carpeta_de_modelos, &otra);
        entorno.ficheros_en_uso = vec![otra.join("sobra.gguf")];
        let antes = foto(&entorno);
        let retirar =
            |entorno: &Entorno| retirar_con("sobra.gguf", entorno, &ficha, &letra_por_letra);
        let texto = retirar(&entorno).unwrap_err().to_string();
        assert!(texto.contains("programator.toml"), "{texto}");
        assert_eq!(foto(&entorno), antes);
        entorno.ficheros_en_uso = vec![raiz.path().join("duro.gguf")];
        assert_eq!(retirar(&entorno).unwrap().borrados, ["sobra.gguf"]);
    }

    /// Lo mismo si a ese nombre lleva un enlace simbólico: el del modelo en uso, o uno de la carpeta.
    #[test]
    fn un_enlace_que_pasa_por_otra_ruta_de_la_carpeta_tambien_protege() {
        for (enlace, aviso) in [
            ("uso.gguf", "programator.toml"),
            ("modelos/otro.gguf", "«otro.gguf»"),
        ] {
            let raiz = tempfile::tempdir().unwrap();
            let mut entorno = montar(raiz.path());
            let otra = raiz.path().join("otra");
            ficheros::crear_carpeta(&otra).unwrap();
            let sobra = entorno.carpeta_de_modelos.join("sobra.gguf");
            for duro in [otra.join("sobra.gguf"), raiz.path().join("duro.gguf")] {
                std::fs::hard_link(&sobra, duro).unwrap();
            }
            let enlace = raiz.path().join(enlace);
            enlazar_fichero(&otra.join("sobra.gguf"), &enlace);
            if aviso == "programator.toml" {
                entorno.ficheros_en_uso = vec![enlace];
            }
            let ficha = con_la_carpeta_por_dos_rutas(&entorno.carpeta_de_modelos, &otra);
            let antes = foto(&entorno);
            let texto = retirar_con("sobra.gguf", &entorno, &ficha, &letra_por_letra)
                .unwrap_err()
                .to_string();
            assert!(texto.contains(aviso), "{texto}");
            assert_eq!(foto(&entorno), antes);
        }
    }

    /// La que comparte está escrita con otras mayúsculas en la configuración, y además tiene otro
    /// nombre en el disco: el que se borra es el que se usa.
    #[cfg(windows)]
    #[test]
    fn un_enlace_duro_de_mas_no_quita_la_proteccion_al_que_se_usa() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
        let [una, dos] = ["ñu-00001-of-00002.gguf", "ñu-00002-of-00002.gguf"].map(en);
        ficheros::escribir(&una, "una").unwrap();
        ficheros::escribir(&dos, "dos").unwrap();
        std::fs::hard_link(&dos, en("copia.gguf")).unwrap();
        let en_uso = [en("copia.gguf"), en("ÑU-00002-of-00002.gguf")];
        entorno.ficheros_en_uso = en_uso.to_vec();
        let texto = retirar("ñu.gguf", &entorno).unwrap_err().to_string();
        assert!(texto.contains("programator.toml"), "{texto}");
        assert!(una.exists() && dos.exists());
    }

    /// Se escribe como lo abriría Windows, y se retira el que hay, con su nombre.
    #[cfg(windows)]
    #[test]
    fn se_retira_el_que_abre_windows_con_otras_mayusculas_que_no_son_ascii() {
        for (fichero, escritos) in [
            ("ñandú.gguf", ["ÑANDÚ.gguf", "Ñandú.GGUF"]),
            (
                "ñandú-00001-of-00001.gguf",
                ["ÑANDÚ.gguf", "ÑANDÚ-00001-OF-00001.gguf"],
            ),
        ] {
            for escrito in escritos {
                let raiz = tempfile::tempdir().unwrap();
                let entorno = montar(raiz.path());
                ficheros::escribir(&entorno.carpeta_de_modelos.join(fichero), "x").unwrap();
                let hecha = retirar(escrito, &entorno).unwrap();
                assert_eq!(hecha.borrados, [fichero], "{escrito}");
            }
        }
    }

    /// Windows abre «ÑANDÚ.gguf» aunque el fichero se llame «ñandú.gguf».
    #[cfg(windows)]
    #[test]
    fn el_modelo_en_uso_escrito_con_otras_mayusculas_no_se_borra() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        ficheros::escribir(&entorno.carpeta_de_modelos.join("ñandú.gguf"), "uso").unwrap();
        entorno.modelo_en_uso = Some("ÑANDÚ".into());
        entorno.ficheros_en_uso = vec![entorno.carpeta_de_modelos.join("ÑANDÚ.gguf")];
        let antes = foto(&entorno);
        let texto = retirar("ñandú.gguf", &entorno).unwrap_err().to_string();
        assert!(texto.contains("programator.toml"), "{texto}");
        assert_eq!(foto(&entorno), antes);
    }

    /// Sin saber si es el mismo fichero, no se borra. Una carpeta de más en la ruta, donde hay un
    /// fichero, da en Linux un error que no es el de «no está».
    #[cfg(unix)]
    #[test]
    fn si_no_se_puede_mirar_el_modelo_en_uso_no_se_borra_y_se_dice() {
        let raiz = tempfile::tempdir().unwrap();
        let mut entorno = montar(raiz.path());
        let sin_mirar = entorno.ruta_del_registro.join("en-uso.gguf");
        entorno.ficheros_en_uso = vec![sin_mirar.clone()];
        let antes = foto(&entorno);
        let texto = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        assert!(
            texto.contains(&sin_mirar.display().to_string())
                && texto.contains("No se ha borrado nada"),
            "{texto}"
        );
        assert_eq!(foto(&entorno), antes);
    }

    #[test]
    fn un_enlace_simbolico_lleva_al_modelo_en_uso_en_los_dos_sentidos() {
        for (de_verdad, enlace) in [("sobra.gguf", "uso.gguf"), ("uso.gguf", "sobra.gguf")] {
            let raiz = tempfile::tempdir().unwrap();
            let mut entorno = montar(raiz.path());
            let en = |nombre: &str| entorno.carpeta_de_modelos.join(nombre);
            std::fs::remove_file(en("sobra.gguf")).unwrap();
            ficheros::escribir(&en(de_verdad), "un modelo").unwrap();
            enlazar_fichero(de_verdad.as_ref(), &en(enlace));
            let en_uso = en("uso.gguf");
            entorno.modelo_en_uso = Some("uso".into());
            entorno.ficheros_en_uso = vec![en_uso];
            let antes = foto(&entorno);
            let texto = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
            assert!(texto.contains("programator.toml"), "{enlace}: {texto}");
            assert_eq!(foto(&entorno), antes, "{enlace}");
        }
    }

    /// Al borrarlo, el otro modelo dejaría de funcionar. Retirar antes el del enlace quita solo el
    /// enlace, y después se puede retirar este.
    #[test]
    fn lo_que_otro_modelo_enlaza_no_se_borra_hasta_que_se_quite_el_enlace() {
        let raiz = tempfile::tempdir().unwrap();
        let (entorno, partes) = montar_partido(raiz.path());
        let enlace = entorno.carpeta_de_modelos.join("otro.gguf");
        enlazar_fichero(partes[1].as_ref(), &enlace);
        let antes = foto(&entorno);
        let texto = retirar("sobra.gguf", &entorno).unwrap_err().to_string();
        assert!(
            texto.contains(&format!("«otro.gguf» (lleva a «{}»)", partes[1])),
            "{texto}"
        );
        assert_eq!(foto(&entorno), antes);

        let del_enlace = retirar("otro.gguf", &entorno).unwrap();
        assert_eq!((del_enlace.liberados, del_enlace.sin_liberar), (0, 2));
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().borrados, partes);
    }

    /// Un juego con un enlace entre sus propias partes se va entero.
    #[cfg(unix)]
    #[test]
    fn un_enlace_entre_las_partes_que_se_van_no_estorba() {
        let raiz = tempfile::tempdir().unwrap();
        let (entorno, partes) = montar_partido(raiz.path());
        let ultima = entorno.carpeta_de_modelos.join(&partes[2]);
        std::fs::remove_file(&ultima).unwrap();
        std::os::unix::fs::symlink(&partes[1], &ultima).unwrap();
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().borrados, partes);
        assert!(en_modelos(&entorno).is_empty());
    }

    #[test]
    fn lo_retirado_se_dice_con_el_nombre_que_tiene_en_el_disco() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let retirada = retirar("SOBRA.GGUF", &entorno).unwrap();
        assert_eq!(retirada.ruta, entorno.carpeta_de_modelos.join("sobra.gguf"));
        assert_eq!((retirada.borrados.len(), retirada.anotadas), (1, 2));
        assert!(en_modelos(&entorno).is_empty());
    }

    /// Como en la 1.7.1: ese fichero es el modelo entero, y su entrada puede llevar el nombre con el
    /// número de la parte.
    #[test]
    fn un_modelo_de_una_sola_parte_se_retira_como_uno_entero() {
        for pedido in ["sobra.gguf", "sobra-00001-of-00001.gguf"] {
            let raiz = tempfile::tempdir().unwrap();
            let entorno = montar(raiz.path());
            let modelos = &entorno.carpeta_de_modelos;
            std::fs::rename(
                modelos.join("sobra.gguf"),
                modelos.join("sobra-00001-of-00001.gguf"),
            )
            .unwrap();
            cambiar_el_registro(&entorno, |registro| {
                registro.modelo[0].nombre = "sobra-00001-of-00001".into();
            });
            let retirada = retirar(pedido, &entorno).unwrap();
            assert!(!retirada.partido);
            assert_eq!(
                (retirada.borrados.len(), retirada.anotadas),
                (1, 2),
                "{pedido}"
            );
            assert!(en_modelos(&entorno).is_empty());
            assert_eq!(retiradas_el(&entorno, "2026-11-13"), 2);
        }
    }

    /// Con el entero y el partido del mismo nombre, el entero se retira por su fichero.
    #[test]
    fn el_entero_se_retira_aunque_haya_un_partido_con_su_nombre() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        let parte = entorno.carpeta_de_modelos.join("sobra-00001-of-00002.gguf");
        ficheros::escribir(&parte, "parte").unwrap();
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 2);
        assert!(parte.exists());
    }

    /// Lo que la 1.7.1 midió de un modelo de una sola parte lleva el nombre de ese fichero.
    #[test]
    fn sin_fichero_se_retira_tambien_lo_medido_con_el_nombre_de_su_unica_parte() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        std::fs::remove_file(entorno.carpeta_de_modelos.join("sobra.gguf")).unwrap();
        cambiar_el_registro(&entorno, |registro| {
            for entrada in registro.modelo.iter_mut().filter(|e| e.nombre == "sobra") {
                entrada.nombre = "sobra-00001-of-00001".into();
            }
        });
        assert_eq!(retirar("sobra.gguf", &entorno).unwrap().anotadas, 2);
    }

    /// Cambia el registro de `montar` con `cambio`.
    fn cambiar_el_registro(entorno: &Entorno, cambio: impl FnOnce(&mut Registro)) {
        let mut registro = modelo::leer(&entorno.ruta_del_registro).unwrap();
        cambio(&mut registro);
        modelo::escribir(&entorno.ruta_del_registro, &registro).unwrap();
    }

    #[test]
    fn sin_fichero_la_entrada_ya_retirada_conserva_su_fecha_y_su_motivo() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        cambiar_el_registro(&entorno, |registro| {
            registro.modelo[1].retirado_el = Some("2026-10-01".into());
            registro.modelo[1].motivo_de_retirada = Some("de antes".into());
        });
        std::fs::remove_file(entorno.carpeta_de_modelos.join("sobra.gguf")).unwrap();

        let retirada = retirar("sobra.gguf", &entorno).unwrap();

        assert_eq!(retirada.anotadas, 1);
        let despues = modelo::leer(&entorno.ruta_del_registro).unwrap();
        assert_eq!(despues.modelo[0].retirado_el.as_deref(), Some("2026-11-13"));
        assert_eq!(despues.modelo[1].retirado_el.as_deref(), Some("2026-10-01"));
        assert_eq!(
            despues.modelo[1].motivo_de_retirada.as_deref(),
            Some("de antes")
        );
    }

    #[test]
    fn la_huella_del_registro_en_mayusculas_tambien_se_anota() {
        let raiz = tempfile::tempdir().unwrap();
        let entorno = montar(raiz.path());
        cambiar_el_registro(&entorno, |registro| {
            registro.modelo[0].huella_sha256 = huella(CONTENIDO).to_uppercase();
        });

        let retirada = retirar("sobra.gguf", &entorno).unwrap();

        assert_eq!(retirada.anotadas, 2);
    }
}
