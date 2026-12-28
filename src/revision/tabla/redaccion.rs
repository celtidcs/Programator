//! `modelos.md`: la tabla para leerla. Cada texto, en una función de aquí.

use super::filas::DondeCabe;
use super::filtros::{ClaseDeLicencia, NotaDeTarea};
use super::lista::{EnFicheros, ListaDeModelos, MuestreoGuardado};
use super::medido::Medido;
use super::{DeDonde, Equipo, FilaDeLaTabla};
use crate::banco::resultados::decimal;
use crate::concordancia::juntar_con_y;
use crate::motor::compilacion::NumeroDeCompilacion;
use crate::motor::encaje::{trato_de_la_memoria, TratoDeLaMemoria};
use crate::revision::config::ConfigRevision;
use crate::revision::lista::enlace_del_repositorio;
use crate::revision::mensajes::partido_sin_detalle;
use crate::revision::motor_del_equipo::Reconocimiento;
use crate::revision::{BYTES_POR_MIB, DECIMALES_DE_LA_NOTA, LARGO_DE_LA_FECHA};
use crate::unidades::en_gib;

const CABECERA_DE_LA_TABLA: &str = "| Repositorio | Fichero | Tamaño | Dónde cabe | Motor | \
     Parámetros | Contexto | Destaca en | Licencia | Likes | Descargas | Modificado | Lo que midió \
     el banco aquí |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";
/// Lo que sale en una celda cuando Hugging Face no dio el dato.
const SIN_DATO: &str = "?";
/// Los parámetros se dicen en miles de millones, con un decimal.
const PARAMETROS_POR_MIL_MILLONES: f64 = 1e9;
const DECIMALES_DE_LOS_PARAMETROS: usize = 1;
/// El muestreo se dice con dos decimales, como lo publican los autores (`0.95`).
const DECIMALES_DEL_MUESTREO: usize = 2;
/// Los tokens por segundo, con uno.
const DECIMALES_DE_LA_VELOCIDAD: usize = 1;

/// El documento entero. `motor`: la compilación del motor instalado, si se sabe.
pub fn componer(
    grupos: &[(String, Vec<FilaDeLaTabla>)],
    lista: &ListaDeModelos,
    de_donde: &DeDonde,
    equipo: &Equipo,
    motor: Option<NumeroDeCompilacion>,
    config: &ConfigRevision,
) -> String {
    let mut texto = String::from("# Modelos para este equipo\n\n");
    texto += &procedencia_de_la_tabla(lista, de_donde, config);
    texto += &lo_que_cabe(equipo);
    texto += &lo_que_dice_la_columna_del_motor(motor);
    texto += &el_elegido(grupos);
    texto += "\n";
    if grupos.is_empty() {
        texto += "Ningún modelo de las procedencias de `[revision] procedencias` cumple las \
                  condiciones.\n";
    }
    for (base, filas) in grupos {
        texto += &seccion_del_modelo_base(base, filas, config);
    }
    texto
}

/// De dónde salen las cifras y cuándo se pidieron.
fn procedencia_de_la_tabla(
    lista: &ListaDeModelos,
    de_donde: &DeDonde,
    config: &ConfigRevision,
) -> String {
    let dia = dia_y_hora(&lista.hecha_el);
    let mut texto = match de_donde {
        DeDonde::Nueva => format!("Pedida a Hugging Face el {dia}.\n\n"),
        DeDonde::Guardada => format!(
            "Es la tabla guardada del {dia}: se vuelve a pedir a Hugging Face cuando tiene {} días \
             (`[revision] refrescar_tabla_cada_dias`).\n\n",
            config.refrescar_tabla_cada_dias
        ),
        DeDonde::AnteriorPorFallo(causa) => format!(
            "Tocaba pedirla de nuevo, pero no se ha podido ({causa}). Es la tabla guardada del \
             {dia}.\n\n"
        ),
    };
    if !lista.sin_pedir.is_empty() {
        texto += &format!(
            "Está incompleta: se gastó la cuota de consultas sin cuenta de Hugging Face antes de \
             pedir enteras {}. Pídela otra vez dentro de unos minutos.\n\n",
            juntar_con_y(lista.sin_pedir.clone())
        );
    }
    texto += "Todo sale de los datos de Hugging Face (la lista de modelos, el detalle de cada \
              repositorio y el `generation_config.json` de su modelo base), nunca del texto libre \
              de las fichas. Solo entran los GGUF que carga llama.cpp, que se bajan sin cuenta, \
              generan texto y traen una plantilla de chat que admite herramientas. Dónde cabe cada \
              fichero es una estimación por su tamaño; la cifra exacta la da el encaje al \
              descargarlo.\n\n";
    texto += &cuantos_entran(config);
    texto
}

