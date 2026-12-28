//! Traer modelos partidos, y enteros que ya están en otra parte, contra un Hugging Face de mentira
//! que sabe reanudar y se corta donde se le diga.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::*;
use crate::motor::carpeta_de_modelos::leer as leer_la_carpeta;
use crate::revision::catalogo::FicheroDelRepositorio;
use crate::revision::descarga::Apertura;
use crate::revision::pruebas_comunes::sobra_espacio;
use crate::revision::tabla::lista::pruebas::modelo;
use crate::revision::tabla::lista::ListaDeModelos;

#[cfg(windows)]
mod ocupados;

/// Las tres partes, en una subcarpeta del repositorio. Las dos primeras pesan lo mismo.
const EN_EL_SITIO: [&str; 3] = [
    "Q4/m-00001-of-00003.gguf",
    "Q4/m-00002-of-00003.gguf",
    "Q4/m-00003-of-00003.gguf",
];
const CONTENIDOS: [&[u8]; 3] = [b"la primera", b"la segunda", b"la tercera parte"];
/// Lo que pesan las tres.
const PESO: u64 = 36;

/// Lo que se le da a una fuente de este repositorio.
struct Trozo {
    contenido: Vec<u8>,
    /// Cuántos bytes llegan antes de que se caiga la red.
    se_corta_en: Option<usize>,
    apertura: Box<dyn Fn(u64)>,
}

struct QueSeCorta(std::io::Cursor<Vec<u8>>);

impl Read for QueSeCorta {
    fn read(&mut self, destino: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(destino)? {
            0 => Err(std::io::Error::other("se cayó la red")),
            leidos => Ok(leidos),
        }
    }
}

impl Fuente for Trozo {
    fn abrir(&self, desde: u64) -> Resultado<Apertura> {
        (self.apertura)(desde);
        let resto = &self.contenido[desde as usize..];
        let lector: Box<dyn Read> = match self.se_corta_en {
            Some(cuantos) => Box::new(QueSeCorta(std::io::Cursor::new(resto[..cuantos].into()))),
            None => Box::new(std::io::Cursor::new(resto.to_vec())),
        };
        Ok(Apertura {
            reanuda: true,
            lector,
        })
    }

    fn principio(&self, bytes: u64) -> Resultado<Box<dyn Read>> {
        Ok(Box::new(
            std::io::Cursor::new(self.contenido.clone()).take(bytes),
        ))
    }
}

struct Mesa {
    raiz: tempfile::TempDir,
    /// Lo que sirve el repositorio, que puede no ser lo que dice la tabla.
    sirve: RefCell<BTreeMap<String, Vec<u8>>>,
    /// En qué fichero se cae la red y tras cuántos bytes.
    se_corta: Cell<Option<(&'static str, usize)>>,
    libre: Cell<u64>,
    con_enlaces: Cell<bool>,
    con_cerrojos: Cell<bool>,
    margen_mib: Cell<u64>,
    /// Los ficheros del modelo de la configuración.
    en_uso: RefCell<Vec<PathBuf>>,
    /// El fichero al que se llega por una unidad que no da su número.
    sin_numero: RefCell<Option<PathBuf>>,
    /// Lo que alguien le hace al disco mientras se baja, al pedirse el primer fichero.
    mientras_baja: MientrasBaja,
    /// Y al empezar a leer el segundo de los que ya estaban.
    en_la_segunda_lectura: MientrasBaja,
    aperturas: std::rc::Rc<RefCell<Vec<(String, u64)>>>,
    avisos: RefCell<Vec<Aviso>>,
}

type MientrasBaja = std::rc::Rc<RefCell<Option<Box<dyn FnOnce()>>>>;

impl Mesa {
    /// Con el partido de tres en la tabla de modelos.
    fn nueva() -> Self {
        Self::con(&EN_EL_SITIO.map(|n| n.to_string()), &CONTENIDOS)
    }

    fn con(nombres: &[String], contenidos: &[&[u8]]) -> Self {
        let raiz = tempfile::tempdir().unwrap();
        let partes: Vec<FicheroDelRepositorio> = nombres
            .iter()
            .zip(contenidos)
            .map(|(nombre, contenido)| FicheroDelRepositorio {
                nombre: nombre.clone(),
                tamano: Some(contenido.len() as u64),
                huella_sha256: Some(ficheros::huella_sha256_de_bytes(contenido)),
            })
            .collect();
        let guardado = match &partes[..] {
            [unico] => FicheroGuardado::entero(unico, "Q4_K_M"),
            _ => FicheroGuardado::partido(partes, "Q4_K_M").unwrap(),
        };
        let tabla = ListaDeModelos {
            hecha_el: "2026-12-27T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![modelo("a/b", vec![guardado])],
        };
        let carpeta = raiz.path().join("revisiones").join(CARPETA_DE_LA_TABLA);
        ficheros::crear_carpeta(&carpeta).unwrap();
        ficheros::escribir(
            &carpeta.join(NOMBRE_DE_LA_LISTA_DE_MODELOS),
            &lista_de_modelos::escribir(&tabla).unwrap(),
        )
        .unwrap();
        ficheros::crear_carpeta(&raiz.path().join("modelos")).unwrap();
        let sirve = nombres
            .iter()
            .cloned()
            .zip(contenidos.iter().map(|c| c.to_vec()))
            .collect();
        Self {
            raiz,
            sirve: RefCell::new(sirve),
            se_corta: Cell::new(None),
            libre: Cell::new(u64::MAX),
            con_enlaces: Cell::new(true),
            con_cerrojos: Cell::new(true),
            margen_mib: Cell::new(0),
            en_uso: RefCell::default(),
            sin_numero: RefCell::default(),
            mientras_baja: std::rc::Rc::default(),
            en_la_segunda_lectura: std::rc::Rc::default(),
            aperturas: std::rc::Rc::default(),
            avisos: RefCell::default(),
        }
    }

    fn modelos(&self) -> PathBuf {
        self.raiz.path().join("modelos")
    }

