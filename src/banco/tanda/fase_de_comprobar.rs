//! La fase 2 de una tanda: prepara el lugar donde corren las pruebas ocultas, si lo hay, comprueba
//! y puntúa todo lo pasado, lo agrupa por encargo y deja el lugar como estaba.

use std::path::{Path, PathBuf};

use super::lugar_de_comprobacion::interprete_de_este_equipo;
use super::puntuar::puntuar;
use super::{
    Pasado, Pruebas, CARPETA_DE_ENCARGOS, CARPETA_DE_RESULTADOS, CARPETA_DE_RUBRICAS,
    CARPETA_DE_TRABAJO,
};
use crate::banco::cerrojo::CerrojoDelBanco;
use crate::banco::comprobacion::lanzador::LanzadorLocal;
use crate::banco::comprobacion::local::{CarpetaLocal, CARPETA_DE_COMPROBACION};
use crate::banco::comprobacion::proteccion::ocultar_lo_esperado;
use crate::banco::comprobacion::{Comprobador, LugarDeEjecucion};
use crate::banco::config::Aislamiento;
use crate::banco::ficha::{Encargo, FichaEncargo};
use crate::banco::lugar::LugarElegido;
use crate::banco::mensajes;
use crate::banco::rastro;
use crate::banco::resultados::{
    calcular_clases, DatosDeTanda, ResultadoDeEncargo, ResultadoDeSemilla, ResultadosDeTanda,
};
use crate::error::{Error, Resultado};
use crate::ficheros::{borrar_si_existe, crear_carpeta, entradas};
use crate::terminal::Terminal;

/// Fase 2: comprueba y puntúa todo lo pasado y lo agrupa por encargo, en el orden en que se pasó.
pub fn puntuar_tanda(
    pasados: &[Pasado],
    datos: DatosDeTanda,
    margen: usize,
    mut pruebas: Option<&mut Pruebas>,
    carpeta_de_la_tanda: &Path,
    terminal: &dyn Terminal,
) -> Resultado<ResultadosDeTanda> {
    let carpeta_rubricas = carpeta_de_la_tanda.join(CARPETA_DE_RUBRICAS);
    crear_carpeta(&carpeta_rubricas)?;
    let mut encargos: Vec<ResultadoDeEncargo> = Vec::new();
    for pasado in pasados {
        let semilla = puntuar(
            pasado,
            margen,
            pruebas.as_deref_mut(),
            &carpeta_rubricas,
            terminal,
        )?;
        anadir_a_su_encargo(&mut encargos, &pasado.encargo.ficha, semilla);
    }
    Ok(ResultadosDeTanda {
        tanda: datos,
        clases: calcular_clases(&encargos),
        encargos,
    })
}

/// Pone la semilla con las de su encargo, o abre el encargo detrás de los que ya hay si es su
/// primera semilla: así quedan en el orden en que se pasaron.
fn anadir_a_su_encargo(
    encargos: &mut Vec<ResultadoDeEncargo>,
    ficha: &FichaEncargo,
    semilla: ResultadoDeSemilla,
) {
    let posicion = match encargos.iter().position(|e| e.id == ficha.id) {
        Some(posicion) => posicion,
        None => {
            encargos.push(ResultadoDeEncargo {
                id: ficha.id.clone(),
                cuenta_como: ficha.encargo_que_cuenta().to_string(),
                titulo: ficha.titulo.clone(),
                familia: ficha.familia,
                clase: ficha.clase,
                semillas: Vec::new(),
            });
            encargos.len() - 1
        }
    };
    encargos[posicion].semillas.push(semilla);
}

