//! `--revision-buscar`: saca los candidatos de la tabla de modelos, los clasifica y los deja en la
//! carpeta del mes.
//!
//! Lo que se mide fuera —la tarjeta, la hora, el registro— llega en [`Entorno`], y Hugging Face
//! llega como un [`CatalogoDeModelos`], para que esto se pruebe sin red, GPU ni reloj. La tabla se
//! pide como con `--modelos` (`tabla::pedir`): la guardada si es reciente; si no, se pide de
//! nuevo, y así la lista y los detalles sirven a las dos sin repetirlos. Sin tabla, no se escribe nada en la carpeta del mes.
//!
//! Entre consultar y clasificar se reponen los modelos útiles del registro que faltan en la
//! carpeta de modelos (`reponer`): así la búsqueda les aporta su origen y lo repuesto ya está en la
//! carpeta cuando se clasifica.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::calendario::FechaHora;

use super::candidatos::{
    clasificar_la_tabla, detalle_de, huellas_del_registro, Clasificacion, Criterios,
};
use super::catalogo::{CatalogoDeModelos, DetalleDeRepositorio};
use super::config::ConfigRevision;
use super::descarga::Fuente;
use super::donde_se_cargan::DondeSeCargan;
use super::lista::{self, EntradaDeLaLista, ListaDeCandidatos, NOMBRE_DE_LA_LISTA};
use super::motor_del_equipo::MotorDelEquipo;
use super::reponer::{self, AvisoDeReposicion, Reposicion};
use super::tabla::lista::{ListaDeModelos, ModeloGuardado};
use super::tabla::{self, DeDonde, CARPETA_DE_LA_TABLA};
use super::{informe, mes, traer, BYTES_POR_MIB, FORMATO_DEL_DIA};
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::carpeta_de_modelos::{como_los_abre, ficheros_con_tamano, modelos_con_tamano};
use crate::motor::hardware::Gpu;
use crate::motor::partes::nombre_del_modelo;
use crate::registro::con_sus_tandas::leer_con_las_tandas;
use crate::registro::modelo::Registro;

/// La lista de candidatos para leerla.
pub const NOMBRE_DEL_INFORME: &str = "candidatos.md";
/// Lo que contestó Hugging Face, tal cual.
pub const CARPETA_DE_RESPUESTAS: &str = "respuestas";

/// Lo que la búsqueda necesita del mundo.
pub struct Entorno<'a> {
    pub catalogo: &'a dyn CatalogoDeModelos,
    /// La tarjeta medida; sin ella no se busca.
    pub tarjeta: Option<Gpu>,
    /// El margen de `[motor]`, en MiB.
    pub margen_vram_mib: u64,
    /// `[motor] vram_maxima_mib`.
    pub vram_maxima_mib: Option<u64>,
    /// El tope de RAM que vale en este equipo, en MiB (`motor::topes::tope_de_ram`).
    pub ram_mib: Option<u64>,
    /// Lo que cuenta de este equipo para la tabla de la que salen los candidatos.
    pub equipo: tabla::Equipo,
    pub ruta_del_registro: PathBuf,
    /// Las tandas del banco, para completar las entradas del registro que no dicen de qué salen.
    pub carpeta_de_las_tandas: PathBuf,
    pub carpeta_de_revisiones: PathBuf,
    pub carpeta_de_modelos: PathBuf,
    pub ahora: FechaHora,
    pub para_reponer: ParaReponer<'a>,
    /// El motor instalado: lo que no carga no se propone probar, y la tabla lo dice.
    pub motor: &'a MotorDelEquipo,
}

/// Lo que hace falta, además, para reponer los modelos que faltan.
pub struct ParaReponer<'a> {
    /// La fuente de un fichero, dado su repositorio y su nombre.
    pub fuente_de: &'a dyn Fn(&str, &str) -> Box<dyn Fuente>,
    pub espacio_libre: &'a dyn Fn(&Path) -> Resultado<u64>,
    pub margen_disco_mib: u64,
    pub avisar_cada_mib: u64,
    /// El nombre, sin extensión, del modelo de la configuración.
    pub modelo_en_uso: Option<String>,
    /// Si falta su fichero también fuera de la carpeta de modelos.
    pub falta_el_modelo_en_uso: bool,
    /// Los ficheros con que se carga.
    pub ficheros_en_uso: Vec<PathBuf>,
    pub se_cargan: DondeSeCargan,
}

/// Lo que dejó una búsqueda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusquedaHecha {
    pub carpeta: PathBuf,
    pub candidatos: usize,
    pub ya_descargados: usize,
    pub descartados: usize,
    /// El nombre con que se guardó la lista anterior del mes, si la había.
    pub anterior: Option<String>,
    /// Lo que se hizo con los modelos del registro que faltaban.
    pub reposicion: Reposicion,
    /// De dónde salió la tabla de la que salen los candidatos.
    pub tabla: DeDonde,
    /// Cuándo se pidió esa tabla a Hugging Face.
    pub tabla_hecha_el: String,
    /// Las procedencias que la tabla no pidió enteras.
    pub sin_pedir: Vec<String>,
}

/// La tabla de la que salen los candidatos, ya filtrada por `busquedas`.
struct Consultas {
    /// Los repositorios que quedan, con su detalle sacado de la tabla.
    modelos: Vec<ModeloGuardado>,
    detalles: Vec<DetalleDeRepositorio>,
    tabla: ListaDeModelos,
    de_donde: DeDonde,
}

