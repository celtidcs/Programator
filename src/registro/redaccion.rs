//! La tabla de desempeño que la guía cuenta al agente de pago, compuesta desde el registro.
//!
//! Sustituye a la tabla escrita a mano que había en `plantillas/desempeno-medido.md`. **La regla
//! de entonces se mantiene: ninguna fila sale sin cifra y sin fecha.** Una clase que el banco no
//! pudo medir dice «sin medir», nunca una estimación.

use crate::banco::puntuacion::NOTA_MAXIMA;
use crate::banco::resultados::{FilaDeDesempeno, FILAS_DE_DESEMPENO};
use crate::config::{CapasEnCpu, CapasGpu, MotorConfig};
use crate::motor::encaje::{EnCpu, RepartoMedido};
use crate::motor::mensajes::inciso_del_reparto;

use super::mensajes::{texto_de_cifra, SIN_MEDIR};
use super::modelo::{EntradaDeModelo, NotaDeClase, Registro};

/// El título de la sección, el mismo con cifras que sin ellas.
const TITULO: &str = "## En qué acierta y en qué no, medido";

/// La entrada de un modelo, por su nombre y los bytes del fichero con que se carga, `pesa`. Si hay
/// varias, también de otras tarjetas, la da [`Registro::la_del_fichero`]. Las de otro que pesa otra cosa
/// no son sus cifras, y las retiradas no cuentan: la guía deja de ofrecer un modelo retirado.
pub fn entrada_del_modelo<'a>(
    registro: &'a Registro,
    nombre: &str,
    pesa: Option<u64>,
) -> Option<&'a EntradaDeModelo> {
    registro
        .la_del_fichero(nombre, None, pesa)
        .filter(|entrada| entrada.retirado_el.is_none())
}

/// La sección de la guía para el modelo configurado.
pub fn componer_desempeno(
    nombre_del_modelo: &str,
    entrada: Option<&EntradaDeModelo>,
    motor: &MotorConfig,
) -> String {
    match entrada {
        None => sin_medir(nombre_del_modelo),
        Some(entrada) => con_cifras(entrada, motor),
    }
}

fn sin_medir(nombre_del_modelo: &str) -> String {
    format!(
        "{TITULO}\n\n**Este modelo ({nombre_del_modelo}) no se ha medido con el banco de modelos**: no \
         hay cifras de lo que hace bien y lo que hace mal. Trátalo como desconocido: encárgale \
         tareas pequeñas y comprueba cada entrega.\n"
    )
}

fn con_cifras(entrada: &EntradaDeModelo, motor: &MotorConfig) -> String {
    let fecha = dia(&entrada.medido_el);
    let capas = entrada
        .capas_en_gpu
        .map_or_else(|| SIN_MEDIR.to_string(), |c| c.to_string());
    let de_un_banco_anterior = entrada.de_un_banco_anterior();
    let filas: Vec<(&NotaDeClase, String)> = entrada
        .clase
        .iter()
        .map(|clase| {
            let nota = if de_un_banco_anterior && clase.clase == FilaDeDesempeno::FicheroLimpio {
                NO_CUENTA.to_string()
            } else {
                texto_de_cifra(clase.nota)
            };
            (clase, nota)
        })
        .collect();
    let aviso_sin_medir = if filas.iter().any(|(_, nota)| nota == SIN_MEDIR) {
        format!(" Una fila que dice «{SIN_MEDIR}» no se pudo medir: no la des por buena.")
    } else {
        String::new()
    };
    let mut texto = format!(
        "{TITULO}\n\nLo midió el banco de modelos de Programator el {fecha}, con {}, en {}, {capas} \
         capas en la GPU{} y {} tokens de contexto (tanda «{}»). Las notas van **de 0 a \
         {NOTA_MAXIMA}**.{aviso_sin_medir}\n\n\
         | Clase de encargo | Nota (sobre {NOTA_MAXIMA}) | Inventados | Fecha |\n|---|---|---|---|\n",
        entrada.nombre,
        entrada.tarjeta,
        inciso_del_reparto(&entrada.reparto_medido()),
        entrada.contexto,
        entrada.tanda,
    );
    for (clase, nota) in &filas {
        texto.push_str(&format!(
            "| {} | {nota} | {} | {fecha} |\n",
            clase.clase.titulo(),
            clase.inventados,
        ));
    }
    if de_un_banco_anterior {
        texto.push_str(&format!("\n{}\n", nota_que_no_cuenta_en_el_desempeno()));
    }
    texto.push_str(&format!(
        "\nVa a unos **{} tokens por segundo** generando y {} leyendo.\n",
        texto_de_cifra(entrada.generando_tokens_por_segundo),
        texto_de_cifra(entrada.leyendo_tokens_por_segundo),
    ));
    if let Some(aviso) = aviso_de_otra_configuracion(entrada, motor) {
        texto.push_str(&format!("\n{aviso}\n"));
    }
    texto
}