    fn poner(&self, nombre: &str, contenido: &[u8]) -> PathBuf {
        let ruta = self.modelos().join(nombre);
        ficheros::crear_carpeta(ruta.parent().unwrap()).unwrap();
        std::fs::write(&ruta, contenido).unwrap();
        ruta
    }

    /// Uno que nadie ha tocado desde hace una hora, como los que hay de verdad en una carpeta.
    fn poner_antiguo(&self, nombre: &str, contenido: &[u8]) -> PathBuf {
        let ruta = self.poner(nombre, contenido);
        let fichero = std::fs::File::options().write(true).open(&ruta).unwrap();
        let hace_una_hora = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fichero.set_modified(hace_una_hora).unwrap();
        ruta
    }

    /// Al pedirse el primer fichero, alguien escribe eso en `ruta`.
    fn alguien_escribe(&self, ruta: &Path, contenido: &'static [u8]) {
        let ruta = ruta.to_path_buf();
        let escribir = move || std::fs::write(ruta, contenido).unwrap();
        *self.mientras_baja.borrow_mut() = Some(Box::new(escribir));
    }

    /// Lo mismo en uno que ya se ha comprobado. En Windows, el sistema no le deja.
    fn alguien_cambia(&self, ruta: &Path, contenido: &'static [u8]) {
        let ruta = ruta.to_path_buf();
        let cambiar = move || {
            let escrito = std::fs::write(ruta, contenido);
            assert_eq!(escrito.is_ok(), cfg!(unix), "{escrito:?}");
        };
        *self.mientras_baja.borrow_mut() = Some(Box::new(cambiar));
    }

    /// Cuántas veces se ha dicho que se va a leer entero un fichero que ya estaba.
    fn lecturas(&self) -> usize {
        let avisos = self.avisos.borrow();
        let mira = |a: &&Aviso| matches!(a, Aviso::MiraLoQueHay { .. });
        avisos.iter().filter(mira).count()
    }

    fn traer(&self) -> Resultado<Traido> {
        self.traer_el(EN_EL_SITIO[0])
    }

    fn traer_el(&self, fichero: &str) -> Resultado<Traido> {
        self.aperturas.borrow_mut().clear();
        self.avisos.borrow_mut().clear();
        let fuente_de = |_: &str, nombre: &str| -> Box<dyn Fuente> {
            let aperturas = self.aperturas.clone();
            let mientras_baja = self.mientras_baja.clone();
            let pedido = nombre.to_string();
            Box::new(Trozo {
                contenido: self.sirve.borrow()[nombre].clone(),
                se_corta_en: self.se_corta.get().filter(|c| c.0 == nombre).map(|c| c.1),
                apertura: Box::new(move |desde| {
                    aperturas.borrow_mut().push((pedido.clone(), desde));
                    if let Some(hacer) = mientras_baja.borrow_mut().take() {
                        hacer();
                    }
                }),
            })
        };
        let libre = |_: &Path| Ok(self.libre.get());
        let enlazar = |origen: &Path, destino: &Path| {
            if self.con_enlaces.get() {
                return crate::revision::descarga::enlazar(origen, destino);
            }
            Err(std::io::ErrorKind::Unsupported.into())
        };
        let sin_numero = self.sin_numero.borrow().clone();
        let ficha = |ruta: &Path| {
            let mut ficha = ficheros::ficha(ruta)?;
            if sin_numero.as_deref() == Some(ruta) {
                ficha.identidad.numero = 0;
            }
            Ok(ficha)
        };
        let turno = |carpeta: &Path| {
            if self.con_cerrojos.get() {
                return tomar_el_turno(carpeta);
            }
            Err(FalloDelCerrojo::NoSePudo(Error::Lectura {
                ruta: carpeta.into(),
                causa: std::io::ErrorKind::Unsupported.into(),
            }))
        };
        let entorno = Entorno {
            carpeta_de_revisiones: self.raiz.path().join("revisiones"),
            carpeta_de_modelos: self.modelos(),
            margen_disco_mib: self.margen_mib.get(),
            avisar_cada_mib: 512,
            fuente_de: &fuente_de,
            espacio_libre: &libre,
            enlazar: &enlazar,
            ficheros_en_uso: self.en_uso.borrow().clone(),
            ficha: &ficha,
            tomar_el_turno: &turno,
        };
        let permiso = Permiso {
            motor: &MotorDelEquipo::del_binario(None),
            quien: QuienDescarga::Nadie,
        };
        traer("a/b", fichero, &entorno, &permiso, &mut |aviso| {
            let lee = matches!(aviso, Aviso::MiraLoQueHay { .. });
            self.avisos.borrow_mut().push(aviso);
            if lee && self.lecturas() == 2 {
                if let Some(hacer) = self.en_la_segunda_lectura.borrow_mut().take() {
                    hacer();
                }
            }
        })
    }

    fn fallo(&self) -> String {
        self.traer().unwrap_err().to_string()
    }

    fn pedidos(&self) -> Vec<(String, u64)> {
        self.aperturas.borrow().clone()
    }

    /// Los ficheros de la carpeta de modelos, sin el del cerrojo de Windows.
    fn hay(&self) -> Vec<String> {
        let mut hay: Vec<String> = ficheros::entradas(&self.modelos())
            .unwrap()
            .iter()
            .map(|ruta| ruta.file_name().unwrap().to_string_lossy().into_owned())
            .filter(|nombre| !nombre.starts_with(".cerrojo"))
            .collect();
        hay.sort();
        hay
    }

    /// El único modelo de la carpeta es el partido, entero.
    fn exigir_completo(&self) {
        let carpeta = leer_la_carpeta(&self.modelos()).unwrap();
        assert_eq!(carpeta.modelos, [(parte(1), PESO)]);
        for (numero, contenido) in (1..).zip(CONTENIDOS) {
            let leido = std::fs::read(self.modelos().join(parte(numero))).unwrap();
            assert_eq!(leido, contenido);
        }
    }

    /// De qué copias se ha dicho que sobran.
    fn sobrantes(&self) -> Vec<PathBuf> {
        let avisos = self.avisos.borrow();
        let copias = avisos.iter().filter_map(|aviso| match aviso {
            Aviso::CopiaSobrante { copia } => Some(copia.clone()),
            _ => None,
        });
        copias.collect()
    }

