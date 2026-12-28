//! Qué ficheros de la carpeta de modelos son el modelo que se pide retirar. Puro: decide solo con
//! los nombres.

use crate::ficheros::solo_cambian_en_mayusculas;
use crate::motor::partes::{
    agrupar_con, leer_parte, nombre_del_modelo, se_llama, Juego, LoAbre, ModelosAgrupados,
    ParteDeModelo,
};

/// Lo que hay en la carpeta del modelo pedido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Eleccion {
    Hay(ARetirar),
    /// Ningún fichero suyo.
    NoEsta {
        /// Hay otro modelo que se llama igual: lo que diga el registro puede ser de él.
        queda_otro: bool,
    },
    /// Varios modelos que se llaman así: el fichero con que se carga cada uno. Hay que decir cuál.
    Varios(Vec<String>),
}

/// Los ficheros de un modelo, para borrarlos en este orden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ARetirar {
    /// El fichero con que se carga, esté o no.
    pub se_carga_con: String,
    /// La primera parte va delante: sin ella el motor ya no carga el modelo, y si el borrado se
    /// corta, lo que queda es un partido incompleto y no uno que parece bueno.
    pub ficheros: Vec<String>,
    /// Están todos sus ficheros y no sobra ninguno.
    pub completo: bool,
    /// Son dos partes o más, estén o no.
    pub partido: bool,
    /// Queda en la carpeta otro modelo que se llama igual.
    pub queda_otro: bool,
}

/// Busca el modelo de `pedido`: un fichero, el nombre de un modelo con la extensión o cualquiera de
/// sus partes. Una parte es siempre la de su juego, nunca el fichero entero del mismo nombre. Lo que
/// no coincide letra por letra vale con otras mayúsculas ([`se_llama`]) solo si no hay más de uno: lo
/// que se borra no vuelve.
pub fn elegir(pedido: &str, en_la_carpeta: &[String], lo_abre: LoAbre) -> Eleccion {
    let agrupados = agrupar_con(en_la_carpeta.iter().map(String::as_str), lo_abre);
    let encontrados = match leer_parte(pedido) {
        Some(parte) => los_de_la_parte(&parte, &agrupados, lo_abre),
        None => los_del_nombre(pedido, &agrupados, lo_abre),
    };
    match &encontrados[..] {
        [] => Eleccion::NoEsta {
            queda_otro: queda_otro(pedido, &[], en_la_carpeta, lo_abre),
        },
        [uno] => {
            let mut elegido = a_retirar(uno);
            elegido.queda_otro = queda_otro(pedido, &elegido.ficheros, en_la_carpeta, lo_abre);
            Eleccion::Hay(elegido)
        }
        varios => Eleccion::Varios(varios.iter().map(|v| a_retirar(v).se_carga_con).collect()),
    }
}

/// El primero de los `ficheros` que, por su nombre, no es del modelo de `pedido`, sin contar las
/// mayúsculas. Es la última comprobación antes de borrar: no se fía de cómo se han elegido.
pub fn el_que_no_se_pidio<'f>(pedido: &str, ficheros: &'f [String]) -> Option<&'f str> {
    let nombre = nombre_del_modelo(pedido)?;
    let total = |fichero: &str| leer_parte(fichero).map(|parte| parte.total);
    let el_de_todos = total(pedido).or_else(|| ficheros.first().and_then(|f| total(f)));
    ficheros.iter().map(String::as_str).find(|fichero| {
        let se_llama_asi =
            nombre_del_modelo(fichero).is_some_and(|suyo| solo_cambian_en_mayusculas(suyo, nombre));
        !se_llama_asi || total(fichero) != el_de_todos
    })
}

enum Encontrado<'a> {
    Entero(&'a str),
    Partido(&'a Juego<'a>),
}

/// Los juegos a los que puede pertenecer una parte.
fn los_de_la_parte<'a>(
    parte: &ParteDeModelo,
    agrupados: &'a ModelosAgrupados<'a>,
    lo_abre: LoAbre,
) -> Vec<Encontrado<'a>> {
    let del_total = agrupados.juegos.iter().filter(|j| j.total() == parte.total);
    con_ese_nombre(del_total, parte.prefijo, lo_abre)
        .into_iter()
        .map(Encontrado::Partido)
        .collect()
}

