//! Escritura en `estado.md`, el único fichero compartido del canal.
//!
//! Programator solo toca **sus** reservas: las anota al empezar algo y las quita al terminarlo. No
//! borra las ajenas ni reescribe hechos: `estado.md` lo actualiza quien cambia el hecho.
//!
//! El formato es el del gestor de agentes que coordina el canal, que revisa `estado.md` cada vez
//! que abre un proyecto y avisa de lo que no sigue su plantilla. Lo que lee es:
//! `- <Agente>, <AAAA-MM-DD HH:MM>: <ruta>[, <ruta>…] — <motivo>`, y `Ninguna.` si no hay ninguna.

use super::saneado::{neutralizar_marcas, sanear_saltos};
use crate::error::Resultado;
use crate::ficheros::actualizar_de_una_vez;
use std::path::Path;

/// El encabezado con que se crea la sección si `estado.md` no la tiene.
const SECCION: &str = "## Reservas activas";
/// Con lo que empieza un `estado.md` que no existía.
const ESTADO_NUEVO: &str = "# Estado — hechos comprobables\n";
/// El título de la sección, en cualquier nivel de encabezado o sin él (el gestor de agentes lo
/// escribía antes como una línea suelta).
const TITULO_DE_LA_SECCION: &str = "reservas activas";
/// Lo que dice la sección cuando queda vacía, como la plantilla de `estado.md` del canal.
pub const SIN_RESERVAS: &str = "Ninguna.";
/// Lo que Programator escribía antes en la sección vacía. Se sigue reconociendo para quitarlo:
/// el gestor de agentes lo lee como una reserva ilegible.
const SIN_RESERVAS_ANTIGUO: &str = "- *(ninguna)*";
/// Separa la ruta del motivo, como en la plantilla del canal.
const SEPARADOR_DEL_MOTIVO: &str = " — ";
/// Separa una ruta de otra en la plantilla del canal; dentro de una ruta partiría la reserva
/// en dos.
const SEPARADOR_DE_RUTAS: &str = ", ";

/// Una reserva que anota Programator.
#[derive(Debug, Clone, Copy)]
pub struct Reserva<'a> {
    /// Quién reserva, el nombre del agente tal como está configurado.
    pub agente: &'a str,
    /// La hora del sistema, `AAAA-MM-DD HH:MM`.
    pub cuando: &'a str,
    /// Lo reservado: una ruta relativa, o una máquina.
    pub ruta: &'a str,
    /// Por qué.
    pub motivo: &'a str,
}

/// La línea de la reserva, con el formato del canal.
///
/// Todo lo que entra puede venir del modelo, así que se sanea: ningún salto de línea (inyectaría
/// líneas falsas en un fichero compartido), ninguna marca del arnés, y ni la raya del motivo ni la
/// coma de separar rutas dentro de la ruta, que cambiarían lo que lee el gestor de agentes.
pub fn linea_de_reserva(reserva: &Reserva) -> String {
    let agente = neutralizar_marcas(&sanear_saltos(reserva.agente));
    let cuando = sanear_saltos(reserva.cuando);
    let ruta = sanear_saltos(reserva.ruta)
        .replace('`', "")
        .replace(SEPARADOR_DEL_MOTIVO, " - ")
        .replace(SEPARADOR_DE_RUTAS, ",");
    let motivo = neutralizar_marcas(&sanear_saltos(reserva.motivo));
    format!("- {agente}, {cuando}: {ruta}{SEPARADOR_DEL_MOTIVO}{motivo}")
}

/// Añade la reserva bajo `## Reservas activas`, creando la sección (y `estado.md`) si faltan, y
/// devuelve la línea escrita, que es lo que hay que pasar a [`retirar_reserva`] al terminar.
///
/// Una línea idéntica ya anotada no se repite.
///
/// Se escribe de una vez ([`actualizar_de_una_vez`]): `estado.md` lo escriben también los demás
/// agentes, y lo que anote otro mientras tanto no se pierde ni nadie lo ve a medias.
pub fn anotar_reserva(ruta_estado: &Path, reserva: &Reserva) -> Resultado<String> {
    let linea = linea_de_reserva(reserva);
    actualizar_de_una_vez(ruta_estado, |actual| {
        let texto = actual.unwrap_or(ESTADO_NUEVO);
        Ok((!texto.lines().any(|l| l.trim() == linea)).then(|| con_la_linea(texto, &linea)))
    })?;
    Ok(linea)
}

