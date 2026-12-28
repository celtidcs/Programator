//! La carpeta de modelos, vista como modelos y no como ficheros: un modelo es un fichero GGUF o un
//! juego completo de partes, y se le nombra por el fichero que se le pasa al motor (en un partido, la
//! primera parte) y por lo que pesa entero.
//!
//! [`ordenar`] y [`CarpetaDeModelos::buscar`] son puros y deciden con los nombres; [`leer`],
//! [`localizar`], [`que_le_falta`] y [`bytes_del_modelo`] miran el disco.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::partes::{
    agrupar_con, huella_del_conjunto, leer_parte, letra_por_letra, nombre_del_modelo, se_llama,
    Juego, LoAbre, ParteDeModelo, PRIMERA_PARTE,
};
use crate::error::Resultado;
use crate::ficheros;

/// Lo que hay en una carpeta de modelos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarpetaDeModelos {
    /// El fichero con que se carga cada modelo y lo que pesa entero, en bytes, por orden de nombre.
    pub modelos: Vec<(String, u64)>,
    /// Los partidos que no se pueden usar, porque no están todas sus partes.
    pub incompletos: Vec<JuegoIncompleto>,
    /// Los partidos que no se usan porque otro modelo con su mismo nombre manda.
    pub repetidos: Vec<Repetido>,
}

/// Un modelo partido al que le falta o le sobra algún fichero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JuegoIncompleto {
    pub nombre: String,
    pub primera_parte: String,
    /// Uno de sus ficheros que está en la carpeta, con su nombre: la primera parte puede faltar.
    pub un_fichero: Option<String>,
    /// Qué le falta o le sobra, dicho para una persona.
    pub que_le_pasa: String,
    /// El nombre del primer fichero que falta, si falta alguno.
    pub primero_que_falta: Option<String>,
}

/// Dos modelos con el mismo nombre: comparten las cifras del registro, así que solo se usa uno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repetido {
    pub nombre: String,
    /// El fichero del que se usa.
    pub se_usa: String,
    /// La primera parte del que no.
    pub no_se_usa: String,
}

impl CarpetaDeModelos {
    /// El fichero con que se carga el modelo que alguien escribió por su nombre, por su fichero o por
    /// el de cualquiera de sus partes. Si ninguno con ese nombre está completo, la primera parte del
    /// juego de la que se escribió o, sin decir ninguna, la del primer incompleto. Primero letra por
    /// letra, y después sin distinguir las mayúsculas ASCII.
    pub fn buscar(&self, escrito: &str) -> Option<&str> {
        self.buscar_como(escrito, &[], &letra_por_letra)
    }

    /// Lo de [`Self::buscar`] en la carpeta de los `ficheros`, que el sistema abre como dice `lo_abre`:
    /// tampoco cuentan las demás mayúsculas si a él le dan igual ([`se_llama`]).
    fn buscar_como(
        &self,
        escrito: &str,
        ficheros: &[(String, u64)],
        lo_abre: LoAbre,
    ) -> Option<&str> {
        let nombre = nombre_del_modelo(escrito).unwrap_or(escrito);
        let total = leer_parte(escrito).map(|parte| parte.total);
        // La primera parte se nombra como la busca el motor, que puede no ser como está en el disco.
        let en_el_disco = |fichero: &str| {
            let nombres = ficheros.iter().map(|(hallado, _)| hallado.as_str());
            nombres
                .into_iter()
                .find(|hallado| lo_abre(fichero, hallado))
        };
        self.con_el_nombre(
            |primera, _| nombre_del_modelo(primera) == Some(nombre),
            total,
        )
        .or_else(|| {
            let puede_llamarse = |primera: &str, un_fichero: &str| {
                se_llama(primera, nombre, &letra_por_letra)
                    || en_el_disco(un_fichero).is_some_and(|f| se_llama(f, nombre, lo_abre))
            };
            self.con_el_nombre(puede_llamarse, total)
        })
    }

    /// El modelo que se puede usar y, si no hay, el incompleto de `total` partes, o el primero si no
    /// se dice cuántas. `es_el` recibe el fichero con que se carga y uno que está en la carpeta.
    fn con_el_nombre(
        &self,
        es_el: impl Fn(&str, &str) -> bool,
        total: Option<u32>,
    ) -> Option<&str> {
        let del_juego = |primera: &str| {
            total.is_none() || leer_parte(primera).map(|parte| parte.total) == total
        };
        let mut modelos = self.modelos.iter().map(|(fichero, _)| fichero.as_str());
        modelos.find(|fichero| es_el(fichero, fichero)).or_else(|| {
            self.incompletos
                .iter()
                .find(|juego| {
                    let primera = juego.primera_parte.as_str();
                    es_el(primera, juego.un_fichero.as_deref().unwrap_or(primera))
                        && del_juego(primera)
                })
                .map(|juego| juego.primera_parte.as_str())
        })
    }
}