    /// Lo que hay no parece un modelo que se pueda usar.
    fn exigir_que_no_se_ofrece(&self) {
        let carpeta = leer_la_carpeta(&self.modelos()).unwrap();
        assert_eq!(carpeta.modelos, []);
    }
}

/// El nombre de una parte en la carpeta de modelos.
fn parte(numero: usize) -> String {
    format!("m-0000{numero}-of-00003.gguf")
}

#[test]
fn un_partido_se_baja_entero_a_la_carpeta_de_modelos() {
    let mesa = Mesa::nueva();
    let traido = mesa.traer().unwrap();
    let ruta = mesa.modelos().join(parte(1));
    assert_eq!(
        traido,
        Traido::Descargado(Descargado {
            ruta: ruta.clone(),
            bajados: PESO
        })
    );
    mesa.exigir_completo();
    assert_eq!(mesa.hay(), [parte(1), parte(2), parte(3)]);
    let puestos: Vec<usize> = mesa
        .avisos
        .borrow()
        .iter()
        .filter_map(|aviso| match aviso {
            Aviso::Parte { puesto, de: 3, .. } => Some(*puesto),
            _ => None,
        })
        .collect();
    assert_eq!(puestos, [1, 2, 3]);
    assert_eq!(mesa.traer().unwrap(), Traido::YaEstaba(ruta));
    assert_eq!(mesa.pedidos(), []);
}

/// Se corte donde se corte, lo que queda no se ofrece como un modelo y la vez siguiente se pide solo
/// lo que falta.
#[test]
fn cortado_en_cualquier_parte_no_se_ofrece_y_se_reanuda_donde_estaba() {
    for (cual, en_el_sitio) in EN_EL_SITIO.iter().enumerate() {
        for llegan in [0, 4] {
            let mesa = Mesa::nueva();
            mesa.se_corta.set(Some((en_el_sitio, llegan)));
            assert!(mesa.fallo().contains("se cayó la red"));
            mesa.exigir_que_no_se_ofrece();
            mesa.se_corta.set(None);
            mesa.traer().unwrap();
            let faltaban: Vec<(String, u64)> = (cual..EN_EL_SITIO.len())
                .map(|n| {
                    let desde = if n == cual { llegan as u64 } else { 0 };
                    (EN_EL_SITIO[n].to_string(), desde)
                })
                .collect();
            assert_eq!(mesa.pedidos(), faltaban);
            mesa.exigir_completo();
        }
    }
}

#[test]
fn con_una_huella_mala_en_la_segunda_no_se_ofrece_y_se_vuelve_a_pedir_solo_esa() {
    let mesa = Mesa::nueva();
    let bueno = mesa
        .sirve
        .borrow_mut()
        .insert(EN_EL_SITIO[1].into(), b"la cambiada".to_vec()[..10].into())
        .unwrap();
    assert!(mesa.fallo().contains("su huella es"));
    mesa.exigir_que_no_se_ofrece();
    assert_eq!(mesa.hay(), [parte(1)]);
    mesa.sirve.borrow_mut().insert(EN_EL_SITIO[1].into(), bueno);
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos()[0], (EN_EL_SITIO[1].to_string(), 0));
    mesa.exigir_completo();
}

/// El espacio es el de todo lo que falta, y se mira antes de pedir nada.
#[test]
fn si_no_cabe_el_conjunto_no_se_pide_ni_la_primera() {
    let mesa = Mesa::nueva();
    mesa.libre.set(PESO - 1);
    assert!(mesa.fallo().contains("no cabe en el disco"));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), Vec::<String>::new());
    // Una parte puesta y otra a medias descuentan lo que ya ocupan.
    mesa.poner(&parte(2), CONTENIDOS[1]);
    mesa.poner(&format!("{}.parcial", parte(3)), &CONTENIDOS[2][..6]);
    mesa.libre.set(PESO - 10 - 6 - 1);
    assert!(mesa.fallo().contains("no cabe en el disco"));
    mesa.libre.set(PESO - 10 - 6);
    mesa.traer().unwrap();
    assert_eq!(
        mesa.pedidos(),
        [
            (EN_EL_SITIO[0].to_string(), 0),
            (EN_EL_SITIO[2].to_string(), 6)
        ]
    );
    mesa.exigir_completo();
}

#[test]
fn una_parte_que_ya_esta_se_aprovecha_y_otra_con_su_nombre_no_se_pisa() {
    let mesa = Mesa::nueva();
    mesa.poner(&parte(1), CONTENIDOS[0]);
    // Del mismo tamaño y de otro: ninguna de las dos es la suya.
    for ajena in [&b"la cambiad"[..], b"otra cosa del usuario"] {
        let ruta = mesa.poner(&parte(2), ajena);
        let fallo = mesa.fallo();
        assert!(
            fallo.contains(&parte(2)) && fallo.contains("No se toca"),
            "{fallo}"
        );
        assert_eq!(std::fs::read(&ruta).unwrap(), ajena);
        assert_eq!(mesa.pedidos(), []);
        assert_eq!(mesa.hay(), [parte(1), parte(2)]);
    }
    std::fs::remove_file(mesa.modelos().join(parte(2))).unwrap();
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos().len(), 2);
    mesa.exigir_completo();
}

/// Varios partidos de un mismo repositorio comparten partes.
#[test]
fn una_parte_igual_con_otro_nombre_se_enlaza_sin_ocupar_disco() {
    let mesa = Mesa::nueva();
    let otro = mesa.poner("otro-00002-of-00002.gguf", CONTENIDOS[2]);
    mesa.libre.set(20);
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos().len(), 2);
    mesa.exigir_completo();
    // Es el mismo fichero con dos nombres, y el del otro modelo sigue.
    let mio = mesa.modelos().join(parte(3));
    std::fs::write(&otro, b"cambiado").unwrap();
    assert_eq!(std::fs::read(mio).unwrap(), b"cambiado");
    assert!(mesa
        .avisos
        .borrow()
        .contains(&Aviso::Compartido { con: otro }));
    assert_eq!(mesa.hay().len(), 4);
}