/// Lo que dice la nota de fichero limpio de una medida hecha con un banco anterior a la 1.4.0
/// (`EntradaDeModelo::de_un_banco_anterior`): se midió, pero no cuenta.
const NO_CUENTA: &str = "no cuenta";

/// Por qué una regla anterior del banco no vale: la que daba la nota máxima a un fichero limpio.
const POR_QUE_NO_CUENTA: &str = "se midió con un banco anterior a la 1.4.0, que daba la nota \
     máxima a una respuesta sin hallazgos aunque no dijera nada";

/// Debajo de la tabla de desempeño de un modelo medido con un banco anterior. Los inventados sí
/// valen: el banco los cuenta igual (`banco::puntuacion::nota_de_fichero_limpio`); solo cambió la
/// nota, que ahora exige la línea `SIN HALLAZGOS`.
fn nota_que_no_cuenta_en_el_desempeno() -> String {
    format!(
        "La nota de «{}» {POR_QUE_NO_CUENTA}: por eso dice «{NO_CUENTA}». Los inventados de esa \
         fila sí valen: son hallazgos que el modelo dio en un fichero sin fallos, y se cuentan igual \
         que ahora.",
        FilaDeDesempeno::FicheroLimpio.titulo()
    )
}

/// Debajo de la tabla por clase, si algún modelo de la tabla tiene notas de un banco anterior.
fn nota_que_no_cuenta_por_clase(nombres: &[&str]) -> String {
    format!(
        "En `{}` no salen las notas de {}: cada una {POR_QUE_NO_CUENTA}. Hasta que se vuelvan a \
         medir, esa clase no elige a ninguno de ellos por su nota.",
        FilaDeDesempeno::FicheroLimpio.nombre_corto(),
        nombres.join(", ")
    )
}

/// El título de la tabla de modelos por clase.
const TITULO_POR_CLASE: &str = "## Qué modelo atiende cada clase de encargo";
/// Lo que dice la tabla de una clase en la que ningún modelo aprobado tiene nota.
const SIN_NOTAS: &str = "ninguno tiene nota";
/// Lo que lleva detrás una nota que no se ha podido comparar con las del que atiende la clase.
const SIN_COMPARAR: &str = ", sin comparar";
/// Quién atiende una clase sin ganador.
const EL_DE_POR_DEFECTO: &str = "el modelo por defecto";

