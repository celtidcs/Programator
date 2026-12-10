//! Dobles de prueba que comparten varios módulos de la revisión: una fuente de descarga que siempre
//! da el mismo contenido, un disco que nunca se llena y un Hugging Face de mentira. Solo existe en
//! las pruebas.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use super::catalogo::{
    leer_detalle, CatalogoDeModelos, DetalleDeRepositorio, FicheroDelRepositorio, Pagina, Respuesta,
};
use super::descarga::{Apertura, Fuente};
use crate::error::{Error, Resultado};

/// Un gibibyte en bytes, para escribir tamaños de modelo y de tarjeta de un vistazo.
pub const GIB: u64 = 1024 * crate::unidades::BYTES_POR_MIB;

/// La tarjeta de las pruebas: una real, con su nombre tal como lo da el sistema.
pub const TARJETA: &str = "NVIDIA GeForce RTX 4070 Ti SUPER";

/// Lo que da [`FuenteFija`].
pub const CONTENIDO_DE_LA_FUENTE_FIJA: &[u8] = b"un modelo";

/// Una fuente que da siempre [`CONTENIDO_DE_LA_FUENTE_FIJA`] entero, sin reanudar.
pub struct FuenteFija;

impl Fuente for FuenteFija {
    fn abrir(&self, _: u64) -> Resultado<Apertura> {
        Ok(Apertura {
            reanuda: false,
            lector: Box::new(CONTENIDO_DE_LA_FUENTE_FIJA),
        })
    }

    fn principio(&self, bytes: u64) -> Resultado<Box<dyn std::io::Read>> {
        use std::io::Read;
        Ok(Box::new(CONTENIDO_DE_LA_FUENTE_FIJA.take(bytes)))
    }
}

/// Una fuente que da siempre `contenido` (en las pruebas, la cabecera de un GGUF de juguete) y
/// cuenta cuántas veces se le pidió el principio y cuántas el contenido entero. Sus copias
/// comparten la cuenta.
#[derive(Clone)]
pub struct FuenteDeCabecera {
    pub contenido: Vec<u8>,
    pub principios: std::rc::Rc<std::cell::Cell<u32>>,
    pub aperturas: std::rc::Rc<std::cell::Cell<u32>>,
}

impl FuenteDeCabecera {
    pub fn nueva(contenido: Vec<u8>) -> Self {
        Self {
            contenido,
            principios: std::rc::Rc::default(),
            aperturas: std::rc::Rc::default(),
        }
    }
}

impl Fuente for FuenteDeCabecera {
    fn abrir(&self, _: u64) -> Resultado<Apertura> {
        self.aperturas.set(self.aperturas.get() + 1);
        Ok(Apertura {
            reanuda: false,
            lector: Box::new(std::io::Cursor::new(self.contenido.clone())),
        })
    }

    fn principio(&self, bytes: u64) -> Resultado<Box<dyn std::io::Read>> {
        use std::io::Read;
        self.principios.set(self.principios.get() + 1);
        Ok(Box::new(
            std::io::Cursor::new(self.contenido.clone()).take(bytes),
        ))
    }
}

/// Un disco que nunca se llena.
pub fn sobra_espacio(_: &Path) -> Resultado<u64> {
    Ok(u64::MAX)
}

/// Un detalle guardado de un repositorio de bartowski, con licencia.
pub const CON_LICENCIA: &str = include_str!("pruebas/detalle-con-licencia.json");

/// Contesta cada detalle con el de bartowski, cambiándole el nombre, y cada página y fichero de
/// texto con lo que se le dé. Anota qué se le pidió, y falla en el detalle que se le diga.
#[derive(Default)]
pub struct CatalogoFalso {
    pub pedidos: RefCell<Vec<String>>,
    /// El repositorio cuyo detalle falla, como sin red.
    pub falla_en: Option<String>,
    /// Ficheros que se ponen delante en cada detalle, para que se elijan antes que los de
    /// bartowski de su misma cuantización.
    pub anadidos: Vec<FicheroDelRepositorio>,
    /// Las páginas de la lista, por su URL. Una URL que no está es un fallo de red.
    pub paginas: BTreeMap<String, Pagina>,
    /// Los ficheros de texto, por su URL. Uno que no está no existe.
    pub ficheros_de_texto: BTreeMap<String, String>,
}

impl CatalogoDeModelos for CatalogoFalso {
    fn detalle(&self, repositorio: &str) -> Resultado<Respuesta<DetalleDeRepositorio>> {
        self.pedidos.borrow_mut().push(repositorio.to_string());
        if self.falla_en.as_deref() == Some(repositorio) {
            return Err(Error::Revision("sin red".into()));
        }
        let mut datos = leer_detalle(CON_LICENCIA)?;
        datos.id = repositorio.to_string();
        datos.ficheros.splice(0..0, self.anadidos.iter().cloned());
        Ok(Respuesta {
            datos,
            en_bruto: CON_LICENCIA.into(),
        })
    }

    fn listar(&self, url: &str) -> Resultado<Pagina> {
        self.pedidos.borrow_mut().push(url.to_string());
        self.paginas
            .get(url)
            .cloned()
            .ok_or_else(|| Error::Revision(format!("sin red para «{url}»")))
    }

    fn fichero_de_texto(&self, url: &str) -> Resultado<Option<String>> {
        self.pedidos.borrow_mut().push(url.to_string());
        Ok(self.ficheros_de_texto.get(url).cloned())
    }
}