#[test]
fn si_el_disco_no_admite_enlaces_se_copia_y_se_cuenta_su_peso() {
    let mesa = Mesa::nueva();
    let otro = mesa.poner("otro-00002-of-00002.gguf", CONTENIDOS[2]);
    mesa.con_enlaces.set(false);
    mesa.libre.set(PESO - 1);
    assert!(mesa.fallo().contains("no cabe en el disco"));
    mesa.libre.set(PESO);
    let Traido::Descargado(hecho) = mesa.traer().unwrap() else {
        panic!("ya estaba");
    };
    assert_eq!(hecho.bajados, 20);
    assert_eq!(mesa.pedidos().len(), 2);
    mesa.exigir_completo();
    // Es de otro modelo: no sobra.
    assert_eq!(mesa.sobrantes(), Vec::<PathBuf>::new());
    std::fs::write(&otro, b"cambiado").unwrap();
    let mio = std::fs::read(mesa.modelos().join(parte(3))).unwrap();
    assert_eq!(mio, CONTENIDOS[2]);
    assert_eq!(mesa.hay().len(), 4);
}

/// La parte que usa la configuración en la subcarpeta se copia si no se puede enlazar: la suya no sobra.
/// Sin nadie que la use se movería, y no quedarían dos.
#[test]
fn la_original_que_se_usa_no_sobra_aunque_se_haya_copiado() {
    let mesa = Mesa::nueva();
    let en_uso = mesa.poner(EN_EL_SITIO[0], CONTENIDOS[0]);
    *mesa.en_uso.borrow_mut() = vec![en_uso.clone()];
    mesa.con_enlaces.set(false);
    mesa.traer().unwrap();
    mesa.exigir_completo();
    let copiada = Aviso::Copia {
        desde: en_uso.clone(),
    };
    assert!(mesa.avisos.borrow().contains(&copiada));
    assert!(en_uso.exists());
    assert_eq!(mesa.sobrantes(), Vec::<PathBuf>::new());
}

/// Uno del mismo tamaño y otro contenido no se toma por la parte.
#[test]
fn una_del_mismo_tamano_con_otra_huella_no_se_enlaza() {
    let mesa = Mesa::nueva();
    let otro = mesa.poner("otro-00002-of-00002.gguf", b"no es la tercera");
    assert_eq!(std::fs::metadata(&otro).unwrap().len(), 16);
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos().len(), 3);
    mesa.exigir_completo();
}

/// Las versiones anteriores dejaban la subcarpeta del repositorio, y la lista de modelos no entra en
/// ella.
#[test]
fn lo_que_dejo_una_version_anterior_en_la_subcarpeta_se_mueve() {
    let mesa = Mesa::nueva();
    for (nombre, contenido) in EN_EL_SITIO.iter().zip(CONTENIDOS) {
        mesa.poner(nombre, contenido);
    }
    mesa.libre.set(0);
    let traido = mesa.traer().unwrap();
    assert!(matches!(traido, Traido::Descargado(d) if d.bajados == 0));
    assert_eq!(mesa.pedidos(), []);
    mesa.exigir_completo();
    assert!(!mesa.modelos().join(EN_EL_SITIO[0]).exists());

    let entero = Mesa::con(&["Q4/e.gguf".into()], &[b"entero"]);
    entero.poner("Q4/e.gguf", b"entero");
    entero.traer_el("Q4/e.gguf").unwrap();
    assert_eq!(entero.pedidos(), []);
    assert_eq!(
        std::fs::read(entero.modelos().join("e.gguf")).unwrap(),
        b"entero"
    );
}

/// El modelo en uso puede ser una de esas partes por otro camino, y moverla lo dejaría sin abrir. Si pesa
/// lo mismo y no se sabe, el modelo se queda y se dice.
#[test]
fn lo_que_puede_ser_el_modelo_en_uso_por_otro_camino_no_se_mueve() {
    let mesa = Mesa::nueva();
    let antiguos = [0, 1, 2].map(|n| mesa.poner(EN_EL_SITIO[n], CONTENIDOS[n]));
    let en_uso = mesa.raiz.path().join("uso.gguf");
    std::fs::write(&en_uso, CONTENIDOS[2]).unwrap();
    *mesa.en_uso.borrow_mut() = vec![en_uso.clone()];
    *mesa.sin_numero.borrow_mut() = Some(en_uso.clone());
    let traido = mesa.traer().unwrap();
    assert_eq!(traido, Traido::YaEstaba(antiguos[0].clone()));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), ["Q4"]);
    assert!(antiguos.iter().all(|ruta| ruta.exists()));
    let lo_dice = Aviso::SeQuedaDondeEsta {
        por_que: PorQueSeQueda::PuedeSerElQueSeUsa {
            fichero: antiguos[2].clone(),
            usado: en_uso.clone(),
        },
    };
    assert!(mesa.avisos.borrow().contains(&lo_dice));

    // De otro tamaño no puede ser el mismo.
    std::fs::write(&en_uso, "de otro tamaño").unwrap();
    mesa.traer().unwrap();
    mesa.exigir_completo();
}

/// Dos copias ocupan el doble: se dice cuál sobra, y no se borra.
#[test]
fn la_copia_que_sigue_en_la_subcarpeta_se_dice_que_sobra() {
    let mesa = Mesa::nueva();
    let copias = [0, 1, 2].map(|n| {
        mesa.poner(&parte(n + 1), CONTENIDOS[n]);
        mesa.poner(EN_EL_SITIO[n], CONTENIDOS[n])
    });
    let ruta = mesa.modelos().join(parte(1));
    assert_eq!(mesa.traer().unwrap(), Traido::YaEstaba(ruta));
    assert_eq!(mesa.sobrantes(), copias);
    assert!(copias.iter().all(|copia| copia.exists()));

    // La que usa la configuración no sobra, ni la que no es igual.
    *mesa.en_uso.borrow_mut() = vec![copias[0].clone()];
    std::fs::write(&copias[1], b"la sebunda").unwrap();
    mesa.traer().unwrap();
    assert_eq!(mesa.sobrantes(), copias[2..]);

    // A la tercera le lleva ahora un enlace.
    ficheros::para_pruebas::enlazar_fichero(&copias[2], &mesa.modelos().join("e.gguf"));
    mesa.traer().unwrap();
    assert_eq!(mesa.sobrantes(), Vec::<PathBuf>::new());
}