/// Los modelos que salen de una lista de ficheros con su tamaño. Lo que no es un GGUF no cuenta.
///
/// Con el mismo nombre, un fichero entero manda sobre un partido; entre dos partidos, el que está
/// completo, y si lo están los dos, el de menos partes. `lo_abre` dice cómo los abre el sistema
/// de ficheros en que están ([`como_los_abre`]).
pub fn ordenar(ficheros: &[(String, u64)], lo_abre: LoAbre) -> CarpetaDeModelos {
    let tamanos: BTreeMap<&str, u64> = ficheros
        .iter()
        .map(|(fichero, bytes)| (fichero.as_str(), *bytes))
        .collect();
    let peso = |fichero: &str| tamanos.get(fichero).copied().unwrap_or(0);
    let agrupados = agrupar_con(tamanos.keys().copied(), lo_abre);

    let mut carpeta = CarpetaDeModelos::default();
    for entero in &agrupados.enteros {
        carpeta.modelos.push((entero.to_string(), peso(entero)));
    }
    let mut con_entero = BTreeSet::new();
    for (juego, entero) in agrupados.juegos_con_su_entero(lo_abre) {
        carpeta.repetidos.push(repetido(juego, entero));
        con_entero.insert(juego.nombre());
    }
    let mut por_nombre: BTreeMap<&str, Vec<&Juego>> = BTreeMap::new();
    for juego in &agrupados.juegos {
        if !con_entero.contains(juego.nombre()) {
            por_nombre.entry(juego.nombre()).or_default().push(juego);
        }
    }
    for juegos in por_nombre.values() {
        // Van por orden de total: el primero completo es el de menos partes.
        let Some(elegido) = juegos.iter().find(|juego| juego.esta_completo()) else {
            carpeta
                .incompletos
                .extend(juegos.iter().map(|juego| incompleto(juego)));
            continue;
        };
        let primera = elegido.primera_parte();
        for otro in juegos.iter().filter(|juego| *juego != elegido) {
            carpeta.repetidos.push(repetido(otro, &primera));
        }
        let bytes = elegido.ficheros().map(peso).sum();
        carpeta.modelos.push((primera, bytes));
    }
    carpeta.modelos.sort();
    carpeta
}

fn repetido(juego: &Juego, se_usa: &str) -> Repetido {
    Repetido {
        nombre: juego.nombre().to_string(),
        se_usa: se_usa.to_string(),
        no_se_usa: juego.primera_parte(),
    }
}

fn incompleto(juego: &Juego) -> JuegoIncompleto {
    JuegoIncompleto {
        nombre: juego.nombre().to_string(),
        primera_parte: juego.primera_parte(),
        un_fichero: juego.ficheros().next().map(str::to_string),
        que_le_pasa: que_le_pasa(juego),
        primero_que_falta: juego
            .primera_que_falta()
            .filter(|_| !juego.nombre().is_empty())
            .map(|numero| juego.nombre_de_la_parte(numero)),
    }
}

/// Qué le falta, qué está mal escrito y qué le sobra a un juego que no está completo.
pub fn que_le_pasa(juego: &Juego) -> String {
    if juego.nombre().is_empty() {
        return "a sus ficheros les falta el nombre del modelo delante del número de parte"
            .to_string();
    }
    let mal_escritos = juego.mal_escritos();
    let mal_escrito = mal_escritos.first().map(|primero| {
        let como = format!(
            "«{}» tiene que llamarse «{}»",
            primero.se_llama, primero.tiene_que_llamarse
        );
        match mal_escritos.len() {
            1 => format!("{como}, con esas mayúsculas y minúsculas"),
            varios => format!(
                "hay {varios} ficheros con las mayúsculas cambiadas: {como}, y así los demás"
            ),
        }
    });
    let mut sobran = juego.ficheros_que_sobran();
    sobran.retain(|fichero| !mal_escritos.iter().any(|parte| parte.se_llama == *fichero));
    let sobra = sobran.first().map(|primero| match sobran.len() - 1 {
        0 => format!("sobra «{primero}»"),
        demas => format!("sobran «{primero}» y {demas} más"),
    });
    let causas: Vec<String> = juego
        .texto_de_las_que_faltan()
        .into_iter()
        .chain(mal_escrito)
        .chain(sobra)
        .collect();
    causas.join("; ")
}

/// Los ficheros de `carpeta`, ordenados como modelos. Sin carpeta, ninguno.
pub fn leer(carpeta: &Path) -> Resultado<CarpetaDeModelos> {
    let ficheros = ficheros_con_tamano(carpeta)?;
    let lo_abre = como_los_abre(carpeta, &ficheros);
    Ok(ordenar(&ficheros, &lo_abre))
}

/// Cómo abre el sistema los `ficheros` que hay en `carpeta`: un nombre abre el fichero que se llama
/// así y, en Windows, también el que solo cambia en las mayúsculas ([`ficheros::el_que_se_abre_con`]).
pub fn como_los_abre<'a>(
    carpeta: &'a Path,
    ficheros: &'a [(String, u64)],
) -> impl Fn(&str, &str) -> bool + 'a {
    move |buscado, hallado| {
        buscado == hallado
            || (ficheros::solo_cambian_en_mayusculas(buscado, hallado)
                && el_que_se_abre(carpeta, ficheros, buscado) == Some(hallado))
    }
}

/// Cuál de los `ficheros` que hay en `carpeta` abre el sistema con ese nombre.
fn el_que_se_abre<'a>(
    carpeta: &Path,
    ficheros: &'a [(String, u64)],
    nombre: &str,
) -> Option<&'a str> {
    let nombres = ficheros.iter().map(|(fichero, _)| fichero.as_str());
    ficheros::el_que_se_abre_con(nombre, nombres, |nombre, parecido| {
        // Cada sistema tiene su tabla de mayúsculas, y ese nombre puede abrir otro fichero.
        let ruta = carpeta.join(nombre);
        ruta.is_file() && !ficheros::son_dos_ficheros(&ruta, &carpeta.join(parecido))
    })
}