/// Deja fuera del alcance del código del modelo las carpetas de `banco` con algo que resuelve un
/// encargo ([`carpetas_que_ocultar`]), antes de lanzar nada en la comprobación de `esta_tanda`.
/// En Windows, con la etiqueta que impide leer a la integridad baja; en los demás sistemas no hace
/// nada ([`ocultar_lo_esperado`]). Antes borra lo que quedara de la comprobación de las demás
/// tandas ([`borrar_los_restos_de_otras_tandas`]): sus carpetas llevan su propia etiqueta baja, que
/// va delante de la heredada, y la etiqueta de arriba no las taparía.
///
/// Pide el cerrojo del banco ([`CerrojoDelBanco`]): con otra tanda en marcha, le borraría la
/// comprobación viva.
pub fn ocultar_lo_que_resuelve(cerrojo: &CerrojoDelBanco, esta_tanda: &Path) -> Resultado<()> {
    let banco = cerrojo.banco();
    borrar_los_restos_de_otras_tandas(cerrojo, esta_tanda)?;
    for oculta in carpetas_que_ocultar(banco)? {
        ocultar_lo_esperado(&oculta)
            .map_err(|fallo| Error::Banco(mensajes::mensaje_fichas_sin_ocultar(&oculta, &fallo)))?;
    }
    Ok(())
}

/// Las carpetas del banco con algo que resuelve un encargo, que el código del modelo no debe
/// poder leer: la de las fichas, con sus pruebas y sus referencias, y, de cada tanda, la de
/// trabajo, con las entregas de los modelos, y la de rúbricas. La comprobación de las demás tandas
/// no se oculta: se borra antes ([`borrar_los_restos_de_otras_tandas`]); la de `esta_tanda`
/// tampoco: allí corre el código, con su propia etiqueta, y se vacía al empezar.
fn carpetas_que_ocultar(banco: &Path) -> Resultado<Vec<PathBuf>> {
    let mut carpetas = vec![banco.join(CARPETA_DE_ENCARGOS)];
    for tanda in tandas_del_banco(banco)? {
        for dentro in [CARPETA_DE_TRABAJO, CARPETA_DE_RUBRICAS] {
            let carpeta = tanda.join(dentro);
            if carpeta.is_dir() {
                carpetas.push(carpeta);
            }
        }
    }
    Ok(carpetas)
}

/// Las carpetas de `banco/resultados`, una por tanda; ninguna si no hay resultados.
fn tandas_del_banco(banco: &Path) -> Resultado<Vec<PathBuf>> {
    let resultados = banco.join(CARPETA_DE_RESULTADOS);
    if !resultados.is_dir() {
        return Ok(Vec::new());
    }
    Ok(entradas(&resultados)?
        .into_iter()
        .filter(|tanda| tanda.is_dir())
        .collect())
}

/// Borra la carpeta de la comprobación de cada tanda de `banco` que no es `esta_tanda`: son restos
/// de una tanda cortada (en Windows, un Ctrl+C sale sin borrarla) o de un borrado que falló, con la
/// entrega de referencia o lo que entregó otro modelo, y la etiqueta baja que les puso el lugar.
/// Si alguna no se puede borrar, la tanda no se comprueba, y el error dice cuál.
/// Pide el cerrojo del banco, como [`ocultar_lo_que_resuelve`].
fn borrar_los_restos_de_otras_tandas(
    cerrojo: &CerrojoDelBanco,
    esta_tanda: &Path,
) -> Resultado<()> {
    for tanda in tandas_del_banco(cerrojo.banco())? {
        if tanda.file_name() == esta_tanda.file_name() {
            continue;
        }
        let restos = tanda.join(CARPETA_DE_COMPROBACION);
        borrar_si_existe(&restos)
            .map_err(|fallo| Error::Banco(mensajes::mensaje_restos_sin_borrar(&restos, &fallo)))?;
    }
    Ok(())
}