/// Con enlaces duros es un solo contenido con dos nombres, y borrar uno no libera nada.
#[test]
fn si_son_dos_nombres_del_mismo_contenido_no_sobra_ninguno() {
    let mesa = Mesa::nueva();
    for (n, en_el_sitio) in EN_EL_SITIO.iter().enumerate() {
        let antiguo = mesa.poner(en_el_sitio, CONTENIDOS[n]);
        std::fs::hard_link(antiguo, mesa.modelos().join(parte(n + 1))).unwrap();
    }
    mesa.traer().unwrap();
    assert_eq!(mesa.sobrantes(), Vec::<PathBuf>::new());
    mesa.exigir_completo();
}

#[test]
fn lo_que_hay_en_la_subcarpeta_y_no_es_lo_mismo_se_queda() {
    let mesa = Mesa::con(&["Q4/e.gguf".into()], &[b"entero"]);
    let ajeno = mesa.poner("Q4/e.gguf", b"distin");
    mesa.traer_el("Q4/e.gguf").unwrap();
    assert_eq!(mesa.pedidos().len(), 1);
    assert_eq!(std::fs::read(ajeno).unwrap(), b"distin");
}

/// Con el entero del mismo nombre no se usaría el partido; bajar el entero dejaría sin usar el
/// partido.
#[test]
fn lo_que_no_se_usaria_o_quitaria_el_sitio_a_otro_no_se_baja() {
    let mesa = Mesa::nueva();
    mesa.poner("m.gguf", b"entero");
    let fallo = mesa.fallo();
    assert!(
        fallo.contains("choca con otro") && fallo.contains("se usa «m.gguf»"),
        "{fallo}"
    );
    let con_mas_partes = Mesa::nueva();
    for numero in 1..=4 {
        con_mas_partes.poner(&format!("m-0000{numero}-of-00004.gguf"), b"x");
    }
    assert!(con_mas_partes.fallo().contains("choca con otro"));
    let entero = Mesa::con(&["m.gguf".into()], &[b"entero"]);
    for (numero, contenido) in (1..).zip(CONTENIDOS) {
        entero.poner(&parte(numero), contenido);
    }
    let fallo = entero.traer_el("m.gguf").unwrap_err().to_string();
    assert!(fallo.contains("choca con otro"), "{fallo}");
    for mesa in [&mesa, &con_mas_partes, &entero] {
        assert_eq!(mesa.pedidos(), []);
    }
    // Un partido a medias con el mismo nombre no estorba: nadie lo usa.
    std::fs::remove_file(entero.modelos().join(parte(2))).unwrap();
    entero.traer_el("m.gguf").unwrap();
}

/// Dos Programator en la misma carpeta: el segundo no toca nada.
#[test]
fn con_otra_descarga_en_marcha_no_se_empieza() {
    let mesa = Mesa::nueva();
    let otra = crate::cerrojo::CerrojoDeCarpeta::tomar(&mesa.modelos(), ".cerrojo-de-descarga");
    let otra = otra.unwrap();
    assert!(mesa.fallo().contains("otro Programator está descargando"));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), Vec::<String>::new());
    drop(otra);
    mesa.traer().unwrap();
    mesa.exigir_completo();
}

/// Algunas unidades de red y algunos USB no admiten cerrojos: se avisa y se descarga.
#[test]
fn en_un_disco_sin_cerrojos_se_avisa_y_se_descarga() {
    let mesa = Mesa::nueva();
    mesa.con_cerrojos.set(false);
    mesa.traer().unwrap();
    mesa.exigir_completo();
    let avisos = || {
        let avisos = mesa.avisos.borrow();
        let sin_cerrojo = |a: &&Aviso| matches!(a, Aviso::SinCerrojo { .. });
        avisos.iter().filter(sin_cerrojo).count()
    };
    assert_eq!(avisos(), 1);
    // Con el modelo ya puesto no se escribe nada, y no hay de qué avisar.
    mesa.traer().unwrap();
    assert_eq!(avisos(), 0);
}

/// La descarga a medias que dejó una versión anterior en la subcarpeta se queda, y se dice dónde está.
#[test]
fn el_parcial_de_la_subcarpeta_se_queda_y_se_dice_donde_esta() {
    let mesa = Mesa::nueva();
    let antiguo = mesa.poner(&format!("{}.parcial", EN_EL_SITIO[1]), b"la se");
    mesa.traer().unwrap();
    mesa.exigir_completo();
    assert_eq!(std::fs::read(&antiguo).unwrap(), b"la se");
    let avisos = mesa.avisos.borrow();
    let parciales: Vec<_> = avisos
        .iter()
        .filter_map(|aviso| match aviso {
            Aviso::ParcialAntiguo { parcial } => Some(parcial),
            _ => None,
        })
        .collect();
    assert_eq!(parciales, [&antiguo]);
}

/// Un nombre de Hugging Face que saldría de la carpeta no llega a tocar el disco.
#[test]
fn un_partido_con_un_nombre_que_no_vale_no_se_pide() {
    for carpeta in ["../../", "a\\..\\..\\", "C:/", "/"] {
        let nombres = [1, 2].map(|n| format!("{carpeta}m-0000{n}-of-00002.gguf"));
        let mesa = Mesa::con(&nombres, &[b"a", b"b"]);
        let fallo = mesa.traer_el(&nombres[0]).unwrap_err().to_string();
        assert!(fallo.contains("no se descarga"), "{carpeta}: {fallo}");
        assert_eq!(mesa.pedidos(), []);
        assert_eq!(mesa.hay(), Vec::<String>::new());
    }
}