/// Los modelos que se pueden llamar como `pedido`, que no es una parte. El fichero que se llama
/// justo así manda, y un entero manda sobre el partido de su mismo nombre.
fn los_del_nombre<'a>(
    pedido: &str,
    agrupados: &'a ModelosAgrupados<'a>,
    lo_abre: LoAbre,
) -> Vec<Encontrado<'a>> {
    if let Some(entero) = agrupados.enteros.iter().find(|e| **e == pedido) {
        return vec![Encontrado::Entero(entero)];
    }
    let nombre = nombre_del_modelo(pedido).unwrap_or(pedido);
    let enteros: Vec<&str> = agrupados
        .enteros
        .iter()
        .copied()
        .filter(|entero| se_llama(entero, nombre, lo_abre))
        .collect();
    if enteros.is_empty() {
        return con_ese_nombre(agrupados.juegos.iter(), nombre, lo_abre)
            .into_iter()
            .map(Encontrado::Partido)
            .collect();
    }
    let es_de_un_entero = |juego: &&Juego| {
        enteros
            .iter()
            .any(|e| nombre_del_modelo(e) == Some(juego.nombre()))
    };
    let partidos = agrupados
        .juegos
        .iter()
        .filter(|juego| juego.se_llama(nombre, lo_abre) && !es_de_un_entero(juego))
        .map(Encontrado::Partido);
    enteros
        .iter()
        .map(|entero| Encontrado::Entero(entero))
        .chain(partidos)
        .collect()
}

/// Los juegos que se llaman así letra por letra y, si no hay, con otras mayúsculas.
fn con_ese_nombre<'a>(
    juegos: impl Iterator<Item = &'a Juego<'a>>,
    nombre: &str,
    lo_abre: LoAbre,
) -> Vec<&'a Juego<'a>> {
    let parecidos: Vec<&Juego> = juegos
        .filter(|juego| juego.se_llama(nombre, lo_abre))
        .collect();
    let iguales: Vec<&Juego> = parecidos
        .iter()
        .copied()
        .filter(|juego| juego.nombre() == nombre)
        .collect();
    if iguales.is_empty() {
        parecidos
    } else {
        iguales
    }
}

fn a_retirar(encontrado: &Encontrado) -> ARetirar {
    match encontrado {
        Encontrado::Entero(fichero) => ARetirar {
            se_carga_con: fichero.to_string(),
            ficheros: vec![fichero.to_string()],
            completo: true,
            partido: false,
            queda_otro: false,
        },
        Encontrado::Partido(juego) => ARetirar {
            se_carga_con: juego.primera_parte(),
            ficheros: con_la_primera_delante(juego),
            completo: juego.esta_completo(),
            partido: juego.esta_partido(),
            queda_otro: false,
        },
    }
}

/// Los ficheros de un juego, incluidos los que sobran, con la primera parte delante.
fn con_la_primera_delante(juego: &Juego) -> Vec<String> {
    let mut ficheros: Vec<String> = juego.ficheros().map(str::to_string).collect();
    // Estable: los demás siguen por orden de número.
    ficheros.sort_by_key(|fichero| !juego.es_la_primera_parte(fichero));
    ficheros
}

