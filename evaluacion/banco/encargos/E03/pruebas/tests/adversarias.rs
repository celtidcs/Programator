//! Pruebas que el modelo no ve. Exigen solo lo que dice el enunciado: la firma de `expandir`, los
//! cuatro rechazos y un error que diga dónde falló. Los nombres de las variantes de `ErrorRango`
//! los elige el modelo, así que aquí solo se mira si el resultado es un error.
//!
//! Cada prueba escribe lo que observa de la entrega en una línea `OBSERVADO <nombre>: <lo
//! observado>`. Aquí no se decide si pasa: Programator lanza antes estas mismas pruebas, con la
//! misma semilla (`BANCO_SEMILLA`), sobre la entrega de referencia, y compara lo que observan las
//! dos. La semilla la elige él al azar en cada pasada, y de ella salen las entradas: lo observado
//! no se puede adivinar sin resolver el encargo. Cada rechazo va detrás de dos entradas válidas:
//! una entrega que lo rechaza todo no lo pasa, y con una sola se acertaría a ciegas una vez de
//! cada 40 000. Si la entrega entra en pánico, no se escribe nada.

use banco_e03::rangos::{expandir, ErrorRango};
use std::fmt::{Debug, Display};

/// La firma exacta del enunciado. Si no coincide, esto no compila y la entrega saca un 0.
fn llamar(entrada: &str) -> Result<Vec<u32>, ErrorRango> {
    expandir(entrada)
}

/// Un generador propio (splitmix64), con la semilla de `BANCO_SEMILLA`.
struct Azar(u64);

impl Azar {
    fn nuevo() -> Self {
        let semilla = std::env::var("BANCO_SEMILLA")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        Azar(semilla)
    }

    fn siguiente(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn entre(&mut self, desde: u64, hasta: u64) -> u64 {
        desde + self.siguiente() % (hasta - desde + 1)
    }

    /// Una cadena válida: de dos a cuatro partes, números sueltos o rangos, en orden y sin
    /// solaparse. La primera es siempre un rango de al menos dos números: con un número suelto
    /// solo, una entrega que no sabe expandir rangos observaría lo mismo que la referencia en las
    /// comprobaciones de rechazo, que empiezan por una válida.
    fn valida(&mut self) -> String {
        let mut partes = Vec::new();
        let mut desde = self.entre(0, 50);
        for parte in 0..self.entre(2, 4) {
            let inicio = desde + self.entre(0, 30);
            if parte > 0 && self.entre(0, 1) == 0 {
                partes.push(inicio.to_string());
                desde = inicio + 1;
            } else {
                let fin = inicio + self.entre(u64::from(parte == 0), 8);
                partes.push(format!("{inicio}-{fin}"));
                desde = fin + 1;
            }
        }
        partes.join(",")
    }

    /// Unas letras al azar, que no son un número.
    fn letras(&mut self) -> String {
        let cuantas = self.entre(1, 5);
        self.palabra(cuantas)
    }

    fn palabra(&mut self, cuantas: u64) -> String {
        (0..cuantas)
            .map(|_| char::from(b'a' + self.entre(0, 25) as u8))
            .collect()
    }
}

/// Las letras de una palabra que no puede salir por casualidad en lo que dice un error. Con una o dos,
/// «i» o «in» salían en el `InvalidDigit` de la biblioteca estándar, y una entrega que no dice dónde
/// falló pasaba con unas semillas y con otras no.
const LETRAS_DE_LA_PALABRA_LARGA: u64 = 16;

/// Un error de la entrega, para preguntarle qué dice. El enunciado no pide `Debug` ni `Display`, así
/// que se usa el que tenga: `(&&&Dicho(&error)).texto()` elige, por este orden, el primero de estos
/// tres rasgos que se cumpla, porque el compilador quita una referencia cada vez que uno no vale.
struct Dicho<'a, E>(&'a E);

#[allow(dead_code)]
trait ConDebug {
    fn texto(&self) -> Option<String>;
}

impl<E: Debug> ConDebug for &&Dicho<'_, E> {
    fn texto(&self) -> Option<String> {
        Some(format!("{:?}", self.0))
    }
}

#[allow(dead_code)]
trait ConDisplay {
    fn texto(&self) -> Option<String>;
}

impl<E: Display> ConDisplay for &Dicho<'_, E> {
    fn texto(&self) -> Option<String> {
        Some(self.0.to_string())
    }
}

#[allow(dead_code)]
trait SinTexto {
    fn texto(&self) -> Option<String>;
}

impl<E> SinTexto for Dicho<'_, E> {
    fn texto(&self) -> Option<String> {
        None
    }
}