/// Si aparece otro fichero en el destino mientras se baja, no se pisa.
#[test]
fn lo_que_aparece_en_el_destino_durante_la_descarga_no_se_pisa() {
    let raiz = tempfile::tempdir().unwrap();
    let destino = raiz.path().join("m.gguf");
    let suyo = destino.clone();
    let fuente = Trozo {
        contenido: CONTENIDOS[0].into(),
        se_corta_en: None,
        apertura: Box::new(move |_| std::fs::write(&suyo, "del usuario").unwrap()),
    };
    let fallo = crate::revision::descarga::descargar(
        &crate::revision::descarga::Descarga {
            fuente: &fuente,
            destino: &destino,
            huella_sha256: &ficheros::huella_sha256_de_bytes(CONTENIDOS[0]),
            tamano: 10,
            margen_disco: 0,
            avisar_cada: 1024,
            espacio_libre: &sobra_espacio,
            enlazar: &crate::revision::descarga::enlazar,
        },
        &mut |_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(fallo.contains("no se pisa"), "{fallo}");
    assert_eq!(ficheros::leer(&destino).unwrap(), "del usuario");
}

/// De dónde sale la tercera parte sin bajarla.
#[derive(Debug, Clone, Copy)]
enum Tercera {
    Movida,
    Enlazada,
    Copiada,
}

const TERCERAS: [Tercera; 3] = [Tercera::Movida, Tercera::Enlazada, Tercera::Copiada];

/// Una mesa en la que solo hay que bajar las dos primeras, y el fichero del que sale la tercera.
fn mesa_con_la_tercera(cual: Tercera) -> (Mesa, PathBuf) {
    let mesa = Mesa::nueva();
    let nombre = match cual {
        Tercera::Movida => EN_EL_SITIO[2],
        Tercera::Enlazada | Tercera::Copiada => "otro-00002-of-00002.gguf",
    };
    let origen = mesa.poner_antiguo(nombre, CONTENIDOS[2]);
    mesa.con_enlaces.set(!matches!(cual, Tercera::Copiada));
    (mesa, origen)
}

/// Bajar las primeras partes dura horas, y mientras tanto puede aparecer un fichero del usuario con el
/// nombre de otra.
#[test]
fn lo_que_aparece_mientras_se_bajan_las_demas_no_se_pisa() {
    for cual in TERCERAS {
        for con_enlaces in [true, false] {
            let (mesa, origen) = mesa_con_la_tercera(cual);
            if !matches!(cual, Tercera::Enlazada) {
                mesa.con_enlaces.set(con_enlaces);
            }
            let suyo = mesa.modelos().join(parte(3));
            mesa.alguien_escribe(&suyo, b"del usuario");
            let fallo = mesa.fallo();
            assert!(fallo.contains("no se pisa"), "{cual:?}: {fallo}");
            assert_eq!(std::fs::read(&suyo).unwrap(), b"del usuario");
            assert_eq!(std::fs::read(&origen).unwrap(), CONTENIDOS[2]);
        }
    }
}

/// El fichero del que sale una parte cambia, con el mismo tamaño, después de haberlo comprobado.
#[test]
fn lo_que_cambia_mientras_se_bajan_las_demas_no_se_da_por_bueno() {
    for cual in TERCERAS {
        let (mesa, origen) = mesa_con_la_tercera(cual);
        mesa.alguien_cambia(&origen, b"no es la tercera");
        if cfg!(windows) {
            mesa.traer().unwrap();
            mesa.exigir_completo();
            continue;
        }
        let fallo = mesa.fallo();
        let lo_dice = fallo.contains("ha cambiado mientras") || fallo.contains("su huella es");
        assert!(lo_dice, "{cual:?}: {fallo}");
        mesa.exigir_que_no_se_ofrece();
        assert!(!mesa.modelos().join(parte(3)).exists());
        assert_eq!(std::fs::read(&origen).unwrap(), b"no es la tercera");
        // Lo ya bajado sirve, y ahora la tercera se baja.
        mesa.traer().unwrap();
        assert_eq!(mesa.pedidos(), [(EN_EL_SITIO[2].to_string(), 0)]);
        mesa.exigir_completo();
    }
}

/// Lo mismo con una que ya estaba en su sitio: es del usuario y se queda como él la dejó.
#[test]
fn si_cambia_una_parte_que_ya_estaba_no_se_dice_que_el_modelo_es_bueno() {
    let mesa = Mesa::nueva();
    let primera = mesa.poner_antiguo(&parte(1), CONTENIDOS[0]);
    mesa.alguien_cambia(&primera, b"la cambiad");
    if cfg!(windows) {
        mesa.traer().unwrap();
        return mesa.exigir_completo();
    }
    let fallo = mesa.fallo();
    assert!(fallo.contains("ha cambiado mientras"), "{fallo}");
    assert_eq!(std::fs::read(&primera).unwrap(), b"la cambiad");
}

/// Un fichero ya leído cambia, con su fecha y su tamaño, mientras se lee otro que pesa lo mismo. El
/// enlace de prueba que se le hace después no puede tapar el cambio.
#[test]
fn lo_que_cambia_mientras_se_lee_otro_no_se_da_por_bueno() {
    let mesa = Mesa::nueva();
    let segunda = mesa.poner_antiguo("a-otro.gguf", CONTENIDOS[1]);
    mesa.poner_antiguo("b-otro.gguf", CONTENIDOS[0]);
    let ruta = segunda.clone();
    *mesa.en_la_segunda_lectura.borrow_mut() = Some(Box::new(move || {
        // La fecha del cambio avanza a saltos de unos milisegundos.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fecha = std::fs::metadata(&ruta).unwrap().modified().unwrap();
        let escrito = std::fs::write(&ruta, b"la cambiad");
        assert_eq!(escrito.is_ok(), cfg!(unix), "{escrito:?}");
        if escrito.is_ok() {
            let fichero = std::fs::File::options().write(true).open(&ruta).unwrap();
            fichero.set_modified(fecha).unwrap();
        }
    }));
    let traido = mesa.traer();
    if cfg!(windows) {
        traido.unwrap();
        let hay = |nombre: String| std::fs::read(mesa.modelos().join(nombre)).unwrap();
        assert_eq!(hay(parte(2)), CONTENIDOS[1]);
        return;
    }
    let fallo = traido.unwrap_err().to_string();
    assert!(fallo.contains("ha cambiado mientras"), "{fallo}");
    assert!(!mesa.modelos().join(parte(2)).exists());
}

/// Otro fichero con el mismo tamaño y la misma fecha ocupa el sitio de uno ya comprobado.
#[test]
fn si_lo_sustituyen_por_otro_con_la_misma_fecha_no_se_da_por_bueno() {
    for cual in TERCERAS {
        let (mesa, origen) = mesa_con_la_tercera(cual);
        let otro = mesa.raiz.path().join("sustituto");
        std::fs::write(&otro, b"no es la tercera").unwrap();
        let fecha = std::fs::metadata(&origen).unwrap().modified().unwrap();
        let fichero = std::fs::File::options().write(true).open(&otro).unwrap();
        fichero.set_modified(fecha).unwrap();
        drop(fichero);
        *mesa.mientras_baja.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(otro, origen).unwrap();
        }));
        let fallo = mesa.fallo();
        let lo_dice = fallo.contains("ha cambiado mientras") || fallo.contains("su huella es");
        assert!(lo_dice, "{cual:?}: {fallo}");
        mesa.exigir_que_no_se_ofrece();
    }
}