/// La tabla de la guía con los modelos aprobados en cada clase y el que la atiende. `aprobado`
/// dice si una entrada cuenta (esta tarjeta, con su fichero); las retiradas no cuentan nunca.
/// `ganador_de` es la misma elección que hace el ciclo para un encargo de esa clase; `se_compara`
/// dice si la nota de un modelo, por su nombre, se ha podido comparar en ella.
pub fn componer_modelos_por_clase(
    registro: &Registro,
    aprobado: impl Fn(&EntradaDeModelo) -> bool,
    ganador_de: impl Fn(FilaDeDesempeno) -> Option<String>,
    se_compara: impl Fn(FilaDeDesempeno, &str) -> bool,
) -> String {
    let aprobados = mas_recientes(
        registro
            .modelo
            .iter()
            .filter(|entrada| entrada.retirado_el.is_none() && aprobado(entrada)),
    );
    let mut texto = format!(
        "{TITULO_POR_CLASE}\n\nCon una línea `Clase:` en el encargo, Programator carga el modelo \
         que mejor hace esa clase según el banco. Sin ella, o si ningún modelo tiene en \
         esa clase una nota que se pueda comparar, lo atiende {EL_DE_POR_DEFECTO}. Las notas van \
         de 0 a {NOTA_MAXIMA}.\n\n\
         | Se escribe | Clase de encargo | Modelos medidos (nota) | Lo atiende |\n\
         |---|---|---|---|\n"
    );
    for fila in FILAS_DE_DESEMPENO {
        let notas: Vec<String> = aprobados
            .iter()
            .filter_map(|entrada| {
                let nota = entrada.clase.iter().find(|c| c.clase == fila)?.nota?;
                let aparte = if se_compara(fila, &entrada.nombre) {
                    ""
                } else {
                    SIN_COMPARAR
                };
                Some(format!(
                    "{} ({}{aparte})",
                    entrada.nombre,
                    texto_de_cifra(Some(nota))
                ))
            })
            .collect();
        let lista = if notas.is_empty() {
            SIN_NOTAS.to_string()
        } else {
            notas.join(", ")
        };
        let atiende = ganador_de(fila).unwrap_or_else(|| EL_DE_POR_DEFECTO.to_string());
        texto.push_str(&format!(
            "| `{}` | {} | {lista} | **{atiende}** |\n",
            fila.nombre_corto(),
            fila.titulo()
        ));
    }
    let de_un_banco_anterior: Vec<&str> = aprobados
        .iter()
        .filter(|entrada| entrada.de_un_banco_anterior())
        .map(|entrada| entrada.nombre.as_str())
        .collect();
    if !de_un_banco_anterior.is_empty() {
        texto.push_str(&format!(
            "\n{}\n",
            nota_que_no_cuenta_por_clase(&de_un_banco_anterior)
        ));
    }
    texto
}

/// De cada modelo, su medida más reciente, en orden de nombre.
fn mas_recientes<'a>(
    entradas: impl Iterator<Item = &'a EntradaDeModelo>,
) -> Vec<&'a EntradaDeModelo> {
    let mut por_nombre: std::collections::BTreeMap<&str, &EntradaDeModelo> =
        std::collections::BTreeMap::new();
    for entrada in entradas {
        let sustituye = por_nombre
            .get(entrada.nombre.as_str())
            .is_none_or(|vieja| vieja.medido_el < entrada.medido_el);
        if sustituye {
            por_nombre.insert(&entrada.nombre, entrada);
        }
    }
    por_nombre.into_values().collect()
}

/// La fecha sin la hora: «2026-11-12 12:19» da «2026-11-12».
fn dia(medido_el: &str) -> &str {
    medido_el.split_whitespace().next().unwrap_or(medido_el)
}

/// Si Programator está configurado con otras capas, otro reparto u otro contexto que los medidos, la
/// velocidad será otra, y las respuestas también pueden cambiar. Lo que está en automático no se puede
/// saber de antemano, así que no se compara.
fn aviso_de_otra_configuracion(entrada: &EntradaDeModelo, motor: &MotorConfig) -> Option<String> {
    let otras_capas = match motor.capas_gpu {
        CapasGpu::Fijas(capas) => entrada.capas_en_gpu != Some(capas),
        CapasGpu::Auto => false,
    };
    let otro_reparto = reparto_escrito(motor).filter(|r| *r != entrada.reparto_medido());
    let en_la_ram = match &otro_reparto {
        Some(reparto) if *reparto == RepartoMedido::default() => ", sin nada en la RAM,".into(),
        Some(reparto) => format!("{},", inciso_del_reparto(reparto)),
        None => String::new(),
    };
    let otro_contexto = motor.contexto != entrada.contexto;
    (otras_capas || otro_reparto.is_some() || otro_contexto).then(|| {
        format!(
            "**Ojo:** ahora Programator está configurado con {}{en_la_ram} y {} tokens de contexto, no como se \
             midió. La velocidad será otra, y las respuestas también pueden cambiar.",
            match motor.capas_gpu {
                CapasGpu::Fijas(capas) => format!("{capas} capas en la GPU"),
                CapasGpu::Auto => "las capas en automático".to_string(),
            },
            motor.contexto,
        )
    })
}

