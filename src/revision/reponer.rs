//! Reponer los modelos útiles del registro que faltan en la carpeta de modelos, y sacar del
//! registro los que faltan y no ganan nada.
//!
//! Lo que se decide lo deciden piezas puras: `origenes::completar_origenes` y
//! `ausentes::clasificar`. Aquí se lee y se escribe el registro, se pregunta a Hugging Face y se
//! descarga con la pieza de siempre (`traer::preparar`). Un fallo con un modelo no para los
//! demás: se anota y se sigue.

use std::path::{Path, PathBuf};

use super::ausentes::{clasificar, Util};
use super::catalogo::{CatalogoDeModelos, DetalleDeRepositorio};
use super::descarga::Aviso;
use super::donde_se_cargan::DondeSeCargan;
use super::juegos_del_repositorio::partidos_completos;
use super::lo_medido::{self, FicherosDeLosModelos, LoMedido};
use super::mensajes;
use super::origenes::{self, completar_origenes, ListaIlegible};
use super::propuesta::{ParaRetirar, Procedencia};
use super::tabla::lista::FicheroGuardado;
use super::traer::{
    self, comprobar_el_nombre_en_modelos, preparar, ModeloPedido, NoTraido, SeQueda,
    SiLoTienenAbierto,
};
use crate::error::{Error, Resultado};
use crate::motor::fichero_de_modelo::con_extension;
use crate::motor::partes::{leer_parte, PRIMERA_PARTE};
use crate::plataforma::nombres::RutaRelativaNoValida;
use crate::registro::con_sus_tandas::para_decidir_con_las_tandas;
use crate::registro::modelo::{self, Registro};

/// Lo que la reposición necesita del mundo.
pub struct Entorno<'a> {
    /// Las carpetas de modelos y de revisiones, los márgenes, la fuente y el disco.
    pub descarga: traer::Entorno<'a>,
    pub catalogo: &'a dyn CatalogoDeModelos,
    /// Los repositorios que ya contestó la búsqueda en curso: no se vuelven a pedir.
    pub detalles: &'a [DetalleDeRepositorio],
    pub tarjeta: &'a str,
    /// El nombre, sin extensión, del modelo de la configuración.
    pub modelo_en_uso: Option<&'a str>,
    pub se_cargan: &'a DondeSeCargan,
    pub ruta_del_registro: &'a Path,
    /// Las tandas del banco, para completar las entradas que no dicen de qué encargos salen.
    pub carpeta_de_las_tandas: &'a Path,
    /// El día de hoy, `AAAA-MM-DD`, para la retirada.
    pub dia: &'a str,
}

/// En qué quedó la reposición.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reposicion {
    pub repuestos: Vec<Repuesto>,
    pub sin_reponer: Vec<SinReponer>,
    /// Los que faltaban y no ganan nada: quedan retirados en esta tarjeta.
    pub fuera_del_registro: Vec<String>,
    /// Los que faltan y no se sabe si son útiles: ni se reponen ni se retiran.
    pub sin_decidir: Vec<String>,
    /// Aquellos por cuyas notas no se ha retirado ninguno, porque su fichero no es el que se midió o no
    /// se ha podido comprobar, con el motivo.
    pub no_son_los_medidos: Vec<(String, String)>,
    /// Cuántas entradas del registro ganaron su origen.
    pub origenes_completados: usize,
    /// Las listas de búsquedas anteriores que no se pudieron leer.
    pub listas_ilegibles: Vec<ListaIlegible>,
}

