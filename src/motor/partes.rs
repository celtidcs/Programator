//! Los modelos partidos en varios ficheros: qué nombre lleva cada parte, qué partes forman un
//! juego y si está completo. Puro: decide solo con los nombres, sin tocar el disco.
//!
//! El nombre es el de `llama_split_path`, `PREFIJO-00001-of-00003.gguf`
//! (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama.cpp#L545). A `llama-server` se le
//! pasa la primera parte, y de ella saca el nombre exacto de las demás, en su misma carpeta
//! (`llama_get_list_splits`,
//! https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model-loader.cpp#L85-L108).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::fichero_de_modelo::{con_extension, es_gguf, nombre_sin_extension, EXTENSION};
use crate::concordancia::{juntar_con_y, segun};
use crate::ficheros::{
    huella_de_las_lineas, sin_distinguir_mayusculas, solo_cambian_en_mayusculas,
};

/// Lo que separa el número de la parte del total, en minúsculas como lo escribe
/// `llama_split_path`.
const SEPARADOR_DE_PARTES: &str = "-of-";
/// Las cifras del número de la parte y del total: el `%05d` de `llama_split_path`.
const CIFRAS_DEL_NUMERO_DE_PARTE: usize = 5;
/// La parte que se le pasa al motor, contando desde 1 como en los nombres.
pub const PRIMERA_PARTE: u32 = 1;
/// Cuántas de las partes que faltan se nombran una a una. El nombre de un fichero puede decir que
/// son hasta 99 999: más de una decena no la va a leer nadie, y basta con contarlas.
const PARTES_QUE_SE_NOMBRAN: usize = 10;
/// Lo que separa las carpetas en el nombre de un fichero de un repositorio.
const SEPARADOR_DE_CARPETAS: char = '/';

/// Dice si, al abrir el primer nombre, el sistema de ficheros da el segundo, que es uno de los de la
/// lista. El motor compone el nombre de cada parte con el prefijo de la primera, «-of-» y la extensión
/// en minúsculas: en Windows encuentra también `M-00002-OF-00002.GGUF`.
pub type LoAbre<'f> = &'f dyn Fn(&str, &str) -> bool;

/// Los nombres de un repositorio, o de un sistema como Linux: cada uno abre solo su fichero.
pub fn letra_por_letra(buscado: &str, hallado: &str) -> bool {
    buscado == hallado
}

/// Lo que dice el nombre de una parte. No garantiza que los números tengan sentido: `numero`
/// puede ser 0 o pasar de `total`, y eso lo decide [`Juego`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParteDeModelo<'a> {
    /// La carpeta, con su barra final; vacía si el nombre no lleva carpeta.
    pub carpeta: &'a str,
    /// Lo de delante del número: el nombre del modelo.
    pub prefijo: &'a str,
    /// El número de la parte, desde 1.
    pub numero: u32,
    /// Cuántas partes dice el nombre que hay.
    pub total: u32,
}

impl ParteDeModelo<'_> {
    /// El nombre con que el motor busca la parte `numero` de este mismo juego.
    pub fn nombre_de_la_parte(&self, numero: u32) -> String {
        nombre_de_parte(self.carpeta, self.prefijo, numero, self.total.into())
    }
}

/// En qué tiene que acabar el nombre de la primera parte de un modelo de `total` partes.
pub fn final_de_la_primera_parte(total: u64) -> String {
    nombre_de_parte("", "", PRIMERA_PARTE, total)
}

/// El nombre de una parte, tal como lo escribe `llama_split_path`.
fn nombre_de_parte(carpeta: &str, prefijo: &str, numero: u32, total: u64) -> String {
    let cifras = CIFRAS_DEL_NUMERO_DE_PARTE;
    format!("{carpeta}{prefijo}-{numero:0cifras$}{SEPARADOR_DE_PARTES}{total:0cifras$}.{EXTENSION}")
}

