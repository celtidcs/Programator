//! Lo que se pide a Hugging Face para la tabla: la lista de cada procedencia y, de los modelos que
//! entran, su detalle y el muestreo de su modelo base.
//!
//! No escribe nada: devuelve la lista y las respuestas en bruto, y quien la llama decide qué
//! guardar. Pide en serie y lleva la cuenta de la cuota que dijo la API: si no queda para seguir,
//! para y devuelve lo que tiene, diciendo qué procedencias faltan.

use std::collections::BTreeMap;

use super::filas::modelo_base;
use super::filtros::{admitir, nombre_de_licencia};
use super::lista::{FicheroGuardado, ListaDeModelos, ModeloGuardado, MuestreoGuardado};
use super::muestreo::{leer_muestreo, url_de_generacion};
use crate::error::Resultado;
use crate::revision::candidatos::{elegir, Eleccion};
use crate::revision::catalogo::{url_de_lista, CatalogoDeModelos, ModeloDeLaLista};
use crate::revision::config::ConfigRevision;

/// Las peticiones que se dejan sin gastar de la ventana de la cuota: las de un modelo nuevo (su
/// detalle y el muestreo de su base) y la lista de la procedencia siguiente, con holgura para lo
/// que pida otro programa de este equipo en la misma ventana.
pub const MARGEN_DE_CUOTA: u32 = 10;

/// Lo que se sacó y lo que contestó Hugging Face.
#[derive(Debug, Clone, PartialEq)]
pub struct Consulta {
    pub lista: ListaDeModelos,
    /// El nombre del fichero de cada respuesta y su texto en bruto.
    pub respuestas: Vec<(String, String)>,
}

/// Pide la tabla. `anterior` es la tabla guardada, si la hay: de un repositorio con la misma fecha
/// de modificación se reutilizan sus ficheros y su muestreo sin volver a pedirlos. `hecha_el` es la
/// hora con que se guarda.
pub fn consultar(
    catalogo: &dyn CatalogoDeModelos,
    config: &ConfigRevision,
    anterior: Option<&ListaDeModelos>,
    hecha_el: String,
) -> Resultado<Consulta> {
    let mut pedido = Pedido {
        catalogo,
        config,
        anterior,
        cuota: None,
        respuestas: Vec::new(),
        muestreos: BTreeMap::new(),
    };
    let mut modelos = Vec::new();
    let mut sin_pedir = Vec::new();
    for autor in &config.procedencias {
        if !pedido.queda_cuota() {
            sin_pedir.push(autor.clone());
            continue;
        }
        match pedido.de_la_procedencia(autor)? {
            Procedencia::Entera(de_esta) => modelos.extend(de_esta),
            Procedencia::AMedias(de_esta) => {
                modelos.extend(de_esta);
                sin_pedir.push(autor.clone());
            }
        }
    }
    Ok(Consulta {
        lista: ListaDeModelos {
            hecha_el,
            sin_pedir,
            modelos,
        },
        respuestas: pedido.respuestas,
    })
}

/// Lo que se sacó de una procedencia.
enum Procedencia {
    Entera(Vec<ModeloGuardado>),
    /// Se acabó la cuota a mitad.
    AMedias(Vec<ModeloGuardado>),
}

struct Pedido<'a> {
    catalogo: &'a dyn CatalogoDeModelos,
    config: &'a ConfigRevision,
    anterior: Option<&'a ListaDeModelos>,
    /// Lo que queda de cuota según la última lista, descontadas las peticiones de después.
    cuota: Option<u32>,
    respuestas: Vec<(String, String)>,
    /// El muestreo de cada modelo base, pedido una sola vez.
    muestreos: BTreeMap<String, Option<MuestreoGuardado>>,
}