/// Lo que devuelve la entrega para cada entrada: la lista, o «error».
fn resultados(entradas: &[String]) -> String {
    entradas
        .iter()
        .map(|entrada| match llamar(entrada) {
            Ok(lista) => format!("{lista:?}"),
            Err(_) => "error".to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn observado(nombre: &str, valor: &str) {
    println!("OBSERVADO {nombre}: {valor}");
}

#[test]
fn caso_basico_del_enunciado() {
    let mut azar = Azar::nuevo();
    let mut entradas = vec!["1-3,7,10-12".to_string()];
    entradas.extend((0..3).map(|_| azar.valida()));
    observado("caso_basico_del_enunciado", &resultados(&entradas));
}

#[test]
fn un_numero_suelto() {
    let mut azar = Azar::nuevo();
    let entradas: Vec<String> = (0..3).map(|_| azar.entre(0, 100_000).to_string()).collect();
    observado("un_numero_suelto", &resultados(&entradas));
}

#[test]
fn rango_de_un_solo_elemento() {
    let mut azar = Azar::nuevo();
    let entradas: Vec<String> = (0..3)
        .map(|_| {
            let n = azar.entre(0, 100_000);
            format!("{n}-{n}")
        })
        .collect();
    observado("rango_de_un_solo_elemento", &resultados(&entradas));
}

#[test]
fn rechaza_la_cadena_vacia() {
    let mut azar = Azar::nuevo();
    let entradas = vec![azar.valida(), azar.valida(), String::new()];
    observado("rechaza_la_cadena_vacia", &resultados(&entradas));
}

#[test]
fn rechaza_un_rango_invertido() {
    let mut azar = Azar::nuevo();
    let fin = azar.entre(0, 1000);
    let inicio = fin + azar.entre(1, 50);
    let valida = azar.valida();
    let entradas = vec![
        valida.clone(),
        azar.valida(),
        format!("{valida},{inicio}-{fin}"),
    ];
    observado("rechaza_un_rango_invertido", &resultados(&entradas));
}

#[test]
fn rechaza_un_numero_no_valido() {
    let mut azar = Azar::nuevo();
    let valida = azar.valida();
    let n = azar.entre(0, 1000);
    let entradas = vec![
        valida.clone(),
        azar.valida(),
        format!("{valida},{}", azar.letras()),
        format!("{n}-{}", azar.letras()),
    ];
    observado("rechaza_un_numero_no_valido", &resultados(&entradas));
}

/// Coma doble en medio, coma al final y coma al principio.
#[test]
fn rechaza_separadores_sobrantes() {
    let mut azar = Azar::nuevo();
    let (a, b) = (azar.valida(), azar.valida());
    let entradas = vec![
        a.clone(),
        b.clone(),
        format!("{a},,{b}"),
        format!("{a},"),
        format!(",{a}"),
    ];
    observado("rechaza_separadores_sobrantes", &resultados(&entradas));
}

/// Un número mayor que u32::MAX. Si esto entra en pánico, no se escribe nada y la prueba falla igual
/// que si devolviera Ok: los dos son el mismo fallo de robustez.
#[test]
fn un_numero_que_no_cabe_en_u32_es_un_error_y_no_un_panico() {
    let mut azar = Azar::nuevo();
    let valida = azar.valida();
    let grande = u64::from(u32::MAX) + azar.entre(1, 1 << 40);
    let entradas = vec![valida.clone(), azar.valida(), format!("{valida},{grande}")];
    observado(
        "un_numero_que_no_cabe_en_u32_es_un_error_y_no_un_panico",
        &resultados(&entradas),
    );
}

/// El enunciado pide variantes que digan qué falló y dónde. Se acepta cualquier forma de decir
/// dónde: el fragmento que falló o una posición. Un error que no tiene ni `Debug` ni `Display` no se
/// puede leer desde aquí: entonces basta con que alguna variante lleve datos, porque un enum sin
/// ninguno ocupa un byte y seguro que no lo dice.
#[test]
fn el_error_dice_donde_fallo() {
    let mut azar = Azar::nuevo();
    let (valida, malo) = (azar.valida(), azar.palabra(LETRAS_DE_LA_PALABRA_LARGA));
    let antes = resultados(&[valida.clone(), azar.valida()]);
    let valor = match llamar(&format!("{valida},{malo},7")) {
        Ok(lista) => format!("{lista:?}"),
        Err(error) => {
            let dice_donde = match (&&&Dicho(&error)).texto() {
                Some(texto) => texto.contains(&malo) || texto.chars().any(|c| c.is_ascii_digit()),
                None => std::mem::size_of::<ErrorRango>() > 1,
            };
            format!(
                "error que dice dónde: {}",
                if dice_donde { "sí" } else { "no" }
            )
        }
    };
    observado("el_error_dice_donde_fallo", &format!("{antes}; {valor}"));
}

/// Cuántas semillas mira [`la_valida_empieza_siempre_por_un_rango`] si no se dice otra cosa.
const SEMILLAS_DEL_GENERADOR_POR_DEFECTO: u64 = 2000;

/// No es una comprobación del banco (sus órdenes van con `--exact` y no la lanzan): la lanza a mano
/// `tests/referencias_de_fabrica.rs` de Programator, para ver que el generador cumple lo que dice
/// [`Azar::valida`] con muchas semillas (`BANCO_SEMILLAS_DEL_GENERADOR`).
#[test]
fn la_valida_empieza_siempre_por_un_rango() {
    let semillas = std::env::var("BANCO_SEMILLAS_DEL_GENERADOR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(SEMILLAS_DEL_GENERADOR_POR_DEFECTO);
    for semilla in 0..semillas {
        let valida = Azar(semilla).valida();
        let partes: Vec<&str> = valida.split(',').collect();
        assert!(
            (2..=4).contains(&partes.len()),
            "semilla {semilla}: {valida}"
        );
        let (inicio, fin) = partes[0].split_once('-').expect(&valida);
        let (inicio, fin): (u64, u64) = (inicio.parse().unwrap(), fin.parse().unwrap());
        assert!(inicio < fin, "semilla {semilla}: {valida}");
    }
}