fn queda_otro(pedido: &str, se_van: &[String], en_la_carpeta: &[String], lo_abre: LoAbre) -> bool {
    let nombre = nombre_del_modelo(pedido).unwrap_or(pedido);
    en_la_carpeta
        .iter()
        .filter(|fichero| !se_van.contains(fichero))
        .any(|fichero| se_llama(fichero, nombre, lo_abre))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::ficheros::de_prueba::{
        carpetas, carpetas_sin_choques, como_windows, con_cada_nombre, con_enye, todos_con_enye,
    };
    use crate::motor::partes::letra_por_letra;

    fn elegir(pedido: &str, en_la_carpeta: &[String]) -> Eleccion {
        super::elegir(pedido, en_la_carpeta, &letra_por_letra)
    }

    fn carpeta(ficheros: &[&str]) -> Vec<String> {
        ficheros.iter().map(|f| f.to_string()).collect()
    }

    fn hay(pedido: &str, ficheros: &[&str]) -> ARetirar {
        match elegir(pedido, &carpeta(ficheros)) {
            Eleccion::Hay(elegido) => elegido,
            otra => panic!("{pedido}: {otra:?}"),
        }
    }

    #[test]
    fn lo_que_no_se_llama_como_lo_pedido_se_ve_antes_de_borrar() {
        let ajeno = |pedido: &str, ficheros: &[&str]| {
            el_que_no_se_pidio(pedido, &carpeta(ficheros)).map(str::to_string)
        };
        for pedido in ["m.gguf", M1, M2, "M.GGUF"] {
            assert_eq!(ajeno(pedido, &[M1, "M-00002-OF-00002.GGUF"]), None);
            assert_eq!(
                ajeno(pedido, &[M1, "b-00002-of-00002.gguf"]).unwrap(),
                "b-00002-of-00002.gguf"
            );
            assert_eq!(ajeno(pedido, &[M1, M2, T1]).unwrap(), T1);
            assert_eq!(ajeno(pedido, &[]), None);
        }
        assert_eq!(ajeno("ñu.gguf", &["ÑU.gguf"]), None);
        assert_eq!(ajeno("m.gguf", &["b.gguf"]).unwrap(), "b.gguf");
        // Se pidió una parte: el fichero entero del mismo nombre no lo es.
        assert_eq!(ajeno(M1, &["m.gguf"]).unwrap(), "m.gguf");
    }

    const M1: &str = "m-00001-of-00002.gguf";
    const M2: &str = "m-00002-of-00002.gguf";
    const T1: &str = "m-00001-of-00003.gguf";

    #[test]
    fn el_nombre_y_cualquiera_de_sus_partes_dan_el_juego_entero_por_orden() {
        for pedido in ["m.gguf", M1, M2, "M.GGUF"] {
            let elegido = hay(pedido, &[M2, "otro.gguf", M1]);
            assert_eq!(elegido.ficheros, [M1, M2], "{pedido}");
            assert_eq!(elegido.se_carga_con, M1);
            assert!(elegido.completo && elegido.partido && !elegido.queda_otro);
        }
    }

    #[test]
    fn de_un_incompleto_salen_los_que_estan() {
        for pedido in ["m.gguf", M1, M2] {
            let elegido = hay(pedido, &[M2]);
            assert_eq!(elegido.ficheros, [M2], "{pedido}");
            assert_eq!(elegido.se_carga_con, M1);
            assert!(!elegido.completo);
        }
    }

    /// El que sobra lleva el número 0 y por orden de número iría delante.
    #[test]
    fn la_primera_parte_va_delante_tambien_de_los_que_sobran() {
        let cero = "m-00000-of-00002.gguf";
        let elegido = hay("m.gguf", &[cero, M1, M2]);
        assert_eq!(elegido.ficheros, [M1, cero, M2]);
        assert!(!elegido.completo);
    }

    #[test]
    fn el_entero_y_el_partido_del_mismo_nombre_no_se_confunden() {
        let todos = ["m.gguf", M1, M2];
        let entero = hay("m.gguf", &todos);
        assert_eq!(entero.ficheros, ["m.gguf"]);
        assert!(entero.queda_otro && !entero.partido);
        let partido = hay(M2, &todos);
        assert_eq!(partido.ficheros, [M1, M2]);
        assert!(partido.queda_otro);
        // Se pide una parte y solo está el entero: no es lo que se pide.
        assert_eq!(
            elegir(M1, &carpeta(&["m.gguf"])),
            Eleccion::NoEsta { queda_otro: true }
        );
    }

    /// Si uno se quedó a medias, elegir por el nombre podría borrar el otro.
    #[test]
    fn con_dos_partidos_del_mismo_nombre_hay_que_decir_cual() {
        let todos = [M2, T1];
        assert_eq!(
            elegir("m.gguf", &carpeta(&todos)),
            Eleccion::Varios(carpeta(&[M1, T1]))
        );
        assert_eq!(hay(M2, &todos).ficheros, [M2]);
        assert_eq!(hay(T1, &todos).ficheros, [T1]);
    }

    #[test]
    fn de_una_sola_parte_es_un_modelo_entero() {
        for pedido in ["m.gguf", "m-00001-of-00001.gguf"] {
            let elegido = hay(pedido, &["m-00001-of-00001.gguf"]);
            assert_eq!(elegido.ficheros, ["m-00001-of-00001.gguf"]);
            assert!(elegido.completo && !elegido.partido);
        }
    }

    #[test]
    fn letra_por_letra_antes_que_sin_distinguir_mayusculas() {
        assert_eq!(hay("m.gguf", &["M.gguf", "m.gguf"]).ficheros, ["m.gguf"]);
        assert_eq!(hay("m.gguf", &["M.gguf"]).ficheros, ["M.gguf"]);
        let partido = ["M-00001-of-00002.gguf", "M-00002-of-00002.gguf"];
        assert_eq!(hay(M2, &partido).ficheros, partido);
        // El partido que se llama como el entero, letra por letra, no estorba.
        assert_eq!(hay("m.gguf", &["M.gguf", partido[0]]).ficheros, ["M.gguf"]);
    }

    /// Lo que se borra no vuelve: si solo cambian las mayúsculas y hay más de uno, no se elige.
    #[test]
    fn si_solo_cambian_las_mayusculas_y_hay_varios_se_nombran_y_no_se_elige() {
        let casos: [(&str, &[&str], &[&str]); 5] = [
            ("x.gguf", &["X.gguf", "x.GGUF"], &["X.gguf", "x.GGUF"]),
            ("mo.gguf", &["MO.gguf", "Mo.gguf"], &["MO.gguf", "Mo.gguf"]),
            // En Windows, «m.gguf» es también el fichero «M.gguf».
            ("m.gguf", &["M.gguf", M1, M2], &["M.gguf", M1]),
            (
                "mo-00001-of-00002.gguf",
                &["MO-00001-of-00002.gguf", "Mo-00002-of-00002.gguf"],
                &["MO-00001-of-00002.gguf", "Mo-00001-of-00002.gguf"],
            ),
            (
                "mo.gguf",
                &["MO.gguf", "Mo-00001-of-00002.gguf"],
                &["MO.gguf", "Mo-00001-of-00002.gguf"],
            ),
        ];
        for (pedido, ficheros, nombrados) in casos {
            assert_eq!(
                elegir(pedido, &carpeta(ficheros)),
                Eleccion::Varios(carpeta(nombrados)),
                "{pedido} en {ficheros:?}"
            );
        }
    }

    const FINALES: [&str; 5] = [
        ".gguf",
        "-00001-of-00002.gguf",
        "-00002-of-00002.GGUF",
        "-00000-of-00002.gguf",
        "-00001-of-00003.gguf",
    ];

    /// Donde dan igual las mayúsculas, se elige, se pregunta o no se encuentra lo mismo con una letra que
    /// no es ASCII que con una que sí.
    #[test]
    fn con_enye_se_elige_lo_mismo_que_con_una_letra_ascii() {
        let nombres = con_cada_nombre(&FINALES);
        let mut preguntan = 0;
        for ascii in carpetas_sin_choques(&nombres) {
            let enye = todos_con_enye(&ascii);
            let (abre_ascii, abre_enye) = (como_windows(&ascii), como_windows(&enye));
            for pedido in &nombres {
                let esperado = super::elegir(pedido, &ascii, &abre_ascii);
                let hallado = super::elegir(&con_enye(pedido), &enye, &abre_enye);
                preguntan += usize::from(matches!(esperado, Eleccion::Varios(_)));
                assert_eq!(
                    format!("{hallado:?}"),
                    con_enye(&format!("{esperado:?}")),
                    "{pedido} en {ascii:?}"
                );
            }
        }
        assert!(preguntan > 0);
    }

    /// Donde el sistema las distingue, los nombres con otra mayúscula que no es ASCII son de otros
    /// modelos: la respuesta es la misma que si no estuvieran.
    #[test]
    fn donde_cuentan_las_mayusculas_la_enye_grande_no_cambia_lo_que_se_elige() {
        let nombres = con_cada_nombre(&FINALES);
        for hay in carpetas(&nombres) {
            let hay = todos_con_enye(&hay);
            for pedido in todos_con_enye(&nombres) {
                let nombre = nombre_del_modelo(&pedido).unwrap();
                let suyos: Vec<String> = hay
                    .iter()
                    .filter(|f| nombre_del_modelo(f).unwrap().eq_ignore_ascii_case(nombre))
                    .cloned()
                    .collect();
                assert_eq!(
                    elegir(&pedido, &hay),
                    elegir(&pedido, &suyos),
                    "{pedido} en {hay:?}"
                );
            }
        }
    }

    #[test]
    fn lo_que_no_esta_no_esta() {
        assert_eq!(
            elegir("m.gguf", &carpeta(&["otro.gguf", "m.txt"])),
            Eleccion::NoEsta { queda_otro: false }
        );
    }
}