/// Consulta Hugging Face, repone los modelos útiles que faltan y clasifica lo encontrado con el
/// registro y la carpeta como quedan después. Sin tarjeta no se consulta nada.
pub fn buscar(
    config: &ConfigRevision,
    entorno: &Entorno,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Resultado<BusquedaHecha> {
    let tarjeta = la_tarjeta(entorno)?;
    let consultas = consultar(config, entorno)?;
    let reposicion = reponer_lo_que_falta(entorno, tarjeta, &consultas, avisar)?;
    let registro = leer_con_las_tandas(&entorno.ruta_del_registro, &entorno.carpeta_de_las_tandas)?;
    clasificar_y_escribir(config, entorno, &registro, &consultas, reposicion)
}

fn reponer_lo_que_falta(
    entorno: &Entorno,
    tarjeta: &Gpu,
    consultas: &Consultas,
    avisar: &mut dyn FnMut(AvisoDeReposicion),
) -> Resultado<Reposicion> {
    let para = &entorno.para_reponer;
    let dia = entorno.ahora.strftime(FORMATO_DEL_DIA).to_string();
    reponer::reponer(
        &reponer::Entorno {
            descarga: traer::Entorno {
                carpeta_de_revisiones: entorno.carpeta_de_revisiones.clone(),
                carpeta_de_modelos: entorno.carpeta_de_modelos.clone(),
                margen_disco_mib: para.margen_disco_mib,
                avisar_cada_mib: para.avisar_cada_mib,
                fuente_de: para.fuente_de,
                espacio_libre: para.espacio_libre,
                enlazar: &super::descarga::enlazar,
                ficheros_en_uso: para.ficheros_en_uso.clone(),
                ficha: &crate::ficheros::ficha,
                tomar_el_turno: &traer::tomar_el_turno,
            },
            catalogo: entorno.catalogo,
            detalles: &consultas.detalles,
            tarjeta: &tarjeta.nombre,
            modelo_en_uso: para.modelo_en_uso.as_deref(),
            se_cargan: &para.se_cargan,
            ruta_del_registro: &entorno.ruta_del_registro,
            carpeta_de_las_tandas: &entorno.carpeta_de_las_tandas,
            dia: &dia,
        },
        avisar,
    )
}

fn la_tarjeta<'a>(entorno: &'a Entorno) -> Resultado<&'a Gpu> {
    entorno
        .tarjeta
        .as_ref()
        .ok_or_else(|| Error::Revision(super::mensajes::sin_tarjeta()))
}

/// Clasifica lo que contestaron las consultas con el registro y la carpeta de modelos, y lo deja
/// en la carpeta del mes.
fn clasificar_y_escribir(
    config: &ConfigRevision,
    entorno: &Entorno,
    registro: &Registro,
    consultas: &Consultas,
    reposicion: Reposicion,
) -> Resultado<BusquedaHecha> {
    let tarjeta = la_tarjeta(entorno)?;
    let en_modelos = modelos_con_tamano(&entorno.carpeta_de_modelos)?;
    let se_cargan = &entorno.para_reponer.se_cargan;
    let huellas = huellas_del_registro(registro, &se_cargan.y_el_configurado(en_modelos));
    let sin_medir = ficheros_sin_medir(&entorno.carpeta_de_modelos, registro)?;
    let ficheros = ficheros_con_tamano(&entorno.carpeta_de_modelos)?;
    let lo_abre = como_los_abre(&entorno.carpeta_de_modelos, &ficheros);
    // El nombre con que se carga un modelo puede no ser justo el que tiene en el disco.
    let abren_el_mismo = |uno: &str, otro: &str| {
        let mut nombres = ficheros.iter().map(|(fichero, _)| fichero);
        nombres.any(|fichero| lo_abre(uno, fichero) && lo_abre(otro, fichero))
    };
    let criterios = Criterios {
        config,
        vram_mib: tarjeta.vram_total / BYTES_POR_MIB,
        margen_vram_mib: entorno.margen_vram_mib,
        vram_maxima_mib: entorno.vram_maxima_mib,
        ram_mib: entorno.ram_mib,
        huellas: &huellas,
        ficheros_en_modelos: &sin_medir,
        abren_el_mismo: &abren_el_mismo,
        hoy: entorno.ahora.date(),
        motor: entorno.motor,
    };
    let clasificacion = clasificar_la_tabla(&consultas.modelos, &criterios);
    let lista = componer_la_lista(&clasificacion, &criterios, tarjeta, config, entorno);
    escribir(
        &lista,
        &clasificacion,
        consultas,
        reposicion,
        config,
        entorno,
    )
}

/// La tabla de modelos, como con `--modelos`, y de ella los repositorios que pasan el filtro de
/// `busquedas`. Sin tabla, el fallo dice que no se ha escrito nada.
fn consultar(config: &ConfigRevision, entorno: &Entorno) -> Resultado<Consultas> {
    let registro = leer_con_las_tandas(&entorno.ruta_del_registro, &entorno.carpeta_de_las_tandas)?;
    let en_modelos = if entorno.carpeta_de_modelos.is_dir() {
        modelos_con_tamano(&entorno.carpeta_de_modelos)?
    } else {
        Vec::new()
    };
    let hecha = tabla::pedir(config, &entorno_de_la_tabla(entorno, &registro, en_modelos))
        .map_err(|fallo| en_la_consulta(&super::mensajes::la_tabla_de_modelos(), fallo))?;
    let modelos = filtrar(&hecha.lista.modelos, &config.busquedas);
    Ok(Consultas {
        detalles: modelos.iter().map(detalle_de).collect(),
        modelos,
        tabla: hecha.lista,
        de_donde: hecha.de_donde,
    })
}

