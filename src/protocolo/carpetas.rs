//! Dónde vive cada cosa del protocolo dentro de una carpeta de trabajo.
//!
//! Es el único sitio que nombra `.gestor/` y `.gestor/canal/`: son el contrato en disco con los
//! demás agentes del equipo, y escrito a mano en cinco sitios bastaba con que uno cambiara para que
//! Programator mirase en una carpeta y escribiese en otra.

use std::path::{Path, PathBuf};

/// La carpeta de coordinación del equipo, en la raíz de la carpeta de trabajo. La fija el
/// protocolo del canal, el mismo que usa el gestor de agentes.
pub const CARPETA_DEL_GESTOR: &str = ".gestor";

/// La carpeta del canal, dentro de [`CARPETA_DEL_GESTOR`].
pub const CARPETA_DEL_CANAL: &str = "canal";

/// La carpeta de las propuestas de todos los agentes, dentro de [`CARPETA_DEL_GESTOR`]. La fija el
/// mismo protocolo: es donde los demás agentes buscan lo que se les entrega.
pub const CARPETA_DE_CANDIDATOS: &str = "candidatos";

/// Dentro de los candidatos, donde van las propuestas de poda de un buzón ajeno.
pub const CARPETA_DE_LA_PODA: &str = "poda";

/// El fichero del canal con el estado del equipo, que no es el buzón de nadie. Lo fija el
/// protocolo del canal.
pub const FICHERO_DE_ESTADO: &str = "estado.md";

/// La extensión de los buzones del canal. La fija el protocolo del canal: cada buzón es un
/// fichero Markdown.
pub const EXTENSION_DEL_BUZON: &str = ".md";

/// El nombre del fichero del buzón de `identidad` en el canal: su nombre en minúsculas con
/// [`EXTENSION_DEL_BUZON`], como `programator.md`. Es la única regla para componerlo: la usan el
/// canal, para el buzón propio y los ajenos, y el banco, para el de quien encarga.
pub fn nombre_del_buzon_de(identidad: &str) -> String {
    format!("{}{EXTENSION_DEL_BUZON}", identidad.to_lowercase())
}

/// El nombre con que se publica en el canal la guía para los demás agentes. Es un contrato
/// publicado: la nombran las instrucciones que se les dan a los modelos de pago.
pub const NOMBRE_DE_LA_GUIA: &str = "COMO-ENCARGAR-A-PROGRAMATOR.md";

/// La ruta de `nombre` dentro del espacio del agente `agente`, relativa a la carpeta de trabajo y
/// con barras `/` en cualquier sistema: `.gestor/<agente en minúsculas>/<nombre>`. Es como la
/// escriben la guía y la configuración; la ruta absoluta la da `arnes::espacio`.
pub fn en_el_espacio_del_agente(agente: &str, nombre: &str) -> String {
    format!("{CARPETA_DEL_GESTOR}/{}/{nombre}", agente.to_lowercase())
}

/// `<carpeta>/.gestor`.
pub fn carpeta_del_gestor(carpeta: &Path) -> PathBuf {
    carpeta.join(CARPETA_DEL_GESTOR)
}

/// `<carpeta>/.gestor/canal`.
pub fn carpeta_del_canal(carpeta: &Path) -> PathBuf {
    carpeta_del_gestor(carpeta).join(CARPETA_DEL_CANAL)
}

/// La ruta del fichero `nombre` del canal relativa a la carpeta de trabajo, con barras normales
/// en cualquier sistema: `.gestor/canal/<nombre>`. Sale de las mismas constantes que
/// [`carpeta_del_canal`], así que nombra el fichero que el canal lee y escribe. Es la ruta que
/// entiende `leer_fichero`, que resuelve desde la carpeta de trabajo y no desde el canal.
pub fn ruta_legible_en_el_canal(nombre: &str) -> String {
    format!("{CARPETA_DEL_GESTOR}/{CARPETA_DEL_CANAL}/{nombre}")
}

/// La ruta de la guía relativa a la carpeta de trabajo, tal como se le enseña a una persona:
/// `.gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md`, con barras normales en cualquier sistema.
pub fn ruta_legible_de_la_guia() -> String {
    ruta_legible_en_el_canal(NOMBRE_DE_LA_GUIA)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// El buzón va siempre en minúsculas, se escriba como se escriba la identidad: con
    /// `buzon_que_encarga = "Banco"` el banco escribía antes `Banco.md`, y en Linux ese no es el
    /// mismo fichero que `banco.md`.
    #[test]
    fn el_nombre_del_buzon_va_en_minusculas_con_su_extension() {
        assert_eq!(nombre_del_buzon_de("Banco"), "banco.md");
        assert_eq!(nombre_del_buzon_de("programator"), "programator.md");
    }

    #[test]
    fn el_canal_esta_en_la_carpeta_de_siempre() {
        let carpeta = Path::new("proyecto");
        assert_eq!(
            carpeta_del_canal(carpeta),
            carpeta.join(".gestor").join("canal")
        );
    }

    #[test]
    fn la_guia_se_ensena_con_su_ruta_de_siempre() {
        assert_eq!(
            ruta_legible_de_la_guia(),
            ".gestor/canal/COMO-ENCARGAR-A-PROGRAMATOR.md"
        );
    }
}