/// `escrito`, que se abre en `carpeta`, con el nombre que tiene en el disco: con ese lo conoce el
/// registro.
fn como_se_llama_en_el_disco(carpeta: &Path, escrito: &str) -> Option<String> {
    let ficheros = ficheros_con_tamano(carpeta).ok()?;
    el_que_se_abre(carpeta, &ficheros, escrito).map(str::to_string)
}

/// Los ficheros de `carpeta` con lo que pesan, por orden de nombre. Sin carpeta, ninguno.
pub fn ficheros_con_tamano(carpeta: &Path) -> Resultado<Vec<(String, u64)>> {
    if !carpeta.is_dir() {
        return Ok(Vec::new());
    }
    let mut con_tamano: Vec<(String, u64)> = ficheros::entradas(carpeta)?
        .into_iter()
        .filter_map(|ruta| {
            let datos = std::fs::metadata(&ruta).ok().filter(|d| d.is_file())?;
            let nombre = ruta.file_name()?.to_string_lossy().into_owned();
            Some((nombre, datos.len()))
        })
        .collect();
    con_tamano.sort();
    Ok(con_tamano)
}

/// Los modelos que se pueden usar de `carpeta`: el fichero con que se carga cada uno y lo que pesa
/// entero. Sin carpeta, ninguno.
pub fn modelos_con_tamano(carpeta: &Path) -> Resultado<Vec<(String, u64)>> {
    Ok(leer(carpeta)?.modelos)
}

/// Dónde está el modelo que se pidió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RutaDelModelo {
    /// El fichero que se le pasa al motor. Si no se encontró el modelo, la ruta tal como se pidió.
    pub ruta: PathBuf,
    /// Lo que quien lo pidió tiene que saber: que pidió una parte y se usa otro modelo con el mismo
    /// nombre, o que hay varios incompletos que se llaman así y ninguno completo.
    pub aviso: Option<String>,
}

/// Lleva `pedido`, que puede ser un fichero, el nombre de un modelo o cualquiera de sus partes, al
/// fichero con que se carga. Se busca en la carpeta de `pedido` y, si no está, en `otra_carpeta`.
pub fn localizar(pedido: &Path, otra_carpeta: Option<&Path>) -> RutaDelModelo {
    let tal_cual = || RutaDelModelo {
        ruta: pedido.to_path_buf(),
        aviso: None,
    };
    let Some(escrito) = pedido.file_name().and_then(|nombre| nombre.to_str()) else {
        return tal_cual();
    };
    let parte = leer_parte(escrito);
    if parte.is_none() && pedido.is_file() {
        return RutaDelModelo {
            ruta: pedido
                .parent()
                .and_then(|carpeta| como_se_llama_en_el_disco(carpeta, escrito))
                .map_or_else(|| pedido.to_path_buf(), |f| pedido.with_file_name(f)),
            aviso: None,
        };
    }
    pedido
        .parent()
        .into_iter()
        .chain(otra_carpeta)
        .find_map(|carpeta| {
            // Una carpeta que no se deja leer es como una sin el modelo: se dirá que falta.
            let ficheros = ficheros_con_tamano(carpeta).ok()?;
            let lo_abre = como_los_abre(carpeta, &ficheros);
            let modelos = ordenar(&ficheros, &lo_abre);
            let fichero = modelos.buscar_como(escrito, &ficheros, &lo_abre)?;
            let del_mismo_juego = |parte: &ParteDeModelo| {
                leer_parte(fichero).is_some_and(|hallada| hallada.total == parte.total)
            };
            let aviso = match &parte {
                Some(parte) => (!del_mismo_juego(parte)).then(|| se_usa_otro(escrito, fichero)),
                None => texto_de_varios_incompletos(&modelos, fichero),
            };
            Some(RutaDelModelo {
                ruta: carpeta.join(fichero),
                aviso,
            })
        })
        .unwrap_or_else(tal_cual)
}

/// Qué le falta al modelo que se carga con `ruta`, si es partido y no está completo; `None` si se
/// puede cargar o si no se sabe.
pub fn que_le_falta(ruta: &Path) -> Option<JuegoIncompleto> {
    let fichero = ruta.file_name()?.to_str()?;
    leer_parte(fichero)?;
    leer(ruta.parent()?)
        .ok()?
        .incompletos
        .into_iter()
        .find(|juego| juego.primera_parte == fichero)
}

/// Lo que pesa entero el modelo que se carga con `ruta`: la suma de sus partes si es partido.
pub fn bytes_del_modelo(ruta: &Path) -> std::io::Result<u64> {
    ficheros_del_modelo(ruta)
        .iter()
        .map(|fichero| std::fs::metadata(fichero).map(|datos| datos.len()))
        .sum()
}

/// La huella con que se conoce el modelo que se carga con `ruta`: la de su fichero o, si está
/// partido en varios, la del conjunto ([`huella_del_conjunto`]).
pub fn huella_del_modelo(ruta: &Path) -> Resultado<String> {
    let huellas = ficheros_del_modelo(ruta)
        .iter()
        .map(|fichero| ficheros::huella_sha256(fichero))
        .collect::<Resultado<Vec<String>>>()?;
    match &huellas[..] {
        [la_del_fichero] => Ok(la_del_fichero.clone()),
        varias => Ok(huella_del_conjunto(varias)),
    }
}