fn entorno_de_la_tabla<'a>(
    entorno: &'a Entorno,
    registro: &'a Registro,
    en_modelos: Vec<(String, u64)>,
) -> tabla::Entorno<'a> {
    tabla::Entorno {
        catalogo: entorno.catalogo,
        carpeta_de_revisiones: entorno.carpeta_de_revisiones.clone(),
        registro,
        equipo: entorno.equipo.clone(),
        en_modelos,
        se_cargan: entorno.para_reponer.se_cargan.clone(),
        modelo_en_uso: entorno.para_reponer.modelo_en_uso.clone(),
        falta_el_modelo_en_uso: entorno.para_reponer.falta_el_modelo_en_uso,
        ahora: entorno.ahora,
        motor: entorno.motor,
    }
}

/// Los repositorios cuyo `id` contiene alguno de los textos de `busquedas`, sin distinguir
/// mayúsculas. Sin textos, todos.
pub fn filtrar(modelos: &[ModeloGuardado], busquedas: &[String]) -> Vec<ModeloGuardado> {
    let buscados: Vec<String> = busquedas.iter().map(|b| b.to_lowercase()).collect();
    modelos
        .iter()
        .filter(|modelo| {
            let id = modelo.repositorio.to_lowercase();
            buscados.is_empty() || buscados.iter().any(|b| id.contains(b.as_str()))
        })
        .cloned()
        .collect()
}

/// El fallo de una consulta, diciendo cuál fue.
fn en_la_consulta(cual: &str, fallo: Error) -> Error {
    let causa = match fallo {
        Error::Revision(texto) => texto,
        otro => otro.to_string(),
    };
    Error::Revision(super::mensajes::consulta_fallida_sin_escribir(cual, &causa))
}

/// El fichero con que se carga cada modelo de `modelos/` que no está en el registro: ni su nombre, ni
/// uno que se llame igual y del que no conste que pesa otra cosa. Sin carpeta, ninguno.
fn ficheros_sin_medir(carpeta: &Path, registro: &Registro) -> Resultado<BTreeSet<String>> {
    let esta_medido = |nombre: &str, pesa: u64| {
        let mut medidos = registro.modelo.iter();
        medidos.any(|e| e.nombre == nombre && !e.pesa_otra_cosa(Some(pesa)))
    };
    Ok(modelos_con_tamano(carpeta)?
        .into_iter()
        .filter(|(fichero, pesa)| {
            nombre_del_modelo(fichero).is_some_and(|n| !esta_medido(n, *pesa))
        })
        .map(|(fichero, _)| fichero)
        .collect())
}

fn componer_la_lista(
    clasificacion: &Clasificacion,
    criterios: &Criterios,
    tarjeta: &Gpu,
    config: &ConfigRevision,
    entorno: &Entorno,
) -> ListaDeCandidatos {
    let entradas = |ficheros: &[super::candidatos::FicheroCandidato]| {
        ficheros
            .iter()
            .map(|f| EntradaDeLaLista::nueva(f.clone(), &config.sitio))
            .collect()
    };
    ListaDeCandidatos {
        fecha: entorno.ahora.strftime(FORMATO_DEL_DIA).to_string(),
        tarjeta: tarjeta.nombre.clone(),
        vram_mib: criterios.vram_mib,
        cabe_mib: criterios.cabe_mib(),
        candidatos: entradas(&clasificacion.candidatos),
        ya_descargados: entradas(&clasificacion.ya_descargados),
    }
}

/// Escribe la lista, el informe y las respuestas en la carpeta del mes, guardando antes con la
/// hora lo que dejara una búsqueda anterior del mismo mes.
fn escribir(
    lista: &ListaDeCandidatos,
    clasificacion: &Clasificacion,
    consultas: &Consultas,
    reposicion: Reposicion,
    config: &ConfigRevision,
    entorno: &Entorno,
) -> Resultado<BusquedaHecha> {
    let texto_de_la_lista = lista::escribir(lista)?;
    let texto_del_informe = informe::componer(
        lista,
        &clasificacion.descartados,
        &reposicion,
        &informe::DeLaTabla {
            tabla: &consultas.tabla,
            de_donde: &consultas.de_donde,
            config,
        },
    );
    let carpeta = mes::carpeta_del_mes(&entorno.carpeta_de_revisiones, entorno.ahora);
    ficheros::crear_carpeta(&carpeta)?;
    let anterior = mes::apartar_lo_anterior(
        &carpeta,
        NOMBRE_DE_LA_LISTA,
        &[NOMBRE_DEL_INFORME, CARPETA_DE_RESPUESTAS],
        entorno.ahora,
    )?;
    // Lo que contestó Hugging Face para la tabla, copiado: así cada mes guarda de dónde salió.
    let de_la_tabla = entorno
        .carpeta_de_revisiones
        .join(CARPETA_DE_LA_TABLA)
        .join(CARPETA_DE_RESPUESTAS);
    let respuestas = carpeta.join(CARPETA_DE_RESPUESTAS);
    if de_la_tabla.is_dir() {
        ficheros::copiar_arbol(&de_la_tabla, &respuestas)?;
    } else {
        ficheros::crear_carpeta(&respuestas)?;
    }
    ficheros::escribir(&carpeta.join(NOMBRE_DEL_INFORME), &texto_del_informe)?;
    ficheros::escribir(&carpeta.join(NOMBRE_DE_LA_LISTA), &texto_de_la_lista)?;
    Ok(BusquedaHecha {
        carpeta,
        candidatos: clasificacion.candidatos.len(),
        ya_descargados: clasificacion.ya_descargados.len(),
        descartados: clasificacion.descartados.len(),
        anterior,
        reposicion,
        tabla: consultas.de_donde.clone(),
        tabla_hecha_el: consultas.tabla.hecha_el.clone(),
        sin_pedir: consultas.tabla.sin_pedir.clone(),
    })
}

