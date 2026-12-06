//! Qué parte de una línea va citada: entre comillas angulares, dobles rectas o tipográficas, o
//! entre acentos graves de código en línea.
//!
//! Por qué existe: los informes de los agentes citan a menudo encargos ajenos, como «…la primera
//! línea «Para Programator: módulo de operaciones aritméticas…»». Si una cita contara como encargo,
//! un solo informe que repasa encargos antiguos haría que Programator los atendiera todos de nuevo.
//! Quien cita un encargo cuenta lo que otro pidió: no se lo pide a nadie.
//!
//! La cita se cuenta solo dentro de la línea: una comilla que no se cierra no se arrastra a la
//! siguiente. La marca `>` de markdown no es una cita a estos efectos: `> Para Programator: x` es
//! un encargo, como lo ha sido siempre.
//!
//! Las dos marcas que abren y cierran con el mismo signo, la comilla recta y los acentos graves,
//! solo abren una cita si se cierran después en la misma línea: una comilla recta suelta es a
//! menudo otra cosa (las pulgadas de `Pantalla de 5"`), y no puede hacer ignorar un encargo que
//! va detrás. Los acentos graves van por rachas, como en markdown: una racha de N abre un código
//! que solo cierra otra racha de exactamente N, así que ``` ``Para Programator: x`` ``` es código.
//! Las comillas angulares y tipográficas, que tienen un signo para abrir y otro para cerrar, abren
//! aunque no se cierren.

/// Abre una cita angular; pueden ir anidadas.
const ANGULAR_ABRE: char = '«';
/// Cierra una cita angular.
const ANGULAR_CIERRA: char = '»';
/// Abre una cita tipográfica; pueden ir anidadas.
const TIPOGRAFICA_ABRE: char = '“';
/// Cierra una cita tipográfica.
const TIPOGRAFICA_CIERRA: char = '”';
/// Abre y cierra una cita recta: la misma comilla hace las dos cosas.
const RECTA: char = '"';
/// Abre y cierra el código en línea de markdown. Dentro del código, las comillas son texto.
const CODIGO: char = '`';

/// Cuántas citas hay abiertas en un punto de la línea.
#[derive(Debug, Default, Clone, Copy)]
struct Abiertas {
    angulares: usize,
    tipograficas: usize,
    recta: bool,
    /// La racha de acentos graves que abrió el código en curso, si hay uno abierto.
    codigo: Option<usize>,
}

impl Abiertas {
    /// Si el punto en que se está va dentro de alguna cita.
    fn alguna(self) -> bool {
        self.angulares > 0 || self.tipograficas > 0 || self.recta || self.codigo.is_some()
    }

    /// Lee la marca con que empieza `resto`, lo que queda de la línea, y devuelve cuántos bytes
    /// ocupa: una racha entera de acentos graves o un carácter.
    fn leer(&mut self, resto: &str) -> usize {
        let Some(c) = resto.chars().next() else {
            return 0;
        };
        if c == CODIGO {
            let racha = resto.chars().take_while(|&x| x == CODIGO).count();
            let despues = resto.get(racha..).unwrap_or_default();
            self.codigo = match self.codigo {
                Some(abierta) if abierta == racha => None,
                Some(abierta) => Some(abierta),
                None => hay_racha_de(despues, racha).then_some(racha),
            };
            return racha;
        }
        let largo = c.len_utf8();
        if self.codigo.is_some() {
            return largo;
        }
        match c {
            ANGULAR_ABRE => self.angulares += 1,
            ANGULAR_CIERRA => self.angulares = self.angulares.saturating_sub(1),
            TIPOGRAFICA_ABRE => self.tipograficas += 1,
            TIPOGRAFICA_CIERRA => self.tipograficas = self.tipograficas.saturating_sub(1),
            RECTA if self.recta => self.recta = false,
            RECTA => self.recta = resto.get(largo..).unwrap_or_default().contains(RECTA),
            _ => {}
        }
        largo
    }
}

