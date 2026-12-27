//! Lógica de recorte seguro UTF-8, acotación por líneas y preparación de texto para lectura.
//!
//! Garantiza que una lectura recortada nunca rompa un carácter multibyte, que los saltos
//! de línea (LF y CRLF) se preserven intactos para no inducir diferencias fantasma en Windows,
//! y que el modelo sea advertido explícitamente cuando visualiza un fragmento acotado o recortado.

use super::mensajes;

/// Si un texto se recortó para caber en el tope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Recorte {
    Entero,
    Recortado,
}

/// Recorta `texto` a lo sumo a `tope` bytes sin partir un carácter multibyte por la mitad: baja
/// hasta el límite de carácter válido más cercano. Devuelve también si hubo recorte.
pub(super) fn recortar_por_caracter(texto: &str, tope: usize) -> (&str, Recorte) {
    if texto.len() <= tope {
        return (texto, Recorte::Entero);
    }
    let mut corte = tope;
    while corte > 0 && !texto.is_char_boundary(corte) {
        corte -= 1;
    }
    (&texto[..corte], Recorte::Recortado)
}

/// Lo que separa el número de línea del texto cuando se piden números (`numerar`).
const SEPARADOR_DEL_NUMERO: &str = ": ";

/// El texto con el número real de cada línea delante: `primera` es el número de la primera. Los
/// finales de línea se conservan tal cual.
pub(super) fn numerar_lineas(texto: &str, primera: usize) -> String {
    let mut salida = String::with_capacity(texto.len());
    for (desplazamiento, (inicio, fin)) in indices_de_lineas(texto).into_iter().enumerate() {
        salida.push_str(&format!(
            "{}{SEPARADOR_DEL_NUMERO}",
            primera + desplazamiento
        ));
        salida.push_str(&texto[inicio..fin]);
    }
    salida
}

/// Cómo empieza la lectura de un fichero entero: cuántas líneas tiene, para que el modelo no las
/// cuente a ojo.
fn encabezado_del_fichero_entero(ruta: &str, total: usize) -> String {
    format!("[«{ruta}»: {}]:\n", cuantas_lineas(total))
}

/// «1 línea», «2 líneas».
fn cuantas_lineas(total: usize) -> String {
    if total == 1 {
        "1 línea".to_string()
    } else {
        format!("{total} líneas")
    }
}

/// Cómo empieza la lectura de un rango de líneas: de `desde` a `hasta`, de un fichero de `total`.
fn encabezado_del_rango(ruta: &str, desde: usize, hasta: usize, total: usize) -> String {
    format!(
        "[Líneas {desde} a {hasta} de «{ruta}» (total {})]:\n",
        cuantas_lineas(total)
    )
}

/// Identifica los intervalos de bytes de cada línea (1-indexada) dentro de `contenido`.
///
/// Cada elemento es `(inicio_byte, fin_byte)`, incluyendo el salto de línea (`\n` o `\r\n`)
/// si la línea lo contenía. No normaliza ni modifica ningún byte del texto original.
pub(super) fn indices_de_lineas(contenido: &str) -> Vec<(usize, usize)> {
    if contenido.is_empty() {
        return Vec::new();
    }
    let mut lineas = Vec::new();
    let mut inicio = 0;
    for (i, b) in contenido.bytes().enumerate() {
        if b == b'\n' {
            lineas.push((inicio, i + 1));
            inicio = i + 1;
        }
    }
    if inicio < contenido.len() {
        lineas.push((inicio, contenido.len()));
    }
    lineas
}

/// Qué parte del fichero queda tras acotar por líneas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlcanceDeLaLectura {
    /// El fichero entero, sin rango pedido.
    Entero,
    /// Un rango de líneas que existe.
    Rango,
    /// Se pidió un rango y empieza después de la última línea (o el fichero está vacío).
    TrasElFinal,
}

/// Resultado de acotar el contenido de un fichero por líneas. Solo lo usan las pruebas: es la
/// lectura de referencia, con el fichero entero en memoria, contra la que se compara
/// [`leer_para_el_modelo`].
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct AcotacionLineas<'a> {
    pub texto: &'a str,
    pub total_lineas: usize,
    pub linea_desde: usize,
    pub linea_hasta: usize,
    pub alcance: AlcanceDeLaLectura,
}