#[cfg(test)]
mod pruebas {

    use super::*;
    use crate::banco::resultados::{FilaDeDesempeno, FILAS_DE_DESEMPENO};
    use crate::registro::modelo::pruebas::entrada_de_ejemplo;
    use crate::registro::modelo::{self, CodigoPuntuadoCon, EntradaDeModelo, NotaDeClase};
    use crate::revision::catalogo::{
        leer_detalle, leer_lista, url_de_lista, FicheroDelRepositorio, Pagina,
    };
    use crate::revision::pruebas_comunes::{
        sobra_espacio, CatalogoFalso, FuenteFija, CONTENIDO_DE_LA_FUENTE_FIJA, CON_LICENCIA,
    };
    use crate::revision::reponer::MotivoSinReponer;
    use crate::revision::tabla::lista::pruebas::{fichero, modelo};

    use crate::revision::pruebas_comunes::GIB;

    /// La búsqueda de siempre, sin mirar los avisos de la reposición.
    fn buscar(config: &ConfigRevision, entorno: &Entorno) -> Resultado<BusquedaHecha> {
        super::buscar(config, entorno, &mut |_| {})
    }

    fn fuente_fija(_: &str, _: &str) -> Box<dyn Fuente> {
        Box::new(FuenteFija)
    }

    const API: &str = "https://huggingface.co/api";
    /// La lista de mistralai guardada el 28/11/2026: de sus cuatro repositorios, dos entran en la
    /// tabla. Cada detalle es el de bartowski con el nombre cambiado.
    const LISTA_MISTRALAI: &str = include_str!("pruebas/lista-mistralai.json");

    fn config() -> ConfigRevision {
        ConfigRevision {
            procedencias: vec!["mistralai".into()],
            modificados_en_los_ultimos_dias: 0,
            ..ConfigRevision::default()
        }
    }

    /// Un Hugging Face de mentira con la lista de mistralai.
    fn con_la_lista(anadidos: Vec<FicheroDelRepositorio>) -> CatalogoFalso {
        let mut catalogo = CatalogoFalso {
            anadidos,
            ..CatalogoFalso::default()
        };
        catalogo.paginas.insert(
            url_de_lista(API, "mistralai", 15),
            Pagina {
                modelos: leer_lista(LISTA_MISTRALAI).unwrap(),
                en_bruto: LISTA_MISTRALAI.into(),
                siguiente: None,
                cuota_restante: Some(499),
            },
        );
        catalogo
    }

    fn tarjeta() -> Gpu {
        Gpu {
            nombre: "Tarjeta de prueba".into(),
            vram_total: 24 * GIB,
            vram_libre: 20 * GIB,
        }
    }

    fn a_las(hora: i8) -> FechaHora {
        crate::calendario::dia(2026, 11, 12).at(hora, 30, 12, 0)
    }