/// La fase 2: las pruebas ocultas en el lugar elegido, si lo hay, y la puntuación.
pub(super) fn comprobar_y_puntuar(
    cerrojo: &CerrojoDelBanco,
    pasados: &[Pasado],
    datos: DatosDeTanda,
    lugar: LugarElegido,
    carpeta: &Path,
    terminal: &dyn Terminal,
) -> Resultado<ResultadosDeTanda> {
    match lugar {
        LugarElegido::Ninguno => {
            let margen = datos.margen_lineas;
            puntuar_tanda(pasados, datos, margen, None, carpeta, terminal)
        }
        LugarElegido::Local(local) => {
            terminal.decir(&mensajes::mensaje_comprobando_en_local(
                &carpeta.join(CARPETA_DE_COMPROBACION),
            ));
            let entorno_del_sistema = crate::orden_acotada::variables_del_sistema();
            let banco = cerrojo.banco().to_path_buf();
            if local.aislamiento == Aislamiento::IntegridadBaja {
                ocultar_lo_que_resuelve(cerrojo, carpeta)?;
            }
            let local = interprete_de_este_equipo(local, &banco, terminal)?;
            if local.aislamiento == Aislamiento::Ninguno {
                terminal.decir(&mensajes::mensaje_sin_aislar());
            }
            let comprobador = Comprobador::nuevo(CarpetaLocal::empezar(
                &local,
                carpeta,
                LanzadorLocal::para(&local),
                &entorno_del_sistema,
                terminal,
            )?);
            comprobar_en(comprobador, pasados, datos, carpeta, terminal)
        }
    }
}

/// Puntúa la tanda comprobando en un lugar ya preparado, y lo deja como estaba.
fn comprobar_en<G: LugarDeEjecucion>(
    mut comprobador: Comprobador<G>,
    pasados: &[Pasado],
    datos: DatosDeTanda,
    carpeta: &Path,
    terminal: &dyn Terminal,
) -> Resultado<ResultadosDeTanda> {
    let margen = datos.margen_lineas;
    // Se dice en el acto: el 12/11/2026 faltaron todas por un fallo del adaptador y la tanda
    // terminó sin avisar, con todo el código «no evaluado».
    let ausentes = comprobador.herramientas_ausentes();
    if !ausentes.is_empty() {
        terminal.avisar(&mensajes::mensaje_herramientas_ausentes(&ausentes));
    }
    let mut pruebas = |encargo: &Encargo, montada: &Path, referencia: Option<&Path>| {
        comprobador.comprobar_y_vigilar_con(&encargo.ficha, montada, referencia)
    };
    let puntuada = puntuar_tanda(
        pasados,
        datos,
        margen,
        Some(&mut pruebas),
        carpeta,
        terminal,
    );
    // Deja el lugar como estaba también si puntuar falló.
    let terminada = comprobador.terminar();
    let mut puntuada = puntuada?;
    let rastro: Vec<String> = terminada?.iter().map(rastro::describir).collect();
    if !rastro.is_empty() {
        terminal.avisar(&mensajes::mensaje_rastro_fuera(&rastro));
    }
    puntuada.tanda.rastro_fuera = rastro;
    Ok(puntuada)
}

#[cfg(test)]
mod pruebas_de_lo_oculto {
    use super::*;

    /// Lo que quedó de la comprobación de otra tanda se borra antes de ocultar nada, con lo de
    /// dentro; la de esta tanda y el trabajo de la otra siguen.
    #[test]
    fn los_restos_de_la_comprobacion_de_otra_tanda_se_borran() {
        let banco = tempfile::tempdir().unwrap();
        let resultados = banco.path().join(CARPETA_DE_RESULTADOS);
        let restos = resultados.join("t0").join(CARPETA_DE_COMPROBACION);
        std::fs::create_dir_all(restos.join("E05-semilla-42-referencia")).unwrap();
        std::fs::write(restos.join("E05-semilla-42-referencia/reintentos.py"), "x").unwrap();
        std::fs::create_dir_all(resultados.join("t0").join(CARPETA_DE_TRABAJO)).unwrap();
        let esta = resultados.join("t1");
        std::fs::create_dir_all(esta.join(CARPETA_DE_COMPROBACION)).unwrap();
        std::fs::create_dir_all(banco.path().join(CARPETA_DE_ENCARGOS)).unwrap();

        let cerrojo = CerrojoDelBanco::tomar(banco.path()).unwrap();
        ocultar_lo_que_resuelve(&cerrojo, &esta).unwrap();

        assert!(std::fs::symlink_metadata(&restos).is_err());
        assert!(esta.join(CARPETA_DE_COMPROBACION).is_dir());
        assert!(resultados.join("t0").join(CARPETA_DE_TRABAJO).is_dir());
    }