/// Lo que la configuración deja en la RAM, si no hay nada en automático.
fn reparto_escrito(motor: &MotorConfig) -> Option<RepartoMedido> {
    let en_auto = [motor.reparto.expertos(), motor.reparto.ffn_en_cpu].contains(&CapasEnCpu::Auto);
    (!en_auto).then(|| RepartoMedido::de(motor, EnCpu::sin_calcular(&motor.reparto)))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;

    #[test]
    fn la_tabla_por_clase_dice_que_nota_no_se_ha_podido_comparar() {
        let mut a = entrada_de_ejemplo();
        a.retirado_el = None;
        a.nombre = "a".into();
        for clase in &mut a.clase {
            clase.nota = Some(3.0);
        }
        let mut b = a.clone();
        b.nombre = "b".into();
        let registro = Registro { modelo: vec![a, b] };
        let tabla = componer_modelos_por_clase(
            &registro,
            |_| true,
            |_| Some("a".into()),
            |_, nombre| nombre == "a",
        );
        assert!(
            tabla.contains("| a (3), b (3, sin comparar) | **a** |"),
            "{tabla}"
        );
    }

    /// La guía dice con cuántos expertos en la RAM se midió, si los hubo.
    #[test]
    fn la_guia_dice_los_expertos_que_estaban_en_la_ram_al_medir() {
        let ajustes = motor(CapasGpu::Auto, 32768);
        let mut entrada = entrada_de_ejemplo();
        let sin_reparto = con_cifras(&entrada, &ajustes);
        assert!(!sin_reparto.contains("expertos"), "{sin_reparto}");
        entrada.reparto = Some(crate::motor::encaje::RepartoMedido {
            expertos_en_cpu: 12,
            ..Default::default()
        });
        let con_reparto = con_cifras(&entrada, &ajustes);
        assert!(
            con_reparto.contains("los expertos de las 12 primeras capas en la RAM"),
            "{con_reparto}"
        );
    }

    fn motor(capas: CapasGpu, contexto: u32) -> MotorConfig {
        let mut config: crate::config::Config = toml::from_str(
            "[motor]\n\
             modelo = \"modelos/devstral.gguf\"\n",
        )
        .unwrap();
        config.motor.capas_gpu = capas;
        config.motor.contexto = contexto;
        config.motor
    }

    fn como_se_midio() -> MotorConfig {
        motor(CapasGpu::Fijas(34), 32768)
    }

    #[test]
    fn ninguna_fila_de_desempeno_puede_ir_sin_cifra_y_sin_fecha() {
        // La regla dura de la ficha del repertorio, que pasa de la plantilla escrita a mano a la
        // redacción desde el registro. Es lo que habría impedido que la fila de «diagnosticar»
        // —«lo mejor que hace»— sobreviviera a la medición que la desmentía: 0 de 12. Una clase
        // sin medir no puede salir en blanco ni con una estimación: dice «sin medir».
        let entrada = entrada_de_ejemplo();
        let texto = componer_desempeno(&entrada.nombre, Some(&entrada), &como_se_midio());

        let filas: Vec<&str> = texto
            .lines()
            .filter(|l| l.starts_with('|') && !l.contains("---") && !l.contains("Clase de encargo"))
            .collect();
        assert_eq!(filas.len(), entrada.clase.len(), "{texto}");

        for fila in filas {
            // «| clase | nota | inventados | fecha |»: seis trozos al partir por la barra.
            let celdas: Vec<&str> = fila.split('|').collect();
            assert_eq!(
                celdas.len(),
                6,
                "la fila no tiene las cuatro columnas: {fila}"
            );
            let nota = celdas[2].trim();
            assert!(
                nota.chars().any(|c| c.is_ascii_digit()) || nota == SIN_MEDIR,
                "la nota no trae cifra ni dice «{SIN_MEDIR}»: {fila}"
            );
            assert!(
                celdas[4].contains("2026") || celdas[4].contains("2027"),
                "la columna de fecha no trae ninguna fecha: {fila}"
            );
        }
    }

    #[test]
    fn con_entrada_la_tabla_dice_como_se_midio_y_la_escala() {
        let entrada = entrada_de_ejemplo();

        let texto = componer_desempeno(&entrada.nombre, Some(&entrada), &como_se_midio());

        assert!(texto.contains("2026-11-12"), "{texto}");
        assert!(
            texto.contains("NVIDIA GeForce RTX 4070 Ti SUPER"),
            "{texto}"
        );
        assert!(texto.contains("34 capas"), "{texto}");
        assert!(texto.contains("32768 tokens de contexto"), "{texto}");
        assert!(texto.contains("de 0 a 5"), "{texto}");
        assert!(
            texto.contains("| Función acotada | 5 | 0 | 2026-11-12 |"),
            "{texto}"
        );
        assert!(
            texto.contains("| Diagnosticar la causa de un fallo | sin medir |"),
            "{texto}"
        );
        assert!(texto.contains("10,5 tokens por segundo"), "{texto}");
        assert!(!texto.contains("Ojo"), "{texto}");
    }

    #[test]
    fn con_otras_capas_u_otro_contexto_se_avisa() {
        let entrada = entrada_de_ejemplo();

        let otras_capas = componer_desempeno(
            &entrada.nombre,
            Some(&entrada),
            &motor(CapasGpu::Fijas(20), 32768),
        );
        let otro_contexto = componer_desempeno(
            &entrada.nombre,
            Some(&entrada),
            &motor(CapasGpu::Auto, 16384),
        );
        let auto_mismo_contexto = componer_desempeno(
            &entrada.nombre,
            Some(&entrada),
            &motor(CapasGpu::Auto, 32768),
        );

        assert!(otras_capas.contains("Ojo"), "{otras_capas}");
        assert!(otras_capas.contains("20 capas"), "{otras_capas}");
        assert!(otro_contexto.contains("Ojo"), "{otro_contexto}");
        assert!(
            !auto_mismo_contexto.contains("Ojo"),
            "{auto_mismo_contexto}"
        );
    }

    /// Con las mismas capas y otros expertos en la RAM, tampoco está como se midió. En automático no
    /// se sabe cuántos habrá y no se dice nada.
    #[test]
    fn la_guia_avisa_si_los_expertos_no_van_donde_se_midio() {
        let mut entrada = entrada_de_ejemplo();
        entrada.reparto = Some(RepartoMedido {
            expertos_en_cpu: 12,
            ..RepartoMedido::default()
        });
        let con = |expertos: Option<CapasEnCpu>| {
            let mut motor = motor(CapasGpu::Auto, 32768);
            motor.reparto.expertos_en_cpu = expertos;
            componer_desempeno(&entrada.nombre, Some(&entrada), &motor)
        };
        for igual in [None, Some(CapasEnCpu::Auto), Some(CapasEnCpu::Fijas(12))] {
            assert!(!con(igual).contains("Ojo"), "{igual:?}");
        }
        let sin_ninguno = con(Some(CapasEnCpu::Fijas(0)));
        assert!(
            sin_ninguno.contains("las capas en automático, sin nada en la RAM, y 32768 tokens"),
            "{sin_ninguno}"
        );
        let menos = con(Some(CapasEnCpu::Fijas(3)));
        assert!(
            menos.contains("con los expertos de las 3 primeras capas en la RAM, y 32768 tokens"),
            "{menos}"
        );
    }

    #[test]
    fn sin_entrada_dice_que_no_esta_medido_y_no_da_cifras() {
        let texto = componer_desempeno("otro-modelo", None, &como_se_midio());

        assert!(texto.contains("otro-modelo"), "{texto}");
        assert!(texto.contains("no se ha medido"), "{texto}");
        assert!(!texto.contains('|'), "{texto}");
    }

    #[test]
    fn la_entrada_se_busca_por_nombre_y_gana_la_medida_mas_reciente() {
        let vieja = entrada_de_ejemplo();
        let mut nueva = vieja.clone();
        nueva.tarjeta = "otra tarjeta".into();
        nueva.medido_el = "2026-12-01 09:00".into();
        let mut otro = vieja.clone();
        otro.nombre = "otro".into();
        let registro = Registro {
            modelo: vec![vieja.clone(), nueva, otro],
        };

        let elegida = entrada_del_modelo(&registro, &vieja.nombre, None).unwrap();

        assert_eq!(elegida.tarjeta, "otra tarjeta");
        assert!(entrada_del_modelo(&registro, "no-esta", None).is_none());
    }

    #[test]
    fn una_entrada_retirada_no_sale_en_la_guia() {
        let mut retirada = entrada_de_ejemplo();
        retirada.retirado_el = Some("2026-12-01".into());
        let registro = Registro {
            modelo: vec![retirada.clone()],
        };

        assert!(entrada_del_modelo(&registro, &retirada.nombre, None).is_none());
    }

    /// La fila de la tabla por clase de `fila`, entera.
    fn fila_de(tabla: &str, fila: FilaDeDesempeno) -> String {
        let marca = format!("| `{}` |", fila.nombre_corto());
        tabla
            .lines()
            .find(|linea| linea.starts_with(&marca))
            .unwrap_or_else(|| {
                panic!(
                    "sin fila {marca}:
{tabla}"
                )
            })
            .to_string()
    }

    #[test]
    fn la_tabla_por_clase_lista_los_aprobados_con_su_nota_y_marca_quien_atiende() {
        let uno = entrada_de_ejemplo();
        let mut otro = entrada_de_ejemplo();
        otro.nombre = "qwen-coder".into();
        otro.clase[0].nota = Some(3.5);
        let registro = Registro {
            modelo: vec![uno.clone(), otro],
        };

        let tabla = componer_modelos_por_clase(
            &registro,
            |_| true,
            |fila| (fila == FilaDeDesempeno::FuncionAcotada).then(|| uno.nombre.clone()),
            |_, _| true,
        );

        let acotada = fila_de(&tabla, FilaDeDesempeno::FuncionAcotada);
        assert!(
            acotada.contains(&format!("{} (5)", uno.nombre)),
            "{acotada}"
        );
        assert!(acotada.contains("qwen-coder (3,5)"), "{acotada}");
        assert!(tabla.contains("Las notas van de 0 a 5."), "{tabla}");
        assert!(
            acotada.ends_with(&format!("**{}** |", uno.nombre)),
            "{acotada}"
        );
        assert!(!tabla.contains("|||"));
    }

    #[test]
    fn una_clase_sin_notas_lo_dice_y_la_atiende_el_de_por_defecto() {
        let registro = Registro {
            modelo: vec![entrada_de_ejemplo()],
        };

        let tabla = componer_modelos_por_clase(&registro, |_| true, |_| None, |_, _| true);

        let diagnostico = fila_de(&tabla, FilaDeDesempeno::Diagnostico);
        assert!(diagnostico.contains(SIN_NOTAS), "{diagnostico}");
        assert!(
            diagnostico.contains(&format!("**{EL_DE_POR_DEFECTO}**")),
            "{diagnostico}"
        );
    }

    #[test]
    fn ni_los_retirados_ni_los_no_aprobados_salen_en_la_tabla() {
        let mut retirado = entrada_de_ejemplo();
        retirado.retirado_el = Some("2026-11-20".into());
        let mut sin_fichero = entrada_de_ejemplo();
        sin_fichero.nombre = "sin-fichero".into();
        let registro = Registro {
            modelo: vec![retirado, sin_fichero],
        };

        let tabla = componer_modelos_por_clase(
            &registro,
            |entrada| entrada.nombre != "sin-fichero",
            |_| None,
            |_, _| true,
        );

        let acotada = fila_de(&tabla, FilaDeDesempeno::FuncionAcotada);
        assert!(acotada.contains(SIN_NOTAS), "{acotada}");
    }

    #[test]
    fn de_cada_modelo_cuenta_su_medida_mas_reciente() {
        let mut vieja = entrada_de_ejemplo();
        vieja.clase[0].nota = Some(1.0);
        let mut nueva = entrada_de_ejemplo();
        nueva.medido_el = "2026-11-20 10:00".into();
        nueva.clase[0].nota = Some(4.0);
        let registro = Registro {
            modelo: vec![nueva, vieja],
        };

        let tabla = componer_modelos_por_clase(&registro, |_| true, |_| None, |_, _| true);

        let acotada = fila_de(&tabla, FilaDeDesempeno::FuncionAcotada);
        assert!(
            acotada.contains("(4)") && !acotada.contains("(1)"),
            "{acotada}"
        );
    }

    /// Una entrada con nota de fichero limpio y 9 inventados en esa clase, medida con `version`.
    fn con_fichero_limpio(nombre: &str, version: &str) -> EntradaDeModelo {
        let mut entrada = entrada_de_ejemplo();
        entrada.nombre = nombre.into();
        entrada.version_programator = version.into();
        entrada.clase.push(NotaDeClase {
            clase: FilaDeDesempeno::FicheroLimpio,
            nota: None,
            inventados: 9,
            tokens_por_segundo: None,
        });
        entrada
    }

    fn fila_de_fichero_limpio(texto: &str) -> &str {
        let titulo = format!("| {} |", FilaDeDesempeno::FicheroLimpio.titulo());
        texto.lines().find(|l| l.starts_with(&titulo)).unwrap()
    }

    /// Medida con un banco anterior a la 1.4.0, la nota de fichero limpio «no cuenta» (no
    /// «sin medir»), y debajo se dice por qué y que los inventados sí valen.
    #[test]
    fn el_desempeno_de_un_banco_anterior_dice_que_la_nota_no_cuenta() {
        let entrada = con_fichero_limpio("viejo", "1.2.0");

        let texto = componer_desempeno(&entrada.nombre, Some(&entrada), &como_se_midio());

        let fila = fila_de_fichero_limpio(&texto);
        assert!(fila.contains(&format!("| {NO_CUENTA} | 9 |")), "{fila}");
        assert!(!fila.contains(SIN_MEDIR), "{fila}");
        assert!(
            texto.contains(&nota_que_no_cuenta_en_el_desempeno()),
            "{texto}"
        );
        let otra = texto
            .lines()
            .find(|l| l.starts_with(&format!("| {} |", FilaDeDesempeno::FuncionAcotada.titulo())))
            .unwrap();
        assert!(otra.contains("| 5 |"), "{otra}");
    }

    /// La frase de qué es «sin medir» solo sale si alguna fila lo dice.
    #[test]
    fn el_aviso_de_sin_medir_sale_solo_si_alguna_fila_lo_dice() {
        let aviso = "no se pudo medir: no la des por buena";

        let mut medida = entrada_de_ejemplo();
        medida.clase.retain(|c| c.nota.is_some());
        let texto = componer_desempeno(&medida.nombre, Some(&medida), &como_se_midio());
        assert!(!texto.contains(aviso), "{texto}");

        let con_hueco = entrada_de_ejemplo();
        let texto = componer_desempeno(&con_hueco.nombre, Some(&con_hueco), &como_se_midio());
        assert!(texto.contains(aviso), "{texto}");

        let vieja = con_fichero_limpio("viejo", "1.2.0");
        let mut solo_limpio = vieja.clone();
        solo_limpio
            .clase
            .retain(|c| c.clase == FilaDeDesempeno::FicheroLimpio);
        let texto = componer_desempeno(&solo_limpio.nombre, Some(&solo_limpio), &como_se_midio());
        assert!(!texto.contains(aviso), "{texto}");
    }

    #[test]
    fn el_desempeno_de_la_1_4_0_no_dice_que_algo_no_cuente() {
        let entrada = con_fichero_limpio("nuevo", "1.4.0");

        let texto = componer_desempeno(&entrada.nombre, Some(&entrada), &como_se_midio());

        let fila = fila_de_fichero_limpio(&texto);
        assert!(fila.contains(&format!("| {SIN_MEDIR} | 9 |")), "{fila}");
        assert!(!texto.contains(POR_QUE_NO_CUENTA), "{texto}");
    }

    /// La tabla por clase dice debajo qué modelos tienen notas de un banco anterior y por qué
    /// no salen en `fichero-limpio`; solo los de la tabla, y nada si no hay ninguno.
    #[test]
    fn la_tabla_por_clase_dice_que_modelos_no_cuentan_en_fichero_limpio() {
        let registro = Registro {
            modelo: vec![
                con_fichero_limpio("viejo", "1.2.0"),
                con_fichero_limpio("nuevo", "1.4.0"),
                con_fichero_limpio("viejo-sin-fichero", "1.3.0"),
            ],
        };

        let tabla = componer_modelos_por_clase(
            &registro,
            |entrada| entrada.nombre != "viejo-sin-fichero",
            |_| None,
            |_, _| true,
        );

        let nota = tabla
            .lines()
            .find(|l| l.contains(POR_QUE_NO_CUENTA))
            .unwrap();
        assert_eq!(nota, nota_que_no_cuenta_por_clase(&["viejo"]));
        assert!(nota.contains("`fichero-limpio`"), "{nota}");
    }

    #[test]
    fn sin_notas_de_un_banco_anterior_la_tabla_por_clase_no_lo_menciona() {
        let registro = Registro {
            modelo: vec![con_fichero_limpio("nuevo", "1.4.0")],
        };

        let tabla = componer_modelos_por_clase(&registro, |_| true, |_| None, |_, _| true);

        assert!(!tabla.contains(POR_QUE_NO_CUENTA), "{tabla}");
    }

    /// La columna lista todos los modelos medidos, también los que sacan un 0, así que no puede
    /// llamarlos «aprobados».
    #[test]
    fn la_cabecera_dice_modelos_medidos_y_no_aprobados() {
        let mut cero = entrada_de_ejemplo();
        cero.clase[0].nota = Some(0.0);
        let registro = Registro { modelo: vec![cero] };

        let tabla = componer_modelos_por_clase(&registro, |_| true, |_| None, |_, _| true);

        let cabecera = tabla
            .lines()
            .find(|linea| linea.starts_with("| Se escribe |"))
            .unwrap();
        assert!(
            cabecera.contains("| Modelos medidos (nota) |"),
            "{cabecera}"
        );
        assert!(!cabecera.to_lowercase().contains("aprobado"), "{cabecera}");
        let acotada = fila_de(&tabla, FilaDeDesempeno::FuncionAcotada);
        assert!(acotada.contains("(0)"), "{acotada}");
    }

    #[test]
    fn la_tabla_tiene_una_fila_por_clase_con_su_nombre_corto() {
        let tabla =
            componer_modelos_por_clase(&Registro::default(), |_| true, |_| None, |_, _| true);
        for fila in FILAS_DE_DESEMPENO {
            fila_de(&tabla, fila);
        }
    }
}