impl Pedido<'_> {
    fn queda_cuota(&self) -> bool {
        self.cuota.is_none_or(|queda| queda > MARGEN_DE_CUOTA)
    }

    fn gastar(&mut self) {
        self.cuota = self.cuota.map(|queda| queda.saturating_sub(1));
    }

    fn de_la_procedencia(&mut self, autor: &str) -> Resultado<Procedencia> {
        let limite = self.config.modelos_por_procedencia;
        let mut url = Some(url_de_lista(&self.config.api, autor, limite));
        let mut vistos: u32 = 0;
        let mut pagina_numero = 0;
        let mut guardados = Vec::new();
        while let Some(esta) = url.take() {
            // La página siguiente también gasta una consulta: sin cuota, se queda en lo visto.
            if pagina_numero > 0 && !self.queda_cuota() {
                return Ok(Procedencia::AMedias(guardados));
            }
            pagina_numero += 1;
            let pagina = self.catalogo.listar(&esta)?;
            self.cuota = pagina
                .cuota_restante
                .or(self.cuota.map(|q| q.saturating_sub(1)));
            self.respuestas.push((
                nombre_de_la_lista(autor, pagina_numero),
                pagina.en_bruto.clone(),
            ));
            for modelo in &pagina.modelos {
                if vistos == limite {
                    break;
                }
                vistos += 1;
                if admitir(modelo, self.config).is_err() {
                    continue;
                }
                if let Some(guardado) = self.reutilizable(modelo) {
                    guardados.push(guardado);
                    continue;
                }
                if !self.queda_cuota() {
                    return Ok(Procedencia::AMedias(guardados));
                }
                if let Some(guardado) = self.nuevo(modelo)? {
                    guardados.push(guardado);
                }
            }
            // Una página vacía es el final, aunque la API diga que hay otra.
            if vistos < limite && !pagina.modelos.is_empty() {
                url = pagina.siguiente;
            }
        }
        Ok(Procedencia::Entera(guardados))
    }

    /// El de la tabla anterior, si el repositorio no ha cambiado desde entonces.
    fn reutilizable(&self, modelo: &ModeloDeLaLista) -> Option<ModeloGuardado> {
        let guardado = self.anterior?.modelo(&modelo.id)?;
        let sin_cambios = modelo.ultima_modificacion.is_some()
            && guardado.ultima_modificacion == modelo.ultima_modificacion;
        sin_cambios.then(|| ModeloGuardado {
            me_gusta: modelo.me_gusta,
            descargas: modelo.descargas,
            ..guardado.clone()
        })
    }

    /// Pide el detalle y el muestreo de un repositorio que entra. Sin ningún fichero de las
    /// cuantizaciones que interesan, no entra.
    fn nuevo(&mut self, modelo: &ModeloDeLaLista) -> Resultado<Option<ModeloGuardado>> {
        let detalle = self.catalogo.detalle(&modelo.id)?;
        self.gastar();
        self.respuestas
            .push((nombre_del_detalle(&modelo.id), detalle.en_bruto));
        let ficheros: Vec<FicheroGuardado> = self
            .config
            .cuantizaciones
            .iter()
            .filter_map(|cuantizacion| {
                fichero_de(elegir(&detalle.datos.ficheros, cuantizacion)?, cuantizacion)
            })
            .collect();
        if ficheros.is_empty() {
            return Ok(None);
        }
        let base = modelo_base(modelo);
        let muestreo = self.muestreo_de(&base)?;
        Ok(Some(ModeloGuardado {
            repositorio: modelo.id.clone(),
            modelo_base: base,
            ultima_modificacion: modelo.ultima_modificacion.clone(),
            me_gusta: modelo.me_gusta,
            descargas: modelo.descargas,
            tarea: modelo.tarea.clone(),
            etiquetas: modelo.etiquetas.clone(),
            licencia: nombre_de_licencia(modelo),
            parametros: modelo.parametros,
            arquitectura: modelo.arquitectura.clone(),
            contexto: modelo.contexto,
            muestreo,
            ficheros,
        }))
    }

    fn muestreo_de(&mut self, base: &str) -> Resultado<Option<MuestreoGuardado>> {
        if let Some(ya) = self.muestreos.get(base) {
            return Ok(*ya);
        }
        let texto = self
            .catalogo
            .fichero_de_texto(&url_de_generacion(&self.config.sitio, base))?;
        self.gastar();
        if let Some(texto) = &texto {
            self.respuestas
                .push((nombre_de_la_generacion(base), texto.clone()));
        }
        let muestreo = texto
            .as_deref()
            .and_then(leer_muestreo)
            .map(|m| MuestreoGuardado {
                temperatura: m.temperatura,
                top_k: m.top_k,
                top_p: m.top_p,
            });
        self.muestreos.insert(base.to_string(), muestreo);
        Ok(muestreo)
    }
}