/// Cuántos repositorios entran de cada organización. En la prueba de uso real de la 1.4.0 el
/// modelo por defecto no salía, porque su organización tiene más que el tope, y la tabla no decía
/// que lo hubiera.
fn cuantos_entran(config: &ConfigRevision) -> String {
    format!(
        "De cada organización de `[revision] procedencias` entran como mucho sus {} repositorios \
         con más likes (`[revision] modelos_por_procedencia`). Un modelo que ya uses, aunque el \
         banco lo haya medido, puede no estar aquí por eso: para que entre, sube esa clave.\n\n",
        config.modelos_por_procedencia
    )
}

fn lo_que_cabe(equipo: &Equipo) -> String {
    let Some(en_la_tarjeta) = equipo.en_la_tarjeta_mib else {
        return "No se ha encontrado la tarjeta gráfica, así que no se dice dónde cabe cada \
                fichero.\n\n"
            .to_string();
    };
    let tarjeta = equipo.tarjeta.as_deref().unwrap_or(SIN_DATO);
    let ram = match (equipo.tope_de_ram_mib, equipo.para_los_expertos_mib) {
        (Some(tope), _) => format!(
            "y, con parte en la RAM, hasta {} más (el tope de RAM de `[motor]`)",
            mib(tope)
        ),
        (None, Some(para_los_expertos)) => format!(
            "; un modelo de mezcla de expertos puede dejar hasta {} en la RAM (la del equipo menos \
             `[motor] reserva_ram_mib`); sin `[motor] ram_maxima_mib` no hay tope de RAM, y todo lo \
             demás que no cabe en la tarjeta sale como «en parte en la RAM», también un modelo de \
             expertos si Hugging Face no deja claro que lo es: el reparto exacto se calcula al \
             arrancarlo",
            mib(para_los_expertos)
        ),
        (None, None) => {
            "; sin `[motor] ram_maxima_mib` no hay tope de RAM, y lo que no cabe en la \
                 tarjeta sale como «en parte en la RAM»"
                .to_string()
        }
    };
    format!(
        "Tarjeta: {tarjeta}. Cabe entero un fichero de hasta {} (la VRAM menos el margen de \
         `[motor]` y la reserva de `[revision]`) {ram}.\n\n",
        mib(en_la_tarjeta)
    )
}

/// Qué dice la columna «Motor» y de qué compilación.
fn lo_que_dice_la_columna_del_motor(motor: Option<NumeroDeCompilacion>) -> String {
    match motor {
        Some(compilacion) => format!(
            "La columna «Motor» dice si el motor instalado ({compilacion}) reconoce la \
             arquitectura que da Hugging Face del modelo, según la lista de compilaciones \
             comprobadas con Programator; si no, qué compilación comprobada la reconoce, o que \
             ninguna todavía. Lo que el motor instalado no carga no se elige nunca. El \
             pre-tokenizador solo se sabe con el fichero: se mira antes de descargarlo.\n\n"
        ),
        None => "No se sabe la compilación del motor instalado (sin `[motor] binario`, un motor \
                 que no la dice o una que la lista de compilaciones comprobadas no trae), así que \
                 la columna «Motor» no dice nada.\n\n"
            .to_string(),
    }
}