/// Acota el contenido por rango de líneas (base 1) preservando exactamente los bytes y finales de línea.
#[cfg(test)]
pub(super) fn acotar_por_lineas(
    contenido: &str,
    desde: Option<usize>,
    hasta: Option<usize>,
) -> AcotacionLineas<'_> {
    let lineas = indices_de_lineas(contenido);
    let total_lineas = lineas.len();

    if total_lineas == 0 {
        return AcotacionLineas {
            texto: "",
            total_lineas: 0,
            linea_desde: 1,
            linea_hasta: 0,
            alcance: if desde.is_some() || hasta.is_some() {
                AlcanceDeLaLectura::TrasElFinal
            } else {
                AlcanceDeLaLectura::Entero
            },
        };
    }

    let d = desde.unwrap_or(1).max(1);
    if d > total_lineas {
        return AcotacionLineas {
            texto: "",
            total_lineas,
            linea_desde: d,
            linea_hasta: d,
            alcance: AlcanceDeLaLectura::TrasElFinal,
        };
    }

    let h = match hasta {
        Some(fin) => fin.min(total_lineas).max(d),
        None => total_lineas,
    };

    let indice_desde = d - 1;
    let indice_hasta = h - 1;

    let byte_inicio = lineas[indice_desde].0;
    let byte_fin = lineas[indice_hasta].1;

    let es_completo = d == 1 && h == total_lineas && desde.is_none() && hasta.is_none();

    AcotacionLineas {
        texto: &contenido[byte_inicio..byte_fin],
        total_lineas,
        linea_desde: d,
        linea_hasta: h,
        alcance: if es_completo {
            AlcanceDeLaLectura::Entero
        } else {
            AlcanceDeLaLectura::Rango
        },
    }
}

/// Si la lectura antepone a cada línea su número. Es un tipo propio y no un `bool`, que se
/// perdería suelto entre los demás argumentos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Numeracion {
    /// El texto tal cual, para reescribirlo.
    SinNumeros,
    /// Cada línea con su número real delante, para citarla.
    ConNumeros,
}

impl Numeracion {
    /// Lo que pidió el modelo con el argumento lógico `numerar`.
    pub(super) fn segun(numerar: bool) -> Self {
        if numerar {
            Self::ConNumeros
        } else {
            Self::SinNumeros
        }
    }
}

/// Deja un fichero en condiciones de entrar en la conversación:
/// - Empieza diciendo cuántas líneas tiene el fichero y, si se indicaron (`desde_linea`,
///   `hasta_linea`), cuáles se muestran.
/// - Con `numerar`, antepone a cada línea su número real; sin él, el texto va intacto.
/// - Lo recorta al tope indicado si excede la capacidad configurada.
/// - Si lo recortó, le dice al modelo cuánto ocupa de verdad, para que sepa que está viendo un trozo.
///
/// **El contenido va tal cual, y eso es deliberado: no lo sanees aquí.** Hubo una versión que
/// le pasaba `neutralizar_marcas` por si el fichero llevaba líneas que fingieran ser marcas
/// del arnés. Era defensa en profundidad redundante y cobraba un precio real. Redundante
/// porque la defensa contra marcas falsas ya vive en `Canal::publicar`, que es el **único**
/// punto por el que el texto del modelo entra al canal, y ahí sí es efectiva: lo que el modelo
/// lea aquí no llega a un fichero compartido sin pasar por allí. Y el precio es que
/// `neutralizar_marcas` normaliza los finales de línea (`\r\n` a `\n`) y se come el salto
/// final, porque está hecha con `lines()` y `join("\n")`. Esta herramienta existe para que el
/// modelo lea código **y lo reescriba**, en un proyecto de Windows: corromper así el fichero
/// que tiene que manipular metería diferencias fantasma de CRLF en sus propuestas. Por la
/// misma razón tampoco se usa `citar`, que le pondría un `> ` a cada línea.
///
/// Es la lectura de referencia, con el fichero entero en memoria: la de verdad es
/// [`leer_para_el_modelo`], que da lo mismo sin cargarlo entero, y las pruebas lo comparan.
#[cfg(test)]
pub(super) fn preparar_lectura(
    ruta: &str,
    contenido: &str,
    tope: usize,
    desde_linea: Option<usize>,
    hasta_linea: Option<usize>,
    numeracion: Numeracion,
) -> String {
    let acotacion = acotar_por_lineas(contenido, desde_linea, hasta_linea);

    if acotacion.alcance == AlcanceDeLaLectura::TrasElFinal {
        return mensajes::rango_tras_el_final(ruta, acotacion.total_lineas, acotacion.linea_desde);
    }

    let mostrado = if numeracion == Numeracion::ConNumeros {
        std::borrow::Cow::Owned(numerar_lineas(acotacion.texto, acotacion.linea_desde))
    } else {
        std::borrow::Cow::Borrowed(acotacion.texto)
    };
    let (trozo, recortado) = recortar_por_caracter(&mostrado, tope);

    let mut salida = if acotacion.alcance == AlcanceDeLaLectura::Rango {
        encabezado_del_rango(
            ruta,
            acotacion.linea_desde,
            acotacion.linea_hasta,
            acotacion.total_lineas,
        )
    } else {
        encabezado_del_fichero_entero(ruta, acotacion.total_lineas)
    };
    salida.push_str(trozo);

    if recortado == Recorte::Recortado {
        let ocupacion = mostrado.len();
        if acotacion.alcance == AlcanceDeLaLectura::Rango {
            salida.push_str(&mensajes::fragmento_recortado(ruta, ocupacion, tope));
        } else {
            salida.push_str(&mensajes::fichero_recortado(ruta, ocupacion, tope));
        }
    }

    salida
}