/// Todos los ficheros del modelo que se carga con `ruta`, por orden, estén o no.
pub fn ficheros_del_modelo(ruta: &Path) -> Vec<PathBuf> {
    match ruta
        .file_name()
        .and_then(|f| f.to_str())
        .and_then(leer_parte)
    {
        Some(parte) => (PRIMERA_PARTE..=parte.total)
            .map(|numero| ruta.with_file_name(parte.nombre_de_la_parte(numero)))
            .collect(),
        None => vec![ruta.to_path_buf()],
    }
}

/// El modelo que se carga con `fichero`, como se le nombra a una persona en una lista: el fichero, o
/// el nombre del modelo si está partido.
pub fn como_se_llama(fichero: &str) -> String {
    match leer_parte(fichero).filter(|parte| parte.total > PRIMERA_PARTE) {
        Some(parte) => format!("{} (partido en {} ficheros)", parte.prefijo, parte.total),
        None => fichero.to_string(),
    }
}

/// Por qué no se usa un modelo partido incompleto, y cómo completarlo. Va también al canal, que
/// escribe en minúscula todo «Para»: por eso el consejo no empieza por ahí.
pub fn texto_de_incompleto(juego: &JuegoIncompleto) -> String {
    let como = juego
        .primero_que_falta
        .as_ref()
        .map(|falta| {
            format!(
                ". Si quieres usarlo, vuelve a pedir la descarga si se cortó, o deja junto a los \
                 demás los ficheros que faltan, con su nombre exacto, como «{falta}»"
            )
        })
        .unwrap_or_default();
    format!(
        "«{}» está partido y no está completo: {}{como}",
        juego.primera_parte, juego.que_le_pasa
    )
}

/// Se pidió un modelo por su nombre, no hay ninguno completo que se llame así y sí varios partidos:
/// qué le falta a cada uno. `primera` es la primera parte del que se ha encontrado.
fn texto_de_varios_incompletos(modelos: &CarpetaDeModelos, primera: &str) -> Option<String> {
    let hallado = modelos
        .incompletos
        .iter()
        .find(|juego| juego.primera_parte == primera)?;
    let del_mismo_nombre: Vec<String> = modelos
        .incompletos
        .iter()
        .filter(|juego| juego.nombre == hallado.nombre)
        .map(|juego| format!("de «{}», {}", juego.primera_parte, juego.que_le_pasa))
        .collect();
    (del_mismo_nombre.len() > 1).then(|| {
        format!(
            "hay {} modelos partidos que se llaman «{}» y ninguno está completo: {}. Basta con \
             completar uno",
            del_mismo_nombre.len(),
            hallado.nombre,
            del_mismo_nombre.join("; ")
        )
    })
}

/// Cuál se usa de dos modelos con el mismo nombre.
pub fn texto_de_repetido(repetido: &Repetido) -> String {
    format!(
        "«{}» está más de una vez: {}",
        repetido.nombre,
        cual_se_usa(&repetido.no_se_usa, &repetido.se_usa)
    )
}

/// Se pidió una parte de un modelo y se usa otro con el mismo nombre.
fn se_usa_otro(pedido: &str, se_usa: &str) -> String {
    format!(
        "se ha pedido el modelo «{pedido}», pero {}",
        cual_se_usa(pedido, se_usa)
    )
}