/// Lee `carpeta/PREFIJO-00001-of-00003.gguf`, sin distinguir mayúsculas y con cinco cifras exactas
/// en cada número. Lo que no tiene esa forma, nada.
pub fn leer_parte(fichero: &str) -> Option<ParteDeModelo<'_>> {
    let base = nombre_sin_extension(fichero)?;
    // Las minúsculas ASCII ocupan los mismos bytes: la posición vale en el nombre original.
    let separador = base.to_ascii_lowercase().rfind(SEPARADOR_DE_PARTES)?;
    let total = base.get(separador + SEPARADOR_DE_PARTES.len()..)?;
    let (delante, numero) = base.get(..separador)?.rsplit_once('-')?;
    let (carpeta, prefijo) = separar_la_carpeta(delante);
    Some(ParteDeModelo {
        carpeta,
        prefijo,
        numero: leer_numero(numero)?,
        total: leer_numero(total)?,
    })
}

/// Un número de cinco cifras exactas.
fn leer_numero(texto: &str) -> Option<u32> {
    let son_cifras =
        texto.len() == CIFRAS_DEL_NUMERO_DE_PARTE && texto.bytes().all(|b| b.is_ascii_digit());
    son_cifras.then(|| texto.parse().ok()).flatten()
}

/// La carpeta, con su barra final, y lo que va detrás.
fn separar_la_carpeta(nombre: &str) -> (&str, &str) {
    let corte = nombre
        .rfind(SEPARADOR_DE_CARPETAS)
        .map_or(0, |barra| barra + SEPARADOR_DE_CARPETAS.len_utf8());
    nombre.split_at(corte)
}

/// Si el nombre tiene la forma del de una parte, tengan o no sentido sus números: un fichero así
/// nunca es un modelo entero.
pub fn es_parte(fichero: &str) -> bool {
    leer_parte(fichero).is_some()
}

/// El nombre del modelo al que pertenece un fichero, sin carpeta: el prefijo si es una parte, o el
/// del fichero sin la extensión. Lo que no es un GGUF, nada.
pub fn nombre_del_modelo(fichero: &str) -> Option<&str> {
    match leer_parte(fichero) {
        Some(parte) => Some(parte.prefijo),
        None => nombre_sin_extension(fichero).map(|nombre| separar_la_carpeta(nombre).1),
    }
}

/// Si el modelo de `fichero`, que está en la carpeta, se puede llamar `nombre`: es el único criterio
/// para comparar un nombre que alguien ha escrito con el de un fichero. Las mayúsculas ASCII no cuentan
/// en ningún sistema. Las demás, solo si el sistema abre también `fichero` con ese nombre: si no, son
/// dos modelos distintos.
pub fn se_llama(fichero: &str, nombre: &str, lo_abre: LoAbre) -> bool {
    let Some(suyo) = nombre_del_modelo(fichero) else {
        return false;
    };
    suyo.eq_ignore_ascii_case(nombre)
        || (solo_cambian_en_mayusculas(suyo, nombre)
            && lo_abre(&con_otro_nombre(fichero, suyo, nombre), fichero))
}

/// `fichero` escrito con `nombre`, si no es el suyo y solo el sistema puede decir que lo abre: las
/// mayúsculas ASCII no cuentan.
pub fn escrito_con_el_nombre(fichero: &str, nombre: &str) -> Option<String> {
    let suyo = nombre_del_modelo(fichero)?;
    (!suyo.eq_ignore_ascii_case(nombre)).then(|| con_otro_nombre(fichero, suyo, nombre))
}

/// `fichero`, que es del modelo `suyo`, con otro nombre de modelo y lo demás tal como está.
fn con_otro_nombre(fichero: &str, suyo: &str, nombre: &str) -> String {
    let (carpeta, base) = separar_la_carpeta(fichero);
    let detras = base.strip_prefix(suyo).unwrap_or_default();
    format!("{carpeta}{nombre}{detras}")
}

/// La huella de un modelo partido en dos o más ficheros: la de las huellas de sus partes, por orden
/// de número y en minúsculas, una por línea. Queda escrita en los registros de modelos: si cambia la
/// forma, lo medido deja de encontrarse.
pub fn huella_del_conjunto<T: AsRef<str>>(huellas: &[T]) -> String {
    let en_minusculas = huellas
        .iter()
        .map(|huella| huella.as_ref().to_ascii_lowercase());
    let en_minusculas: Vec<String> = en_minusculas.collect();
    let lineas: Vec<&str> = en_minusculas.iter().map(String::as_str).collect();
    huella_de_las_lineas(&lineas)
}