    /// El entorno de la búsqueda, con `registro` escrito en la carpeta y una fuente que da siempre
    /// el mismo contenido.
    fn entorno<'a>(
        catalogo: &'a CatalogoFalso,
        registro: &Registro,
        raiz: &Path,
        ahora: FechaHora,
    ) -> Entorno<'a> {
        let ruta_del_registro = raiz.join("registro-de-modelos.toml");
        modelo::escribir(&ruta_del_registro, registro).unwrap();
        Entorno {
            catalogo,
            tarjeta: Some(tarjeta()),
            margen_vram_mib: 2048,
            vram_maxima_mib: None,
            ram_mib: None,
            equipo: tabla::Equipo {
                tarjeta: Some(tarjeta().nombre),
                // Los 24 GiB menos los 2 del margen y los 2 de la reserva.
                en_la_tarjeta_mib: Some(20 * 1024),
                tope_de_ram_mib: None,
                para_los_expertos_mib: Some(12_345),
            },
            ruta_del_registro,
            carpeta_de_las_tandas: raiz.join("banco/resultados"),
            carpeta_de_revisiones: raiz.join("revisiones"),
            carpeta_de_modelos: raiz.join("modelos"),
            ahora,
            para_reponer: ParaReponer {
                fuente_de: &fuente_fija,
                espacio_libre: &sobra_espacio,
                margen_disco_mib: 0,
                avisar_cada_mib: 512,
                modelo_en_uso: None,
                falta_el_modelo_en_uso: false,
                ficheros_en_uso: Vec::new(),
                se_cargan: DondeSeCargan::de_la_carpeta(raiz.join("modelos")),
            },
            // Sin motor que preguntar; se suelta para toda la prueba, que termina enseguida.
            motor: Box::leak(Box::new(MotorDelEquipo::del_binario(None))),
        }
    }

    /// Un modelo medido en la tarjeta de prueba, con `nota` en todas las clases.
    fn medido(nombre: &str, huella: &str, nota: f64) -> EntradaDeModelo {
        let mut e = entrada_de_ejemplo();
        e.nombre = nombre.into();
        e.tarjeta = tarjeta().nombre;
        e.huella_sha256 = huella.into();
        e.codigo_puntuado_con = Some(CodigoPuntuadoCon::PruebasOcultas);
        e.clase = FILAS_DE_DESEMPENO
            .iter()
            .map(|&clase| NotaDeClase {
                clase,
                nota: Some(nota),
                inventados: 0,
                tokens_por_segundo: Some(10.0),
            })
            .collect();
        e
    }

    fn en_hugging_face(nombre: &str, huella: &str) -> FicheroDelRepositorio {
        FicheroDelRepositorio {
            nombre: nombre.into(),
            tamano: Some(CONTENIDO_DE_LA_FUENTE_FIJA.len() as u64),
            huella_sha256: Some(huella.into()),
        }
    }

    fn el_informe(hecha: &BusquedaHecha) -> String {
        ficheros::leer(&hecha.carpeta.join(NOMBRE_DEL_INFORME)).unwrap()
    }

    #[test]
    fn la_busqueda_repone_antes_de_clasificar_y_lo_repuesto_sale_como_ya_registrado() {
        let raiz = tempfile::tempdir().unwrap();
        let huella = ficheros::huella_sha256_de_bytes(CONTENIDO_DE_LA_FUENTE_FIJA);
        let catalogo = con_la_lista(vec![en_hugging_face("Repuesto-Q4_K_M.gguf", &huella)]);
        // Sin origen: lo aprende de la búsqueda.
        let registro = Registro {
            modelo: vec![medido("repuesto", &huella, 4.0)],
        };
        let hecha = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        let nombres: Vec<&str> = hecha
            .reposicion
            .repuestos
            .iter()
            .map(|r| r.nombre.as_str())
            .collect();
        assert_eq!(nombres, ["repuesto"]);
        assert!(raiz.path().join("modelos").join("repuesto.gguf").is_file());
        let informe = el_informe(&hecha);
        assert!(
            informe.contains("## Modelos del registro que faltaban (1)\n\n- `repuesto`: repuesto"),
            "{informe}"
        );
        let registrados = informe.find("### Ya en el registro").unwrap();
        assert!(
            informe[registrados..].contains("Repuesto-Q4_K_M.gguf"),
            "{informe}"
        );
        assert!(
            !informe.contains("### En el registro, sin fichero"),
            "{informe}"
        );
        let lista =
            lista::leer(&ficheros::leer(&hecha.carpeta.join(NOMBRE_DE_LA_LISTA)).unwrap()).unwrap();
        assert!(lista
            .candidatos
            .iter()
            .all(|c| c.fichero.fichero != "Repuesto-Q4_K_M.gguf"));
    }

    #[test]
    fn el_registro_de_probador_1_con_modelos_vacia() {
        // El registro del 23/11, con huellas cortas de mentira: el modelo por defecto, que no gana
        // nada, y los dos que ganaban una clase cada uno. Hugging Face los tiene con esas huellas,
        // pero lo que se baja no cuadra con ellas: no se repone ninguno, y ninguno sale como «ya
        // en el registro».
        let raiz = tempfile::tempdir().unwrap();
        let por_defecto = "devstral-small-2-24b-Q4_K_M";
        let mut jackod = medido("JackOD-9B-Coder-CD-Q4_K_M", "j1", 2.0);
        let mut qwen = medido("Qwen2.5-Coder-14B-Instruct-Q4_K_M", "q1", 2.0);
        for (modelo, fila) in [
            (&mut jackod, FilaDeDesempeno::Diagnostico),
            (&mut qwen, FilaDeDesempeno::FicheroLimpio),
        ] {
            for clase in modelo.clase.iter_mut().filter(|c| c.clase == fila) {
                clase.nota = Some(5.0);
            }
        }
        let registro = Registro {
            modelo: vec![medido(por_defecto, "d1", 1.0), jackod, qwen],
        };
        let catalogo = con_la_lista(vec![
            en_hugging_face("Devstral-Q4_K_M.gguf", "d1"),
            en_hugging_face("JackOD-Q6_K.gguf", "J1"),
            en_hugging_face("Qwen-Q8_0.gguf", "q1"),
        ]);
        let mut con_el_de_por_defecto = entorno(&catalogo, &registro, raiz.path(), a_las(15));
        con_el_de_por_defecto.para_reponer.modelo_en_uso = Some(por_defecto.into());
        let hecha = buscar(&config(), &con_el_de_por_defecto).unwrap();

        let sin_reponer: Vec<&str> = hecha
            .reposicion
            .sin_reponer
            .iter()
            .map(|s| s.nombre.as_str())
            .collect();
        assert_eq!(
            sin_reponer,
            [
                por_defecto,
                "JackOD-9B-Coder-CD-Q4_K_M",
                "Qwen2.5-Coder-14B-Instruct-Q4_K_M"
            ]
        );
        assert!(hecha
            .reposicion
            .sin_reponer
            .iter()
            .all(|s| matches!(s.motivo, MotivoSinReponer::FalloAlDescargar(_))));
        let informe = el_informe(&hecha);
        assert!(!informe.contains("### Ya en el registro"), "{informe}");
        assert!(
            informe.contains("### En el registro, sin fichero"),
            "{informe}"
        );
    }

    #[test]
    fn deja_la_lista_el_informe_y_las_respuestas_en_la_carpeta_del_mes() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        let hecha = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        let mes = raiz.path().join("revisiones").join("2026-11");
        assert_eq!(hecha.carpeta, mes);
        assert_eq!(hecha.anterior, None);
        let leida = lista::leer(&ficheros::leer(&mes.join(NOMBRE_DE_LA_LISTA)).unwrap()).unwrap();
        assert_eq!(leida.fecha, "2026-11-12");
        assert_eq!(leida.tarjeta, "Tarjeta de prueba");
        assert_eq!(leida.cabe_mib, 20 * 1024);
        assert_eq!(leida.candidatos.len(), hecha.candidatos);
        assert!(hecha.candidatos > 0);
        assert!(ficheros::leer(&mes.join(NOMBRE_DEL_INFORME))
            .unwrap()
            .starts_with("# Candidatos de la revisión del 2026-11-12"));
        // Lo que contestó Hugging Face para la tabla, copiado en la carpeta del mes.
        let respuestas = mes.join(CARPETA_DE_RESPUESTAS);
        assert!(respuestas.join("lista-mistralai-1.json").is_file());
        assert!(respuestas
            .join("detalle-mistralai__Devstral-Small-2507_gguf.json")
            .is_file());
        // La tabla que rehace la búsqueda cuenta con el equipo que se le dio.
        let tabla = raiz.path().join("revisiones").join(CARPETA_DE_LA_TABLA);
        let tabla = ficheros::leer(&tabla.join(tabla::NOMBRE_DE_LA_TABLA)).unwrap();
        assert!(
            tabla.contains("puede dejar hasta 12,1 GiB en la RAM"),
            "{tabla}"
        );
        assert_eq!(hecha.tabla, DeDonde::Nueva);
        assert!(el_informe(&hecha).contains("pedida ahora"));
    }

    #[test]
    fn t11_la_lista_y_los_detalles_se_piden_una_vez_y_sirven_a_las_dos() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(9)),
        )
        .unwrap();
        let pedidos_de_la_primera = catalogo.pedidos.borrow().len();
        // La lista, dos detalles y el generation_config.json de cada modelo base.
        assert_eq!(pedidos_de_la_primera, 5, "{:?}", catalogo.pedidos.borrow());
        let hecha = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        assert_eq!(catalogo.pedidos.borrow().len(), pedidos_de_la_primera);
        assert_eq!(hecha.tabla, DeDonde::Guardada);
        let en_el_mundo = entorno(&catalogo, &registro, raiz.path(), a_las(16));
        let tabla = tabla::pedir(
            &config(),
            &tabla::Entorno {
                catalogo: &catalogo,
                carpeta_de_revisiones: en_el_mundo.carpeta_de_revisiones.clone(),
                registro: &registro,
                equipo: tabla::Equipo::default(),
                en_modelos: Vec::new(),
                se_cargan: en_el_mundo.para_reponer.se_cargan.clone(),
                modelo_en_uso: None,
                falta_el_modelo_en_uso: false,
                ahora: en_el_mundo.ahora,
                motor: en_el_mundo.motor,
            },
        )
        .unwrap();
        assert_eq!(tabla.de_donde, DeDonde::Guardada);
        assert_eq!(catalogo.pedidos.borrow().len(), pedidos_de_la_primera);
    }

    /// La tabla de la que salen los candidatos sabe con qué fichero se carga el configurado.
    #[test]
    fn la_tabla_de_la_busqueda_cuenta_con_el_fichero_del_configurado() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        let mut entorno = entorno(&catalogo, &registro, raiz.path(), a_las(9));
        let se_cargan = entorno
            .para_reponer
            .se_cargan
            .con_el_configurado(raiz.path().join("otra/m.gguf"));
        entorno.para_reponer.se_cargan = se_cargan.clone();
        let de_la_tabla = entorno_de_la_tabla(&entorno, &registro, Vec::new());
        assert_eq!(de_la_tabla.se_cargan, se_cargan);
    }

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre, medido después
    /// y peor que «b», que falta. «b» sale del registro porque pierde con el que se carga.
    #[test]
    fn al_reponer_la_busqueda_cuenta_con_el_fichero_del_configurado() {
        let raiz = tempfile::tempdir().unwrap();
        let de_m = |carpeta: &str, contenido: &str, dia: u8, nota: f64| {
            let ruta = raiz.path().join(carpeta).join("m.gguf");
            ficheros::crear_carpeta(ruta.parent().unwrap()).unwrap();
            ficheros::escribir(&ruta, contenido).unwrap();
            let huella = ficheros::huella_sha256_de_bytes(contenido.as_bytes());
            let mut e = medido("m", &huella, nota);
            e.medido_el = format!("2026-11-0{dia} 10:00");
            e.origen = Some(crate::registro::modelo::Origen {
                repositorio: "r".into(),
                fichero: "m.gguf".into(),
                tamano: Some(contenido.len() as u64),
                partes: None,
            });
            e
        };
        let registro = Registro {
            modelo: vec![
                de_m("otra", "uno más grande", 1, 4.0),
                de_m("modelos", "uno", 2, 1.0),
                medido("b", "h-b", 2.0),
            ],
        };
        let catalogo = con_la_lista(Vec::new());
        let mut entorno = entorno(&catalogo, &registro, raiz.path(), a_las(9));
        let para = &mut entorno.para_reponer;
        para.modelo_en_uso = Some("m".into());
        para.se_cargan = para
            .se_cargan
            .clone()
            .con_el_configurado(raiz.path().join("otra/m.gguf"));
        let hecha = buscar(&config(), &entorno).unwrap();
        assert_eq!(hecha.reposicion.fuera_del_registro, ["b"]);
    }

    #[test]
    fn t11_las_busquedas_filtran_por_el_id_sin_distinguir_mayusculas() {
        let modelos = vec![
            modelo(
                "mistralai/Devstral-Small-2507_gguf",
                vec![fichero("a.gguf", None, None)],
            ),
            modelo(
                "mistralai/Magistral-Small-2509-GGUF",
                vec![fichero("b.gguf", None, None)],
            ),
        ];
        let ids = |busquedas: &[&str]| -> Vec<String> {
            let busquedas: Vec<String> = busquedas.iter().map(|b| b.to_string()).collect();
            filtrar(&modelos, &busquedas)
                .into_iter()
                .map(|m| m.repositorio)
                .collect()
        };
        assert_eq!(ids(&[]).len(), 2);
        assert_eq!(ids(&["DEVSTRAL"]), ["mistralai/Devstral-Small-2507_gguf"]);
        assert_eq!(
            ids(&["coder", "magistral"]),
            ["mistralai/Magistral-Small-2509-GGUF"]
        );
        assert!(ids(&["coder GGUF"]).is_empty());
    }

    #[test]
    fn t11_una_busqueda_que_no_coincide_con_nada_no_da_candidatos() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        let con_filtro = ConfigRevision {
            busquedas: vec!["coder GGUF".into()],
            ..config()
        };
        let hecha = buscar(
            &con_filtro,
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        assert_eq!((hecha.candidatos, hecha.descartados), (0, 0));
    }

    #[test]
    fn una_segunda_busqueda_del_mes_guarda_la_anterior_con_la_hora() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(9)),
        )
        .unwrap();
        let hecha = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        assert_eq!(hecha.anterior.as_deref(), Some("candidatos-153012.toml"));
        let mes = &hecha.carpeta;
        for nombre in [
            "candidatos.toml",
            "candidatos-153012.toml",
            "candidatos.md",
            "candidatos-153012.md",
        ] {
            assert!(mes.join(nombre).is_file(), "falta {nombre}");
        }
        assert!(mes.join("respuestas-153012").is_dir());
        assert!(mes.join(CARPETA_DE_RESPUESTAS).is_dir());
    }

    #[test]
    fn sin_tarjeta_se_niega_y_no_escribe_nada() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        let mut sin_tarjeta = entorno(&catalogo, &registro, raiz.path(), a_las(15));
        sin_tarjeta.tarjeta = None;
        let fallo = buscar(&config(), &sin_tarjeta).unwrap_err().to_string();
        assert!(fallo.contains("tarjeta"), "{fallo}");
        assert!(!raiz.path().join("revisiones").exists());
        assert!(catalogo.pedidos.borrow().is_empty());
    }

    #[test]
    fn un_fallo_de_red_dice_que_consulta_fallo_y_no_deja_lista() {
        let raiz = tempfile::tempdir().unwrap();
        let catalogo = CatalogoFalso {
            falla_en: Some("mistralai/Devstral-Small-2507_gguf".into()),
            ..con_la_lista(Vec::new())
        };
        let registro = Registro::default();
        let fallo = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap_err()
        .to_string();
        assert!(
            fallo.contains("la tabla de modelos") && fallo.contains("sin red"),
            "{fallo}"
        );
        assert!(!raiz.path().join("revisiones").exists());
    }

    #[test]
    fn lo_que_hay_en_modelos_sin_medir_sale_como_ya_descargado() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        let nombre = "mistralai_Devstral-Small-2-24B-Instruct-2512-Q4_K_M";
        ficheros::escribir(&modelos.join(format!("{nombre}.gguf")), "").unwrap();
        let catalogo = con_la_lista(Vec::new());
        let registro = Registro::default();
        let hecha = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        assert!(hecha.ya_descargados > 0);
    }

    /// Con otra «Ñ» es el mismo modelo si el disco abre el fichero con los dos nombres, y si no, otro.
    #[test]
    fn el_que_esta_con_otra_enye_no_es_nuevo_donde_el_disco_lo_abre() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        ficheros::escribir(&modelos.join("ñu-Q4_K_M.gguf"), "").unwrap();
        let lo_abre = modelos.join("ÑU-Q4_K_M.gguf").is_file();
        let catalogo = con_la_lista(vec![en_hugging_face("ÑU-Q4_K_M.gguf", "a1")]);
        let entorno = entorno(&catalogo, &Registro::default(), raiz.path(), a_las(15));
        let hecha = buscar(&config(), &entorno).unwrap();
        assert_eq!(hecha.ya_descargados > 0, lo_abre);
    }

    #[test]
    fn lo_que_hay_en_modelos_y_esta_medido_no_cuenta_como_sin_medir() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        ficheros::crear_carpeta(&modelos).unwrap();
        ficheros::escribir(&modelos.join("medido.gguf"), "").unwrap();
        ficheros::escribir(&modelos.join("nuevo.GGUF"), "").unwrap();
        ficheros::escribir(&modelos.join("notas.txt"), "").unwrap();
        let mut medido = crate::registro::modelo::pruebas::entrada_de_ejemplo();
        medido.nombre = "medido".into();
        let registro = Registro {
            modelo: vec![medido],
        };
        let sin_medir = ficheros_sin_medir(&modelos, &registro).unwrap();
        let esperado: BTreeSet<String> = ["nuevo.GGUF".to_string()].into();
        assert_eq!(sin_medir, esperado);
    }

    /// Se midió uno y en la carpeta hay otro que se llama igual y pesa más: ese está sin medir.
    #[test]
    fn el_que_se_llama_como_uno_medido_y_pesa_otra_cosa_cuenta_como_sin_medir() {
        let modelos = tempfile::tempdir().unwrap();
        ficheros::escribir(&modelos.path().join("m.gguf"), "uno").unwrap();
        for (pesaba, sin_medir) in [(Some(3), false), (Some(4), true), (None, false)] {
            let mut entrada = medido("m", "h", 3.0);
            entrada.origen = Some(crate::registro::modelo::Origen {
                repositorio: "r".into(),
                fichero: "m.gguf".into(),
                tamano: pesaba,
                partes: None,
            });
            let registro = Registro {
                modelo: vec![entrada],
            };
            let hay = ficheros_sin_medir(modelos.path(), &registro).unwrap();
            assert_eq!(hay.contains("m.gguf"), sin_medir, "{pesaba:?}");
        }
    }

    /// Del configurado que se carga desde otra carpeta no se dice que falta su fichero.
    #[test]
    fn el_configurado_de_otra_carpeta_no_sale_como_registrado_sin_fichero() {
        for en_otra in [true, false] {
            let raiz = tempfile::tempdir().unwrap();
            let registro = Registro {
                modelo: vec![medido("m", "h-m", 3.0)],
            };
            let catalogo = con_la_lista(vec![en_hugging_face("m-Q4_K_M.gguf", "h-m")]);
            let mut entorno = entorno(&catalogo, &registro, raiz.path(), a_las(9));
            if en_otra {
                let suyo = raiz.path().join("otra").join("m.gguf");
                ficheros::crear_carpeta(suyo.parent().unwrap()).unwrap();
                ficheros::escribir(&suyo, "uno").unwrap();
                let para = &mut entorno.para_reponer;
                para.se_cargan = para.se_cargan.clone().con_el_configurado(suyo);
            }
            let hecha = buscar(&config(), &entorno).unwrap();
            let informe = el_informe(&hecha);
            let falta = informe.contains("En el registro, sin fichero");
            assert_eq!(falta, !en_otra, "{informe}");
            assert_eq!(informe.contains("Ya en el registro"), en_otra, "{informe}");
        }
    }

    #[test]
    fn de_un_partido_sin_medir_cuenta_la_primera_parte_y_el_medido_y_el_incompleto_no() {
        let modelos = tempfile::tempdir().unwrap();
        for fichero in [
            "medido-00001-of-00002.gguf",
            "medido-00002-of-00002.gguf",
            "nuevo-00001-of-00002.gguf",
            "nuevo-00002-of-00002.gguf",
            "cojo-00001-of-00002.gguf",
        ] {
            ficheros::escribir(&modelos.path().join(fichero), "").unwrap();
        }
        let mut medido = crate::registro::modelo::pruebas::entrada_de_ejemplo();
        medido.nombre = "medido".into();
        let registro = Registro {
            modelo: vec![medido],
        };
        let sin_medir = ficheros_sin_medir(modelos.path(), &registro).unwrap();
        let esperado: BTreeSet<String> = ["nuevo-00001-of-00002.gguf".to_string()].into();
        assert_eq!(sin_medir, esperado);
    }

    #[test]
    fn la_huella_de_lo_registrado_descarta_su_fichero() {
        let raiz = tempfile::tempdir().unwrap();
        let detalle = leer_detalle(CON_LICENCIA).unwrap();
        let mut medido = crate::registro::modelo::pruebas::entrada_de_ejemplo();
        medido.huella_sha256 = detalle.ficheros[1].huella_sha256.clone().unwrap();
        let registro = Registro {
            modelo: vec![medido],
        };
        let catalogo = con_la_lista(Vec::new());
        let sin = buscar(
            &config(),
            &entorno(&catalogo, &Registro::default(), raiz.path(), a_las(9)),
        )
        .unwrap();
        let con = buscar(
            &config(),
            &entorno(&catalogo, &registro, raiz.path(), a_las(15)),
        )
        .unwrap();
        assert!(con.descartados > sin.descartados, "{sin:?} {con:?}");
    }
}