impl Reposicion {
    /// Si faltaba algún modelo del registro.
    pub fn hubo_ausentes(&self) -> bool {
        !(self.repuestos.is_empty()
            && self.sin_reponer.is_empty()
            && self.fuera_del_registro.is_empty()
            && self.sin_decidir.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repuesto {
    pub nombre: String,
    /// El repositorio de Hugging Face del que se bajó.
    pub repositorio: String,
    /// Lo que pesa, con todas sus partes.
    pub bytes: u64,
    /// Si hubo que pedirle algo a Hugging Face, o bastó con lo que ya había en el disco.
    pub se_bajo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinReponer {
    pub nombre: String,
    pub motivo: MotivoSinReponer,
}

/// Por qué no se repuso un modelo útil.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotivoSinReponer {
    SinOrigen,
    FalloAlConsultar(String),
    YaNoEstaEnElSitio,
    HuellaCambiada,
    SinTamano,
    HayOtroFichero,
    FalloAlDescargar(String),
    /// El nombre del registro no vale como fichero de la carpeta de los modelos.
    NombreNoValido(String),
    /// Está entero en la subcarpeta donde lo dejó una versión anterior, y no se puede mover ni compartir.
    SeQuedaDondeEsta(SeQueda),
}

/// Lo que va pasando, para decirlo según ocurre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AvisoDeReposicion {
    Empieza {
        nombre: String,
        repositorio: String,
        /// Lo que hay que bajar; 0 si basta con lo que ya hay en el disco.
        bytes: u64,
    },
    Descarga(Aviso),
    /// Va a leer un fichero entero para saber si es el que se midió.
    Comprueba {
        fichero: String,
        bytes: u64,
    },
}

pub fn reponer(
    entorno: &Entorno,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Resultado<Reposicion> {
    let mut registro = modelo::leer_tal_cual(entorno.ruta_del_registro)?;
    let de_las_listas = origenes::de_las_listas(&entorno.descarga.carpeta_de_revisiones)?;
    let mut conocidos = origenes::de_la_busqueda(entorno.detalles);
    conocidos.extend(de_las_listas.conocidos);
    let origenes_completados = completar_origenes(&mut registro, &conocidos);
    let se_cargan = entorno.se_cargan;
    let en_modelos = se_cargan.y_el_configurado(se_cargan.modelos_con_tamano()?);
    let ausentes = clasificar(
        &para_decidir_con_las_tandas(registro.clone(), entorno.carpeta_de_las_tandas),
        entorno.tarjeta,
        &en_modelos,
        entorno.modelo_en_uso,
    );
    let mut reposicion = Reposicion {
        sin_decidir: ausentes.sin_decidir.clone(),
        origenes_completados,
        listas_ilegibles: de_las_listas.ilegibles,
        ..Reposicion::default()
    };
    for util in &ausentes.utiles {
        match reponer_uno(util, entorno, avisar) {
            Ok(repuesto) => reposicion.repuestos.push(repuesto),
            Err(motivo) => reposicion.sin_reponer.push(SinReponer {
                nombre: util.nombre.clone(),
                motivo,
            }),
        }
    }
    let mut lo_medido = LoMedido::default();
    let (no_utiles, sin_retirar): (Vec<ParaRetirar>, Vec<ParaRetirar>) =
        ausentes.no_utiles.into_iter().partition(|ausente| {
            let en_uso = entorno.modelo_en_uso;
            let mut ficheros = LosQueSeCargan { entorno, avisar };
            lo_medido.dejan_retirar(ausente, en_uso, &ausentes.procedencia, &mut ficheros)
        });
    let sin_retirar = sin_retirar.into_iter().map(|ausente| ausente.nombre);
    reposicion.sin_decidir.extend(sin_retirar);
    reposicion.no_son_los_medidos = lo_medido.los_que_no();
    reposicion.fuera_del_registro =
        retirar_los_no_utiles(&mut registro, &no_utiles, entorno.tarjeta, entorno.dia);
    if origenes_completados > 0 || !reposicion.fuera_del_registro.is_empty() {
        modelo::escribir(entorno.ruta_del_registro, &registro)?;
    }
    Ok(reposicion)
}

struct LosQueSeCargan<'a, 'e> {
    entorno: &'a Entorno<'e>,
    avisar: &'a mut dyn FnMut(AvisoDeReposicion),
}

impl FicherosDeLosModelos for LosQueSeCargan<'_, '_> {
    fn con_que_se_carga(&self, nombre: &str) -> Resultado<PathBuf> {
        self.entorno.se_cargan.el_de(nombre)
    }

    fn es_el_medido(&mut self, ruta: &Path, medido: &Procedencia) -> Resultado<bool> {
        lo_medido::es_el_medido(ruta, medido, &mut |fichero, bytes| {
            let fichero = fichero.to_string();
            (self.avisar)(AvisoDeReposicion::Comprueba { fichero, bytes });
        })
    }
}

/// Antes de bajar nada se comprueba que el modelo de su origen sigue siendo el que se midió.
fn reponer_uno(
    util: &Util,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Result<Repuesto, MotivoSinReponer> {
    let no_valido =
        |motivo: RutaRelativaNoValida| MotivoSinReponer::NombreNoValido(motivo.to_string());
    let al_descargar = |fallo: Error| MotivoSinReponer::FalloAlDescargar(fallo.to_string());
    // El registro es un fichero que se puede editar: el nombre se comprueba antes que nada.
    comprobar_el_nombre_en_modelos(&con_extension(&util.nombre)).map_err(no_valido)?;
    let origen = util.origen.as_ref().ok_or(MotivoSinReponer::SinOrigen)?;
    let en_el_sitio = el_del_sitio(&origen.repositorio, &origen.fichero, entorno)?;
    let misma_huella = en_el_sitio
        .huella_sha256
        .as_deref()
        .is_some_and(|h| h.eq_ignore_ascii_case(&util.huella));
    if !misma_huella {
        return Err(MotivoSinReponer::HuellaCambiada);
    }
    let bytes = en_el_sitio.tamano.ok_or(MotivoSinReponer::SinTamano)?;
    let repuesto = |se_bajo: bool| Repuesto {
        nombre: util.nombre.clone(),
        repositorio: origen.repositorio.clone(),
        bytes,
        se_bajo,
    };
    let pedido = ModeloPedido::nuevo(&origen.repositorio, &en_el_sitio)
        .map_err(al_descargar)?
        .con_el_nombre(&util.nombre)
        .map_err(no_valido)?;
    let descarga = &entorno.descarga;
    // Quien lanza la revisión no ha pedido este modelo: no se le hace cerrar nada si basta un enlace.
    let abierto = SiLoTienenAbierto::SeComparte;
    let preparado = preparar(&pedido, descarga, abierto, &mut |aviso| {
        // Lo demás que se dice al preparar tampoco le interesa.
        if matches!(
            aviso,
            Aviso::NoSeAprovecha { .. } | Aviso::CopiaSobrante { .. }
        ) {
            avisar(AvisoDeReposicion::Descarga(aviso));
        }
    })
    .map_err(|fallo| match fallo {
        NoTraido::HayOtro(_) => MotivoSinReponer::HayOtroFichero,
        NoTraido::Fallo(fallo) => al_descargar(fallo),
    })?;
    if let Some(queda) = preparado.donde_se_queda() {
        return Err(MotivoSinReponer::SeQuedaDondeEsta(queda.clone()));
    }
    let se_baja = preparado.hay_que_bajar();
    if !preparado.ya_estaba() {
        avisar(AvisoDeReposicion::Empieza {
            nombre: util.nombre.clone(),
            repositorio: origen.repositorio.clone(),
            bytes: preparado.por_bajar(),
        });
    }
    preparado
        .completar(descarga, &mut |aviso| {
            avisar(AvisoDeReposicion::Descarga(aviso))
        })
        .map_err(al_descargar)?;
    Ok(repuesto(se_baja))
}

/// El modelo que empieza en `fichero` tal como está ahora en su repositorio, con todas sus partes si
/// está partido.
fn el_del_origen(
    detalle: &DetalleDeRepositorio,
    fichero: &str,
) -> Result<FicheroGuardado, MotivoSinReponer> {
    // La cuantización no hace falta para traerlo.
    let cuantizacion = "";
    let guardado = if leer_parte(fichero).is_some_and(|parte| parte.total > PRIMERA_PARTE) {
        partidos_completos(&detalle.ficheros)
            .into_iter()
            .find(|partes| partes.first().is_some_and(|p| p.nombre == fichero))
            .and_then(|partes| {
                FicheroGuardado::partido(partes.into_iter().cloned().collect(), cuantizacion)
            })
    } else {
        detalle
            .ficheros
            .iter()
            .find(|f| f.nombre == fichero)
            .map(|f| FicheroGuardado::entero(f, cuantizacion))
    };
    guardado.ok_or(MotivoSinReponer::YaNoEstaEnElSitio)
}

/// El modelo como lo dio la búsqueda o, si no está en lo que contestó, como lo dé Hugging Face ahora: la
/// búsqueda solo guarda las cuantizaciones de `[revision]`, y el registro puede tener otra.
fn el_del_sitio(
    repositorio: &str,
    fichero: &str,
    entorno: &Entorno,
) -> Result<FicheroGuardado, MotivoSinReponer> {
    let en_la_busqueda = entorno
        .detalles
        .iter()
        .find(|d| d.id.eq_ignore_ascii_case(repositorio))
        .and_then(|detalle| el_del_origen(detalle, fichero).ok());
    if let Some(guardado) = en_la_busqueda {
        return Ok(guardado);
    }
    let detalle = entorno
        .catalogo
        .detalle(repositorio)
        .map_err(|fallo| MotivoSinReponer::FalloAlConsultar(fallo.to_string()))?
        .datos;
    el_del_origen(&detalle, fichero)
}

/// Saca del registro de `ruta_del_registro` los no útiles, como la reposición, y lo escribe si
/// sacó alguno. Es la que usa `revisión: cerrar`. Devuelve sus nombres.
pub(crate) fn sacar_del_registro(
    ruta_del_registro: &Path,
    no_utiles: &[ParaRetirar],
    tarjeta: &str,
    dia: &str,
) -> Resultado<Vec<String>> {
    if no_utiles.is_empty() {
        return Ok(Vec::new());
    }
    let mut registro = modelo::leer_tal_cual(ruta_del_registro)?;
    let fuera = retirar_los_no_utiles(&mut registro, no_utiles, tarjeta, dia);
    modelo::escribir(ruta_del_registro, &registro)?;
    Ok(fuera)
}

/// Marca retiradas en esta tarjeta las entradas de los no útiles, con su motivo. Las de otras
/// tarjetas no se tocan: allí el mismo modelo puede ganar. Tampoco las de otro fichero que se llamó
/// igual: sus notas no se han comparado. Devuelve sus nombres.
fn retirar_los_no_utiles(
    registro: &mut Registro,
    no_utiles: &[ParaRetirar],
    tarjeta: &str,
    dia: &str,
) -> Vec<String> {
    for retirar in no_utiles {
        let motivo = mensajes::motivo_de_retirada_por_ausencia(retirar);
        for entrada in registro.modelo.iter_mut().filter(|e| {
            e.tarjeta == tarjeta
                && e.retirado_el.is_none()
                && e.modelo().is_some_and(|modelo| modelo == retirar.nombre)
                && e.huella_sha256.eq_ignore_ascii_case(&retirar.huella_sha256)
        }) {
            entrada.retirado_el = Some(dia.to_string());
            entrada.motivo_de_retirada = Some(motivo.clone());
        }
    }
    no_utiles.iter().map(|r| r.nombre.clone()).collect()
}

#[cfg(test)]
mod pruebas {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::*;
    use crate::banco::resultados::{FilaDeDesempeno, FILAS_DE_DESEMPENO};
    use crate::error::Error;
    use crate::ficheros;
    use crate::motor::carpeta_de_modelos::modelos_con_tamano;
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::{
        CodigoPuntuadoCon, EntradaDeModelo, NotaDeClase, NotasDeFamilia, Origen,
    };
    use crate::revision::catalogo::{FicheroDelRepositorio, Pagina, Respuesta};
    use crate::revision::descarga::Fuente;
    use crate::revision::pruebas_comunes::{
        sobra_espacio, FuenteFija, CONTENIDO_DE_LA_FUENTE_FIJA as CONTENIDO,
    };

    use crate::revision::pruebas_comunes::TARJETA;
    use crate::revision::traer::PorQueSeQueda;
    const DIA: &str = "2026-11-24";

    fn huella_del_contenido() -> String {
        ficheros::huella_sha256_de_bytes(CONTENIDO)
    }

    /// Contesta el detalle de los repositorios que se le dan, y anota cuáles se le pidieron. No
    /// busca: la reposición no busca.
    #[derive(Default)]
    struct CatalogoDeDetalles {
        detalles: Vec<DetalleDeRepositorio>,
        pedidos: RefCell<Vec<String>>,
    }

    impl CatalogoDeModelos for CatalogoDeDetalles {
        fn listar(&self, _: &str) -> Resultado<Pagina> {
            Err(Error::Revision("la reposición no lista".into()))
        }

        fn fichero_de_texto(&self, _: &str) -> Resultado<Option<String>> {
            Err(Error::Revision(
                "la reposición no pide ficheros de texto".into(),
            ))
        }

        fn detalle(&self, repositorio: &str) -> Resultado<Respuesta<DetalleDeRepositorio>> {
            self.pedidos.borrow_mut().push(repositorio.to_string());
            let datos = self
                .detalles
                .iter()
                .find(|d| d.id == repositorio)
                .cloned()
                .ok_or_else(|| Error::Revision(format!("no existe «{repositorio}»")))?;
            Ok(Respuesta {
                datos,
                en_bruto: String::new(),
            })
        }
    }

    /// Un repositorio con un fichero, de la huella y el tamaño que se digan.
    fn repositorio(id: &str, fichero: &str, huella: Option<&str>) -> DetalleDeRepositorio {
        DetalleDeRepositorio {
            id: id.into(),
            ultima_modificacion: None,
            descargas: None,
            licencia: None,
            ficheros: vec![FicheroDelRepositorio {
                nombre: fichero.into(),
                tamano: Some(CONTENIDO.len() as u64),
                huella_sha256: huella.map(str::to_string),
            }],
        }
    }

    /// Un modelo de esta tarjeta con la misma nota en todo, con la huella del contenido de la
    /// fuente fija y su origen en `r/<nombre>`.
    fn modelo(nombre: &str, nota: f64) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.tarjeta = TARJETA.into();
        e.tanda = format!("tanda-{nombre}");
        e.huella_sha256 = huella_del_contenido();
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::PruebasOcultas);
        e.familias = NotasDeFamilia {
            oficio: Some(nota),
            criterio: Some(nota),
            uso: Some(nota),
        };
        e.clase = FILAS_DE_DESEMPENO
            .iter()
            .map(|&fila| NotaDeClase {
                clase: fila,
                nota: Some(nota),
                inventados: 0,
                tokens_por_segundo: Some(10.0),
            })
            .collect();
        e.origen = Some(Origen {
            repositorio: format!("r/{nombre}"),
            fichero: format!("{nombre}-Q4_K_M.gguf"),
            tamano: Some(CONTENIDO.len() as u64),
            partes: None,
        });
        e
    }

    /// El repositorio del origen de `modelo(nombre, _)`, con el fichero de la fuente fija.
    fn su_repositorio(nombre: &str) -> DetalleDeRepositorio {
        repositorio(
            &format!("r/{nombre}"),
            &format!("{nombre}-Q4_K_M.gguf"),
            Some(&huella_del_contenido()),
        )
    }

    /// Lo que tiene dentro el fichero de cada modelo que está en la carpeta de modelos.
    const EL_PRESENTE: &str = "presente";

    /// Un modelo que está en la carpeta de modelos y es el que se midió.
    fn presente(nombre: &str, nota: f64) -> EntradaDeModelo {
        let mut e = modelo(nombre, nota);
        e.huella_sha256 = ficheros::huella_sha256_de_bytes(EL_PRESENTE.as_bytes());
        if let Some(origen) = &mut e.origen {
            origen.tamano = Some(EL_PRESENTE.len() as u64);
        }
        e
    }

    /// Una carpeta temporal con el registro, la carpeta de modelos (con los ficheros de
    /// `presentes`) y la de revisiones.
    struct Mesa {
        raiz: tempfile::TempDir,
    }

    impl Mesa {
        fn nueva(registro: &Registro, presentes: &[&str]) -> Self {
            let raiz = tempfile::tempdir().unwrap();
            let mesa = Self { raiz };
            ficheros::crear_carpeta(&mesa.modelos()).unwrap();
            for nombre in presentes {
                ficheros::escribir(&mesa.modelos().join(con_extension(nombre)), EL_PRESENTE)
                    .unwrap();
            }
            modelo::escribir(&mesa.registro(), registro).unwrap();
            mesa
        }

        fn modelos(&self) -> std::path::PathBuf {
            self.raiz.path().join("modelos")
        }

        /// El configurado, en su otra carpeta si la prueba lo ha puesto en ella.
        fn se_cargan(&self, en_uso: Option<&str>) -> DondeSeCargan {
            let se_cargan = DondeSeCargan::de_la_carpeta(self.modelos());
            let suyo = en_uso.map(|nombre| self.en_otra_carpeta(nombre));
            match suyo.filter(|ruta| ruta.is_file()) {
                Some(suyo) => se_cargan.con_el_configurado(suyo),
                None => se_cargan,
            }
        }

        fn en_otra_carpeta(&self, nombre: &str) -> std::path::PathBuf {
            self.raiz.path().join("otra").join(con_extension(nombre))
        }

        fn registro(&self) -> std::path::PathBuf {
            self.raiz.path().join("registro-de-modelos.toml")
        }

        fn leer_registro(&self) -> Registro {
            modelo::leer(&self.registro()).unwrap()
        }
    }

    /// Lo que pasó al reponer: el resultado, los ficheros que se abrieron y los avisos.
    struct Hecho {
        reposicion: Reposicion,
        abiertos: Vec<(String, String)>,
        avisos: Vec<AvisoDeReposicion>,
    }

    fn reponer_en(
        mesa: &Mesa,
        catalogo: &CatalogoDeDetalles,
        detalles: &[DetalleDeRepositorio],
        en_uso: Option<&str>,
    ) -> Hecho {
        reponer_con(mesa, catalogo, detalles, en_uso, &[])
    }

    fn reponer_con(
        mesa: &Mesa,
        catalogo: &CatalogoDeDetalles,
        detalles: &[DetalleDeRepositorio],
        en_uso: Option<&str>,
        ficheros_en_uso: &[PathBuf],
    ) -> Hecho {
        let enlazar = &crate::revision::descarga::enlazar;
        reponer_enlazando(mesa, catalogo, detalles, en_uso, ficheros_en_uso, enlazar)
    }

    fn reponer_enlazando(
        mesa: &Mesa,
        catalogo: &CatalogoDeDetalles,
        detalles: &[DetalleDeRepositorio],
        en_uso: Option<&str>,
        ficheros_en_uso: &[PathBuf],
        enlazar: ficheros::Enlazar,
    ) -> Hecho {
        let abiertos = RefCell::new(Vec::new());
        let fuente_de = |repositorio: &str, fichero: &str| -> Box<dyn Fuente> {
            abiertos
                .borrow_mut()
                .push((repositorio.to_string(), fichero.to_string()));
            Box::new(FuenteFija)
        };
        let ruta_del_registro = mesa.registro();
        let entorno = Entorno {
            descarga: traer::Entorno {
                carpeta_de_revisiones: mesa.raiz.path().join("revisiones"),
                carpeta_de_modelos: mesa.modelos(),
                margen_disco_mib: 0,
                avisar_cada_mib: 512,
                fuente_de: &fuente_de,
                espacio_libre: &sobra_espacio,
                enlazar,
                ficheros_en_uso: ficheros_en_uso.to_vec(),
                ficha: &ficheros::ficha,
                tomar_el_turno: &traer::tomar_el_turno,
            },
            catalogo,
            detalles,
            tarjeta: TARJETA,
            modelo_en_uso: en_uso,
            se_cargan: &mesa.se_cargan(en_uso),
            ruta_del_registro: &ruta_del_registro,
            carpeta_de_las_tandas: &ruta_del_registro.with_file_name("resultados"),
            dia: DIA,
        };
        let mut avisos = Vec::new();
        let reposicion = reponer(&entorno, &mut |aviso| avisos.push(aviso)).unwrap();
        Hecho {
            reposicion,
            abiertos: abiertos.into_inner(),
            avisos,
        }
    }

    fn catalogo_con(detalles: Vec<DetalleDeRepositorio>) -> CatalogoDeDetalles {
        CatalogoDeDetalles {
            detalles,
            ..CatalogoDeDetalles::default()
        }
    }

    fn sin_reponer(nombre: &str, motivo: MotivoSinReponer) -> Vec<SinReponer> {
        vec![SinReponer {
            nombre: nombre.into(),
            motivo,
        }]
    }

    #[test]
    fn un_util_ausente_se_baja_con_el_nombre_del_registro_y_su_huella() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.repuestos,
            [Repuesto {
                nombre: "b".into(),
                repositorio: "r/b".into(),
                bytes: CONTENIDO.len() as u64,
                se_bajo: true,
            }]
        );
        assert!(hecho.reposicion.sin_reponer.is_empty());
        assert_eq!(
            hecho.abiertos,
            [("r/b".to_string(), "b-Q4_K_M.gguf".to_string())]
        );
        assert_eq!(
            std::fs::read(mesa.modelos().join("b.gguf")).unwrap(),
            CONTENIDO
        );
        assert_eq!(
            hecho.avisos.first(),
            Some(&AvisoDeReposicion::Empieza {
                nombre: "b".into(),
                repositorio: "r/b".into(),
                bytes: CONTENIDO.len() as u64,
            })
        );
    }