/// El modelo al que se refieren las cifras que el banco guardó con el nombre `medido`. Hasta la 1.7.1
/// cada parte pasaba por un modelo: si el partido solo tiene una, las cifras son las del modelo; si
/// tiene más, son las de un trozo y no valen, y entonces no hay nombre.
pub fn modelo_de_lo_medido(medido: &str) -> Option<String> {
    match leer_parte(&con_extension(medido)) {
        Some(parte) if parte.total > PRIMERA_PARTE => None,
        Some(parte) => Some(parte.prefijo.to_string()),
        None => Some(medido.to_string()),
    }
}

/// Un fichero de un juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Parte<'a> {
    numero: u32,
    fichero: &'a str,
    /// El motor lo encuentra al buscar la parte `numero`.
    vale: bool,
}

/// Las partes con el mismo prefijo, la misma carpeta y el mismo total.
///
/// El motor compone el nombre de cada parte a partir del de la primera: dos prefijos son el mismo solo
/// si el sistema de ficheros abre con uno los ficheros del otro ([`LoAbre`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Juego<'a> {
    carpeta: &'a str,
    prefijo: &'a str,
    total: u32,
    /// Por orden de número.
    partes: Vec<Parte<'a>>,
}

/// Un fichero que sería una de las partes que faltan si se llamara como la busca el motor: solo
/// cambian las mayúsculas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalEscrito<'a> {
    numero: u32,
    pub se_llama: &'a str,
    pub tiene_que_llamarse: String,
}

impl<'a> Juego<'a> {
    /// Si tiene más de una parte. Con una sola, ese fichero es el modelo entero.
    pub fn esta_partido(&self) -> bool {
        self.total > PRIMERA_PARTE
    }

