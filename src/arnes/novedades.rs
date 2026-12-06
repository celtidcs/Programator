//! El tope de las novedades del canal que se le enseñan al modelo (`[motor]
//! tope_novedades_porcentaje`).
//!
//! Sin tope, un buzón ajeno grande entraría entero en cada encargo y la petición pasaría de la
//! ventana, así que el motor rechazaría todos los encargos mientras ese buzón siguiera ahí. Desde
//! la 1.5.0, si las novedades pasan del tope, de cada buzón se queda lo más reciente, cortado en
//! el principio de una intervención o, si no hay ninguna, de una línea, y se dice cuánto se omitió
//! y cómo leerlo. El encargo no pasa por aquí: no se recorta nunca.

use crate::protocolo::carpetas::ruta_legible_en_el_canal;
use crate::protocolo::saneado::MARCA_DE_LATIDO;
use crate::protocolo::Delta;

/// Las novedades de un buzón tal como se le enseñan al modelo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Novedad {
    /// El nombre del fichero del buzón.
    pub nombre: String,
    /// Lo que se enseña: el incremento o el buzón releído, ya recortado.
    pub delta: Delta,
    /// Cuántos bytes del principio se quitaron; 0 si va entero.
    pub omitidos: usize,
}

/// Cuántos bytes pueden ocupar las novedades: el porcentaje de la ventana, pasado a bytes con la
/// razón de la estimación. Es un tope previo a la cuenta, que se hace con la conversación entera.
pub fn tope_en_bytes(ventana: u32, porcentaje: u32, bytes_por_token: u32) -> usize {
    let tokens =
        u64::from(ventana) * u64::from(porcentaje) / u64::from(crate::unidades::CIEN_POR_CIEN);
    let bytes = tokens * u64::from(bytes_por_token.max(1));
    usize::try_from(bytes).unwrap_or(usize::MAX)
}

/// Las novedades con el tope aplicado. Si todo cabe, van enteras. Si no, el tope se reparte entre
/// los buzones de forma que ninguno se quede con menos de lo que tiene si otro deja sitio: los
/// pequeños van enteros y los grandes se reparten lo que queda.
pub fn recortar(deltas: &[(String, Delta)], tope_bytes: usize) -> Vec<Novedad> {
    let cupos = repartir(
        &deltas.iter().map(|(_, d)| largo(d)).collect::<Vec<_>>(),
        tope_bytes,
    );
    deltas
        .iter()
        .zip(cupos)
        .map(|((nombre, delta), cupo)| recortar_uno(nombre, delta, cupo))
        .collect()
}

/// La línea que ocupa el sitio de lo quitado del buzón `nombre`. Da la ruta del buzón desde la
/// carpeta de trabajo, porque `leer_fichero` resuelve desde ahí y el buzón vive en el canal: con
/// el nombre suelo, el modelo pediría un fichero que no existe.
pub fn linea_de_lo_omitido(omitidos: usize, nombre: &str) -> String {
    let ruta = ruta_legible_en_el_canal(nombre);
    format!(
        "(se omiten {omitidos} bytes anteriores de `{ruta}`; si los necesitas, léelos con \
         leer_fichero)"
    )
}

/// Los bytes que trae un delta.
fn largo(delta: &Delta) -> usize {
    match delta {
        Delta::Nada => 0,
        Delta::Incremento(texto) | Delta::Completo(texto) => texto.len(),
    }
}

/// Cuánto le toca a cada buzón: de menor a mayor, cada uno se lleva lo suyo o su parte igual de lo
/// que queda, lo que sea menos.
fn repartir(largos: &[usize], tope: usize) -> Vec<usize> {
    let mut orden: Vec<usize> = (0..largos.len()).collect();
    orden.sort_by_key(|&i| largos[i]);
    let mut cupos = vec![0; largos.len()];
    let mut queda = tope;
    for (vistos, &i) in orden.iter().enumerate() {
        let parte = queda / (largos.len() - vistos);
        cupos[i] = largos[i].min(parte);
        queda -= cupos[i];
    }
    cupos
}

/// Un buzón con su cupo: entero si cabe y, si no, desde el primer corte limpio que deja dentro del
/// cupo lo más reciente.
fn recortar_uno(nombre: &str, delta: &Delta, cupo: usize) -> Novedad {
    let (texto, completo) = match delta {
        Delta::Nada => {
            return Novedad {
                nombre: nombre.to_string(),
                delta: Delta::Nada,
                omitidos: 0,
            }
        }
        Delta::Incremento(texto) => (texto, false),
        Delta::Completo(texto) => (texto, true),
    };
    let desde = if texto.len() <= cupo {
        0
    } else {
        corte_limpio(texto, texto.len() - cupo)
    };
    let queda = texto[desde..].to_string();
    Novedad {
        nombre: nombre.to_string(),
        delta: if completo {
            Delta::Completo(queda)
        } else {
            Delta::Incremento(queda)
        },
        omitidos: desde,
    }
}