fn cual_se_usa(no_se_usa: &str, se_usa: &str) -> String {
    let por_que = if leer_parte(se_usa).is_some() {
        "que es el partido completo con menos partes"
    } else {
        "que es el fichero entero"
    };
    format!("se usa «{se_usa}», {por_que}, y no el partido de «{no_se_usa}»")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::ficheros::de_prueba::{
        carpetas_sin_choques, como_windows, con_cada_nombre, con_enye, todos_con_enye,
    };

    /// Lo de [`super::ordenar`] en un sistema de ficheros en el que cuentan las mayúsculas.
    fn ordenar(ficheros: &[(String, u64)]) -> CarpetaDeModelos {
        super::ordenar(ficheros, &letra_por_letra)
    }

    fn con_tamano(ficheros: &[(&str, u64)]) -> Vec<(String, u64)> {
        ficheros.iter().map(|(f, b)| (f.to_string(), *b)).collect()
    }

    /// Una carpeta con esos ficheros, cada uno con los bytes que se dicen.
    fn en_disco(ficheros: &[(&str, u64)]) -> tempfile::TempDir {
        let carpeta = tempfile::tempdir().unwrap();
        for (nombre, bytes) in ficheros {
            std::fs::write(carpeta.path().join(nombre), vec![0; *bytes as usize]).unwrap();
        }
        carpeta
    }

    #[test]
    fn un_partido_es_un_solo_modelo_con_el_peso_de_todas_sus_partes() {
        let carpeta = ordenar(&con_tamano(&[
            ("p-00002-of-00003.gguf", 20),
            ("z.gguf", 5),
            ("p-00001-of-00003.gguf", 1),
            ("leeme.txt", 99),
            ("p-00003-of-00003.gguf", 300),
            ("a.GGUF", 7),
        ]));
        assert_eq!(
            carpeta.modelos,
            con_tamano(&[("a.GGUF", 7), ("p-00001-of-00003.gguf", 321), ("z.gguf", 5)])
        );
        assert!(carpeta.incompletos.is_empty());
        assert!(carpeta.repetidos.is_empty());
    }

    #[test]
    fn un_incompleto_no_es_un_modelo_y_se_dice_que_le_falta() {
        let carpeta = ordenar(&con_tamano(&[
            ("p-00001-of-00003.gguf", 1),
            ("p-00003-of-00003.gguf", 1),
        ]));
        assert!(carpeta.modelos.is_empty());
        let [juego] = &carpeta.incompletos[..] else {
            panic!("{carpeta:?}");
        };
        assert_eq!(juego.nombre, "p");
        let texto = texto_de_incompleto(juego);
        assert!(texto.contains("falta la parte 2 de 3"), "{texto}");
        assert!(texto.contains("como «p-00002-of-00003.gguf»"), "{texto}");
    }

    #[test]
    fn de_lo_que_sobra_se_nombra_uno_y_se_cuentan_los_demas() {
        let que_le_pasa = |ficheros: &[(&str, u64)]| {
            let carpeta = ordenar(&con_tamano(ficheros));
            assert!(carpeta.modelos.is_empty(), "{carpeta:?}");
            carpeta.incompletos[0].que_le_pasa.clone()
        };
        let mut ficheros = vec![("p-00001-of-00001.gguf", 1), ("p-00002-of-00001.gguf", 1)];
        assert_eq!(que_le_pasa(&ficheros), "sobra «p-00002-of-00001.gguf»");
        ficheros.push(("p-00003-of-00001.gguf", 1));
        assert_eq!(
            que_le_pasa(&ficheros),
            "sobran «p-00002-of-00001.gguf» y 1 más"
        );
        assert!(que_le_pasa(&[("-00001-of-00001.gguf", 1)]).contains("falta el nombre"));
    }

    /// De un fichero al que solo le cambian las mayúsculas se dice cómo tiene que llamarse, y no que
    /// falta y que sobra. Donde dan igual, el modelo vale con el peso de todos.
    #[test]
    fn de_unas_partes_con_otras_mayusculas_se_dice_como_se_tienen_que_llamar() {
        let mut ficheros =
            con_tamano(&[("p-00001-of-00002.gguf", 1), ("p-00002-of-00002.GGUF", 2)]);
        let texto =
            |ficheros: &[(String, u64)]| texto_de_incompleto(&ordenar(ficheros).incompletos[0]);
        assert_eq!(
            texto(&ficheros),
            "«p-00001-of-00002.gguf» está partido y no está completo: «p-00002-of-00002.GGUF» \
             tiene que llamarse «p-00002-of-00002.gguf», con esas mayúsculas y minúsculas"
        );
        ficheros[0].0 = "p-00001-of-00002.GGUF".to_string();
        let de_las_dos = texto(&ficheros);
        assert!(de_las_dos.contains("hay 2 ficheros"), "{de_las_dos}");
        assert!(!de_las_dos.contains("falta"), "{de_las_dos}");
        assert!(!de_las_dos.contains("sobra"), "{de_las_dos}");

        let en_windows = super::ordenar(&ficheros, &|a: &str, b: &str| a.eq_ignore_ascii_case(b));
        assert_eq!(
            en_windows.modelos,
            con_tamano(&[("p-00001-of-00002.gguf", 3)])
        );
        assert!(en_windows.incompletos.is_empty());
    }

    #[test]
    fn el_entero_manda_sobre_el_partido_de_su_nombre() {
        let carpeta = ordenar(&con_tamano(&[
            ("m-00001-of-00002.gguf", 1),
            ("m-00002-of-00002.gguf", 1),
            ("m.gguf", 9),
        ]));
        assert_eq!(carpeta.modelos, con_tamano(&[("m.gguf", 9)]));
        assert_eq!(carpeta.repetidos.len(), 1);
        let texto = texto_de_repetido(&carpeta.repetidos[0]);
        assert!(
            texto.contains("se usa «m.gguf», que es el fichero entero"),
            "{texto}"
        );
        assert!(texto.contains("«m-00001-of-00002.gguf»"), "{texto}");
        assert_eq!(carpeta.buscar("m-00002-of-00002.gguf"), Some("m.gguf"));
    }

    #[test]
    fn de_dos_partidos_manda_el_completo_y_despues_el_de_menos_partes() {
        let completos = con_tamano(&[
            ("m-00001-of-00002.gguf", 1),
            ("m-00002-of-00002.gguf", 1),
            ("m-00001-of-00001.gguf", 5),
        ]);
        let los_dos = ordenar(&completos);
        assert_eq!(los_dos.modelos, con_tamano(&[("m-00001-of-00001.gguf", 5)]));
        assert_eq!(los_dos.repetidos[0].no_se_usa, "m-00001-of-00002.gguf");

        let el_mayor = ordenar(&con_tamano(&[
            ("m-00001-of-00002.gguf", 1),
            ("m-00001-of-00003.gguf", 1),
            ("m-00002-of-00003.gguf", 1),
            ("m-00003-of-00003.gguf", 1),
        ]));
        assert_eq!(
            el_mayor.modelos,
            con_tamano(&[("m-00001-of-00003.gguf", 3)])
        );
        assert!(el_mayor.incompletos.is_empty());
        let texto = texto_de_repetido(&el_mayor.repetidos[0]);
        assert!(texto.contains("partido completo"), "{texto}");
    }

    #[test]
    fn cada_forma_de_nombrar_un_modelo_llega_al_mismo_fichero() {
        let carpeta = en_disco(&[
            ("Qwen2.5-Q4-00001-of-00002.gguf", 1),
            ("Qwen2.5-Q4-00002-of-00002.gguf", 1),
            ("otro.gguf", 1),
        ]);
        let primera = carpeta.path().join("Qwen2.5-Q4-00001-of-00002.gguf");
        for escrito in [
            "Qwen2.5-Q4",
            "qwen2.5-q4",
            "Qwen2.5-Q4.gguf",
            "Qwen2.5-Q4-00001-of-00002.gguf",
            "Qwen2.5-Q4-00002-of-00002.gguf",
        ] {
            let hallado = localizar(&carpeta.path().join(escrito), None);
            assert_eq!(hallado.ruta, primera, "{escrito}");
            assert_eq!(hallado.aviso, None, "{escrito}");
        }
        let otro = carpeta.path().join("otro.gguf");
        assert_eq!(localizar(&otro, None).ruta, otro);
    }

    #[test]
    fn lo_que_no_esta_se_busca_en_la_otra_carpeta_y_si_no_se_queda_como_se_escribio() {
        let modelos = en_disco(&[("m.gguf", 1)]);
        let vacia = en_disco(&[]);
        let pedido = vacia.path().join("m");
        assert_eq!(
            localizar(&pedido, Some(modelos.path())).ruta,
            modelos.path().join("m.gguf")
        );
        assert_eq!(localizar(&pedido, None).ruta, pedido);
    }

    #[test]
    fn si_se_pide_una_parte_y_manda_otro_se_avisa() {
        let carpeta = en_disco(&[
            ("m-00001-of-00002.gguf", 1),
            ("m-00002-of-00002.gguf", 1),
            ("m.gguf", 1),
        ]);
        let hallado = localizar(&carpeta.path().join("m-00001-of-00002.gguf"), None);
        assert_eq!(hallado.ruta, carpeta.path().join("m.gguf"));
        let aviso = hallado.aviso.unwrap();
        assert!(
            aviso.contains("«m-00001-of-00002.gguf»") && aviso.contains("se usa «m.gguf»"),
            "{aviso}"
        );
        assert_eq!(localizar(&carpeta.path().join("m"), None).aviso, None);
    }

    /// Dos incompletos con el mismo nombre: se habla del que se pide, y ninguno pasa por completo.
    #[test]
    fn de_varios_incompletos_se_da_el_que_se_pide_y_si_no_se_dice_lo_de_todos() {
        let carpeta = en_disco(&[
            ("q-00002-of-00002.gguf", 1),
            ("q-00001-of-00003.gguf", 1),
            ("q-00003-of-00003.gguf", 1),
        ]);
        let casos = [
            ("q-00001-of-00003.gguf", "falta la parte 2 de 3"),
            ("Q-00003-of-00003.gguf", "falta la parte 2 de 3"),
            ("q-00002-of-00002.gguf", "falta la parte 1 de 2"),
        ];
        for (pedido, falta) in casos {
            let hallado = localizar(&carpeta.path().join(pedido), None);
            assert_eq!(hallado.aviso, None, "{pedido}");
            assert_eq!(que_le_falta(&hallado.ruta).unwrap().que_le_pasa, falta);
        }

        let hallado = localizar(&carpeta.path().join("q"), None);
        assert!(que_le_falta(&hallado.ruta).is_some());
        let aviso = hallado.aviso.unwrap();
        for trozo in [
            "ninguno está completo",
            "de «q-00001-of-00002.gguf», falta la parte 1 de 2",
            "de «q-00001-of-00003.gguf», falta la parte 2 de 3",
        ] {
            assert!(aviso.contains(trozo), "{aviso}");
        }

        // De un juego del que no hay nada no se da otro.
        let ninguno = carpeta.path().join("q-00001-of-00004.gguf");
        assert_eq!(localizar(&ninguno, None).ruta, ninguno);
        assert_eq!(localizar(&ninguno, None).aviso, None);
    }

    #[test]
    fn de_un_solo_incompleto_no_hay_nada_que_avisar_al_localizarlo() {
        let carpeta = en_disco(&[("q-00002-of-00002.gguf", 1), ("r-00001-of-00002.gguf", 1)]);
        assert_eq!(localizar(&carpeta.path().join("q"), None).aviso, None);
    }

    /// Un enlace duro es el mismo contenido con otro nombre: ni junta dos modelos ni hace pasar uno por
    /// otro, tampoco en Windows con las partes acabadas en `.GGUF`.
    #[test]
    fn compartir_contenido_no_es_llamarse_igual() {
        let carpeta = en_disco(&[
            ("a.gguf", 1),
            ("beta-00001-of-00002.gguf", 2),
            ("beta-00002-of-00002.gguf", 3),
            ("alfa-00002-of-00002.GGUF", 4),
        ]);
        let en = |nombre: &str| carpeta.path().join(nombre);
        std::fs::hard_link(en("a.gguf"), en("ñu.gguf")).unwrap();
        let [de_beta, de_alfa] = ["beta-00001-of-00002.gguf", "alfa-00001-of-00002.GGUF"].map(en);
        std::fs::hard_link(de_beta, de_alfa).unwrap();
        let modelos = leer(carpeta.path()).unwrap();
        assert_eq!(modelos.buscar("beta"), Some("beta-00001-of-00002.gguf"));
        assert!(que_le_falta(&en("beta-00001-of-00002.gguf")).is_none());
        let escrito = en("ÑU.gguf");
        let hallado = localizar(&escrito, None).ruta;
        assert!(hallado == en("ñu.gguf") || !escrito.exists(), "{hallado:?}");
        assert_ne!(hallado, en("a.gguf"));
    }

    /// En Windows, un modelo se encuentra por el nombre que abre su sistema de ficheros, y sale con el
    /// que tiene en el disco, que es el del registro.
    #[cfg(windows)]
    #[test]
    fn se_encuentra_con_otras_mayusculas_que_no_son_ascii() {
        let raiz = tempfile::tempdir().unwrap();
        let en = |nombre: &str| raiz.path().join(nombre);
        for fichero in [
            "ñandú.gguf",
            "ñu-00001-of-00002.gguf",
            "ÑU-00002-of-00002.gguf",
        ] {
            std::fs::write(en(fichero), "x").unwrap();
        }
        for (escrito, hallado) in [
            ("ÑANDÚ.gguf", "ñandú.gguf"),
            ("ÑANDÚ", "ñandú.gguf"),
            ("Ñandú", "ñandú.gguf"),
            ("ÑU", "ñu-00001-of-00002.gguf"),
            ("ÑU-00001-of-00002.gguf", "ñu-00001-of-00002.gguf"),
            ("Ñu-00002-of-00002.gguf", "ñu-00001-of-00002.gguf"),
        ] {
            for (pedido, otra) in [
                (en(escrito), None),
                (en("no").join(escrito), Some(raiz.path())),
            ] {
                let modelo = localizar(&pedido, otra);
                assert_eq!(modelo.ruta, en(hallado), "{escrito}");
                assert_eq!(modelo.aviso, None);
            }
        }
        assert!(que_le_falta(&en("ñu-00001-of-00002.gguf")).is_none());
        assert_eq!(modelos_con_tamano(raiz.path()).unwrap().len(), 2);
        // Aunque le falte la primera parte, con la que se busca.
        std::fs::remove_file(en("ñu-00001-of-00002.gguf")).unwrap();
        for escrito in ["ñu", "ñU-00001-of-00002.gguf", "Ñu-00002-of-00002.gguf"] {
            let modelo = localizar(&en(escrito), None);
            assert_eq!(modelo.ruta, en("ÑU-00001-of-00002.gguf"), "{escrito}");
            assert!(que_le_falta(&modelo.ruta).is_some());
        }
    }

    /// Donde dan igual las mayúsculas, la lista de modelos, lo que se dice de cada uno y el que se
    /// encuentra son los mismos con una letra que no es ASCII que con una que sí.
    #[test]
    fn con_enye_se_ordena_y_se_encuentra_lo_mismo_que_con_una_letra_ascii() {
        let nombres = con_cada_nombre(&[
            ".gguf",
            "-00001-of-00002.gguf",
            "-00002-of-00002.GGUF",
            "-00001-of-00003.gguf",
        ]);
        let sin_peso = |ficheros: &[String]| -> Vec<(String, u64)> {
            ficheros.iter().map(|f| (f.clone(), 1)).collect()
        };
        for ascii in carpetas_sin_choques(&nombres) {
            let enye = todos_con_enye(&ascii);
            let (abre_ascii, abre_enye) = (como_windows(&ascii), como_windows(&enye));
            let (ascii, enye) = (sin_peso(&ascii), sin_peso(&enye));
            let esperada = super::ordenar(&ascii, &abre_ascii);
            let hallada = super::ordenar(&enye, &abre_enye);
            assert_eq!(
                format!("{hallada:?}"),
                con_enye(&format!("{esperada:?}")),
                "{ascii:?}"
            );
            for escrito in nombres.iter().map(String::as_str).chain(["wu", "WU"]) {
                let con_ascii = esperada.buscar_como(escrito, &ascii, &abre_ascii);
                let con_la_enye = hallada.buscar_como(&con_enye(escrito), &enye, &abre_enye);
                assert_eq!(
                    con_la_enye.map(str::to_string),
                    con_ascii.map(con_enye),
                    "{escrito} en {ascii:?}"
                );
            }
        }
    }

    /// Para Windows, «ß» y «ẞ» son dos letras. El nombre se abre, pero lleva a otro fichero que el
    /// parecido, aunque este sea el único que se vio al leer la carpeta. Un disco de Linux que no
    /// distingue las mayúsculas las da por iguales: ahí solo hay un fichero.
    #[test]
    fn un_nombre_que_abre_otro_fichero_no_es_el_del_parecido() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("ß.gguf"), "uno").unwrap();
        let vistos = con_tamano(&[("ß.gguf", 3)]);
        let lo_abre = como_los_abre(carpeta.path(), &vistos);
        let es_el_mismo = carpeta.path().join("ẞ.gguf").is_file();
        assert_eq!(lo_abre("ẞ.gguf", "ß.gguf"), es_el_mismo);
        std::fs::write(carpeta.path().join("ẞ.gguf"), "otro").unwrap();
        assert_eq!(lo_abre("ẞ.gguf", "ß.gguf"), es_el_mismo);
        assert!(lo_abre("ß.gguf", "ß.gguf"));
    }

    /// Donde el sistema las distingue, «ñ» y «Ñ» son dos nombres.
    #[test]
    fn donde_cuentan_las_mayusculas_la_enye_grande_es_otro_nombre() {
        let ficheros = con_tamano(&[("ñu.gguf", 1), ("ÑU-00001-of-00001.gguf", 1)]);
        let carpeta = ordenar(&ficheros);
        assert!(carpeta.repetidos.is_empty());
        let buscar = |escrito| carpeta.buscar_como(escrito, &ficheros, &letra_por_letra);
        assert_eq!(buscar("ñU"), Some("ñu.gguf"));
        assert_eq!(buscar("ÑU.gguf"), Some("ÑU-00001-of-00001.gguf"));
        assert_eq!(
            buscar("ÑU-00001-of-00001.gguf"),
            Some("ÑU-00001-of-00001.gguf")
        );
        let sola = con_tamano(&[("ñu.gguf", 1)]);
        assert_eq!(
            ordenar(&sola).buscar_como("ÑU", &sola, &letra_por_letra),
            None
        );
    }

    #[test]
    fn el_nombre_letra_por_letra_va_antes_que_el_que_solo_cambia_en_las_mayusculas() {
        let carpeta = ordenar(&con_tamano(&[("L-Q4.gguf", 1), ("l-q4.gguf", 1)]));
        assert_eq!(carpeta.buscar("L-Q4"), Some("L-Q4.gguf"));
        assert_eq!(carpeta.buscar("l-q4"), Some("l-q4.gguf"));
        assert_eq!(carpeta.buscar("l-Q4"), Some("L-Q4.gguf"));
    }

    #[test]
    fn una_carpeta_con_nombre_de_parte_no_es_una_parte() {
        let carpeta = en_disco(&[("m-00001-of-00002.gguf", 1)]);
        std::fs::create_dir(carpeta.path().join("m-00002-of-00002.gguf")).unwrap();
        std::fs::create_dir(carpeta.path().join("e.gguf")).unwrap();
        let modelos = leer(carpeta.path()).unwrap();
        assert!(modelos.modelos.is_empty(), "{modelos:?}");
        assert_eq!(modelos.incompletos[0].que_le_pasa, "falta la parte 2 de 2");
    }

    #[test]
    fn a_un_incompleto_le_falta_algo_y_a_los_demas_no() {
        let carpeta = en_disco(&[
            ("a-00001-of-00002.gguf", 1),
            ("b-00001-of-00002.gguf", 1),
            ("b-00002-of-00002.gguf", 1),
            ("c.gguf", 1),
        ]);
        let falta = |fichero: &str| que_le_falta(&carpeta.path().join(fichero));
        assert_eq!(falta("a-00001-of-00002.gguf").unwrap().nombre, "a");
        assert_eq!(falta("b-00001-of-00002.gguf"), None);
        assert_eq!(falta("c.gguf"), None);
        // También si lo que falta es la primera.
        let sin_primera = en_disco(&[("d-00002-of-00002.gguf", 1)]);
        let hallado = localizar(&sin_primera.path().join("d-00002-of-00002.gguf"), None);
        assert!(que_le_falta(&hallado.ruta).is_some(), "{hallado:?}");
    }

    #[test]
    fn el_peso_de_un_partido_es_el_de_todas_sus_partes() {
        let carpeta = en_disco(&[
            ("m-00001-of-00002.gguf", 3),
            ("m-00002-of-00002.gguf", 40),
            ("e.gguf", 5),
        ]);
        let peso = |fichero: &str| bytes_del_modelo(&carpeta.path().join(fichero));
        assert_eq!(peso("m-00001-of-00002.gguf").unwrap(), 43);
        assert_eq!(peso("e.gguf").unwrap(), 5);
        std::fs::remove_file(carpeta.path().join("m-00002-of-00002.gguf")).unwrap();
        assert!(peso("m-00001-of-00002.gguf").is_err());
    }

    /// Las huellas esperadas están calculadas con `sha256sum`.
    #[test]
    fn la_huella_de_un_partido_es_la_de_todas_sus_partes_y_la_de_un_fichero_no_cambia() {
        const DE_LA_PRIMERA: &str =
            "d0e1dc3b345bbf56e558489fc3d5f19543fa20528bc4a70ef101109474c4e008";
        const DEL_CONJUNTO: &str =
            "86840bdc5d5ba139bcc612f4070deecc2da1525330af4f0b6acc67b72c1ecee9";
        let carpeta = tempfile::tempdir().unwrap();
        let escribir = |fichero: &str, contenido: &str| {
            let ruta = carpeta.path().join(fichero);
            std::fs::write(&ruta, contenido).unwrap();
            ruta
        };
        let entero = escribir("e.gguf", "primera parte");
        let de_una = escribir("u-00001-of-00001.gguf", "primera parte");
        let primera = escribir("p-00001-of-00002.gguf", "primera parte");
        escribir("p-00002-of-00002.gguf", "segunda parte");
        assert_eq!(huella_del_modelo(&entero).unwrap(), DE_LA_PRIMERA);
        assert_eq!(huella_del_modelo(&de_una).unwrap(), DE_LA_PRIMERA);
        assert_eq!(huella_del_modelo(&primera).unwrap(), DEL_CONJUNTO);
        escribir("p-00002-of-00002.gguf", "segunda partE");
        assert_ne!(huella_del_modelo(&primera).unwrap(), DEL_CONJUNTO);
        std::fs::remove_file(carpeta.path().join("p-00002-of-00002.gguf")).unwrap();
        assert!(huella_del_modelo(&primera).is_err());
    }

    #[test]
    fn un_partido_se_llama_por_su_modelo_y_uno_entero_por_su_fichero() {
        assert_eq!(
            como_se_llama("m-Q4-00001-of-00003.gguf"),
            "m-Q4 (partido en 3 ficheros)"
        );
        assert_eq!(como_se_llama("m-Q4.gguf"), "m-Q4.gguf");
        // De una sola parte: ese fichero es el modelo entero.
        assert_eq!(
            como_se_llama("m-Q4-00001-of-00001.gguf"),
            "m-Q4-00001-of-00001.gguf"
        );
    }

    #[test]
    fn sin_carpeta_no_hay_modelos() {
        assert_eq!(
            leer(Path::new("no/existe")).unwrap(),
            CarpetaDeModelos::default()
        );
    }
}