fn el_elegido(grupos: &[(String, Vec<FilaDeLaTabla>)]) -> String {
    let elegido = grupos
        .iter()
        .flat_map(|(_, filas)| filas)
        .find(|fila| fila.elegido);
    match elegido {
        Some(fila) => format!(
            "El que elegiría: `{}` de {}, marcado con «(elegido)». Es el que la revisión mensual \
             dejaría por defecto con lo que el banco ha medido en esta tarjeta.\n",
            fila.fichero.nombre, fila.modelo.repositorio
        ),
        None => {
            let medidos = grupos
                .iter()
                .flat_map(|(_, filas)| filas)
                .filter(|fila| fila.medido.is_some())
                .count();
            format!(
                "{} Si quieres que pruebe uno, un agente que pueda ordenar revisiones \
                 (`[revision] identidades_que_ordenan`) le escribe a Programator \
                 `modelos: probar <repositorio> <fichero>`.\n",
                super::super::mensajes::sin_elegido_en_la_tabla(medidos)
            )
        }
    }
}

/// Lo que dice la tabla cuando no se pudo leer el `generation_config.json` del modelo base.
const SIN_MUESTREO: &str = "no lo publica, o no se puede leer sin cuenta";

fn seccion_del_modelo_base(base: &str, filas: &[FilaDeLaTabla], config: &ConfigRevision) -> String {
    let mut texto = format!("## {base}\n\n");
    let primera = filas.first().map(|fila| fila.modelo);
    texto += &format!(
        "Muestreo que publica su autor: {}.\n",
        primera
            .and_then(|m| m.muestreo)
            // Hugging Face contesta igual sin fichero y con el repositorio restringido (en las pruebas
            // manuales: Llama 3.1 da 401 sin cuenta), y no se distingue.
            .map_or(SIN_MUESTREO.to_string(), muestreo)
    );
    if let Some(nota) = filas.iter().find_map(|fila| fila.nota) {
        texto += &format!("{}\n", nota_de_tarea(nota));
    }
    texto += "\n";
    texto += CABECERA_DE_LA_TABLA;
    for fila in filas {
        texto += &fila_de_la_tabla(fila, config);
    }
    texto + "\n"
}

fn fila_de_la_tabla(fila: &FilaDeLaTabla, config: &ConfigRevision) -> String {
    let modelo = fila.modelo;
    let elegido = if fila.elegido { " (elegido)" } else { "" };
    format!(
        "| [{}]({}) | {}{elegido} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
        modelo.repositorio,
        enlace_del_repositorio(&config.sitio, &modelo.repositorio),
        fila.fichero.nombre,
        fila.fichero.tamano.map_or(SIN_DATO.to_string(), en_gib),
        donde_con_la_memoria(fila),
        motor(fila.motor),
        parametros(modelo.parametros, modelo.arquitectura.as_deref()),
        modelo
            .contexto
            .map_or(SIN_DATO.to_string(), |c| c.to_string()),
        destaca_en(&fila.destaca_en),
        licencia(fila.licencia, modelo.licencia.as_deref()),
        modelo
            .me_gusta
            .map_or(SIN_DATO.to_string(), |n| n.to_string()),
        modelo
            .descargas
            .map_or(SIN_DATO.to_string(), |n| n.to_string()),
        modelo
            .ultima_modificacion
            .as_deref()
            .and_then(|f| f.get(..LARGO_DE_LA_FECHA))
            .unwrap_or(SIN_DATO),
        fila.medido
            .as_ref()
            .map_or("sin probar".to_string(), medido),
    )
}

/// Lo que dice la celda «Dónde cabe».
pub fn donde(fila: &FilaDeLaTabla) -> String {
    match fila.fichero.en_ficheros() {
        EnFicheros::Uno => donde_cabe(fila.donde),
        EnFicheros::Partido(partes) => format!(
            "{}; partido en {} ficheros",
            donde_cabe(fila.donde),
            partes.len()
        ),
        EnFicheros::Incompleto(que_le_pasa) => {
            format!("no se puede usar: está partido y {que_le_pasa}")
        }
        EnFicheros::SinDetalle(partes) => partido_sin_detalle(partes),
    }
}

fn donde_cabe(donde: Option<DondeCabe>) -> String {
    match donde {
        None => SIN_DATO.to_string(),
        Some(DondeCabe::EnteroEnLaTarjeta) => "entero en la tarjeta".to_string(),
        Some(DondeCabe::ConRam { en_ram_mib }) => format!("con {} en la RAM", mib(en_ram_mib)),
        Some(DondeCabe::EnParteSinTope { en_ram_mib }) => {
            format!("en parte en la RAM ({}, sin tope)", mib(en_ram_mib))
        }
        Some(DondeCabe::NoCabe { falta_mib }) => format!("no cabe: faltan {}", mib(falta_mib)),
    }
}