    /// El nombre del modelo: el prefijo, sin carpeta ni número de parte.
    pub fn nombre(&self) -> &'a str {
        self.prefijo
    }

    /// Si el juego se puede llamar `nombre` ([`se_llama`]).
    pub fn se_llama(&self, nombre: &str, lo_abre: LoAbre) -> bool {
        self.ficheros()
            .any(|fichero| se_llama(fichero, nombre, lo_abre))
    }

    /// Cuántas partes dicen los nombres que hay.
    pub fn total(&self) -> u32 {
        self.total
    }

    /// Los ficheros del juego, por orden de número, incluidos los que sobran.
    pub fn ficheros(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.partes.iter().map(|parte| parte.fichero)
    }

    /// El nombre con que el motor busca la parte `numero`, esté o no.
    pub fn nombre_de_la_parte(&self, numero: u32) -> String {
        nombre_de_parte(self.carpeta, self.prefijo, numero, self.total.into())
    }

    /// El fichero que se le pasa al motor, esté o no.
    pub fn primera_parte(&self) -> String {
        self.nombre_de_la_parte(PRIMERA_PARTE)
    }

    /// Los números de las partes que faltan, por orden. Pueden ser decenas de miles: para
    /// contárselo a una persona está [`Juego::texto_de_las_que_faltan`].
    pub fn partes_que_faltan(&self) -> Vec<u32> {
        let estan = self.partes_que_estan();
        self.las_que_no_estan(&estan).collect()
    }

    /// La primera parte que falta, si falta alguna, sin contar las que solo están mal escritas.
    pub fn primera_que_falta(&self) -> Option<u32> {
        let estan = self.partes_que_estan_o_mal_escritas();
        let primera = self.las_que_no_estan(&estan).next();
        primera
    }

    /// Qué partes faltan, como se le dice a una persona: las primeras por su número y las demás
    /// contadas. Las que solo están mal escritas no cuentan: están en [`Juego::mal_escritos`]. Nada
    /// si no falta ninguna.
    pub fn texto_de_las_que_faltan(&self) -> Option<String> {
        let estan = self.partes_que_estan_o_mal_escritas();
        let faltan = (self.total as usize).saturating_sub(estan.len());
        if faltan == 0 {
            return None;
        }
        let mut nombradas: Vec<String> = self
            .las_que_no_estan(&estan)
            .take(PARTES_QUE_SE_NOMBRAN)
            .map(|numero| numero.to_string())
            .collect();
        let sin_nombrar = faltan - nombradas.len();
        if sin_nombrar > 0 {
            nombradas.push(format!("{sin_nombrar} más,"));
        }
        Some(format!(
            "{} {} de {}",
            segun(faltan, "falta la parte", "faltan las partes"),
            juntar_con_y(nombradas),
            self.total
        ))
    }

    /// Los números de las partes que el motor encontraría.
    fn partes_que_estan(&self) -> BTreeSet<u32> {
        self.partes
            .iter()
            .filter(|parte| parte.vale)
            .map(|parte| parte.numero)
            .collect()
    }

    /// Los ficheros que sobran solo por sus mayúsculas, uno por cada parte que falta, por orden.
    pub fn mal_escritos(&self) -> Vec<MalEscrito<'a>> {
        let mut vistas = self.partes_que_estan();
        self.partes
            .iter()
            .filter(|parte| self.esta_mal_escrita(parte) && vistas.insert(parte.numero))
            .map(|parte| MalEscrito {
                numero: parte.numero,
                se_llama: parte.fichero,
                tiene_que_llamarse: self.nombre_de_la_parte(parte.numero),
            })
            .collect()
    }

    fn partes_que_estan_o_mal_escritas(&self) -> BTreeSet<u32> {
        let mal_escritas = self.mal_escritos().into_iter().map(|parte| parte.numero);
        self.partes_que_estan()
            .into_iter()
            .chain(mal_escritas)
            .collect()
    }

    fn las_que_no_estan<'b>(&self, estan: &'b BTreeSet<u32>) -> impl Iterator<Item = u32> + 'b {
        (PRIMERA_PARTE..=self.total).filter(move |numero| !estan.contains(numero))
    }

    /// Los ficheros que el motor no usaría: con un número imposible, repetidos o con un nombre con el
    /// que no los encuentra.
    pub fn ficheros_que_sobran(&self) -> Vec<&'a str> {
        let mut vistos = BTreeSet::new();
        self.partes
            .iter()
            .filter(|parte| !(parte.vale && vistos.insert(parte.numero)))
            .map(|parte| parte.fichero)
            .collect()
    }

    /// Si están las partes de la 1 a la última, una vez cada una y sin nada de más.
    pub fn esta_completo(&self) -> bool {
        self.partes_que_estan().len() == self.total as usize
            && self.ficheros_que_sobran().is_empty()
    }

    /// Si `fichero`, que es del juego, es el que abre el motor al cargar el modelo.
    pub fn es_la_primera_parte(&self, fichero: &str) -> bool {
        self.partes
            .iter()
            .any(|parte| parte.vale && parte.numero == PRIMERA_PARTE && parte.fichero == fichero)
    }

    fn esta_mal_escrita(&self, parte: &Parte) -> bool {
        self.puede_ser(parte.numero)
            && self
                .nombre_de_la_parte(parte.numero)
                .eq_ignore_ascii_case(parte.fichero)
    }

    /// Si puede haber una parte `numero`. Sin prefijo no hay nombre con que elegir ni medir el modelo,
    /// aunque el motor lo cargaría si la ruta lleva carpeta.
    fn puede_ser(&self, numero: u32) -> bool {
        !self.prefijo.is_empty() && (PRIMERA_PARTE..=self.total).contains(&numero)
    }

    /// Si los ficheros de `otro` son de este juego, aunque su prefijo esté escrito de otra manera.
    fn es_el_mismo_que(&self, otro: &Juego, lo_abre: LoAbre) -> bool {
        self.carpeta == otro.carpeta
            && self.total == otro.total
            && otro
                .partes
                .iter()
                .any(|parte| lo_abre(&self.nombre_de_la_parte(parte.numero), parte.fichero))
    }

    fn mirar_cuales_valen(&mut self, lo_abre: LoAbre) {
        let mut partes = std::mem::take(&mut self.partes);
        self.prefijo = prefijo_de_la_primera(&partes).unwrap_or(self.prefijo);
        for parte in &mut partes {
            parte.vale = self.puede_ser(parte.numero)
                && lo_abre(&self.nombre_de_la_parte(parte.numero), parte.fichero);
        }
        partes.sort_unstable();
        self.partes = partes;
    }
}