    #[test]
    fn sin_origen_no_se_pide_nada_y_queda_sin_reponer() {
        let mut b = modelo("b", 4.0);
        b.origen = None;
        let registro = Registro {
            modelo: vec![presente("a", 3.0), b],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.sin_reponer,
            sin_reponer("b", MotivoSinReponer::SinOrigen)
        );
        assert!(catalogo.pedidos.borrow().is_empty());
        assert!(hecho.abiertos.is_empty());
    }

    /// Lo que una versión anterior midió con una sola parte de un partido no se toma por un modelo que
    /// falta: sus cifras siguen en el fichero. Si la parte era la única, su modelo sí falta.
    #[test]
    fn lo_medido_con_un_trozo_ni_se_repone_ni_sale_del_registro() {
        let registro = Registro {
            modelo: vec![
                presente("a", 3.0),
                modelo("trozo-00001-of-00002", 1.0),
                modelo("solo-00001-of-00001", 1.0),
            ],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let hecho = reponer_en(&mesa, &catalogo_con(vec![]), &[], None);
        assert_eq!(hecho.reposicion.sin_reponer, vec![]);
        assert_eq!(hecho.reposicion.fuera_del_registro, ["solo"]);
        let guardado = modelo::leer_tal_cual(&mesa.registro()).unwrap();
        let retiradas: Vec<bool> = guardado
            .modelo
            .iter()
            .map(|e| e.retirado_el.is_some())
            .collect();
        assert_eq!(retiradas, [false, false, true]);
    }

    /// Un nombre del registro que saldría de la carpeta de los modelos no se baja ni se pide.
    #[test]
    fn un_nombre_que_sale_de_la_carpeta_no_se_repone() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("../fuera", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![su_repositorio("../fuera")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert!(
            matches!(
                hecho.reposicion.sin_reponer.as_slice(),
                [uno] if matches!(uno.motivo, MotivoSinReponer::NombreNoValido(_))
            ),
            "{:?}",
            hecho.reposicion.sin_reponer
        );
        assert!(catalogo.pedidos.borrow().is_empty());
        assert!(hecho.abiertos.is_empty());
        assert!(!mesa.modelos().join("../fuera.gguf").exists());
    }

    /// `modelo("b", _)` medido como un partido en dos, y el repositorio que lo tiene.
    fn partido_en_dos() -> (EntradaDeModelo, DetalleDeRepositorio) {
        let huella = huella_del_contenido();
        let partes = [1, 2].map(|n| format!("Q4/b-Q4_K_M-0000{n}-of-00002.gguf"));
        let mut b = modelo("b", 4.0);
        b.huella_sha256 = crate::motor::partes::huella_del_conjunto(&[&huella, &huella]);
        if let Some(origen) = &mut b.origen {
            origen.fichero = partes[0].clone();
        }
        let mut sitio = repositorio("r/b", &partes[0], Some(&huella));
        let mut segunda = sitio.ficheros[0].clone();
        segunda.nombre = partes[1].clone();
        sitio.ficheros.push(segunda);
        (b, sitio)
    }

    /// La huella que se compara es la de todas las partes, no la de la primera.
    #[test]
    fn un_partido_se_repone_entero_con_el_nombre_del_registro() {
        let (b, sitio) = partido_en_dos();
        let registro = Registro {
            modelo: vec![presente("a", 3.0), b],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let hecho = reponer_en(&mesa, &catalogo_con(vec![sitio]), &[], None);
        assert_eq!(hecho.reposicion.sin_reponer, []);
        assert_eq!(hecho.abiertos.len(), 2);
        let en_modelos = modelos_con_tamano(&mesa.modelos()).unwrap();
        let b = (
            "b-00001-of-00002.gguf".to_string(),
            2 * CONTENIDO.len() as u64,
        );
        assert!(en_modelos.contains(&b), "{en_modelos:?}");
        assert_eq!(hecho.reposicion.repuestos[0].bytes, b.1);
    }

    /// Lo que dejó una versión anterior en la subcarpeta se mueve sin bajar nada, y se dice así; si es
    /// el modelo de la configuración, se queda donde ella lo busca.
    #[test]
    fn lo_de_la_subcarpeta_se_mueve_sin_anunciar_bajada_y_lo_configurado_se_queda() {
        for configurado in [false, true] {
            let (b, sitio) = partido_en_dos();
            let registro = Registro {
                modelo: vec![presente("a", 3.0), b],
            };
            let mesa = Mesa::nueva(&registro, &["a"]);
            let antiguos: Vec<PathBuf> = sitio
                .ficheros
                .iter()
                .map(|f| mesa.modelos().join(&f.nombre))
                .collect();
            ficheros::crear_carpeta(&mesa.modelos().join("Q4")).unwrap();
            for antiguo in &antiguos {
                std::fs::write(antiguo, CONTENIDO).unwrap();
            }
            let en_uso = if configurado { &antiguos[..] } else { &[] };
            let hecho = reponer_con(&mesa, &catalogo_con(vec![sitio]), &[], None, en_uso);
            assert!(hecho.abiertos.is_empty());
            assert!(antiguos.iter().all(|ruta| ruta.exists() == configurado));
            if configurado {
                let motivo = MotivoSinReponer::SeQuedaDondeEsta(SeQueda {
                    ruta: antiguos[0].clone(),
                    por_que: PorQueSeQueda::LoBuscaLaConfiguracion {
                        fichero: antiguos[0].clone(),
                    },
                });
                assert_eq!(hecho.reposicion.sin_reponer, sin_reponer("b", motivo));
                assert_eq!(hecho.avisos, []);
            } else {
                assert!(!hecho.reposicion.repuestos[0].se_bajo);
                let anunciado = &hecho.avisos[0];
                assert!(matches!(
                    anunciado,
                    AvisoDeReposicion::Empieza { bytes: 0, .. }
                ));
            }
        }
    }

    /// El partido `b` del registro, entero en la subcarpeta donde lo dejaba una versión anterior.
    fn mesa_con_b_en_su_subcarpeta() -> (Mesa, DetalleDeRepositorio, Vec<PathBuf>) {
        let (b, sitio) = partido_en_dos();
        let registro = Registro {
            modelo: vec![presente("a", 3.0), b],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        ficheros::crear_carpeta(&mesa.modelos().join("Q4")).unwrap();
        let en_su_sitio = |f: &FicheroDelRepositorio| mesa.modelos().join(&f.nombre);
        let antiguos: Vec<PathBuf> = sitio.ficheros.iter().map(en_su_sitio).collect();
        for antiguo in &antiguos {
            std::fs::write(antiguo, CONTENIDO).unwrap();
        }
        (mesa, sitio, antiguos)
    }

    #[test]
    fn si_se_queda_por_un_enlace_se_dice_cual() {
        let (mesa, sitio, antiguos) = mesa_con_b_en_su_subcarpeta();
        let enlace = mesa.modelos().join("e.gguf");
        ficheros::para_pruebas::enlazar_fichero(&antiguos[1], &enlace);
        let hecho = reponer_en(&mesa, &catalogo_con(vec![sitio]), &[], None);
        let motivo = MotivoSinReponer::SeQuedaDondeEsta(SeQueda {
            ruta: antiguos[0].clone(),
            por_que: PorQueSeQueda::LeLlevaUnEnlace {
                fichero: antiguos[1].clone(),
                enlace: "e.gguf".into(),
            },
        });
        assert_eq!(hecho.reposicion.sin_reponer, sin_reponer("b", motivo));
        assert!(hecho.abiertos.is_empty());
        assert!(antiguos.iter().all(|ruta| ruta.exists()));
    }

    /// Un útil que otro programa está leyendo vale igual: basta con darle su nombre.
    #[cfg(windows)]
    #[test]
    fn uno_que_otro_esta_leyendo_se_comparte_o_se_dice_que_lo_impide() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let sin_enlaces = |_: &Path, _: &Path| Err(std::io::Error::other("no admitido"));
        for con_enlaces in [true, false] {
            let (mesa, sitio, antiguos) = mesa_con_b_en_su_subcarpeta();
            let abierto = std::fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&antiguos[1])
                .unwrap();
            let enlazar: ficheros::Enlazar = if con_enlaces {
                &crate::revision::descarga::enlazar
            } else {
                &sin_enlaces
            };
            let catalogo = catalogo_con(vec![sitio]);
            let hecho = reponer_enlazando(&mesa, &catalogo, &[], None, &[], enlazar);
            drop(abierto);
            assert!(hecho.abiertos.is_empty());
            assert!(antiguos[1].exists());
            let disponibles = modelos_con_tamano(&mesa.modelos()).unwrap();
            let esta = |(nombre, _): &(String, u64)| nombre == "b-00001-of-00002.gguf";
            assert_eq!(disponibles.iter().any(esta), con_enlaces);
            if con_enlaces {
                assert_eq!(hecho.reposicion.sin_reponer, []);
                assert!(!hecho.reposicion.repuestos[0].se_bajo);
            } else {
                let motivo = MotivoSinReponer::SeQuedaDondeEsta(SeQueda {
                    ruta: antiguos[0].clone(),
                    por_que: PorQueSeQueda::AbiertoYSinEnlaces {
                        fichero: antiguos[1].clone(),
                        causa: "no admitido".into(),
                    },
                });
                assert_eq!(hecho.reposicion.sin_reponer, sin_reponer("b", motivo));
                assert!(antiguos[0].exists());
            }
        }
    }

    /// Se baja habiendo uno que podría ser el mismo: quien lo ve tiene que saber por qué.
    #[cfg(windows)]
    #[test]
    fn si_otro_igual_no_se_deja_leer_se_dice() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let otro = mesa.modelos().join("otro.gguf");
        std::fs::write(&otro, CONTENIDO).unwrap();
        let abierto = std::fs::File::options().write(true).open(&otro).unwrap();
        let hecho = reponer_en(&mesa, &catalogo_con(vec![su_repositorio("b")]), &[], None);
        drop(abierto);
        assert!(hecho.reposicion.repuestos[0].se_bajo);
        let primero = &hecho.avisos[0];
        assert!(
            matches!(primero, AvisoDeReposicion::Descarga(Aviso::NoSeAprovecha { fichero, .. }) if *fichero == otro),
            "{primero:?}"
        );
    }

    /// Con el nombre que tiene en su repositorio es otro modelo de la carpeta, que se puede estar
    /// usando: se comparte y no pierde el suyo.
    #[test]
    fn el_que_esta_en_la_carpeta_con_el_nombre_del_repositorio_se_queda() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let otro = mesa.modelos().join("b-Q4_K_M.gguf");
        std::fs::write(&otro, CONTENIDO).unwrap();
        let hecho = reponer_en(&mesa, &catalogo_con(vec![su_repositorio("b")]), &[], None);
        assert!(hecho.abiertos.is_empty());
        assert!(!hecho.reposicion.repuestos[0].se_bajo);
        assert!(otro.exists() && mesa.modelos().join("b.gguf").exists());
    }