/// Lo más que ocupa un carácter en UTF-8: lo que se guarda de más sobre el tope para poder cortar
/// por un límite de carácter igual que si se hubiera leído todo.
const BYTES_MAXIMOS_DE_UN_CARACTER: usize = 4;

/// Cuánto se lee del disco de una vez: 64 KiB, lo que basta para que leer un fichero grande no
/// sea lento sin guardar en memoria más que eso.
const TAMANO_DEL_TROZO_DE_LECTURA: usize = 64 * 1024;

/// Lo que hace falta saber de un fichero para componer su lectura sin tenerlo entero en memoria:
/// sus líneas, cuánto ocupa el rango pedido (con y sin números) y, del rango, solo lo que cabe en
/// el tope más un carácter.
#[derive(Debug, Default)]
pub(super) struct Medida {
    pub total_lineas: usize,
    /// Los primeros bytes del rango, como mucho `tope + BYTES_MAXIMOS_DE_UN_CARACTER`.
    pub retenido: Vec<u8>,
    /// Lo que ocupa el rango entero, sin números.
    pub bytes_del_rango: usize,
    /// Lo que añaden los números al rango entero (`N: ` por línea).
    pub bytes_de_los_numeros: usize,
}

/// Recorre lo que da `lector` contando líneas y guardando solo el principio del rango que va de
/// `desde` a `hasta` (base 1, como [`acotar_por_lineas`]), hasta `tope` bytes y un carácter más.
/// Comprueba que todo es UTF-8, como `read_to_string`.
///
/// Errores: los del lector, y `InvalidData` si no es UTF-8.
pub(super) fn medir(
    mut lector: impl std::io::Read,
    desde: Option<usize>,
    hasta: Option<usize>,
    tope: usize,
) -> std::io::Result<Medida> {
    let primera = desde.unwrap_or(1).max(1);
    let ultima = hasta.map(|h| h.max(primera));
    let cabida = tope.saturating_add(BYTES_MAXIMOS_DE_UN_CARACTER);
    let mut medida = Medida::default();
    let mut trozo = vec![0u8; TAMANO_DEL_TROZO_DE_LECTURA];
    let mut sin_validar: Vec<u8> = Vec::new();
    // La línea en la que cae el byte siguiente, y si ya lleva alguno.
    let mut linea = 1usize;
    let mut linea_empezada = false;
    loop {
        let leidos = match lector.read(&mut trozo) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        sin_validar.extend_from_slice(&trozo[..leidos]);
        let validos = match std::str::from_utf8(&sin_validar) {
            Ok(_) => sin_validar.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => return Err(no_es_utf8()),
        };
        for &byte in &sin_validar[..validos] {
            let en_el_rango = linea >= primera && ultima.is_none_or(|u| linea <= u);
            if !linea_empezada {
                linea_empezada = true;
                medida.total_lineas += 1;
                if en_el_rango {
                    medida.bytes_de_los_numeros += cifras(linea) + SEPARADOR_DEL_NUMERO.len();
                }
            }
            if en_el_rango {
                medida.bytes_del_rango += 1;
                if medida.retenido.len() < cabida {
                    medida.retenido.push(byte);
                }
            }
            if byte == b'\n' {
                linea += 1;
                linea_empezada = false;
            }
        }
        sin_validar.drain(..validos);
    }
    if !sin_validar.is_empty() {
        return Err(no_es_utf8());
    }
    Ok(medida)
}

/// El error de un fichero que no es UTF-8: el mismo tipo que da `read_to_string`
/// (`InvalidData`), con el texto en español, porque llega al modelo.
fn no_es_utf8() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, mensajes::no_es_utf8())
}

/// Cuántas cifras tiene `numero` en base 10.
fn cifras(numero: usize) -> usize {
    numero.checked_ilog10().map_or(1, |l| l as usize + 1)
}

