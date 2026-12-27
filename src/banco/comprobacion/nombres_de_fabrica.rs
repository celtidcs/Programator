//! Los nombres de las fichas que, sin configurar nada, se cambian por otro si en esta máquina solo
//! está el otro: `python3` por `python`.
//!
//! Se resuelven una vez por tanda, buscando en el PATH de las órdenes, sin ejecutar nada. En
//! Windows, `python3` y `python` suelen ser el alias de la Tienda de Microsoft
//! ([`crate::plataforma::alias_de_la_tienda`]): ninguno de esa carpeta cuenta como el programa, y
//! no se lanza nunca.

use std::path::{Path, PathBuf};

use crate::banco::mensajes;
use crate::plataforma::alias_de_la_tienda::{con_el_nombre, ConElNombre};

/// Los nombres de las fichas que, sin configurar nada, se cambian por otro. En Windows, el Python
/// de python.org responde a `python` y no a `python3`: en una máquina Windows 11 de pruebas, el
/// banco sin configurar dejó «pendientes» los encargos de Python hasta poner `python3 = "python"`
/// en `[comprobacion_local.nombres]` (18/12/2026).
pub const NOMBRES_ALTERNATIVOS_DE_FABRICA: [(&str, &str); 1] = [("python3", "python")];

/// Lo que hay en esta máquina con un nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoQueHay {
    /// Nada en el PATH.
    Nada,
    /// Solo el alias de la Tienda de Microsoft, que no se lanza.
    ElAliasDeLaTienda,
    /// Un programa que se puede usar, el primero que encuentra bash con ese nombre.
    UnPrograma,
    /// Un programa que se puede usar, pero detrás de un alias de la Tienda que bash encontraría
    /// antes: se llama por su ruta.
    DetrasDelAlias(PathBuf),
}

/// Lo que hay con el nombre `nombre` en `carpetas`, en su orden, como lo buscaría bash (los
/// ficheros que existen, `existe`, con una de las extensiones del sistema, `en_windows`), saltando
/// los alias de la Tienda.
pub fn lo_que_hay(
    nombre: &str,
    carpetas: &[PathBuf],
    en_windows: bool,
    existe: &dyn Fn(&Path) -> bool,
) -> LoQueHay {
    match con_el_nombre(nombre, carpetas, en_windows, existe) {
        ConElNombre::Nada => LoQueHay::Nada,
        ConElNombre::SoloElAlias(_) => LoQueHay::ElAliasDeLaTienda,
        ConElNombre::ElPrimero(_) => LoQueHay::UnPrograma,
        ConElNombre::DetrasDelAlias(ruta) => LoQueHay::DetrasDelAlias(ruta),
    }
}

/// Las funciones de bash para el nombre de la ficha `en_la_ficha`, que se cambia por `aqui`,
/// sabiendo lo que hay con cada uno:
/// - si `en_la_ficha` es el primer programa con su nombre, ninguna;
/// - si está detrás de un alias de la Tienda, `en_la_ficha` llama a su ruta;
/// - si no, y `aqui` es el primer programa con el suyo, `en_la_ficha` llama a `aqui`;
/// - si no, y `aqui` está detrás de un alias, `en_la_ficha` llama a la ruta de `aqui`;
/// - si no, y `en_la_ficha` es el alias de la Tienda, una función que dice por qué no lo usa y
///   sale con 127, como un programa que no está.
///
/// Además, para `aqui`: si es el alias de la Tienda, lo mismo; si está detrás de uno, llama a su
/// ruta.
pub fn funciones_de_fabrica(
    en_la_ficha: &str,
    aqui: &str,
    con_el_de_la_ficha: &LoQueHay,
    con_el_de_aqui: &LoQueHay,
) -> String {
    let para_la_ficha = match (con_el_de_la_ficha, con_el_de_aqui) {
        (LoQueHay::UnPrograma, _) => String::new(),
        (LoQueHay::DetrasDelAlias(ruta), _) | (_, LoQueHay::DetrasDelAlias(ruta)) => {
            llamar_a_la_ruta(en_la_ficha, ruta)
        }
        (_, LoQueHay::UnPrograma) => format!("{en_la_ficha}() {{ {aqui} \"$@\"; }}\n"),
        (LoQueHay::ElAliasDeLaTienda, _) => sin_el_alias(en_la_ficha),
        (LoQueHay::Nada, _) => String::new(),
    };
    let para_aqui = match con_el_de_aqui {
        LoQueHay::ElAliasDeLaTienda => sin_el_alias(aqui),
        LoQueHay::DetrasDelAlias(ruta) => llamar_a_la_ruta(aqui, ruta),
        LoQueHay::Nada | LoQueHay::UnPrograma => String::new(),
    };
    para_la_ficha + &para_aqui
}

/// La función que llama a `nombre` por su ruta, entre comillas simples y con barras normales,
/// que el bash de Git entiende en Windows.
fn llamar_a_la_ruta(nombre: &str, ruta: &Path) -> String {
    let ruta = ruta
        .display()
        .to_string()
        .replace('\\', "/")
        .replace('\'', r"'\''");
    format!("{nombre}() {{ '{ruta}' \"$@\"; }}\n")
}

/// La función que ocupa el sitio del alias de la Tienda `nombre`: lo dice y sale con 127.
fn sin_el_alias(nombre: &str) -> String {
    let texto = mensajes::mensaje_el_alias_de_la_tienda(nombre).replace('\'', "");
    format!("{nombre}() {{ echo '{texto}' >&2; return 127; }}\n")
}