/// Quita de `estado.md` exactamente esa línea de reserva. Si ya no está, o no hay `estado.md`, no
/// hace nada.
/// Se escribe de una vez, como [`anotar_reserva`].
pub fn retirar_reserva(ruta_estado: &Path, linea: &str) -> Resultado<()> {
    actualizar_de_una_vez(ruta_estado, |actual| {
        Ok(actual
            .filter(|texto| texto.lines().any(|l| l.trim() == linea.trim()))
            .map(|texto| sin_la_linea(texto, linea)))
    })?;
    Ok(())
}

/// Si `linea` es el título de la sección «Reservas activas».
pub fn es_titulo_de_la_seccion(linea: &str) -> bool {
    linea
        .trim()
        .trim_start_matches('#')
        .trim()
        .trim_matches('*')
        .trim()
        .eq_ignore_ascii_case(TITULO_DE_LA_SECCION)
}

/// Si la línea solo dice que la sección está vacía, en la forma de ahora o en la antigua.
fn dice_que_no_hay_ninguna(linea: &str) -> bool {
    let recortada = linea.trim();
    recortada == SIN_RESERVAS || recortada == SIN_RESERVAS_ANTIGUO
}

/// Las líneas de la sección, hasta el siguiente encabezado: las de lista y sus continuaciones
/// sangradas. Una nota en prosa no es reserva ni corta la sección: el gestor de agentes pone la
/// nota de formato antes del «Ninguna.». El «ninguna» no cuenta como reserva.
pub fn lineas_de_la_seccion(estado: &str) -> Vec<&str> {
    let mut lineas = estado.lines().skip_while(|l| !es_titulo_de_la_seccion(l));
    if lineas.next().is_none() {
        return Vec::new();
    }
    let mut reservas = Vec::new();
    let mut tras_una_de_lista = false;
    for linea in lineas {
        let recortada = linea.trim_start();
        if recortada.starts_with('#') {
            break;
        }
        if recortada.is_empty() {
            continue;
        }
        let de_lista = !dice_que_no_hay_ninguna(linea)
            && (recortada.starts_with("- ") || recortada.starts_with("* "));
        let continuacion = tras_una_de_lista && linea.starts_with(char::is_whitespace);
        if de_lista || continuacion {
            reservas.push(linea);
        }
        tras_una_de_lista = de_lista || continuacion;
    }
    reservas
}

/// Añade `linea` a la sección: en el sitio del «ninguna» si lo había, quitando los demás de la
/// sección (solo de esa: el de «Mutaciones vivas» se queda), y si no, al principio. Así, al
/// quitarla, el «ninguna» vuelve a su sitio. Si no hay sección, la crea al final.
pub fn con_la_linea(estado: &str, linea: &str) -> String {
    let mut lineas: Vec<String> = estado.lines().map(str::to_string).collect();
    match lineas.iter().position(|l| es_titulo_de_la_seccion(l)) {
        Some(titulo) => {
            let fin = fin_de_la_seccion(&lineas, titulo);
            let ningunas: Vec<usize> = (titulo + 1..fin)
                .filter(|&indice| dice_que_no_hay_ninguna(&lineas[indice]))
                .collect();
            match ningunas.split_first() {
                Some((&primera, resto)) => {
                    for &indice in resto.iter().rev() {
                        lineas.remove(indice);
                    }
                    lineas[primera] = linea.to_string();
                }
                None => {
                    let hueco = if lineas.get(titulo + 1).is_some_and(|l| l.trim().is_empty()) {
                        titulo + 2
                    } else {
                        titulo + 1
                    };
                    lineas.insert(hueco.min(fin.max(titulo + 1)), linea.to_string());
                }
            }
        }
        None => {
            lineas.push(String::new());
            lineas.push(SECCION.to_string());
            lineas.push(String::new());
            lineas.push(linea.to_string());
        }
    }
    unidas(&lineas, estado)
}