/// Los modelos que salen de una lista de ficheros.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelosAgrupados<'a> {
    /// Los GGUF que no son parte de nada, en el orden de la lista.
    pub enteros: Vec<&'a str>,
    /// Los juegos, completos o no, ordenados por carpeta, prefijo y total.
    pub juegos: Vec<Juego<'a>>,
}

impl<'a> ModelosAgrupados<'a> {
    /// Los juegos que se llaman como un fichero entero de su misma carpeta ([`se_llama`]), con ese
    /// fichero: manda el entero.
    pub fn juegos_con_su_entero(&self, lo_abre: LoAbre) -> Vec<(&Juego<'a>, &'a str)> {
        let mut por_nombre: HashMap<String, Vec<&'a str>> = HashMap::new();
        for entero in &self.enteros {
            if let Some(nombre) = nombre_sin_extension(entero) {
                por_nombre
                    .entry(sin_distinguir_mayusculas(nombre))
                    .or_default()
                    .push(entero);
            }
        }
        self.juegos
            .iter()
            .filter_map(|juego| {
                let nombre = format!("{}{}", juego.carpeta, juego.prefijo);
                // De dos que solo cambian en las mayúsculas, el primero de la lista.
                let entero = por_nombre
                    .get(&sin_distinguir_mayusculas(&nombre))?
                    .iter()
                    .find(|entero| se_llama(entero, juego.prefijo, lo_abre))?;
                Some((juego, *entero))
            })
            .collect()
    }
}

/// El prefijo de la primera parte: si las demás lo llevan escrito de otra manera, el modelo se llama
/// como ella, que es la que se le da al motor.
fn prefijo_de_la_primera<'a>(partes: &[Parte<'a>]) -> Option<&'a str> {
    let primera = partes.iter().find(|parte| parte.numero == PRIMERA_PARTE)?;
    Some(leer_parte(primera.fichero)?.prefijo)
}

/// Separa los modelos enteros de los partidos y junta las partes de cada juego. Lo que no es un
/// GGUF no cuenta. Los nombres se comparan letra por letra, como en un repositorio de Hugging Face; los
/// de una carpeta de este equipo van por [`agrupar_con`].
pub fn agrupar<'a>(ficheros: impl IntoIterator<Item = &'a str>) -> ModelosAgrupados<'a> {
    agrupar_con(ficheros, &letra_por_letra)
}