    /// La búsqueda solo guarda las cuantizaciones de la configuración: lo que no está en lo que
    /// contestó se pregunta, y solo entonces se dice que ya no está.
    #[test]
    fn uno_de_otra_cuantizacion_se_pregunta_antes_de_decir_que_ya_no_esta() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let otra = Some(huella_del_contenido());
        let de_la_busqueda = repositorio("r/b", "b-Q8_0.gguf", otra.as_deref());
        let catalogo = catalogo_con(vec![su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[de_la_busqueda], None);
        assert_eq!(hecho.reposicion.sin_reponer, []);
        assert_eq!(*catalogo.pedidos.borrow(), ["r/b"]);
        assert!(mesa.modelos().join("b.gguf").exists());
    }

    #[test]
    fn de_un_partido_que_cambio_o_que_ya_no_esta_entero_no_se_baja_nada() {
        for (cambia, motivo) in [
            (true, MotivoSinReponer::HuellaCambiada),
            (false, MotivoSinReponer::YaNoEstaEnElSitio),
        ] {
            let (b, mut sitio) = partido_en_dos();
            if cambia {
                sitio.ficheros[1].huella_sha256 = Some("otra".into());
            } else {
                sitio.ficheros.pop();
            }
            let registro = Registro {
                modelo: vec![presente("a", 3.0), b],
            };
            let mesa = Mesa::nueva(&registro, &["a"]);
            let hecho = reponer_en(&mesa, &catalogo_con(vec![sitio]), &[], None);
            assert_eq!(hecho.reposicion.sin_reponer, sin_reponer("b", motivo));
            assert!(hecho.abiertos.is_empty());
        }
    }