    /// Si los restos de otra tanda no se pueden borrar, no se comprueba nada y se dice cuáles.
    #[cfg(unix)]
    #[test]
    fn si_los_restos_no_se_borran_la_tanda_no_se_comprueba() {
        use std::os::unix::fs::PermissionsExt;
        let banco = tempfile::tempdir().unwrap();
        let tanda_vieja = banco.path().join(CARPETA_DE_RESULTADOS).join("t0");
        let restos = tanda_vieja.join(CARPETA_DE_COMPROBACION);
        std::fs::create_dir_all(restos.join("E05-semilla-42")).unwrap();
        std::fs::set_permissions(&tanda_vieja, std::fs::Permissions::from_mode(0o555)).unwrap();

        let cerrojo = CerrojoDelBanco::tomar(banco.path()).unwrap();
        let fallo = ocultar_lo_que_resuelve(
            &cerrojo,
            &banco.path().join(CARPETA_DE_RESULTADOS).join("t1"),
        );
        std::fs::set_permissions(&tanda_vieja, std::fs::Permissions::from_mode(0o755)).unwrap();

        let texto = fallo.unwrap_err().to_string();
        assert!(
            texto.contains(&format!("«{}», lo que quedó", restos.display())),
            "{texto}"
        );
    }

    /// Lo mismo en Windows, con un fichero de los restos abierto sin compartir, que no deja
    /// borrarlo.
    #[cfg(windows)]
    #[test]
    fn si_los_restos_no_se_borran_la_tanda_no_se_comprueba_en_windows() {
        use std::os::windows::fs::OpenOptionsExt;
        let banco = tempfile::tempdir().unwrap();
        let restos = banco
            .path()
            .join(CARPETA_DE_RESULTADOS)
            .join("t0")
            .join(CARPETA_DE_COMPROBACION);
        let copia = restos.join("E05-semilla-42-referencia");
        std::fs::create_dir_all(&copia).unwrap();
        std::fs::write(copia.join("reintentos.py"), "x").unwrap();
        let abierto = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(copia.join("reintentos.py"))
            .unwrap();

        let cerrojo = CerrojoDelBanco::tomar(banco.path()).unwrap();
        let fallo = ocultar_lo_que_resuelve(
            &cerrojo,
            &banco.path().join(CARPETA_DE_RESULTADOS).join("t1"),
        );
        drop(abierto);

        let texto = fallo.unwrap_err().to_string();
        assert!(
            texto.contains(&format!("«{}», lo que quedó", restos.display())),
            "{texto}"
        );
    }