/// Lo de [`agrupar`], con los nombres como los abre el sistema de ficheros en que están.
pub fn agrupar_con<'a>(
    ficheros: impl IntoIterator<Item = &'a str>,
    lo_abre: LoAbre,
) -> ModelosAgrupados<'a> {
    let mut enteros = Vec::new();
    let mut por_prefijo: BTreeMap<(&str, &str, u32), Vec<Parte>> = BTreeMap::new();
    for fichero in ficheros {
        if let Some(parte) = leer_parte(fichero) {
            por_prefijo
                .entry((parte.carpeta, parte.prefijo, parte.total))
                .or_default()
                .push(Parte {
                    numero: parte.numero,
                    fichero,
                    vale: false,
                });
        } else if es_gguf(fichero) {
            enteros.push(fichero);
        }
    }
    let mut juegos: Vec<Juego> = Vec::new();
    for ((carpeta, prefijo, total), partes) in por_prefijo {
        let nuevo = Juego {
            carpeta,
            prefijo,
            total,
            partes,
        };
        match juegos
            .iter_mut()
            .find(|juego| juego.es_el_mismo_que(&nuevo, lo_abre))
        {
            Some(juego) => juego.partes.extend(nuevo.partes),
            None => juegos.push(nuevo),
        }
    }
    for juego in &mut juegos {
        juego.mirar_cuales_valen(lo_abre);
    }
    ModelosAgrupados { enteros, juegos }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El único juego que sale de `ficheros`.
    fn el_juego<'a>(ficheros: &[&'a str]) -> Juego<'a> {
        let modelos = agrupar(ficheros.iter().copied());
        assert_eq!(modelos.juegos.len(), 1, "{modelos:?}");
        assert_eq!(modelos.enteros, Vec::<&str>::new());
        modelos.juegos[0].clone()
    }

    #[test]
    fn el_nombre_de_una_parte_da_carpeta_prefijo_numero_y_total() {
        assert_eq!(
            leer_parte("UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M-00002-of-00003.gguf"),
            Some(ParteDeModelo {
                carpeta: "UD-Q4_K_M/",
                prefijo: "Qwen4-35B-A3B-UD-Q4_K_M",
                numero: 2,
                total: 3,
            })
        );
    }

    #[test]
    fn el_prefijo_puede_llevar_el_separador_de_las_partes() {
        assert_eq!(
            leer_parte("Best-of-5-00001-of-00002.gguf"),
            Some(ParteDeModelo {
                carpeta: "",
                prefijo: "Best-of-5",
                numero: 1,
                total: 2,
            })
        );
    }

    #[test]
    fn el_final_de_la_primera_parte_es_el_que_busca_el_motor() {
        assert_eq!(final_de_la_primera_parte(2), "-00001-of-00002.gguf");
    }

    #[test]
    fn solo_es_una_parte_con_cinco_cifras_exactas_en_los_dos_numeros() {
        assert!(es_parte("m-00001-of-00002.gguf"));
        for nombre in [
            "m.gguf",
            "m-1-of-2.gguf",
            "m-0001-of-00002.gguf",
            "m-000001-of-00002.gguf",
            "m-00001-of-0002.gguf",
            "m-00001-of-000002.gguf",
            "m-0000a-of-00002.gguf",
            "m-+0001-of-00002.gguf",
            "m-00001-of-00002.bin",
            "m-00001-of-00002.gguf.parcial",
            "m-00001-of-00002-Q4.gguf",
            "00001-of-00002.gguf",
            "m-0000ñ-of-00002.gguf",
        ] {
            assert!(!es_parte(nombre), "{nombre}");
        }
    }

    #[test]
    fn las_mayusculas_no_esconden_una_parte_y_el_prefijo_conserva_las_suyas() {
        let parte = leer_parte("Ñandú-00001-OF-00002.GGUF").unwrap();
        assert_eq!((parte.prefijo, parte.numero), ("Ñandú", 1));
    }

    #[test]
    fn de_la_1_a_la_ultima_una_vez_cada_una_es_un_juego_completo() {
        let juego = el_juego(&[
            "c/m-00003-of-00003.gguf",
            "c/m-00001-of-00003.gguf",
            "c/m-00002-of-00003.gguf",
        ]);
        assert!(juego.esta_completo());
        assert_eq!(juego.nombre(), "m");
        assert_eq!(juego.total(), 3);
        assert_eq!(juego.primera_parte(), "c/m-00001-of-00003.gguf");
        assert_eq!(
            juego.ficheros().collect::<Vec<_>>(),
            [
                "c/m-00001-of-00003.gguf",
                "c/m-00002-of-00003.gguf",
                "c/m-00003-of-00003.gguf"
            ],
            "por orden de número"
        );
    }

    #[test]
    fn un_juego_de_una_sola_parte_esta_completo() {
        assert!(el_juego(&["m-00001-of-00001.gguf"]).esta_completo());
    }

    #[test]
    fn de_un_juego_incompleto_se_sabe_que_partes_faltan() {
        let juego = el_juego(&["m-00002-of-00004.gguf", "m-00004-of-00004.gguf"]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.partes_que_faltan(), [1, 3]);
        assert_eq!(juego.nombre_de_la_parte(3), "m-00003-of-00004.gguf");
        assert_eq!(juego.primera_parte(), "m-00001-of-00004.gguf");
        assert_eq!(juego.ficheros_que_sobran(), Vec::<&str>::new());
    }

    #[test]
    fn las_partes_que_faltan_se_nombran_hasta_un_tope_y_las_demas_se_cuentan() {
        for (ficheros, texto) in [
            (vec!["m-00001-of-00001.gguf"], None),
            (vec!["m-00000-of-00000.gguf"], None),
            (vec!["m-00001-of-00002.gguf"], Some("falta la parte 2 de 2")),
            (
                vec!["m-00002-of-00004.gguf", "m-00004-of-00004.gguf"],
                Some("faltan las partes 1 y 3 de 4"),
            ),
            (
                vec!["m-00001-of-00011.gguf"],
                Some("faltan las partes 2, 3, 4, 5, 6, 7, 8, 9, 10 y 11 de 11"),
            ),
            (
                vec!["m-00001-of-00012.gguf"],
                Some("faltan las partes 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 y 1 más, de 12"),
            ),
            (
                vec!["m-00003-of-99999.gguf"],
                Some("faltan las partes 1, 2, 4, 5, 6, 7, 8, 9, 10, 11 y 99988 más, de 99999"),
            ),
        ] {
            let juego = el_juego(&ficheros);
            assert_eq!(
                juego.texto_de_las_que_faltan().as_deref(),
                texto,
                "{ficheros:?}"
            );
        }
    }

    #[test]
    fn un_total_de_cero_no_es_nunca_un_juego_completo() {
        let juego = el_juego(&["m-00000-of-00000.gguf"]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.partes_que_faltan(), Vec::<u32>::new());
        assert_eq!(juego.ficheros_que_sobran(), ["m-00000-of-00000.gguf"]);
    }

    #[test]
    fn una_parte_cero_o_mayor_que_el_total_sobra() {
        let juego = el_juego(&[
            "m-00000-of-00002.gguf",
            "m-00001-of-00002.gguf",
            "m-00002-of-00002.gguf",
            "m-00003-of-00002.gguf",
        ]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.partes_que_faltan(), Vec::<u32>::new());
        assert_eq!(
            juego.ficheros_que_sobran(),
            ["m-00000-of-00002.gguf", "m-00003-of-00002.gguf"]
        );
    }

    #[test]
    fn una_parte_repetida_sobra() {
        let juego = el_juego(&[
            "m-00001-of-00002.gguf",
            "m-00002-of-00002.gguf",
            "m-00002-of-00002.gguf",
        ]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.ficheros_que_sobran(), ["m-00002-of-00002.gguf"]);
    }

    /// El motor busca `m-00002-of-00002.gguf`, letra por letra.
    #[test]
    fn una_parte_que_el_motor_no_encontraria_falta_y_sobra() {
        let juego = el_juego(&["m-00001-of-00002.gguf", "m-00002-of-00002.GGUF"]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.partes_que_faltan(), [2]);
        assert_eq!(juego.ficheros_que_sobran(), ["m-00002-of-00002.GGUF"]);
    }

    /// Lo mal escrito se dice aparte: la misma parte no puede faltar y sobrar a la vez.
    #[test]
    fn una_parte_con_otras_mayusculas_esta_mal_escrita_y_no_falta() {
        let juego = el_juego(&[
            "m-00001-of-00004.gguf",
            "m-00001-of-00004.GGUF",
            "m-00002-OF-00004.gguf",
            "m-00002-of-00004.GGUF",
            "m-00005-of-00004.GGUF",
        ]);
        let mal_escritos: Vec<(&str, String)> = juego
            .mal_escritos()
            .into_iter()
            .map(|parte| (parte.se_llama, parte.tiene_que_llamarse))
            .collect();
        // De la 1 ya hay una buena, y la 5 no es de este juego.
        assert_eq!(
            mal_escritos,
            [("m-00002-OF-00004.gguf", "m-00002-of-00004.gguf".to_string())]
        );
        assert_eq!(juego.primera_que_falta(), Some(3));
        assert_eq!(
            juego.texto_de_las_que_faltan().as_deref(),
            Some("faltan las partes 3 y 4 de 4")
        );
    }

    /// En Windows el motor abre `m-00002-of-00002.gguf` aunque el fichero acabe en `.GGUF`, y también
    /// aunque el prefijo tenga otras mayúsculas, sean o no ASCII.
    #[test]
    fn donde_el_sistema_abre_el_fichero_con_otro_nombre_el_juego_esta_completo() {
        let ficheros = ["ÑU-00002-OF-00002.GGUF", "ñu-00001-of-00002.gguf"];
        let como_windows = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        for ficheros in [ficheros, [ficheros[1], ficheros[0]]] {
            let modelos = agrupar_con(ficheros, &como_windows);
            let [juego] = &modelos.juegos[..] else {
                panic!("{modelos:?}");
            };
            assert!(juego.esta_completo());
            assert!(juego.mal_escritos().is_empty());
            assert_eq!(juego.nombre_de_la_parte(1), "ñu-00001-of-00002.gguf");
            assert!(juego.es_la_primera_parte("ñu-00001-of-00002.gguf"));
            assert!(!juego.es_la_primera_parte("ÑU-00002-OF-00002.GGUF"));
        }
        assert_eq!(agrupar(ficheros).juegos.len(), 2);
    }

    #[test]
    fn sin_prefijo_no_hay_juego_que_valga() {
        let juego = el_juego(&["-00001-of-00001.gguf"]);
        assert!(!juego.esta_completo());
        assert_eq!(juego.partes_que_faltan(), [1]);
    }

    #[test]
    fn el_mismo_prefijo_con_otro_total_o_en_otra_carpeta_es_otro_juego() {
        let modelos = agrupar([
            "m-00001-of-00002.gguf",
            "m-00002-of-00003.gguf",
            "a/m-00002-of-00002.gguf",
            "M-00002-of-00002.gguf",
        ]);
        let vistos: Vec<(String, bool)> = modelos
            .juegos
            .iter()
            .map(|juego| (juego.primera_parte(), juego.esta_completo()))
            .collect();
        assert_eq!(
            vistos,
            [
                ("M-00001-of-00002.gguf".to_string(), false),
                ("m-00001-of-00002.gguf".to_string(), false),
                ("m-00001-of-00003.gguf".to_string(), false),
                ("a/m-00001-of-00002.gguf".to_string(), false),
            ]
        );
    }

    #[test]
    fn los_enteros_van_aparte_y_lo_que_no_es_un_gguf_no_cuenta() {
        let modelos = agrupar(["b.gguf", "leeme.txt", "m-00001-of-00001.gguf", "a.GGUF"]);
        assert_eq!(modelos.enteros, ["b.gguf", "a.GGUF"]);
        assert_eq!(modelos.juegos.len(), 1);
        assert!(modelos.juegos_con_su_entero(&letra_por_letra).is_empty());
    }

    #[test]
    fn el_entero_y_el_juego_con_el_mismo_nombre_se_reconocen_en_la_misma_carpeta() {
        let modelos = agrupar([
            "a/m.gguf",
            "M.gguf",
            "m-00001-of-00002.gguf",
            "b/m-00001-of-00002.gguf",
        ]);
        let iguales: Vec<(String, &str)> = modelos
            .juegos_con_su_entero(&letra_por_letra)
            .iter()
            .map(|(juego, entero)| (juego.primera_parte(), *entero))
            .collect();
        assert_eq!(iguales, [("m-00001-of-00002.gguf".to_string(), "M.gguf")]);
    }

    /// En Linux caben los dos en la misma carpeta.
    #[test]
    fn de_dos_enteros_que_solo_cambian_en_las_mayusculas_vale_el_primero() {
        let modelos = agrupar(["M.gguf", "m.gguf", "m-00001-of-00002.gguf"]);
        let enteros: Vec<&str> = modelos
            .juegos_con_su_entero(&letra_por_letra)
            .iter()
            .map(|(_, entero)| *entero)
            .collect();
        assert_eq!(enteros, ["M.gguf"]);
    }

    #[test]
    fn el_nombre_del_modelo_no_lleva_carpeta_ni_numero_de_parte() {
        for (fichero, nombre) in [
            ("a/m-Q4-00002-of-00002.gguf", Some("m-Q4")),
            ("a/m-Q4.GGUF", Some("m-Q4")),
            ("m-Q4.txt", None),
        ] {
            assert_eq!(nombre_del_modelo(fichero), nombre, "{fichero}");
        }
    }

    #[test]
    fn la_huella_del_conjunto_no_depende_de_las_mayusculas_y_si_del_orden() {
        let huella = huella_del_conjunto(&["aB", "c"]);
        assert_eq!(huella, huella_del_conjunto(&["ab", "C"]));
        assert_ne!(huella, huella_del_conjunto(&["c", "ab"]));
    }

    #[test]
    fn lo_medido_con_una_parte_solo_vale_si_era_el_modelo_entero() {
        let casos = [
            ("Qwen2.5-Q4_K_M", Some("Qwen2.5-Q4_K_M")),
            ("m-00001-of-00001", Some("m")),
            ("m-00001-of-00002", None),
            ("m-00002-of-00002", None),
        ];
        for (medido, modelo) in casos {
            assert_eq!(modelo_de_lo_medido(medido).as_deref(), modelo, "{medido}");
        }
    }
}