/// Lo mismo que [`preparar_lectura`] sobre el contenido entero, pero leyendo de `lector` y sin
/// guardar en memoria más que el tope (más un carácter) del rango pedido: un fichero de varios
/// gigas no se carga entero para devolver unos miles de bytes. El recorrido sí pasa por todo el
/// fichero, porque la lectura dice cuántas líneas tiene y cuánto ocupa lo pedido.
pub(super) fn leer_para_el_modelo(
    lector: impl std::io::Read,
    ruta: &str,
    tope: usize,
    desde_linea: Option<usize>,
    hasta_linea: Option<usize>,
    numeracion: Numeracion,
) -> std::io::Result<String> {
    let medida = medir(lector, desde_linea, hasta_linea, tope)?;
    let total = medida.total_lineas;
    let con_rango = desde_linea.is_some() || hasta_linea.is_some();
    let primera = desde_linea.unwrap_or(1).max(1);
    // Como en `acotar_por_lineas`: con rango pedido, aunque abarque el fichero entero, se dice
    // qué líneas se muestran; y un rango en un fichero vacío empieza en la 1.
    let alcance = if con_rango && (total == 0 || primera > total) {
        AlcanceDeLaLectura::TrasElFinal
    } else if con_rango {
        AlcanceDeLaLectura::Rango
    } else {
        AlcanceDeLaLectura::Entero
    };
    if alcance == AlcanceDeLaLectura::TrasElFinal {
        let desde = if total == 0 { 1 } else { primera };
        return Ok(mensajes::rango_tras_el_final(ruta, total, desde));
    }
    let ultima = hasta_linea.map_or(total, |h| h.min(total).max(primera));

    // Lo retenido puede acabar a mitad de un carácter: se corta antes de él.
    let valido = match std::str::from_utf8(&medida.retenido) {
        Ok(texto) => texto,
        Err(e) => std::str::from_utf8(&medida.retenido[..e.valid_up_to()]).unwrap_or_default(),
    };
    let (mostrado, ocupacion) = if numeracion == Numeracion::ConNumeros {
        (
            std::borrow::Cow::Owned(numerar_lineas(valido, primera)),
            medida.bytes_del_rango + medida.bytes_de_los_numeros,
        )
    } else {
        (std::borrow::Cow::Borrowed(valido), medida.bytes_del_rango)
    };
    let (trozo, _) = recortar_por_caracter(&mostrado, tope);
    let recortado = ocupacion > tope;

    let es_rango = alcance == AlcanceDeLaLectura::Rango;
    let mut salida = if es_rango {
        encabezado_del_rango(ruta, primera, ultima, total)
    } else {
        encabezado_del_fichero_entero(ruta, total)
    };
    salida.push_str(trozo);
    if recortado {
        if es_rango {
            salida.push_str(&mensajes::fragmento_recortado(ruta, ocupacion, tope));
        } else {
            salida.push_str(&mensajes::fichero_recortado(ruta, ocupacion, tope));
        }
    }
    Ok(salida)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn leyendo_entero_empieza_por_el_total_y_el_texto_va_intacto() {
        assert_eq!(
            preparar_lectura(
                "a.rs",
                "uno\ndos\n",
                100,
                None,
                None,
                Numeracion::SinNumeros
            ),
            "[«a.rs»: 2 líneas]:\nuno\ndos\n"
        );
        assert_eq!(
            preparar_lectura(
                "a.rs",
                "uno\r\ndos",
                100,
                None,
                None,
                Numeracion::SinNumeros
            ),
            "[«a.rs»: 2 líneas]:\nuno\r\ndos"
        );
        assert_eq!(
            preparar_lectura("vacio.rs", "", 100, None, None, Numeracion::SinNumeros),
            "[«vacio.rs»: 0 líneas]:\n"
        );
    }

    #[test]
    fn numerar_pone_el_numero_real_tambien_con_rango_y_conserva_los_finales() {
        assert_eq!(
            preparar_lectura(
                "a.rs",
                "uno\r\ndos\r\n",
                100,
                None,
                None,
                Numeracion::ConNumeros
            ),
            "[«a.rs»: 2 líneas]:\n1: uno\r\n2: dos\r\n"
        );
        assert_eq!(
            preparar_lectura(
                "a.rs",
                "a\nb\nc\nd",
                100,
                Some(3),
                Some(4),
                Numeracion::ConNumeros
            ),
            "[Líneas 3 a 4 de «a.rs» (total 4 líneas)]:\n3: c\n4: d"
        );
    }

    #[test]
    fn el_recorte_no_parte_un_caracter_multibyte_por_la_mitad() {
        let tope = 16_384;
        let cabida = tope / 3;
        let contenido = "€".repeat(tope);

        let (trozo, recortado) = recortar_por_caracter(&contenido, tope);
        assert_eq!(recortado, Recorte::Recortado);
        assert_eq!(trozo.chars().count(), cabida);
        assert!(trozo.len() <= tope);
        assert!(trozo.chars().all(|c| c == '€'));
    }

    #[test]
    fn texto_que_no_supera_tope_no_se_recorta() {
        let texto = "código corto";
        let (trozo, recortado) = recortar_por_caracter(texto, 100);
        assert_eq!(recortado, Recorte::Entero);
        assert_eq!(trozo, texto);
    }

    #[test]
    fn preparar_lectura_incluye_aviso_solo_si_se_recorta() {
        let corto = preparar_lectura(
            "src/main.rs",
            "fn main() {}",
            100,
            None,
            None,
            Numeracion::SinNumeros,
        );
        assert_eq!(corto, "[«src/main.rs»: 1 línea]:\nfn main() {}");

        let largo = preparar_lectura(
            "src/largo.rs",
            "abcdefghij",
            5,
            None,
            None,
            Numeracion::SinNumeros,
        );
        assert!(largo.starts_with("[«src/largo.rs»: 1 línea]:\nabcde"));
        assert!(largo.contains(
            "[Aviso del arnés: «src/largo.rs» ocupa 10 bytes y solo se te muestran los primeros 5."
        ));
    }

    #[test]
    fn acotar_por_lineas_extrae_rango_exacto_conservando_saltos() {
        let contenido = "linea 1\nlinea 2\nlinea 3\nlinea 4\n";
        let acotado = acotar_por_lineas(contenido, Some(2), Some(3));
        assert_eq!(acotado.texto, "linea 2\nlinea 3\n");
        assert_eq!(acotado.total_lineas, 4);
        assert_eq!(acotado.linea_desde, 2);
        assert_eq!(acotado.linea_hasta, 3);
        assert_eq!(acotado.alcance, AlcanceDeLaLectura::Rango);
    }

    #[test]
    fn acotar_por_lineas_preserva_crlf_en_windows() {
        let contenido = "primera\r\nsegunda\r\ntercera\r\n";
        let acotado = acotar_por_lineas(contenido, Some(2), Some(2));
        assert_eq!(acotado.texto, "segunda\r\n");
        assert_eq!(acotado.linea_desde, 2);
        assert_eq!(acotado.linea_hasta, 2);
    }

    #[test]
    fn acotar_por_lineas_avisa_si_desde_supera_total() {
        let contenido = "uno\ndos\n";
        let acotado = acotar_por_lineas(contenido, Some(10), None);
        assert_eq!(acotado.alcance, AlcanceDeLaLectura::TrasElFinal);
        assert_eq!(acotado.total_lineas, 2);

        let preparado = preparar_lectura(
            "test.txt",
            contenido,
            100,
            Some(10),
            None,
            Numeracion::SinNumeros,
        );
        assert!(preparado.contains("«test.txt» tiene 2 líneas; el rango solicitado (desde 10)"));
    }

    #[test]
    fn acotar_por_lineas_acota_hasta_al_total_si_se_pasa() {
        let contenido = "l1\nl2\nl3\n";
        let acotado = acotar_por_lineas(contenido, Some(2), Some(50));
        assert_eq!(acotado.texto, "l2\nl3\n");
        assert_eq!(acotado.linea_desde, 2);
        assert_eq!(acotado.linea_hasta, 3);
    }

    #[test]
    fn preparar_lectura_con_lineas_incluye_encabezado_y_aviso_si_recorta() {
        let contenido = "linea 1\nlinea 2\nlinea 3\n";
        let lectura = preparar_lectura(
            "codigo.rs",
            contenido,
            1000,
            Some(1),
            Some(2),
            Numeracion::SinNumeros,
        );
        assert!(lectura
            .starts_with("[Líneas 1 a 2 de «codigo.rs» (total 3 líneas)]:\nlinea 1\nlinea 2\n"));

        // Si excede el tope de bytes, avisa indicando acotar rango menor
        let lectura_corta = preparar_lectura(
            "codigo.rs",
            contenido,
            5,
            Some(1),
            Some(2),
            Numeracion::SinNumeros,
        );
        assert!(lectura_corta
            .contains("[Aviso del arnés: el fragmento solicitado de «codigo.rs» ocupa"));
        assert!(lectura_corta.contains("acota un rango menor"));
    }
}