/// La celda «Dónde cabe» entera: dónde cabe y, si el encaje no calcula como llama.cpp la memoria
/// de la arquitectura del modelo, cómo la calcula.
fn donde_con_la_memoria(fila: &FilaDeLaTabla) -> String {
    let trato = trato_de_la_memoria(fila.modelo.arquitectura.as_deref());
    donde(fila) + nota_de_la_memoria(trato)
}

/// Lo que se añade a «Dónde cabe» según cómo calcula el encaje la memoria de la arquitectura.
pub fn nota_de_la_memoria(trato: TratoDeLaMemoria) -> &'static str {
    match trato {
        TratoDeLaMemoria::Exacto => "",
        TratoDeLaMemoria::DeMas => {
            "; al cargarlo, el encaje calcula de más la memoria de esta arquitectura"
        }
        TratoDeLaMemoria::SinCalcular => {
            "; al cargarlo, el encaje no sabe calcular la memoria de esta arquitectura: con \
             capas_gpu = \"auto\" ajusta las capas llama-server, salvo que se repartan tensores a \
             la CPU"
        }
    }
}

/// Lo que dice la celda «Motor».
pub fn motor(reconocimiento: Option<Reconocimiento>) -> String {
    match reconocimiento {
        None => SIN_DATO.to_string(),
        Some(Reconocimiento::ElInstalado) => "lo carga".to_string(),
        Some(Reconocimiento::OtraCompilacion(compilacion)) => {
            format!("no lo carga; sí la {compilacion}")
        }
        Some(Reconocimiento::Ninguna) => "no lo carga ninguna compilación comprobada".to_string(),
    }
}

fn parametros(parametros: Option<u64>, arquitectura: Option<&str>) -> String {
    let cifra = parametros.map_or(SIN_DATO.to_string(), |p| {
        format!(
            "{} mil millones",
            decimal(
                p as f64 / PARAMETROS_POR_MIL_MILLONES,
                DECIMALES_DE_LOS_PARAMETROS
            )
        )
    });
    match arquitectura {
        Some(arquitectura) => format!("{cifra} ({arquitectura})"),
        None => cifra,
    }
}

pub(crate) fn destaca_en(textos: &[String]) -> String {
    if textos.is_empty() {
        "uso general".to_string()
    } else {
        textos.join(", ")
    }
}

/// Lo que dice la celda «Licencia».
pub fn licencia(clase: ClaseDeLicencia, nombre: Option<&str>) -> String {
    let nombre = nombre.unwrap_or("sin licencia declarada");
    match clase {
        ClaseDeLicencia::Libre => nombre.to_string(),
        ClaseDeLicencia::ConCondiciones => {
            format!("{nombre}: tiene condiciones de uso, léela antes de usarlo")
        }
        ClaseDeLicencia::SinClasificar | ClaseDeLicencia::Excluida => {
            format!("{nombre}: su licencia no está clasificada, compruébala antes de usarlo")
        }
    }
}

fn nota_de_tarea(nota: NotaDeTarea) -> &'static str {
    match nota {
        NotaDeTarea::VeImagenes => "También ve imágenes; Programator no lo usa.",
        NotaDeTarea::EntiendeImagenesOSonido => {
            "También entiende imágenes o sonido; Programator no lo usa."
        }
    }
}

pub(crate) fn muestreo(muestreo: MuestreoGuardado) -> String {
    let mut partes = Vec::new();
    if let Some(t) = muestreo.temperatura {
        partes.push(format!(
            "temperature {}",
            decimal(t, DECIMALES_DEL_MUESTREO)
        ));
    }
    if let Some(k) = muestreo.top_k {
        partes.push(format!("top_k {k}"));
    }
    if let Some(p) = muestreo.top_p {
        partes.push(format!("top_p {}", decimal(p, DECIMALES_DEL_MUESTREO)));
    }
    partes.join(", ")
}