    #[test]
    fn con_la_huella_cambiada_en_el_sitio_no_se_descarga() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![repositorio("r/b", "b-Q4_K_M.gguf", Some("otra"))]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.sin_reponer,
            sin_reponer("b", MotivoSinReponer::HuellaCambiada)
        );
        assert!(hecho.abiertos.is_empty());
        assert!(!mesa.modelos().join("b.gguf").exists());
    }

    #[test]
    fn si_el_fichero_ya_no_esta_en_el_repositorio_no_se_descarga() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let otro_fichero = repositorio("r/b", "b-Q8_0.gguf", Some(&huella_del_contenido()));
        let catalogo = catalogo_con(vec![otro_fichero]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.sin_reponer,
            sin_reponer("b", MotivoSinReponer::YaNoEstaEnElSitio)
        );
        assert!(hecho.abiertos.is_empty());
    }

    #[test]
    fn un_fallo_de_descarga_no_para_el_siguiente() {
        // b gana el diagnóstico y c todo lo demás: los dos son útiles. La huella de b, en el
        // registro y en el sitio, no es la de lo que se baja: su descarga falla al comprobarla.
        let mut b = modelo("b", 2.0);
        b.huella_sha256 = "huella-de-b".into();
        for clase in b
            .clase
            .iter_mut()
            .filter(|c| c.clase == FilaDeDesempeno::Diagnostico)
        {
            clase.nota = Some(5.0);
        }
        let registro = Registro {
            modelo: vec![presente("a", 1.0), b, modelo("c", 3.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![
            repositorio("r/b", "b-Q4_K_M.gguf", Some("huella-de-b")),
            su_repositorio("c"),
        ]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(hecho.reposicion.sin_reponer.len(), 1);
        assert_eq!(hecho.reposicion.sin_reponer[0].nombre, "b");
        assert!(matches!(
            hecho.reposicion.sin_reponer[0].motivo,
            MotivoSinReponer::FalloAlDescargar(_)
        ));
        assert_eq!(
            hecho
                .reposicion
                .repuestos
                .iter()
                .map(|r| r.nombre.as_str())
                .collect::<Vec<_>>(),
            ["c"]
        );
        assert!(mesa.modelos().join("c.gguf").is_file());
        assert!(!mesa.modelos().join("b.gguf").exists());
    }

    #[test]
    fn uno_que_ya_esta_con_su_huella_no_se_baja() {
        // a está en la carpeta y gana el diagnóstico; b falta y gana lo demás. Solo se baja b.
        let mut a = presente("a", 1.0);
        for clase in a
            .clase
            .iter_mut()
            .filter(|c| c.clase == FilaDeDesempeno::Diagnostico)
        {
            clase.nota = Some(5.0);
        }
        let registro = Registro {
            modelo: vec![a, modelo("b", 3.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![su_repositorio("a"), su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.abiertos,
            [("r/b".to_string(), "b-Q4_K_M.gguf".to_string())]
        );
        assert_eq!(
            ficheros::leer(&mesa.modelos().join("a.gguf")).unwrap(),
            "presente"
        );
    }

    #[test]
    fn los_no_utiles_quedan_retirados_en_esta_tarjeta_y_no_en_otra() {
        let mut en_otra = modelo("b", 2.0);
        en_otra.tarjeta = "otra".into();
        let registro = Registro {
            modelo: vec![presente("a", 4.0), modelo("b", 2.0), en_otra],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(hecho.reposicion.fuera_del_registro, ["b"]);
        assert!(hecho.reposicion.repuestos.is_empty());
        assert!(hecho.abiertos.is_empty());
        let leido = mesa.leer_registro();
        let de = |tarjeta: &str| {
            leido
                .modelo
                .iter()
                .find(|e| e.nombre == "b" && e.tarjeta == tarjeta)
                .unwrap()
                .clone()
        };
        assert_eq!(de(TARJETA).retirado_el.as_deref(), Some(DIA));
        let motivo = de(TARJETA).motivo_de_retirada.unwrap();
        assert!(
            motivo.starts_with("Faltaba su fichero en «modelos». No gana ninguna clase"),
            "{motivo}"
        );
        assert_eq!(de("otra").retirado_el, None);
    }

    /// De dos medidas con el mismo nombre solo se comparó la última: la otra no se retira.
    #[test]
    fn de_un_ausente_solo_se_retira_la_medida_que_se_comparo() {
        let mut anterior = modelo("b", 5.0);
        anterior.huella_sha256 = "la del fichero de antes".into();
        anterior.medido_el = "2020-01-01 10:00".into();
        let registro = Registro {
            modelo: vec![presente("a", 4.0), anterior, modelo("b", 2.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let hecho = reponer_en(&mesa, &catalogo_con(vec![]), &[], None);
        assert_eq!(hecho.reposicion.fuera_del_registro, ["b"]);
        let retiradas: Vec<bool> = mesa
            .leer_registro()
            .modelo
            .iter()
            .map(|e| e.retirado_el.is_some())
            .collect();
        assert_eq!(retiradas, [false, false, true]);
    }

    #[test]
    fn el_origen_aprendido_de_la_busqueda_queda_en_el_registro() {
        let mut b = modelo("b", 4.0);
        b.origen = None;
        let registro = Registro {
            modelo: vec![presente("a", 3.0), b],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![]);
        let hecho = reponer_en(&mesa, &catalogo, &[su_repositorio("b")], None);
        assert_eq!(hecho.reposicion.origenes_completados, 1);
        assert_eq!(hecho.reposicion.repuestos.len(), 1);
        // El detalle ya lo había contestado la búsqueda: no se vuelve a pedir.
        assert!(catalogo.pedidos.borrow().is_empty());
        let leido = mesa.leer_registro();
        let origen = leido
            .modelo
            .iter()
            .find(|e| e.nombre == "b")
            .and_then(|e| e.origen.clone());
        assert_eq!(
            origen,
            Some(Origen {
                repositorio: "r/b".into(),
                fichero: "b-Q4_K_M.gguf".into(),
                tamano: Some(CONTENIDO.len() as u64),
                partes: None,
            })
        );
    }

    /// El configurado que no está en la carpeta de modelos se repone solo si falta de verdad: si se carga
    /// desde otra, no hay que bajarlo otra vez.
    #[test]
    fn el_configurado_que_se_carga_de_otra_carpeta_no_se_vuelve_a_bajar() {
        for en_otra in [true, false] {
            let registro = Registro {
                modelo: vec![presente("a", 3.0), modelo("uso", 4.0)],
            };
            let mesa = Mesa::nueva(&registro, &["a"]);
            if en_otra {
                let suyo = mesa.en_otra_carpeta("uso");
                ficheros::crear_carpeta(suyo.parent().unwrap()).unwrap();
                std::fs::write(&suyo, CONTENIDO).unwrap();
            }
            let catalogo = catalogo_con(vec![su_repositorio("uso")]);
            let hecho = reponer_en(&mesa, &catalogo, &[], Some("uso"));
            assert_eq!(hecho.abiertos.is_empty(), en_otra, "{:?}", hecho.abiertos);
            assert_eq!(hecho.reposicion.repuestos.is_empty(), en_otra);
            assert!(hecho.reposicion.sin_reponer.is_empty());
            assert_eq!(mesa.modelos().join("uso.gguf").exists(), !en_otra);
            assert_eq!(hecho.reposicion.hubo_ausentes(), !en_otra);
        }
    }

    /// Las notas de un banco anterior no deciden: el ausente que solo ganaría con su nota del
    /// fichero limpio de entonces no se repone, se retira. Y siguen en el fichero, con la retirada
    /// anotada.
    #[test]
    fn las_notas_de_un_banco_anterior_no_deciden_y_siguen_en_el_fichero() {
        let mut viejo = modelo("b", 1.0);
        viejo.version_programator = "1.2.0".into();
        viejo.familias.uso = Some(5.0);
        for nota in &mut viejo.clase {
            if nota.clase == FilaDeDesempeno::FicheroLimpio {
                nota.nota = Some(5.0);
            }
        }
        let registro = Registro {
            modelo: vec![presente("a", 3.0), viejo.clone()],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let catalogo = catalogo_con(vec![]);

        let hecho = reponer_en(&mesa, &catalogo, &[su_repositorio("b")], None);

        assert_eq!(hecho.reposicion.fuera_del_registro, ["b"]);
        assert!(hecho.reposicion.repuestos.is_empty());
        assert!(modelo::pruebas::conserva(&mesa.registro(), &viejo));
    }

    #[test]
    fn sin_ausentes_no_se_escribe_el_registro() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        // Un comentario que se perdería si se volviera a escribir el registro.
        let a_mano = format!(
            "# puesto a mano\n{}",
            ficheros::leer(&mesa.registro()).unwrap()
        );
        ficheros::escribir(&mesa.registro(), &a_mano).unwrap();
        let catalogo = catalogo_con(vec![]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert!(!hecho.reposicion.hubo_ausentes());
        assert_eq!(ficheros::leer(&mesa.registro()).unwrap(), a_mano);
    }

    /// «b» falta y pierde con «a»; «uso» es el configurado. Si el fichero de uno de los dos ya no es el
    /// que se midió, «b» sigue en el registro y se dice. Sin ninguno que retirar, no se lee nada.
    #[test]
    fn por_las_notas_de_un_fichero_que_ha_cambiado_no_se_saca_a_nadie_del_registro() {
        let texto = |cual: &str| cual.to_string();
        for (cambiado, falta_b, leidos) in [
            (None, true, vec!["uso.gguf", "a.gguf"]),
            (Some("a"), true, vec!["uso.gguf", "a.gguf"]),
            (Some("uso"), true, vec!["uso.gguf"]),
            (Some("a"), false, vec![]),
        ] {
            let mut b = presente("b", 2.0);
            b.origen = None;
            let registro = Registro {
                modelo: vec![presente("a", 4.0), b, presente("uso", 1.0)],
            };
            let en_la_carpeta: &[&str] = if falta_b {
                &["a", "uso"]
            } else {
                &["a", "b", "uso"]
            };
            let mesa = Mesa::nueva(&registro, en_la_carpeta);
            if let Some(cual) = cambiado {
                let del_mismo_peso = EL_PRESENTE.to_uppercase();
                let ruta = mesa.modelos().join(con_extension(cual));
                ficheros::escribir(&ruta, &del_mismo_peso).unwrap();
            }

            let hecho = reponer_en(&mesa, &catalogo_con(vec![]), &[], Some("uso"));

            let sale = falta_b && cambiado.is_none();
            let se_queda = falta_b && cambiado.is_some();
            let solo_b = |esta: bool| Vec::from_iter(esta.then(|| texto("b")));
            assert_eq!(hecho.reposicion.fuera_del_registro, solo_b(sale));
            assert_eq!(hecho.reposicion.sin_decidir, solo_b(se_queda));
            let dichos = hecho
                .reposicion
                .no_son_los_medidos
                .iter()
                .map(|(n, _)| n.as_str());
            let esperados = Vec::from_iter(cambiado.filter(|_| falta_b));
            assert_eq!(dichos.collect::<Vec<_>>(), esperados);
            let avisos: Vec<AvisoDeReposicion> = leidos
                .into_iter()
                .map(|fichero| AvisoDeReposicion::Comprueba {
                    fichero: texto(fichero),
                    bytes: EL_PRESENTE.len() as u64,
                })
                .collect();
            assert_eq!(hecho.avisos, avisos, "{cambiado:?}");
            let registro = mesa.leer_registro();
            let b = registro.modelo.iter().find(|e| e.nombre == "b").unwrap();
            assert_eq!(b.retirado_el.is_some(), sale, "{cambiado:?}");
        }
    }

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre, medido después
    /// y peor que «b», que falta. Cuenta la medida del que se carga, que gana a «b», y su fichero.
    #[test]
    fn del_configurado_de_otra_carpeta_cuenta_su_medida_al_sacar_a_otro() {
        const EL_SUYO: &str = "el de la otra carpeta";
        let mut suyo = presente("uso", 4.0);
        suyo.huella_sha256 = ficheros::huella_sha256_de_bytes(EL_SUYO.as_bytes());
        suyo.medido_el = "2026-01-01 10:00".into();
        if let Some(origen) = &mut suyo.origen {
            origen.tamano = Some(EL_SUYO.len() as u64);
        }
        let mut b = presente("b", 2.0);
        b.origen = None;
        let registro = Registro {
            modelo: vec![suyo, presente("uso", 1.0), b],
        };
        let mesa = Mesa::nueva(&registro, &["uso"]);
        let ruta = mesa.en_otra_carpeta("uso");
        ficheros::crear_carpeta(ruta.parent().unwrap()).unwrap();
        ficheros::escribir(&ruta, EL_SUYO).unwrap();

        let hecho = reponer_en(&mesa, &catalogo_con(vec![]), &[], Some("uso"));

        assert_eq!(hecho.reposicion.fuera_del_registro, ["b"]);
        assert!(hecho.reposicion.no_son_los_medidos.is_empty());
    }

    /// «c» falta, gana a todos y no se puede reponer. No hay fichero suyo que haya podido cambiar, así
    /// que sus notas valen, y «b», que también falta y pierde con él, sale del registro.
    #[test]
    fn el_que_gana_y_falta_no_impide_sacar_a_otro_del_registro() {
        let sin_origen = |nombre: &str, nota: f64| {
            let mut e = modelo(nombre, nota);
            e.origen = None;
            e
        };
        let registro = Registro {
            modelo: vec![sin_origen("b", 2.0), sin_origen("c", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &[]);
        let hecho = reponer_en(&mesa, &catalogo_con(vec![]), &[], None);
        assert_eq!(hecho.reposicion.sin_reponer.len(), 1);
        assert_eq!(hecho.reposicion.fuera_del_registro, ["b"]);
        assert!(hecho.reposicion.no_son_los_medidos.is_empty());
    }

    #[test]
    fn sacar_del_registro_retira_los_no_utiles_y_sin_ninguno_no_lo_escribe() {
        let registro = Registro {
            modelo: vec![presente("a", 4.0), modelo("b", 2.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let a_mano = format!(
            "# puesto a mano\n{}",
            ficheros::leer(&mesa.registro()).unwrap()
        );
        ficheros::escribir(&mesa.registro(), &a_mano).unwrap();

        let nada = sacar_del_registro(&mesa.registro(), &[], TARJETA, DIA).unwrap();
        assert!(nada.is_empty());
        assert_eq!(ficheros::leer(&mesa.registro()).unwrap(), a_mano);

        let en_modelos = [(con_extension("a"), 1)];
        let no_utiles = clasificar(&registro, TARJETA, &en_modelos, None).no_utiles;
        let fuera = sacar_del_registro(&mesa.registro(), &no_utiles, TARJETA, DIA).unwrap();
        assert_eq!(fuera, ["b"]);
        let leido = mesa.leer_registro();
        let b = leido.modelo.iter().find(|e| e.nombre == "b").unwrap();
        assert_eq!(b.retirado_el.as_deref(), Some(DIA));
    }

    /// Sacar del registro los no útiles no borra del fichero las notas que otra entrada midió con
    /// un banco anterior.
    #[test]
    fn sacar_del_registro_conserva_las_notas_de_un_banco_anterior() {
        let registro = Registro {
            modelo: vec![presente("a", 4.0), modelo("b", 2.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let antigua = modelo::pruebas::anadir_una_entrada_de_un_banco_anterior(&mesa.registro());
        let en_modelos = [(con_extension("a"), 1)];
        let no_utiles = clasificar(&registro, TARJETA, &en_modelos, None).no_utiles;

        let fuera = sacar_del_registro(&mesa.registro(), &no_utiles, TARJETA, DIA).unwrap();

        assert_eq!(fuera, ["b"]);
        assert!(modelo::pruebas::conserva(&mesa.registro(), &antigua));
    }

    #[test]
    fn sin_tamano_en_el_sitio_no_se_descarga() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let mut sin_tamano = su_repositorio("b");
        sin_tamano.ficheros[0].tamano = None;
        let catalogo = catalogo_con(vec![sin_tamano]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.sin_reponer,
            sin_reponer("b", MotivoSinReponer::SinTamano)
        );
        assert!(hecho.abiertos.is_empty());
        assert!(!mesa.modelos().join("b.gguf").exists());
    }

    /// En Windows, «B.gguf» y «b.gguf» son el mismo fichero, pero la carpeta lo lista como «B» y
    /// «b» cuenta como ausente: es el caso en que la reposición se encuentra algo en el destino.
    #[cfg(windows)]
    #[test]
    fn con_otro_fichero_en_el_destino_no_se_pisa() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        let en_el_destino = mesa.modelos().join("B.gguf");
        ficheros::escribir(&en_el_destino, "otro contenido").unwrap();
        let catalogo = catalogo_con(vec![su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        assert_eq!(
            hecho.reposicion.sin_reponer,
            sin_reponer("b", MotivoSinReponer::HayOtroFichero)
        );
        assert!(hecho.abiertos.is_empty());
        assert_eq!(ficheros::leer(&en_el_destino).unwrap(), "otro contenido");
    }

    /// El mismo caso que el anterior, con el fichero que se midió: no se baja y cuenta como
    /// repuesto.
    #[cfg(windows)]
    #[test]
    fn con_el_mismo_fichero_en_el_destino_no_se_baja() {
        let registro = Registro {
            modelo: vec![presente("a", 3.0), modelo("b", 4.0)],
        };
        let mesa = Mesa::nueva(&registro, &["a"]);
        std::fs::write(mesa.modelos().join("B.gguf"), CONTENIDO).unwrap();
        let catalogo = catalogo_con(vec![su_repositorio("b")]);
        let hecho = reponer_en(&mesa, &catalogo, &[], None);
        // Ni se anuncia una descarga que no va a haber.
        assert!(hecho.avisos.is_empty(), "{:?}", hecho.avisos);
        assert_eq!(
            hecho.reposicion.repuestos,
            [Repuesto {
                nombre: "b".into(),
                repositorio: "r/b".into(),
                bytes: CONTENIDO.len() as u64,
                se_bajo: false,
            }]
        );
        assert!(hecho.abiertos.is_empty());
    }

    #[test]
    fn los_que_quedan_sin_decidir_tambien_son_ausentes() {
        assert!(!Reposicion::default().hubo_ausentes());
        let sin_decidir = Reposicion {
            sin_decidir: vec!["a".into()],
            ..Reposicion::default()
        };
        assert!(sin_decidir.hubo_ausentes());
    }
}