fn fichero_de(eleccion: Eleccion, cuantizacion: &str) -> Option<FicheroGuardado> {
    Some(match eleccion {
        Eleccion::Entero(fichero) => FicheroGuardado {
            nombre: fichero.nombre.clone(),
            cuantizacion: cuantizacion.to_string(),
            tamano: fichero.tamano,
            huella_sha256: fichero.huella_sha256.clone(),
            partes: None,
        },
        Eleccion::Partido {
            primera,
            partes,
            tamano,
        } => FicheroGuardado {
            nombre: primera.nombre.clone(),
            cuantizacion: cuantizacion.to_string(),
            tamano,
            huella_sha256: None,
            partes: Some(partes),
        },
    })
}

/// Un repositorio en un nombre de fichero: la barra entre autor y nombre, como `__`, y cualquier
/// otro carácter que no sea letra, cifra, `-`, `_` o `.` (los que admite un nombre de repositorio
/// de Hugging Face), como `_`, para que la barra inversa u otro separador no saquen el fichero de
/// la carpeta de revisiones.
fn plano(repositorio: &str) -> String {
    repositorio
        .replace('/', "__")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn nombre_de_la_lista(autor: &str, pagina: usize) -> String {
    format!("lista-{}-{pagina}.json", plano(autor))
}

fn nombre_del_detalle(repositorio: &str) -> String {
    format!("detalle-{}.json", plano(repositorio))
}

fn nombre_de_la_generacion(base: &str) -> String {
    format!("generacion-{}.json", plano(base))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::catalogo::{leer_lista, Pagina};
    use crate::revision::pruebas_comunes::CatalogoFalso;

    const API: &str = "https://huggingface.co/api";
    const SITIO: &str = "https://huggingface.co";
    const LISTA_MISTRALAI: &str = include_str!("../pruebas/lista-mistralai.json");
    const DETALLE_QWEN: &str = include_str!("../pruebas/detalle-qwen.json");
    const GENERACION: &str = include_str!("../pruebas/generation-config.json");
    const DEVSTRAL: &str = "mistralai/Devstral-Small-2507_gguf";
    const MINISTRAL: &str = "mistralai/Ministral-3-8B-Instruct-2512-GGUF";

    fn config(limite: u32) -> ConfigRevision {
        ConfigRevision {
            procedencias: vec!["mistralai".into(), "Qwen".into()],
            modelos_por_procedencia: limite,
            ..ConfigRevision::default()
        }
    }

    fn pagina(texto: &str, siguiente: Option<&str>, cuota: Option<u32>) -> Pagina {
        Pagina {
            modelos: leer_lista(texto).unwrap(),
            en_bruto: texto.into(),
            siguiente: siguiente.map(str::to_string),
            cuota_restante: cuota,
        }
    }

    /// Hugging Face con la lista real de mistralai, una lista vacía de Qwen y el muestreo de
    /// Devstral. Los detalles son el de bartowski de `CatalogoFalso`, con el nombre cambiado.
    fn hugging_face_falso(limite: u32, cuota: Option<u32>) -> CatalogoFalso {
        let mut catalogo = CatalogoFalso::default();
        catalogo.paginas.insert(
            url_de_lista(API, "mistralai", limite),
            pagina(LISTA_MISTRALAI, None, cuota),
        );
        catalogo
            .paginas
            .insert(url_de_lista(API, "Qwen", limite), pagina("[]", None, cuota));
        catalogo.ficheros_de_texto.insert(
            url_de_generacion(SITIO, "mistralai/Devstral-Small-2507"),
            GENERACION.into(),
        );
        catalogo
    }

    fn consultar_con(
        catalogo: &CatalogoFalso,
        limite: u32,
        anterior: Option<&ListaDeModelos>,
    ) -> Consulta {
        consultar(
            catalogo,
            &config(limite),
            anterior,
            "2026-11-28T20:00:00".into(),
        )
        .unwrap()
    }

    #[test]
    fn t9_entran_los_que_admiten_herramientas_con_sus_ficheros_y_su_muestreo() {
        let catalogo = hugging_face_falso(15, Some(499));
        let consulta = consultar_con(&catalogo, 15, None);
        let repositorios: Vec<&str> = consulta
            .lista
            .modelos
            .iter()
            .map(|m| m.repositorio.as_str())
            .collect();
        assert_eq!(repositorios, [MINISTRAL, DEVSTRAL]);
        let devstral = consulta.lista.modelo(DEVSTRAL).unwrap();
        assert_eq!(devstral.modelo_base, "mistralai/Devstral-Small-2507");
        assert_eq!(devstral.licencia.as_deref(), Some("apache-2.0"));
        assert_eq!(
            devstral.muestreo.and_then(|m| m.top_k),
            Some(20),
            "{devstral:?}"
        );
        assert!(devstral.ficheros.iter().any(|f| f.cuantizacion == "Q4_K_M"
            && f.huella_sha256.is_some()
            && f.tamano.is_some()));
        assert!(consulta.lista.sin_pedir.is_empty());
        assert_eq!(consulta.lista.hecha_el, "2026-11-28T20:00:00");
    }

    #[test]
    fn t9_se_guardan_todas_las_respuestas_en_bruto() {
        let catalogo = hugging_face_falso(15, Some(499));
        let nombres: Vec<String> = consultar_con(&catalogo, 15, None)
            .respuestas
            .into_iter()
            .map(|(nombre, _)| nombre)
            .collect();
        assert!(nombres.contains(&"lista-mistralai-1.json".to_string()));
        assert!(nombres.contains(&"lista-Qwen-1.json".to_string()));
        assert!(nombres.contains(&format!("detalle-{}.json", plano(DEVSTRAL))));
        assert!(nombres.contains(&"generacion-mistralai__Devstral-Small-2507.json".to_string()));
    }

    /// Un repositorio con barra inversa o dos puntos no saca su fichero de la carpeta.
    #[test]
    fn plano_no_deja_separadores() {
        assert_eq!(plano("a/b"), "a__b");
        assert_eq!(plano("a\\..\\b:c"), "a_.._b_c");
        assert_eq!(nombre_del_detalle("x/..\\y"), "detalle-x__.._y.json");
    }

    #[test]
    fn t9_sin_generation_config_el_muestreo_queda_sin_publicar() {
        let catalogo = hugging_face_falso(15, Some(499));
        let consulta = consultar_con(&catalogo, 15, None);
        assert_eq!(consulta.lista.modelo(MINISTRAL).unwrap().muestreo, None);
    }

    #[test]
    fn t9_un_repositorio_sin_cambios_se_reutiliza_sin_pedir_su_detalle() {
        let catalogo = hugging_face_falso(15, Some(499));
        let anterior = consultar_con(&catalogo, 15, None).lista;
        let otro = hugging_face_falso(15, Some(499));
        let mut anterior_con_cambio = anterior.clone();
        anterior_con_cambio.modelos[0].ultima_modificacion = Some("2020-01-01".into());
        consultar_con(&otro, 15, Some(&anterior_con_cambio));
        let pedidos = otro.pedidos.borrow();
        assert!(pedidos.iter().any(|p| p == MINISTRAL), "{pedidos:?}");
        assert!(!pedidos.iter().any(|p| p == DEVSTRAL), "{pedidos:?}");
    }

    #[test]
    fn t9_sin_fecha_de_modificacion_no_se_reutiliza() {
        let catalogo = hugging_face_falso(15, Some(499));
        let mut anterior = consultar_con(&catalogo, 15, None).lista;
        for modelo in &mut anterior.modelos {
            modelo.ultima_modificacion = None;
        }
        let mut sin_fechas = hugging_face_falso(15, Some(499));
        let url = url_de_lista(API, "mistralai", 15);
        let mut pagina = sin_fechas.paginas[&url].clone();
        for modelo in &mut pagina.modelos {
            modelo.ultima_modificacion = None;
        }
        sin_fechas.paginas.insert(url, pagina);
        consultar_con(&sin_fechas, 15, Some(&anterior));
        assert!(sin_fechas.pedidos.borrow().iter().any(|p| p == DEVSTRAL));
    }

    #[test]
    fn t9_el_muestreo_de_un_modelo_base_se_pide_una_sola_vez() {
        let mut catalogo = hugging_face_falso(15, Some(499));
        let url = url_de_lista(API, "mistralai", 15);
        let mut pagina = catalogo.paginas[&url].clone();
        let mut copia = pagina
            .modelos
            .iter()
            .find(|m| m.id == DEVSTRAL)
            .unwrap()
            .clone();
        copia.id = "mistralai/Devstral-Small-2507-copia".into();
        pagina.modelos.push(copia);
        catalogo.paginas.insert(url, pagina);
        let consulta = consultar_con(&catalogo, 15, None);
        assert_eq!(consulta.lista.modelos.len(), 3);
        let generacion = url_de_generacion(SITIO, "mistralai/Devstral-Small-2507");
        let veces = catalogo
            .pedidos
            .borrow()
            .iter()
            .filter(|p| **p == generacion)
            .count();
        assert_eq!(veces, 1);
    }

    #[test]
    fn t9_sin_ninguna_de_las_cuantizaciones_el_modelo_no_entra() {
        let catalogo = hugging_face_falso(15, Some(499));
        let config = ConfigRevision {
            cuantizaciones: vec!["IQ1_S".into()],
            ..config(15)
        };
        let consulta = consultar(&catalogo, &config, None, String::new()).unwrap();
        assert!(consulta.lista.modelos.is_empty());
    }

    #[test]
    fn t9_lo_reutilizado_lleva_los_likes_de_ahora() {
        let catalogo = hugging_face_falso(15, Some(499));
        let mut anterior = consultar_con(&catalogo, 15, None).lista;
        let descargas_de_ahora = anterior.modelo(DEVSTRAL).unwrap().descargas;
        assert!(descargas_de_ahora.is_some());
        anterior.modelos[1].me_gusta = Some(1);
        anterior.modelos[1].descargas = Some(1);
        let lista = consultar_con(&catalogo, 15, Some(&anterior)).lista;
        assert_eq!(lista.modelo(DEVSTRAL).unwrap().me_gusta, Some(67));
        assert_eq!(
            lista.modelo(DEVSTRAL).unwrap().descargas,
            descargas_de_ahora
        );
    }

    /// Con todo reutilizado y la cuota en el margen, la página siguiente
    /// de la lista no se pide.
    #[test]
    fn sin_cuota_no_se_pide_la_pagina_siguiente() {
        let anterior = consultar_con(&hugging_face_falso(15, Some(499)), 15, None).lista;
        let mut catalogo = hugging_face_falso(15, Some(MARGEN_DE_CUOTA));
        catalogo.paginas.insert(
            url_de_lista(API, "mistralai", 15),
            pagina(
                LISTA_MISTRALAI,
                Some("https://huggingface.co/api/siguiente"),
                Some(MARGEN_DE_CUOTA),
            ),
        );
        catalogo.paginas.insert(
            "https://huggingface.co/api/siguiente".into(),
            pagina("[]", None, Some(MARGEN_DE_CUOTA)),
        );
        let consulta = consultar_con(&catalogo, 15, Some(&anterior));
        assert!(!catalogo
            .pedidos
            .borrow()
            .iter()
            .any(|p| p.ends_with("/siguiente")));
        assert!(consulta.lista.sin_pedir.contains(&"mistralai".to_string()));
    }

    #[test]
    fn t9_sin_red_es_un_error_y_no_una_tabla_a_medias() {
        let mut catalogo = hugging_face_falso(15, Some(499));
        catalogo.paginas.remove(&url_de_lista(API, "Qwen", 15));
        assert!(consultar(&catalogo, &config(15), None, String::new()).is_err());
    }

    #[test]
    fn t9_con_poca_cuota_para_guarda_lo_que_tiene_y_dice_lo_que_falta() {
        let catalogo = hugging_face_falso(15, Some(MARGEN_DE_CUOTA + 2));
        let consulta = consultar_con(&catalogo, 15, None);
        assert_eq!(consulta.lista.sin_pedir, ["mistralai", "Qwen"]);
        assert_eq!(consulta.lista.modelos.len(), 1);
        assert!(!catalogo
            .pedidos
            .borrow()
            .iter()
            .any(|p| p.contains("author=Qwen")));
    }

    #[test]
    fn t9_se_ven_como_mucho_los_modelos_por_procedencia() {
        let catalogo = hugging_face_falso(1, Some(499));
        let consulta = consultar_con(&catalogo, 1, None);
        assert_eq!(consulta.lista.modelos.len(), 1);
        assert_eq!(consulta.lista.modelos[0].repositorio, MINISTRAL);
    }

    #[test]
    fn t1_se_sigue_la_pagina_siguiente_hasta_el_limite() {
        let mut catalogo = CatalogoFalso::default();
        let primera = url_de_lista(API, "mistralai", 15);
        catalogo.paginas.insert(
            primera,
            pagina(
                LISTA_MISTRALAI,
                Some("https://huggingface.co/api/siguiente"),
                None,
            ),
        );
        catalogo.paginas.insert(
            "https://huggingface.co/api/siguiente".into(),
            pagina("[]", Some("https://huggingface.co/api/no-se-pide"), None),
        );
        let config = ConfigRevision {
            procedencias: vec!["mistralai".into()],
            ..ConfigRevision::default()
        };
        consultar(&catalogo, &config, None, String::new()).unwrap();
        let pedidos = catalogo.pedidos.borrow();
        assert!(pedidos.iter().any(|p| p.ends_with("/siguiente")));
        assert!(!pedidos.iter().any(|p| p.ends_with("/no-se-pide")));
    }

    #[test]
    fn t1_con_el_limite_ya_visto_no_se_pide_la_pagina_siguiente() {
        let mut catalogo = CatalogoFalso::default();
        catalogo.paginas.insert(
            url_de_lista(API, "mistralai", 4),
            pagina(
                LISTA_MISTRALAI,
                Some("https://huggingface.co/api/sobra"),
                None,
            ),
        );
        let config = ConfigRevision {
            procedencias: vec!["mistralai".into()],
            modelos_por_procedencia: 4,
            ..ConfigRevision::default()
        };
        consultar(&catalogo, &config, None, String::new()).unwrap();
        assert!(!catalogo
            .pedidos
            .borrow()
            .iter()
            .any(|p| p.ends_with("/sobra")));
    }

    #[test]
    fn un_repositorio_partido_guarda_sus_partes_sin_huella() {
        // El repositorio real trae el Q8_0 entero y en tres partes: sin el entero, quedan las partes.
        let mut partido = crate::revision::catalogo::leer_detalle(include_str!(
            "../pruebas/detalle-partido.json"
        ))
        .unwrap();
        partido.ficheros.retain(|f| f.nombre.contains("-of-"));
        let guardado = fichero_de(elegir(&partido.ficheros, "Q8_0").unwrap(), "Q8_0").unwrap();
        assert_eq!(guardado.partes, Some(3), "{guardado:?}");
        assert_eq!(
            guardado.nombre,
            "qwen2.5-coder-7b-instruct-q8_0-00001-of-00003.gguf"
        );
        assert_eq!(guardado.huella_sha256, None);
    }

    #[test]
    fn t4_de_un_detalle_real_se_toma_el_modelo_y_no_su_cabeza_mtp_ni_su_bf16() {
        let qwen = crate::revision::catalogo::leer_detalle(DETALLE_QWEN).unwrap();
        let q4 = fichero_de(elegir(&qwen.ficheros, "Q4_0").unwrap(), "Q4_0").unwrap();
        assert_eq!(q4.nombre, "Qwen3.8-27B-Q4_0.gguf");
        assert!(q4.huella_sha256.is_some() && q4.tamano.is_some(), "{q4:?}");
        assert!(elegir(&qwen.ficheros, "BF16").is_none());
    }
}