/// El PATH de las órdenes: el de `entorno`, o si no lo trae, el de `sistema`. En Windows la
/// variable se llama `Path`, y los nombres no distinguen mayúsculas.
pub fn path_de<'a>(
    entorno: impl IntoIterator<Item = (&'a str, &'a str)>,
    sistema: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    path_entre(entorno).or_else(|| path_entre(sistema))
}

/// El valor de la variable PATH, con cualquier mayúscula, entre `variables`.
fn path_entre<'a>(variables: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<String> {
    variables
        .into_iter()
        .find(|(nombre, _)| nombre.eq_ignore_ascii_case("PATH"))
        .map(|(_, valor)| valor.to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::collections::BTreeSet;

    fn existe_en(ficheros: &[&str]) -> impl Fn(&Path) -> bool {
        let ficheros: BTreeSet<PathBuf> = ficheros.iter().map(PathBuf::from).collect();
        move |ruta: &Path| ficheros.contains(ruta)
    }

    /// Se queda con la primera carpeta del PATH que lo tiene, con `.exe` en Windows, y dice si es
    /// el alias.
    #[test]
    fn lo_que_hay_mira_las_carpetas_en_orden() {
        let alias = "/u/AppData/Local/Microsoft/WindowsApps";
        let carpetas = [PathBuf::from(alias), PathBuf::from("/p")];
        let existe = existe_en(&[
            "/u/AppData/Local/Microsoft/WindowsApps/python3.exe",
            "/p/python.exe",
            "/p/python3",
        ]);
        assert_eq!(
            lo_que_hay("python3", &carpetas, true, &existe),
            LoQueHay::DetrasDelAlias(PathBuf::from("/p/python3"))
        );
        assert_eq!(
            lo_que_hay("python3", &carpetas[..1], true, &existe),
            LoQueHay::ElAliasDeLaTienda
        );
        assert_eq!(
            lo_que_hay("python", &carpetas, true, &existe),
            LoQueHay::UnPrograma
        );
        assert_eq!(
            lo_que_hay("python", &carpetas, false, &existe),
            LoQueHay::Nada
        );
        assert_eq!(
            lo_que_hay("python3", &carpetas, false, &existe),
            LoQueHay::UnPrograma
        );
        assert_eq!(lo_que_hay("lua", &carpetas, true, &existe), LoQueHay::Nada);
    }

    /// Cada combinación da las funciones de su caso, y ninguna lanza el alias.
    #[test]
    fn las_funciones_de_cada_caso() {
        use LoQueHay::*;
        assert_eq!(
            funciones_de_fabrica("python3", "python", &UnPrograma, &UnPrograma),
            ""
        );
        assert_eq!(
            funciones_de_fabrica("python3", "python", &UnPrograma, &Nada),
            ""
        );
        assert_eq!(funciones_de_fabrica("python3", "python", &Nada, &Nada), "");
        assert_eq!(
            funciones_de_fabrica("python3", "python", &Nada, &UnPrograma),
            "python3() { python \"$@\"; }\n"
        );
        assert_eq!(
            funciones_de_fabrica("python3", "python", &ElAliasDeLaTienda, &UnPrograma),
            "python3() { python \"$@\"; }\n"
        );
        let solo_alias = funciones_de_fabrica("python3", "python", &ElAliasDeLaTienda, &Nada);
        assert!(solo_alias.starts_with("python3() { echo '"), "{solo_alias}");
        assert!(
            solo_alias.ends_with("' >&2; return 127; }\n"),
            "{solo_alias}"
        );
        let los_dos =
            funciones_de_fabrica("python3", "python", &ElAliasDeLaTienda, &ElAliasDeLaTienda);
        assert_eq!(los_dos.lines().count(), 2, "{los_dos}");
        assert!(
            los_dos.lines().all(|l| l.ends_with("return 127; }")),
            "{los_dos}"
        );
        let detras = DetrasDelAlias(PathBuf::from(r"C:\Program Files\Python313\python.exe"));
        assert_eq!(
            funciones_de_fabrica("python3", "python", &ElAliasDeLaTienda, &detras),
            "python3() { 'C:/Program Files/Python313/python.exe' \"$@\"; }\n\
             python() { 'C:/Program Files/Python313/python.exe' \"$@\"; }\n"
        );
        assert_eq!(
            funciones_de_fabrica("python3", "python", &detras, &UnPrograma),
            "python3() { 'C:/Program Files/Python313/python.exe' \"$@\"; }\n"
        );
        assert_eq!(
            funciones_de_fabrica("python3", "python", &UnPrograma, &detras),
            "python() { 'C:/Program Files/Python313/python.exe' \"$@\"; }\n"
        );
        let con_comilla = DetrasDelAlias(PathBuf::from("/o'k/python3"));
        assert_eq!(
            funciones_de_fabrica("python3", "python", &con_comilla, &Nada),
            "python3() { '/o'\\''k/python3' \"$@\"; }\n"
        );
        let con_python3 =
            funciones_de_fabrica("python3", "python", &UnPrograma, &ElAliasDeLaTienda);
        assert!(
            con_python3.starts_with("python() { echo '"),
            "{con_python3}"
        );
    }

    /// El PATH sale del entorno de las órdenes, con cualquier mayúscula, y si no lo trae, del
    /// sistema.
    #[test]
    fn el_path_del_entorno_o_del_sistema() {
        let entorno = [("Path", "/a"), ("HOME", "/h")];
        let sistema = [("PATH", "/s")];
        assert_eq!(
            path_de(entorno.iter().copied(), sistema.iter().copied()),
            Some("/a".into())
        );
        assert_eq!(
            path_de([("HOME", "/h")].iter().copied(), sistema.iter().copied()),
            Some("/s".into())
        );
        assert_eq!(path_de([].iter().copied(), [].iter().copied()), None);
    }
}