/// Si `texto` tiene una racha de exactamente `largo` acentos graves: la que cerraría un código
/// abierto por otra igual. Los acentos graves ocupan un byte cada uno.
fn hay_racha_de(texto: &str, largo: usize) -> bool {
    texto
        .split(|c: char| c != CODIGO)
        .any(|racha| racha.len() == largo)
}

/// Si el byte `posicion` de `linea` cae dentro de una cita abierta antes en la misma línea. Una
/// comilla recta o una racha de acentos graves solo abren si se cierran más adelante en la línea.
///
/// `posicion` tiene que ser el comienzo de un carácter, como las que da `match_indices`. Una
/// posición más allá del final cuenta lo abierto en toda la línea.
pub fn esta_citada(linea: &str, posicion: usize) -> bool {
    let hasta = posicion.min(linea.len());
    let mut abiertas = Abiertas::default();
    let mut leido = 0;
    while leido < hasta {
        let avance = abiertas.leer(linea.get(leido..).unwrap_or_default());
        if avance == 0 {
            break;
        }
        leido += avance;
    }
    abiertas.alguna()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Si el primer «Para» de la línea va citado.
    fn para_citado(linea: &str) -> bool {
        esta_citada(linea, linea.find("Para").unwrap())
    }

    #[test]
    fn sin_comillas_nada_va_citado() {
        assert!(!para_citado("Para Programator: x"));
        assert!(!para_citado("13:00 — Para Programator: x"));
    }

    #[test]
    fn cada_clase_de_comilla_cita() {
        assert!(para_citado("Dijo «Para Programator: x»"));
        assert!(para_citado("Dijo \"Para Programator: x\""));
        assert!(para_citado("Dijo “Para Programator: x”"));
        assert!(para_citado("Dijo `Para Programator: x`"));
    }

    #[test]
    fn una_cita_cerrada_ya_no_cuenta() {
        assert!(!para_citado("Dijo «hola». Para Programator: x"));
        assert!(!para_citado("Dijo \"hola\". Para Programator: x"));
        assert!(!para_citado("Usa `x`. Para Programator: x"));
    }

    #[test]
    fn las_angulares_anidadas_siguen_abiertas_hasta_cerrar_todas() {
        assert!(para_citado("«uno «dos» Para Programator: x»"));
        assert!(!para_citado("«uno «dos» tres» Para Programator: x"));
    }

    #[test]
    fn dentro_del_codigo_las_comillas_son_texto() {
        assert!(!para_citado("`\"` Para Programator: x"));
        assert!(!para_citado("`«` Para Programator: x"));
    }

    #[test]
    fn un_cierre_sin_apertura_no_abre_nada() {
        assert!(!para_citado("» ” Para Programator: x"));
    }

    #[test]
    fn la_marca_de_cita_de_markdown_no_cita() {
        assert!(!para_citado("> Para Programator: x"));
    }

    /// Una comilla recta suelta, como la de las pulgadas, no cita lo que va detrás.
    #[test]
    fn una_comilla_recta_que_no_se_cierra_no_cita() {
        assert!(!para_citado("Pantalla de 5\" y algo. Para Programator: x"));
        assert!(!para_citado("Para Programator: x, con 5\" de pantalla"));
    }

    /// Los acentos graves van por rachas: dos abren un código que solo cierran otros dos.
    #[test]
    fn los_acentos_graves_van_por_rachas() {
        assert!(para_citado("``Para Programator: x``"));
        assert!(para_citado("Usa ``a ` Para Programator: x`` ya"));
        assert!(!para_citado("``x`` Para Programator: x"));
        assert!(!para_citado("Un ` suelto. Para Programator: x"));
    }

    #[test]
    fn una_posicion_mas_alla_del_final_mira_la_linea_entera() {
        assert!(esta_citada("«abierta", 1000));
        assert!(!esta_citada("cerrada", 1000));
    }
}