/// Leer entero un modelo tarda minutos: si nadie lo ha tocado, basta con una vez.
#[test]
fn lo_que_no_ha_cambiado_solo_se_lee_una_vez() {
    for cual in TERCERAS {
        let (mesa, _) = mesa_con_la_tercera(cual);
        mesa.traer().unwrap();
        mesa.exigir_completo();
        assert_eq!(mesa.lecturas(), 1, "{cual:?}");
    }
    // Las dos primeras pesan lo mismo: la que falta se compara con la que ya está.
    for esta in [1, 2] {
        let mesa = Mesa::nueva();
        mesa.poner_antiguo(&parte(esta), CONTENIDOS[esta - 1]);
        mesa.traer().unwrap();
        assert_eq!(mesa.lecturas(), 1);
    }
}

/// Una parte que desaparece mientras se bajan las demás.
#[test]
fn si_al_terminar_falta_una_parte_no_se_dice_que_esta_descargado() {
    let mesa = Mesa::nueva();
    let primera = mesa.poner(&parte(1), CONTENIDOS[0]);
    *mesa.mientras_baja.borrow_mut() = Some(Box::new(move || {
        std::fs::remove_file(primera).unwrap();
    }));
    let fallo = mesa.fallo();
    assert!(fallo.contains("falta la parte 1 de 3"), "{fallo}");
}

/// El margen se cuenta antes de pedir nada, y no se descuenta un parcial que no vale.
#[test]
fn el_margen_y_un_parcial_que_se_pasa_cuentan_enteros_al_mirar_el_espacio() {
    let mesa = Mesa::nueva();
    mesa.margen_mib.set(1);
    mesa.libre.set(PESO + BYTES_POR_MIB - 1);
    assert!(mesa.fallo().contains("no cabe en el disco"));
    assert_eq!(mesa.pedidos(), []);
    mesa.libre.set(PESO + BYTES_POR_MIB);
    mesa.traer().unwrap();

    let mesa = Mesa::nueva();
    mesa.poner(&format!("{}.parcial", parte(3)), &[b'x'; 17]);
    mesa.libre.set(PESO - 1);
    assert!(mesa.fallo().contains("no cabe en el disco"));
    assert_eq!(mesa.pedidos(), []);
    mesa.libre.set(PESO);
    mesa.traer().unwrap();
    mesa.exigir_completo();
}

/// Lo que se había bajado de una parte sobra cuando esa parte llega de otro sitio.
#[test]
fn el_parcial_de_una_parte_que_se_mueve_o_se_enlaza_se_borra() {
    for cual in TERCERAS {
        let (mesa, _) = mesa_con_la_tercera(cual);
        let parcial = mesa.poner(&format!("{}.parcial", parte(3)), &CONTENIDOS[2][..6]);
        mesa.traer().unwrap();
        mesa.exigir_completo();
        assert!(!parcial.exists(), "{cual:?}");
    }
}

/// La configuración lo busca en la subcarpeta donde lo dejó una versión anterior: moverlo la dejaría
/// sin modelo.
#[test]
fn el_modelo_de_la_configuracion_no_se_mueve_y_cuenta_como_descargado() {
    let mesa = Mesa::nueva();
    let antiguos: Vec<PathBuf> = EN_EL_SITIO
        .iter()
        .zip(CONTENIDOS)
        .map(|(nombre, contenido)| mesa.poner(nombre, contenido))
        .collect();
    *mesa.en_uso.borrow_mut() = antiguos.clone();
    let traido = mesa.traer().unwrap();
    assert_eq!(traido, Traido::YaEstaba(antiguos[0].clone()));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), ["Q4"]);
    assert!(antiguos.iter().all(|ruta| ruta.exists()));
    let lo_dice = Aviso::SeQuedaDondeEsta {
        por_que: PorQueSeQueda::LoBuscaLaConfiguracion {
            fichero: antiguos[0].clone(),
        },
    };
    assert!(mesa.avisos.borrow().contains(&lo_dice));

    // Con una parte mala no cuenta: lo que vale se comparte, y tampoco se mueve nada.
    std::fs::write(&antiguos[2], b"no es la tercera").unwrap();
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos(), [(EN_EL_SITIO[2].to_string(), 0)]);
    mesa.exigir_completo();
    assert!(antiguos.iter().all(|ruta| ruta.exists()));
}