/// Lo que dice la celda «Lo que midió el banco aquí».
pub fn medido(medido: &Medido) -> String {
    let nota =
        |n: Option<f64>| n.map_or(SIN_DATO.to_string(), |n| decimal(n, DECIMALES_DE_LA_NOTA));
    let velocidad = medido.tokens_por_segundo.map_or(SIN_DATO.to_string(), |v| {
        decimal(v, DECIMALES_DE_LA_VELOCIDAD)
    });
    let mut texto = format!(
        "oficio {}, criterio {}, uso {}; {velocidad} tokens/s",
        nota(medido.oficio),
        nota(medido.criterio),
        nota(medido.uso)
    );
    if let Some(dia) = &medido.retirado_el {
        texto += &format!("; retirado el {dia}");
    }
    texto
}

fn mib(cifra: u64) -> String {
    en_gib(cifra.saturating_mul(BYTES_POR_MIB))
}

/// Lo que ocupa `THH:MM` detrás de la fecha en una marca ISO 8601 como `2026-11-28T20:00:00`.
const LARGO_DE_LA_HORA: usize = "T20:00".len();

/// `2026-11-28T20:00:00` como `2026-11-28 20:00`.
pub(crate) fn dia_y_hora(hecha_el: &str) -> String {
    let sin_segundos = hecha_el
        .get(..LARGO_DE_LA_FECHA + LARGO_DE_LA_HORA)
        .unwrap_or(hecha_el);
    sin_segundos.replacen('T', " ", 1)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::tabla::lista::pruebas::{fichero, modelo, partido};
    use crate::revision::tabla::lista::PartesGuardadas;

    fn fila<'a>(
        modelo: &'a super::super::lista::ModeloGuardado,
        donde: Option<DondeCabe>,
    ) -> FilaDeLaTabla<'a> {
        FilaDeLaTabla {
            modelo,
            fichero: &modelo.ficheros[0],
            donde,
            destaca_en: Vec::new(),
            licencia: ClaseDeLicencia::Libre,
            nota: None,
            medido: None,
            motor: None,
            elegido: false,
        }
    }

    /// La celda «Dónde cabe» dice cuándo el encaje calcula de más la memoria de la arquitectura y
    /// cuándo no sabe calcularla; con las demás, nada.
    #[test]
    fn donde_cabe_dice_si_el_encaje_no_calcula_la_memoria_como_el_motor() {
        let mut m = modelo("a/b", vec![fichero("b.gguf", Some("ab"), Some(1))]);
        let con = |m: &super::super::lista::ModeloGuardado| {
            donde_con_la_memoria(&fila(m, Some(DondeCabe::EnteroEnLaTarjeta)))
        };
        for arquitectura in [None, Some("llama"), Some("gemma3"), Some("qwen4exp")] {
            m.arquitectura = arquitectura.map(String::from);
            assert_eq!(con(&m), "entero en la tarjeta", "{arquitectura:?}");
        }
        m.arquitectura = Some("nemotron_h".into());
        assert_eq!(
            con(&m),
            "entero en la tarjeta; al cargarlo, el encaje calcula de más la memoria de esta \
             arquitectura"
        );
        m.arquitectura = Some("kimi-linear".into());
        assert_eq!(
            con(&m),
            "entero en la tarjeta; al cargarlo, el encaje no sabe calcular la memoria de esta \
             arquitectura: con capas_gpu = \"auto\" ajusta las capas llama-server, salvo que se \
             repartan tensores a la CPU"
        );
    }

    #[test]
    fn la_celda_del_motor_dice_quien_reconoce_la_arquitectura() {
        let b2 = crate::revision::motor_del_equipo::pruebas_apoyo::numero("b2");
        assert_eq!(motor(Some(Reconocimiento::ElInstalado)), "lo carga");
        assert_eq!(
            motor(Some(Reconocimiento::OtraCompilacion(b2))),
            "no lo carga; sí la b2"
        );
        assert_eq!(
            motor(Some(Reconocimiento::Ninguna)),
            "no lo carga ninguna compilación comprobada"
        );
        assert_eq!(motor(None), "?");
    }

    /// La tabla lleva la columna «Motor» en cada fila y explica qué dice, con la compilación
    /// instalada, o que no se sabe.
    #[test]
    fn la_tabla_explica_la_columna_del_motor_y_la_rellena() {
        let m = modelo("a/b", vec![fichero("b-Q4_K_M.gguf", Some("ab"), Some(1))]);
        let mut con_motor = fila(&m, Some(DondeCabe::EnteroEnLaTarjeta));
        con_motor.motor = Some(Reconocimiento::Ninguna);
        let lista = ListaDeModelos::default();
        let b1 = crate::revision::motor_del_equipo::pruebas_apoyo::numero("b1");
        let texto = componer(
            &[("base/modelo".to_string(), vec![con_motor])],
            &lista,
            &DeDonde::Nueva,
            &Equipo::default(),
            Some(b1),
            &ConfigRevision::default(),
        );
        assert!(texto.contains("| Dónde cabe | Motor |"), "{texto}");
        assert!(texto.contains("motor instalado (b1)"), "{texto}");
        assert!(
            texto.contains("| entero en la tarjeta | no lo carga ninguna compilación comprobada |"),
            "{texto}"
        );
        let sin_motor = componer(
            &[],
            &lista,
            &DeDonde::Nueva,
            &Equipo::default(),
            None,
            &ConfigRevision::default(),
        );
        assert!(
            sin_motor.contains("No se sabe la compilación del motor instalado"),
            "{sin_motor}"
        );
    }

    #[test]
    fn t5_cada_caso_de_donde_cabe_se_dice_con_su_cifra() {
        let m = modelo("a/b", vec![fichero("b.gguf", Some("ab"), Some(1))]);
        let decir = |d| donde(&fila(&m, d));
        assert_eq!(
            decir(Some(DondeCabe::EnteroEnLaTarjeta)),
            "entero en la tarjeta"
        );
        assert_eq!(
            decir(Some(DondeCabe::ConRam { en_ram_mib: 2048 })),
            "con 2,0 GiB en la RAM"
        );
        assert_eq!(
            decir(Some(DondeCabe::EnParteSinTope { en_ram_mib: 1024 })),
            "en parte en la RAM (1,0 GiB, sin tope)"
        );
        assert_eq!(
            decir(Some(DondeCabe::NoCabe { falta_mib: 512 })),
            "no cabe: faltan 0,5 GiB"
        );
        assert_eq!(decir(None), "?");
    }

    /// La cabecera de la tabla dice cuánta RAM cuenta para los modelos de expertos, solo si la hay.
    #[test]
    fn lo_que_cabe_dice_la_ram_que_cuenta_para_los_expertos() {
        let equipo = |tope, para_los_expertos_mib| Equipo {
            tarjeta: Some("inventada".into()),
            en_la_tarjeta_mib: Some(8 * 1024),
            tope_de_ram_mib: tope,
            para_los_expertos_mib,
        };
        let texto = lo_que_cabe(&equipo(None, Some(12 * 1024)));
        assert!(
            texto.contains("un modelo de mezcla de expertos puede dejar hasta 12,0 GiB en la RAM"),
            "{texto}"
        );
        assert!(texto.contains("todo lo demás que no cabe"), "{texto}");
        assert!(
            texto.contains("también un modelo de expertos si Hugging Face no deja claro que lo es"),
            "{texto}"
        );
        for otro in [equipo(None, None), equipo(Some(1024), Some(12 * 1024))] {
            let texto = lo_que_cabe(&otro);
            assert!(!texto.contains("expertos"), "{texto}");
        }
    }

    #[test]
    fn t4_un_modelo_partido_dice_donde_cabe_o_por_que_no_se_sabe() {
        let dice = |fichero, cabe| donde(&fila(&modelo("a/b", vec![fichero]), cabe));
        let completo = partido(&["b-00001-of-00002.gguf", "b-00002-of-00002.gguf"]);
        assert_eq!(
            dice(completo, Some(DondeCabe::EnteroEnLaTarjeta)),
            "entero en la tarjeta; partido en 2 ficheros"
        );
        assert_eq!(
            dice(partido(&["b-00001-of-00002.gguf"]), None),
            "no se puede usar: está partido y falta la parte 2 de 2"
        );
        let mut antiguo = fichero("b-00001-of-00003.gguf", None, Some(1));
        antiguo.partes = Some(PartesGuardadas::SinDetalle(3));
        let texto = dice(antiguo, None);
        assert!(
            texto.contains("partido en 3 ficheros") && texto.contains("--modelos»"),
            "{texto}"
        );
    }

    #[test]
    fn t3_cada_clase_de_licencia_lleva_su_aviso() {
        assert_eq!(licencia(ClaseDeLicencia::Libre, Some("mit")), "mit");
        assert!(licencia(ClaseDeLicencia::ConCondiciones, Some("gemma")).contains("condiciones"));
        assert!(
            licencia(ClaseDeLicencia::SinClasificar, Some("qwen")).contains("no está clasificada")
        );
        assert!(
            licencia(ClaseDeLicencia::SinClasificar, None).starts_with("sin licencia declarada")
        );
    }

    #[test]
    fn t7_lo_medido_dice_sus_tres_notas_y_su_velocidad() {
        let m = Medido {
            nombre: "x".into(),
            huella_sha256: "h".into(),
            oficio: Some(4.25),
            criterio: None,
            uso: Some(3.0),
            tokens_por_segundo: Some(41.66),
            medido_el: "2026-11-20".into(),
            retirado_el: Some("2026-11-21".into()),
        };
        assert_eq!(
            medido(&m),
            "oficio 4,2, criterio ?, uso 3,0; 41,7 tokens/s; retirado el 2026-11-21"
        );
    }

    #[test]
    fn t8_el_muestreo_se_dice_con_los_parametros_que_publica() {
        let todos = MuestreoGuardado {
            temperatura: Some(1.0),
            top_k: Some(20),
            top_p: Some(0.95),
        };
        assert_eq!(muestreo(todos), "temperature 1,00, top_k 20, top_p 0,95");
    }

    /// Sin elegido, la tabla dice cómo pedir que pruebe uno sin ningún «Para» suelto, que el
    /// canal pondría en minúscula.
    #[test]
    fn sin_elegido_no_lleva_un_para_que_el_canal_cambie() {
        let texto = el_elegido(&[]);
        assert!(texto.contains("`modelos: probar"), "{texto}");
        assert_eq!(crate::protocolo::respuesta::neutralizar_para(&texto), texto);
    }

    #[test]
    fn t4_la_tabla_agrupa_por_modelo_base_y_marca_el_elegido() {
        let m = modelo("a/b", vec![fichero("b-Q4_K_M.gguf", Some("ab"), Some(1))]);
        let mut elegida = fila(&m, Some(DondeCabe::EnteroEnLaTarjeta));
        elegida.elegido = true;
        let lista = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: vec!["nvidia".into()],
            modelos: Vec::new(),
        };
        let texto = componer(
            &[("base/modelo".to_string(), vec![elegida])],
            &lista,
            &DeDonde::Nueva,
            &Equipo::default(),
            None,
            &ConfigRevision::default(),
        );
        assert!(texto.contains("## base/modelo"), "{texto}");
        assert!(texto.contains("b-Q4_K_M.gguf (elegido)"), "{texto}");
        assert!(
            texto.contains("El que elegiría: `b-Q4_K_M.gguf` de a/b"),
            "{texto}"
        );
        assert!(
            texto.contains("Pedida a Hugging Face el 2026-11-28 20:00."),
            "{texto}"
        );
        assert!(texto.contains("pedir enteras nvidia"), "{texto}");
        assert!(texto.contains("nunca del texto libre"), "{texto}");
        assert!(
            texto.contains("entran como mucho sus 15 repositorios con más likes"),
            "{texto}"
        );
    }

    #[test]
    fn t9_la_tabla_que_se_queda_por_un_fallo_lo_dice_con_su_causa() {
        let lista = ListaDeModelos {
            hecha_el: "2026-11-01T08:00:00".into(),
            ..ListaDeModelos::default()
        };
        let texto = componer(
            &[],
            &lista,
            &DeDonde::AnteriorPorFallo("sin red".into()),
            &Equipo::default(),
            None,
            &ConfigRevision::default(),
        );
        assert!(texto.contains("no se ha podido (sin red)"), "{texto}");
        assert!(texto.contains("guardada del 2026-11-01 08:00"), "{texto}");
        assert!(texto.contains("Ninguno marcado"), "{texto}");
    }
}