/// Las líneas unidas con el mismo fin de línea que traía `original`: un `estado.md` escrito en
/// Windows con CRLF no se convierte a LF por anotar una reserva.
fn unidas(lineas: &[String], original: &str) -> String {
    let fin = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    format!("{}{fin}", lineas.join(fin))
}

/// Dónde acaba la sección que empieza en `titulo`: en el siguiente encabezado o al final.
fn fin_de_la_seccion(lineas: &[String], titulo: usize) -> usize {
    lineas
        .iter()
        .enumerate()
        .skip(titulo + 1)
        .find(|(_, l)| l.trim_start().starts_with('#'))
        .map_or(lineas.len(), |(indice, _)| indice)
}

/// Quita exactamente `linea`; si la sección se queda vacía, vuelve a poner el «ninguna» donde
/// estaba la línea quitada.
pub fn sin_la_linea(estado: &str, linea: &str) -> String {
    let sitio = estado.lines().position(|l| l.trim() == linea.trim());
    let mut lineas: Vec<String> = estado
        .lines()
        .filter(|l| l.trim() != linea.trim())
        .map(str::to_string)
        .collect();
    let texto = unidas(&lineas, estado);
    if lineas_de_la_seccion(&texto).is_empty() {
        if let Some(titulo) = lineas.iter().position(|l| es_titulo_de_la_seccion(l)) {
            let fin = fin_de_la_seccion(&lineas, titulo);
            let ya_lo_dice = lineas[titulo + 1..fin]
                .iter()
                .any(|l| dice_que_no_hay_ninguna(l));
            let en_la_seccion = sitio.filter(|&indice| indice > titulo && indice <= fin);
            if !ya_lo_dice {
                match en_la_seccion {
                    Some(indice) => lineas.insert(indice, SIN_RESERVAS.to_string()),
                    None if lineas.get(titulo + 1).is_some_and(|l| l.trim().is_empty()) => {
                        lineas.insert(titulo + 2, SIN_RESERVAS.to_string());
                    }
                    None => {
                        lineas.insert(titulo + 1, String::new());
                        lineas.insert(titulo + 2, SIN_RESERVAS.to_string());
                    }
                }
            }
        }
        return unidas(&lineas, estado);
    }
    texto
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn reserva<'a>(ruta: &'a str, motivo: &'a str) -> Reserva<'a> {
        Reserva {
            agente: "Programator",
            cuando: "2026-11-13 15:40",
            ruta,
            motivo,
        }
    }

    /// Lo que pide la plantilla del canal: agente
    /// seguido de coma, la hora, dos puntos, las rutas y el motivo tras la raya.
    #[test]
    fn la_linea_sigue_el_formato_del_canal() {
        assert_eq!(
            linea_de_reserva(&reserva("src/main.rs", "refactor del arranque")),
            "- Programator, 2026-11-13 15:40: src/main.rs — refactor del arranque"
        );
    }

    /// Anotar y quitar una reserva no pasa un `estado.md` con CRLF a LF.
    #[test]
    fn un_estado_con_crlf_conserva_sus_finales_de_linea() {
        let estado = format!("# Estado\r\n\r\n{SECCION}\r\n\r\n{SIN_RESERVAS}\r\n");
        let linea = "- Programator, 2026-11-13 15:40: a.rs — m";

        let con = con_la_linea(&estado, linea);
        assert!(con.contains(&format!("{linea}\r\n")), "{con:?}");
        assert!(!con.replace("\r\n", "").contains('\n'), "{con:?}");

        let sin = sin_la_linea(&con, linea);
        assert_eq!(sin, estado);
    }

    #[test]
    fn anade_la_reserva_bajo_la_seccion_correspondiente() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(
            &ruta,
            "# Estado\n\n## Reservas activas\n\n- Codex, 2026-11-13 10:00: src/main.rs — refactor\n\n## Código\n\n- Rama: main\n",
        )
        .unwrap();

        let linea = anotar_reserva(
            &ruta,
            &reserva(".gestor/candidatos/poda/claude.md", "propuesta de poda"),
        )
        .unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(
            linea,
            "- Programator, 2026-11-13 15:40: .gestor/candidatos/poda/claude.md — propuesta de poda"
        );
        assert!(texto.lines().any(|l| l == linea));
        assert!(
            texto.contains("- Codex, 2026-11-13 10:00: src/main.rs — refactor"),
            "no puede borrar reservas ajenas"
        );
        let pos_reserva = texto.find("Programator").unwrap();
        let pos_codigo = texto.find("## Código").unwrap();
        assert!(pos_reserva < pos_codigo, "debe quedar dentro de su sección");
    }

    #[test]
    fn crea_la_seccion_si_el_estado_no_la_tiene() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, "# Estado\n\n## Código\n\n- Rama: main\n").unwrap();

        anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert!(texto.contains("## Reservas activas"));
        assert!(texto.contains("- Programator, 2026-11-13 15:40: x.md — motivo"));
    }

    #[test]
    fn no_duplica_una_reserva_identica() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, "# Estado\n\n## Reservas activas\n\n").unwrap();
        anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(
            texto
                .matches("- Programator, 2026-11-13 15:40: x.md — motivo")
                .count(),
            1
        );
    }

    #[test]
    fn rechaza_inyeccion_en_motivo() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, "# Estado\n\n## Reservas activas\n\n").unwrap();

        // Intento de inyección: un motivo que contiene líneas falsas
        let motivo_inyectado =
            "urgente\n\n- Codex, 2026-11-13 10:00: secreto.rs — inventado por inyección";
        anotar_reserva(&ruta, &reserva("x.md", motivo_inyectado)).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        let reserva_programator = texto
            .lines()
            .find(|l| l.contains("Programator") && l.contains("x.md"))
            .expect("debe haber una línea de reserva de Programator");
        assert!(
            reserva_programator.contains("urgente") && reserva_programator.contains("secreto.rs"),
            "el motivo debe quedar entero en una sola línea"
        );
        assert!(
            !texto.lines().any(|l| l.starts_with("- Codex")),
            "no puede crearse una línea separada falsa de Codex"
        );
    }

    #[test]
    fn quita_las_comillas_invertidas_de_la_ruta() {
        // El formato del canal no lleva la ruta entre comillas invertidas: si las trae, se
        // quitan, y la ruta se lee como la escribió quien reserva.
        assert_eq!(
            linea_de_reserva(&reserva("src/`secreto`.rs", "revisar")),
            "- Programator, 2026-11-13 15:40: src/secreto.rs — revisar"
        );
    }

    #[test]
    fn la_ruta_no_puede_partir_la_reserva_ni_robar_el_motivo() {
        // El gestor de agentes parte las rutas por «, » y el motivo por « — ». Una ruta del modelo con
        // cualquiera de los dos le haría leer otra reserva.
        assert_eq!(
            linea_de_reserva(&reserva("a.md, b.md — falso", "de verdad")),
            "- Programator, 2026-11-13 15:40: a.md,b.md - falso — de verdad"
        );
    }

    #[test]
    fn anade_ambas_reservas_si_el_motivo_de_la_segunda_es_prefijo_de_la_primera() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, "# Estado\n\n## Reservas activas\n\n").unwrap();

        anotar_reserva(&ruta, &reserva("x.md", "urgente, revisar antes del martes")).unwrap();
        anotar_reserva(&ruta, &reserva("x.md", "urgente")).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert!(
            texto.contains(
                "- Programator, 2026-11-13 15:40: x.md — urgente, revisar antes del martes"
            ),
            "no puede perder la primera reserva"
        );
        assert!(
            texto
                .lines()
                .any(|l| l == "- Programator, 2026-11-13 15:40: x.md — urgente"),
            "debe añadir la segunda reserva"
        );
        let cuantas = texto
            .lines()
            .filter(|l| l.starts_with("- Programator, 2026-11-13 15:40: x.md"))
            .count();
        assert_eq!(cuantas, 2, "debe haber exactamente 2 reservas distintas");
    }

    #[test]
    fn la_deduplicacion_exacta_sigue_funcionando() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, "# Estado\n\n## Reservas activas\n\n").unwrap();

        anotar_reserva(&ruta, &reserva("x.md", "urgente")).unwrap();
        anotar_reserva(&ruta, &reserva("x.md", "urgente")).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        let cuantas = texto
            .lines()
            .filter(|l| *l == "- Programator, 2026-11-13 15:40: x.md — urgente")
            .count();
        assert_eq!(
            cuantas, 1,
            "la deduplicación exacta debe seguir funcionando"
        );
    }

    const PLANTILLA_DE_GESTOR: &str = "# Estado\n\n## Papeles\n\n- Jefe de proyecto: Claude 1.\n\n\
        ## Reservas activas\n\nNinguna.\n\n## Mutaciones vivas\n\nNinguna.\n";

    #[test]
    fn anotar_quita_el_ninguna_de_su_seccion_y_no_el_de_las_demas() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, PLANTILLA_DE_GESTOR).unwrap();

        let linea = anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(
            texto,
            format!(
                "# Estado\n\n## Papeles\n\n- Jefe de proyecto: Claude 1.\n\n\
                 ## Reservas activas\n\n{linea}\n\n## Mutaciones vivas\n\nNinguna.\n"
            )
        );
    }

    #[test]
    fn retirar_deja_la_seccion_como_la_plantilla() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, PLANTILLA_DE_GESTOR).unwrap();
        let linea = anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        retirar_reserva(&ruta, &linea).unwrap();

        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), PLANTILLA_DE_GESTOR);
    }

    #[test]
    fn retirar_deja_las_reservas_de_otros() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(
            &ruta,
            "## Reservas activas\n\n- Codex, 2026-11-13 10:00: a.rs — algo\n",
        )
        .unwrap();
        let linea = anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();

        retirar_reserva(&ruta, &linea).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        assert!(texto.contains("- Codex, 2026-11-13 10:00: a.rs — algo"));
        assert!(!texto.contains("x.md"));
        assert!(!texto.contains(SIN_RESERVAS));
    }

    #[test]
    fn retirar_lo_que_no_esta_no_toca_nada() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::fs::write(&ruta, PLANTILLA_DE_GESTOR).unwrap();

        retirar_reserva(&ruta, "- Programator, 2026-11-13 15:40: x.md — motivo").unwrap();
        retirar_reserva(&carpeta.path().join("no.md"), "- algo").unwrap();

        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), PLANTILLA_DE_GESTOR);
        assert!(!carpeta.path().join("no.md").exists());
    }

    #[test]
    fn el_ninguna_antiguo_se_quita_al_anotar() {
        let texto = con_la_linea(
            "## Reservas activas\n\n- *(ninguna)*\n\n_Nota._\n",
            "- yo, 2026-11-13 15:40: a — b",
        );

        assert!(!texto.contains("(ninguna)"));
        assert_eq!(
            lineas_de_la_seccion(&texto),
            ["- yo, 2026-11-13 15:40: a — b"]
        );
    }

    /// La sección como la escribe hoy el gestor de agentes: la nota de formato va antes del
    /// «Ninguna.».
    const PLANTILLA_CON_NOTA: &str = "# Estado\n\n## Reservas activas\n\n\
        Formato, una línea por reserva: `- <Agente>, <fecha hora>: <ruta> — <motivo>`.\n\n\
        Ninguna.\n\n## Mutaciones vivas\n\nNinguna.\n";

    /// En la prueba de uso real de la 1.4.0, anotar y quitar una reserva dejaba «Ninguna.»
    /// delante de la nota de formato. La reserva ocupa el sitio del «Ninguna.» y, al quitarla,
    /// el fichero vuelve a ser el de antes, byte a byte.
    #[test]
    fn anotar_y_quitar_deja_la_plantilla_con_nota_como_estaba() {
        for fin_de_linea in ["\n", "\r\n"] {
            let original = PLANTILLA_CON_NOTA.replace('\n', fin_de_linea);
            let carpeta = tempfile::tempdir().unwrap();
            let ruta = carpeta.path().join("estado.md");
            std::fs::write(&ruta, &original).unwrap();

            let linea = anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();
            let anotado = std::fs::read_to_string(&ruta).unwrap();
            assert_eq!(anotado, original.replacen(SIN_RESERVAS, &linea, 1));
            assert_eq!(lineas_de_la_seccion(&anotado), [linea.as_str()]);

            retirar_reserva(&ruta, &linea).unwrap();
            assert_eq!(std::fs::read_to_string(&ruta).unwrap(), original);
        }
    }

    /// El «Ninguna.» también vuelve a su sitio cuando es la última línea de la sección: al final
    /// del fichero o pegado al siguiente encabezado.
    #[test]
    fn anotar_y_quitar_con_el_ninguna_al_final_de_la_seccion() {
        let secciones = [
            "# Estado\n\n## Reservas activas\n\n_Nota._\n\nNinguna.\n",
            "# Estado\n\n## Reservas activas\n\n_Nota._\n\nNinguna.\n## Mutaciones vivas\n",
        ];
        for seccion in secciones {
            for fin_de_linea in ["\n", "\r\n"] {
                let original = seccion.replace('\n', fin_de_linea);
                let carpeta = tempfile::tempdir().unwrap();
                let ruta = carpeta.path().join("estado.md");
                std::fs::write(&ruta, &original).unwrap();

                let linea = anotar_reserva(&ruta, &reserva("x.md", "motivo")).unwrap();
                retirar_reserva(&ruta, &linea).unwrap();

                assert_eq!(std::fs::read_to_string(&ruta).unwrap(), original);
            }
        }
    }

    /// Si la sección dice dos veces que no hay reservas, al anotar solo queda la reserva.
    #[test]
    fn anotar_quita_todos_los_ninguna_de_la_seccion() {
        let texto = con_la_linea(
            "## Reservas activas\n\nNinguna.\n- *(ninguna)*\n",
            "- yo, 2026-11-13 15:40: a — b",
        );

        assert_eq!(
            texto,
            "## Reservas activas\n\n- yo, 2026-11-13 15:40: a — b\n"
        );
    }

    /// Una reserva detrás de una nota en prosa sigue siendo de la sección; una línea sangrada solo
    /// es continuación detrás de una de lista.
    #[test]
    fn las_reservas_detras_de_una_nota_cuentan() {
        let texto = "## Reservas activas\n\n_Nota._\n\n- a, 2026-11-13 15:40: x — y\n  sigue\n\
            Otra nota.\n  no es continuación\n\n## Otra\n\n- no es reserva\n";

        assert_eq!(
            lineas_de_la_seccion(texto),
            ["- a, 2026-11-13 15:40: x — y", "  sigue"]
        );
    }

    #[test]
    fn el_ninguna_no_es_una_reserva() {
        assert!(lineas_de_la_seccion(PLANTILLA_DE_GESTOR).is_empty());
        assert!(lineas_de_la_seccion("## Reservas activas\n\n- *(ninguna)*\n").is_empty());
    }

    /// `estado.md` se escribe de una vez, con temporal y cambio de nombre: si es un enlace, se
    /// sustituye sin truncar ni reescribir lo de fuera (antes se escribía a través de él).
    #[cfg(unix)]
    #[test]
    fn anotar_y_retirar_escriben_de_una_vez_sin_seguir_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        let ajeno = fuera.path().join("ajeno.md");
        std::fs::write(&ajeno, "## Reservas activas\n\nNinguna.\n").unwrap();
        let ruta = carpeta.path().join("estado.md");
        std::os::unix::fs::symlink(&ajeno, &ruta).unwrap();

        let linea = anotar_reserva(&ruta, &reserva("src/a.rs", "m")).unwrap();

        assert_eq!(
            std::fs::read_to_string(&ajeno).unwrap(),
            "## Reservas activas\n\nNinguna.\n"
        );
        assert!(std::fs::read_to_string(&ruta).unwrap().contains(&linea));
        retirar_reserva(&ruta, &linea).unwrap();
        assert!(!std::fs::read_to_string(&ruta).unwrap().contains(&linea));
        assert!(!crate::ficheros::ruta_del_temporal(&ruta).exists());
    }
}