/// Un enlace de la carpeta de modelos lleva a la subcarpeta: moverlo lo rompería, y un encargo puede
/// pedir el modelo por el nombre del enlace.
#[cfg(unix)]
#[test]
fn el_modelo_al_que_lleva_un_enlace_de_la_carpeta_no_se_mueve() {
    let mesa = Mesa::con(&["Q4/e.gguf".into()], &[b"entero"]);
    let antiguo = mesa.poner("Q4/e.gguf", b"entero");
    let enlace = mesa.modelos().join("mio.gguf");
    std::os::unix::fs::symlink(&antiguo, &enlace).unwrap();
    let traido = mesa.traer_el("Q4/e.gguf").unwrap();
    assert_eq!(traido, Traido::YaEstaba(antiguo));
    assert_eq!(std::fs::read(&enlace).unwrap(), b"entero");
    let lo_dice = |aviso: &Aviso| {
        matches!(aviso, Aviso::SeQuedaDondeEsta {
            por_que: PorQueSeQueda::LeLlevaUnEnlace { enlace, .. },
        } if enlace == "mio.gguf")
    };
    assert!(mesa.avisos.borrow().iter().any(lo_dice));
}

/// En Windows un fichero se abre aunque cambien las mayúsculas, así que lo que ya está con otras vale:
/// ni se cuenta dos veces ni se baja otra vez.
#[cfg(windows)]
#[test]
fn unas_partes_con_otras_mayusculas_se_aprovechan() {
    let casos: [&[&str]; 5] = [
        &[
            "m-00001-of-00003.GGUF",
            "m-00002-of-00003.GGUF",
            "m-00003-of-00003.GGUF",
        ],
        &[
            "M-00001-OF-00003.GGUF",
            "M-00002-OF-00003.GGUF",
            "M-00003-OF-00003.GGUF",
        ],
        &["M-00001-OF-00003.GGUF"],
        &["m-00001-of-00003.gguf", "M-00002-of-00003.gguf"],
        &["M-00001-of-00003.gguf", "m-00002-of-00003.gguf"],
    ];
    for ya_hay in casos {
        let mesa = Mesa::nueva();
        for (nombre, contenido) in ya_hay.iter().zip(CONTENIDOS) {
            mesa.poner(nombre, contenido);
        }
        let traido = mesa.traer();
        assert!(traido.is_ok(), "{ya_hay:?}: {traido:?}");
        assert_eq!(mesa.pedidos().len(), 3 - ya_hay.len(), "{ya_hay:?}");
        let carpeta = leer_la_carpeta(&mesa.modelos()).unwrap();
        let pesos: Vec<u64> = carpeta.modelos.iter().map(|(_, bytes)| *bytes).collect();
        assert_eq!(pesos, [PESO], "{ya_hay:?}: {carpeta:?}");
        let ruta = mesa.modelos().join(parte(1));
        assert_eq!(mesa.traer().unwrap(), Traido::YaEstaba(ruta), "{ya_hay:?}");
        assert_eq!(mesa.hay().len(), 3);
    }
    // Un enlace duro de otro modelo a una de las partes no hace que se tome por ella.
    let mesa = Mesa::nueva();
    let nombres = ["M-00001-OF-00003.GGUF", "M-00002-OF-00003.GGUF"];
    let ultima = mesa.poner("M-00003-OF-00003.GGUF", CONTENIDOS[2]);
    for (nombre, contenido) in nombres.iter().zip(CONTENIDOS) {
        mesa.poner(nombre, contenido);
    }
    std::fs::hard_link(ultima, mesa.modelos().join("a-Q4.gguf")).unwrap();
    let traido = mesa.traer();
    assert!(matches!(traido, Ok(Traido::YaEstaba(_))), "{traido:?}");
    // De verdad es otro contenido: se dice antes de bajar nada.
    let mesa = Mesa::nueva();
    mesa.poner("M-00001-OF-00003.GGUF", b"la cambiad");
    assert!(mesa.fallo().contains("No se toca"));
    assert_eq!(mesa.pedidos(), []);
}

/// Los enlaces que ya hay en la carpeta no llevan lo que se escribe a otro sitio ni sacan nada de
/// donde apuntan.
#[cfg(unix)]
#[test]
fn los_enlaces_de_la_carpeta_no_sacan_nada_de_ella() {
    use std::os::unix::fs::symlink;
    let mesa = Mesa::nueva();
    let fuera = mesa.raiz.path().join("fuera");
    ficheros::crear_carpeta(&fuera).unwrap();

    // El parcial.
    let ajeno = fuera.join("ajeno");
    ficheros::escribir(&ajeno, "del usuario").unwrap();
    let parcial = mesa.modelos().join(format!("{}.parcial", parte(2)));
    symlink(&ajeno, &parcial).unwrap();
    assert!(mesa.fallo().contains("no es un fichero normal"));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(ficheros::leer(&ajeno).unwrap(), "del usuario");
    std::fs::remove_file(&parcial).unwrap();

    // El destino, con un enlace que no lleva a nada.
    let destino = mesa.modelos().join(parte(3));
    symlink(fuera.join("no-existe"), &destino).unwrap();
    assert!(mesa.fallo().contains("No se toca"));
    assert_eq!(mesa.pedidos(), []);
    std::fs::remove_file(&destino).unwrap();

    // La subcarpeta antigua: lo de detrás no se mueve.
    let detras = fuera.join("m-00001-of-00003.gguf");
    std::fs::write(&detras, CONTENIDOS[0]).unwrap();
    symlink(&fuera, mesa.modelos().join("Q4")).unwrap();
    // Uno igual que es un enlace no se comparte: el nuevo nombre sería otro enlace.
    let enlace = mesa.modelos().join("otro-00001-of-00002.gguf");
    symlink(&detras, enlace).unwrap();
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos().len(), 3);
    assert_eq!(std::fs::read(&detras).unwrap(), CONTENIDOS[0]);
    mesa.exigir_completo();
}

/// Un modelo que la persona tiene enlazado a otro disco, si es el pedido, vale.
#[cfg(unix)]
#[test]
fn una_parte_que_es_un_enlace_a_la_buena_se_aprovecha() {
    let mesa = Mesa::nueva();
    let fuera = mesa.raiz.path().join("fuera.gguf");
    std::fs::write(&fuera, CONTENIDOS[1]).unwrap();
    std::os::unix::fs::symlink(&fuera, mesa.modelos().join(parte(2))).unwrap();
    mesa.traer().unwrap();
    assert_eq!(mesa.pedidos().len(), 2);
    mesa.exigir_completo();
}