/// Dónde cortar para quedarse con lo que empieza en `minimo` o después: el primer `LATIDO:` a
/// principio de línea y, si no hay, el primer principio de línea. Sin ninguno, todo se omite.
fn corte_limpio(texto: &str, minimo: usize) -> usize {
    let principios: Vec<usize> = texto
        .match_indices('\n')
        .map(|(i, _)| i + 1)
        .filter(|&i| i >= minimo && i < texto.len())
        .collect();
    principios
        .iter()
        .copied()
        .find(|&i| texto[i..].trim_start().starts_with(MARCA_DE_LATIDO))
        .or_else(|| principios.first().copied())
        .unwrap_or(texto.len())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn incremento(nombre: &str, texto: &str) -> (String, Delta) {
        (nombre.to_string(), Delta::Incremento(texto.to_string()))
    }

    #[test]
    fn lo_que_cabe_va_entero() {
        let deltas = [
            incremento("a.md", "uno\ndos\n"),
            ("b.md".into(), Delta::Nada),
        ];
        let novedades = recortar(&deltas, 1_000);
        assert_eq!(novedades[0].delta, Delta::Incremento("uno\ndos\n".into()));
        assert_eq!(novedades[0].omitidos, 0);
        assert_eq!(novedades[1].delta, Delta::Nada);
    }

    /// Un buzón de 221 KB se queda en el tope, con lo último, empezando en un `LATIDO:`.
    #[test]
    fn un_buzon_enorme_se_queda_en_el_tope_con_lo_ultimo() {
        let mut texto = String::new();
        for n in 0..2_000 {
            texto.push_str(&format!(
                "LATIDO: 2026-12-04 10:{:02}:00\nIntervención {n} con algo de texto de relleno para \
                 que ocupe.\nSegunda línea de la intervención {n}, también con relleno.\n",
                n % 60
            ));
        }
        assert!(texto.len() > 200_000, "{}", texto.len());
        let tope = 16_384;

        let novedades = recortar(&[incremento("probador.md", &texto)], tope);

        let Delta::Incremento(queda) = &novedades[0].delta else {
            panic!("{:?}", novedades[0].delta)
        };
        assert!(queda.len() <= tope, "{}", queda.len());
        assert!(queda.starts_with("LATIDO:"), "{}", &queda[..40]);
        assert!(queda.ends_with("intervención 1999, también con relleno.\n"));
        assert_eq!(novedades[0].omitidos + queda.len(), texto.len());
    }

    #[test]
    fn sin_latidos_se_corta_en_un_principio_de_linea() {
        let texto = "aaaa\nbbbb\ncccc\n";
        let novedades = recortar(&[incremento("a.md", texto)], 7);
        assert_eq!(novedades[0].delta, Delta::Incremento("cccc\n".into()));
        assert_eq!(novedades[0].omitidos, 10);
    }

    #[test]
    fn una_sola_linea_que_no_cabe_se_omite_entera() {
        let novedades = recortar(&[incremento("a.md", "una línea muy larga")], 5);
        assert_eq!(novedades[0].delta, Delta::Incremento(String::new()));
        assert_eq!(novedades[0].omitidos, "una línea muy larga".len());
    }

    #[test]
    fn un_buzon_releido_sigue_siendo_releido_al_recortarlo() {
        let deltas = [("a.md".to_string(), Delta::Completo("x\ny\nz\n".into()))];
        let novedades = recortar(&deltas, 2);
        assert_eq!(novedades[0].delta, Delta::Completo("z\n".into()));
    }

    #[test]
    fn el_reparto_deja_enteros_los_pequenos_y_reparte_el_resto() {
        assert_eq!(repartir(&[10, 1_000, 1_000], 310), vec![10, 150, 150]);
        assert_eq!(repartir(&[10, 20], 100), vec![10, 20]);
        assert_eq!(repartir(&[], 100), Vec::<usize>::new());
    }

    /// La línea dice cuántos bytes, de qué buzón y cómo leerlos.
    #[test]
    fn la_linea_de_lo_omitido_dice_cuanto_de_donde_y_como() {
        let linea = linea_de_lo_omitido(204_800, "probador.md");
        assert!(linea.contains("204800 bytes"), "{linea}");
        assert!(linea.contains("`.gestor/canal/probador.md`"), "{linea}");
        assert!(linea.contains("leer_fichero"), "{linea}");
    }

    /// La ruta que da la línea, resuelta como la resuelve `leer_fichero` (desde la carpeta de
    /// trabajo, por el confinamiento), es la del fichero del buzón en el canal.
    #[test]
    fn la_ruta_de_lo_omitido_lleva_al_buzon_del_canal() {
        let carpeta = tempfile::tempdir().unwrap();
        let canal = crate::protocolo::Canal::nuevo(carpeta.path(), "programator").unwrap();
        let buzon = canal.ruta_del_fichero("Revisor.md");
        std::fs::write(&buzon, "LATIDO: 2026-12-04 10:00:00\nlo de antes\n").unwrap();
        let linea = linea_de_lo_omitido(204_800, "Revisor.md");
        let ruta = linea
            .split('`')
            .nth(1)
            .expect("la ruta va entre comillas invertidas");
        let ambito = crate::arnes::Ambito::nuevo(carpeta.path()).unwrap();
        let resuelta = ambito.resolver(ruta).unwrap();
        assert_eq!(resuelta, buzon.canonicalize().unwrap(), "{linea}");
        assert!(std::fs::read_to_string(&resuelta)
            .unwrap()
            .contains("lo de antes"));
    }

    #[test]
    fn el_tope_es_el_porcentaje_de_la_ventana_en_bytes() {
        assert_eq!(tope_en_bytes(32_768, 25, 2), 16_384);
        assert_eq!(tope_en_bytes(32_768, 25, 0), 8_192);
    }
}