    /// Se ocultan las fichas y, de cada tanda, su trabajo y sus rúbricas; no la comprobación de
    /// ninguna, ni lo que no existe.
    #[test]
    fn se_ocultan_las_fichas_y_el_trabajo_de_cada_tanda() {
        let banco = tempfile::tempdir().unwrap();
        let resultados = banco.path().join(CARPETA_DE_RESULTADOS);
        for carpeta in [
            "t0/trabajo",
            "t0/rubricas",
            "t0/comprobacion",
            "t1/trabajo",
            "t1/comprobacion",
        ] {
            std::fs::create_dir_all(resultados.join(carpeta)).unwrap();
        }
        std::fs::write(resultados.join("suelto.md"), "x").unwrap();
        let mut ocultas = carpetas_que_ocultar(banco.path()).unwrap();
        ocultas.sort();
        let mut esperadas = vec![
            banco.path().join(CARPETA_DE_ENCARGOS),
            resultados.join("t0").join(CARPETA_DE_RUBRICAS),
            resultados.join("t0").join(CARPETA_DE_TRABAJO),
            resultados.join("t1").join(CARPETA_DE_TRABAJO),
        ];
        esperadas.sort();
        assert_eq!(ocultas, esperadas);
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::dobles_de_prueba::{carpeta_tanda, criterio, datos, formas, pasar};
    use super::*;
    use crate::banco::resultados::{
        guardar, leer_toml, EstadoDeNota, FilaDeDesempeno, NOMBRE_INFORME, NOMBRE_RESULTADOS,
    };
    use crate::motor::Respuesta;
    use crate::terminal::TerminalDeMentira;

    #[test]
    fn una_tanda_completa_sin_comprobacion_deja_un_toml_y_un_informe_validos() {
        let carpeta_temporal = tempfile::tempdir().unwrap();
        let encargos = vec![
            criterio(carpeta_temporal.path()),
            formas(carpeta_temporal.path()),
        ];
        let pasados = pasar(
            carpeta_temporal.path(),
            &encargos,
            vec![
                vec![Respuesta::Texto("El protocolo dice esto.".into())],
                vec![Respuesta::Texto(
                    "NUMERO_MAGICO | Pedidos.cs | Calcular | 11 | 0.21 | sin nombre\n\
                     METODO_LARGO | Pedidos.cs | Otro | 90 | Otro | inventado"
                        .into(),
                )],
            ],
        );
        let carpeta = carpeta_tanda(carpeta_temporal.path());

        let resultados = puntuar_tanda(
            &pasados,
            datos(),
            2,
            None,
            &carpeta,
            &TerminalDeMentira::default(),
        )
        .unwrap();
        guardar(&resultados, &carpeta).unwrap();

        let leido =
            leer_toml(&std::fs::read_to_string(carpeta.join(NOMBRE_RESULTADOS)).unwrap()).unwrap();
        assert_eq!(leido, resultados);
        let rubrica = &leido.encargos[0].semillas[0];
        assert_eq!(rubrica.estado, EstadoDeNota::Pendiente);
        let fichero = carpeta.join(rubrica.rubrica.as_ref().unwrap());
        assert!(std::fs::read_to_string(fichero)
            .unwrap()
            .contains("El protocolo dice esto."));
        let auditoria = &leido.encargos[1].semillas[0];
        assert_eq!(auditoria.aciertos, Some(1));
        assert_eq!(auditoria.inventados, Some(1));
        // 5 · 1 acierto / (2 sembrados + 1 inventado) = 1,67, a medio punto: 1,5.
        assert_eq!(auditoria.nota, Some(1.5));
        let formas = leido
            .clases
            .iter()
            .find(|c| c.fila == FilaDeDesempeno::Formas)
            .unwrap();
        assert_eq!(formas.nota_media, Some(1.5));
        let informe = std::fs::read_to_string(carpeta.join(NOMBRE_INFORME)).unwrap();
        assert!(informe.contains("Queda 1 rúbrica por puntuar"));
    }

    #[test]
    fn las_semillas_se_agrupan_por_encargo_en_el_orden_en_que_se_pasaron() {
        let ficha = |id: &str| -> FichaEncargo {
            toml::from_str(&format!(
                "id = \"{id}\"\ntitulo = \"T\"\nfamilia = \"criterio\"\n"
            ))
            .unwrap()
        };
        let semilla = |numero: i64| ResultadoDeSemilla {
            semilla: numero,
            ..ResultadoDeSemilla::default()
        };
        let mut encargos = Vec::new();

        anadir_a_su_encargo(&mut encargos, &ficha("E02"), semilla(1));
        anadir_a_su_encargo(&mut encargos, &ficha("E01"), semilla(1));
        anadir_a_su_encargo(&mut encargos, &ficha("E02"), semilla(2));

        let ids: Vec<&str> = encargos.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["E02", "E01"]);
        let semillas: Vec<i64> = encargos[0].semillas.iter().map(|s| s.semilla).collect();
        assert_eq!(semillas, [1, 2]);
        assert_eq!(encargos[1].semillas.len(), 1);
    }
}
