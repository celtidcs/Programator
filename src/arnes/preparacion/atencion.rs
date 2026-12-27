//! Un `preparar:` de principio a fin: busca la propuesta, copia el proyecto con ella en su sitio,
//! ejecuta las órdenes de su extensión en la copia y cuenta lo que pasó. El proyecto no se toca.
//!
//! Cada preparación vive en `<[preparacion] carpeta>/<id del encargo>/`: la copia en `proyecto/`,
//! las cachés de las órdenes en `cache/` y la marca de su caducidad al lado.

use super::caducidad::{marcar, Marca, FORMATO_DE_LA_FECHA};
use super::copia::{copiar, Copia, PedidoDeCopia};
use super::diferencias::{diferencias, Diferencias};
use super::mensajes::{self, Informe, SinAislamiento};
use super::ordenes::{ejecutar, entornos_de_la_preparacion, Ejecucion, ResultadoDeOrden};
use super::pedido::Pedido;
use crate::arnes::entregas::RegistroDeEntregas;
use crate::arnes::verificacion::recortar;
use crate::banco::comprobacion::lanzador::LanzadorConEntorno;
use crate::banco::comprobacion::local::{crear_las_caches, prefijo_probado, Entornos};
use crate::banco::comprobacion::red::sin_los_programas_del_sistema;
use crate::banco::comprobacion::tope_de_disco::TopeDeDisco;
use crate::banco::comprobacion::trampa::Trampa;
use crate::banco::config::ComprobacionLocal;
use crate::calendario::FechaHora;
use crate::config::preparacion::OrdenesDeLaExtension;
use crate::config::Preparacion;
use crate::error::Resultado;
use crate::ficheros::LecturaAcotada;
use crate::unidades::BYTES_POR_MIB;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// La carpeta de la copia, dentro de la de cada preparación.
pub const CARPETA_DE_LA_COPIA: &str = "proyecto";
/// La de las cachés de las órdenes (`CARGO_HOME` y demás), al lado de la copia.
pub const CARPETA_DE_LAS_CACHES: &str = "cache";

/// Cuántas celdas puede tener la tabla con que se comparan lo que había y la propuesta: 16 MiB de
/// `u32`, dos ficheros de unas dos mil líneas distintas cada uno.
const TOPE_DE_CELDAS_DE_LAS_DIFERENCIAS: usize = 4 * 1024 * 1024;

/// Lo que hace falta para preparar.
pub struct Entorno<'a> {
    /// La carpeta de trabajo, la raíz del proyecto.
    pub raiz: &'a Path,
    /// La carpeta de candidatos, donde están las propuestas.
    pub candidatos: &'a Path,
    pub entregas: &'a RegistroDeEntregas,
    pub preparacion: &'a Preparacion,
    /// La carpeta donde se hacen las copias, ya resuelta: la de
    /// [`Preparacion::carpeta_de_las_copias`] dentro de `raiz`.
    pub copias: &'a Path,
    /// Cómo se aíslan las órdenes: el de las comprobaciones del banco.
    pub comprobacion: &'a ComprobacionLocal,
    /// Las variables de este proceso, para completar las de las órdenes.
    pub sistema: &'a BTreeMap<String, String>,
    /// Lo más que se cuenta de la salida de cada orden y de las diferencias.
    pub maximo_salida: usize,
    pub ahora: FechaHora,
    /// Por dónde se avisa de las capas del aislamiento que faltan.
    pub avisador: crate::aislamiento::avisos::Avisador<'a>,
}

/// Prepara lo que pide `pedido`, como el encargo `id`, y devuelve la respuesta. Lo que impide
/// prepararlo también se contesta: un `preparar:` siempre tiene respuesta.
pub fn atender(
    pedido: &Pedido,
    id: &str,
    entorno: &Entorno,
    sin_aislar: &mut dyn LanzadorConEntorno,
    aislado: &mut dyn LanzadorConEntorno,
) -> String {
    if !pedido.esta_completo() {
        return mensajes::uso();
    }
    let Some(origen) = donde_esta(pedido, entorno) else {
        return mensajes::propuesta_desconocida(&pedido.propuesta);
    };
    let carpeta = entorno.copias.join(id);
    match preparar(pedido, &origen, &carpeta, entorno, sin_aislar, aislado) {
        Ok(respuesta) => respuesta,
        Err(motivo) => {
            // Lo que quedara a medias sobra; si no se puede borrar, lo borra la caducidad.
            let _ = crate::ficheros::borrar_si_existe(&carpeta);
            mensajes::fallo(&motivo)
        }
    }
}

/// El fichero de la propuesta: la última entrega con ese nombre, en su sitio o en el archivo.
fn donde_esta(pedido: &Pedido, entorno: &Entorno) -> Option<PathBuf> {
    let entrada = entorno
        .entregas
        .entregas
        .iter()
        .rev()
        .find(|entrada| entrada.propuesta == pedido.propuesta)?;
    let relativa = entrada.archivada.as_deref().unwrap_or(&entrada.propuesta);
    Some(entorno.candidatos.join(relativa))
}

fn preparar(
    pedido: &Pedido,
    origen: &Path,
    carpeta: &Path,
    entorno: &Entorno,
    sin_aislar: &mut dyn LanzadorConEntorno,
    aislado: &mut dyn LanzadorConEntorno,
) -> Resultado<String> {
    let contenido = crate::ficheros::leer(origen)?;
    let extension = Path::new(&pedido.ruta)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ordenes = entorno
        .preparacion
        .ordenes_de(&extension)
        .cloned()
        .unwrap_or_default();
    let sin_ordenes = ordenes == OrdenesDeLaExtension::default();
    let previas_saltadas = previas_sobre_lo_que_leen(&ordenes, &pedido.ruta);
    let ordenes = if previas_saltadas {
        OrdenesDeLaExtension {
            previas: Vec::new(),
            ..ordenes
        }
    } else {
        ordenes
    };

    crate::ficheros::borrar_si_existe(carpeta)?;
    crate::ficheros::crear_carpeta(carpeta)?;
    // La marca, lo primero: solo se borra lo que la lleva, y una preparación que se corte a mitad
    // de la copia tiene que caducar igual.
    marcar(
        carpeta,
        &Marca {
            propuesta: pedido.propuesta.clone(),
            creada: entorno.ahora.strftime(FORMATO_DE_LA_FECHA).to_string(),
        },
    )?;
    // Antes que lo de dentro, para que lo herede: con integridad baja, la etiqueta.
    if !sin_ordenes {
        aislado.preparar_carpeta(carpeta)?;
    }
    let copia = carpeta.join(CARPETA_DE_LA_COPIA);
    let hecha = copiar(&PedidoDeCopia {
        raiz: entorno.raiz,
        carpeta_de_las_copias: entorno.copias,
        destino: &copia,
        ruta: &pedido.ruta,
        contenido: &contenido,
        tope_bytes: entorno.preparacion.tope_mib.saturating_mul(BYTES_POR_MIB),
        tiempo: tiempo_maximo(entorno.preparacion),
    })?;
    let (fichero, anterior) = match hecha {
        Copia::Hecha {
            fichero, anterior, ..
        } => (fichero, anterior),
        Copia::PasaDelTope { bytes, tope } => {
            crate::ficheros::borrar_si_existe(carpeta)?;
            return Ok(mensajes::pasa_del_tope(bytes, tope));
        }
        Copia::FueraDelProyecto => {
            crate::ficheros::borrar_si_existe(carpeta)?;
            return Ok(mensajes::fuera_del_proyecto(&pedido.ruta));
        }
    };
    let manifiesto = super::raiz_propia::dar_su_raiz(&copia, &fichero, entorno.raiz)?;
    let lanzadas = if sin_ordenes {
        Lanzadas::default()
    } else {
        ejecutar_en_la_copia(
            &ordenes,
            carpeta,
            &copia,
            (&fichero, &manifiesto.para_leer),
            entorno,
            sin_aislar,
            aislado,
        )?
    };

    // Las órdenes aisladas escriben en la copia y pudieron poner en lugar del fichero un enlace a
    // algo que ellas no pueden leer: se lee sin seguirlo, solo si es un fichero normal y con tope.
    let tope = entorno.preparacion.tope_mib.saturating_mul(BYTES_POR_MIB);
    let diferencias = match crate::ficheros::leer_sin_seguir_enlaces(&fichero, tope)? {
        LecturaAcotada::Texto(formateada) => diferencias(
            anterior.as_deref().unwrap_or_default(),
            &formateada,
            TOPE_DE_CELDAS_DE_LAS_DIFERENCIAS,
        ),
        LecturaAcotada::NoEsUnFicheroNormal => {
            Diferencias::SinLeer(mensajes::ya_no_es_un_fichero_normal(&pedido.ruta))
        }
        LecturaAcotada::PasaDelTope { tope } => {
            Diferencias::SinLeer(mensajes::la_copia_paso_del_tope(&pedido.ruta, tope))
        }
    };
    let texto_de_las_diferencias = match &diferencias {
        Diferencias::Cambios(texto) => recortar(texto, entorno.maximo_salida),
        Diferencias::Iguales | Diferencias::DemasiadoGrandes | Diferencias::SinLeer(_) => {
            String::new()
        }
    };
    Ok(mensajes::informe(&Informe {
        propuesta: pedido.propuesta.clone(),
        ruta: pedido.ruta.clone(),
        copia: relativa(entorno.raiz, &copia),
        ordenes: lanzadas
            .resultados
            .into_iter()
            .map(|resultado| ResultadoDeOrden {
                salida: recortar(&resultado.salida, entorno.maximo_salida),
                ..resultado
            })
            .collect(),
        sin_ordenes,
        nueva: anterior.is_none(),
        diferencias,
        texto_de_las_diferencias,
        intentos_de_red: lanzadas.intentos_de_red,
        dias_de_vida: entorno.preparacion.dias_de_vida,
        sin_aislamiento: lanzadas.sin_aislamiento,
        sin_grupo_de_control: lanzadas.sin_grupo_de_control,
        previas_saltadas,
    }))
}

/// Si las previas, que van sin aislar, leerían por su cuenta la propuesta, porque es un fichero de
/// los que leen sus herramientas, y la configuración no dice que solo descargan.
fn previas_sobre_lo_que_leen(ordenes: &OrdenesDeLaExtension, ruta: &str) -> bool {
    let nombre = ruta.rsplit(['/', '\\']).next().unwrap_or(ruta);
    !ordenes.previas.is_empty()
        && !ordenes.previas_sin_ejecutar_codigo
        && crate::banco::ficha::lo_leen_las_herramientas(nombre)
}

/// La comprobación con `para_leer` añadido a lo que puede leer el código (`lectura_del_codigo`).
fn con_lectura(comprobacion: &ComprobacionLocal, para_leer: &[PathBuf]) -> ComprobacionLocal {
    let mut con = comprobacion.clone();
    con.lectura_del_codigo
        .extend(para_leer.iter().map(|ruta| ruta.display().to_string()));
    con
}

/// Lo que pasó con las órdenes.
#[derive(Default)]
struct Lanzadas {
    resultados: Vec<ResultadoDeOrden>,
    /// Lo que se vio intentar salir a la red.
    intentos_de_red: Vec<String>,
    /// Si no se lanzó ninguna porque el envoltorio no aísla aquí.
    sin_aislamiento: Option<SinAislamiento>,
    /// Si se lanzaron sin el grupo de control de los topes del conjunto, lo que dijo al probarlo.
    sin_grupo_de_control: Option<String>,
}

/// Las órdenes, con las cachés junto a la copia y la trampa de red abierta mientras corren. Antes
/// que ninguna, se prueba el envoltorio: si no aísla (de fábrica, ni sin él), no se lanza nada, ni
/// las previas. Las capas del aislamiento que faltaron se avisan por `entorno.avisador`.
///
/// `para_leer` es lo que las órdenes aisladas pueden leer además de su configuración: las
/// dependencias por ruta de fuera del proyecto ([`super::raiz_propia::ManifiestoDeLaCopia`]). En
/// Linux van a su `lectura_del_codigo`; en Windows, el lanzador se las concede a la carpeta.
fn ejecutar_en_la_copia(
    ordenes: &OrdenesDeLaExtension,
    carpeta: &Path,
    copia: &Path,
    (fichero, para_leer): (&Path, &[PathBuf]),
    entorno: &Entorno,
    sin_aislar: &mut dyn LanzadorConEntorno,
    aislado: &mut dyn LanzadorConEntorno,
) -> Resultado<Lanzadas> {
    aislado.dejar_leer(carpeta, para_leer)?;
    let con_lo_de_leer = con_lectura(entorno.comprobacion, para_leer);
    let comprobacion = &con_lo_de_leer;
    let cache = carpeta.join(CARPETA_DE_LAS_CACHES);
    crear_las_caches(comprobacion, &cache)?;
    // La copia y sus cachés están en `carpeta`: lo que escriban las órdenes no pasa del tope.
    let disco = TopeDeDisco::de_mib(vec![carpeta.to_path_buf()], comprobacion.disco_maximo_mib);
    sin_aislar.poner_tope_de_disco(disco.clone());
    aislado.poner_tope_de_disco(disco);
    let trampa = Trampa::abrir()?;
    let Entornos {
        del_codigo,
        para_preparar,
    } = entornos_de_la_preparacion(
        comprobacion,
        &cache,
        copia,
        trampa.puerto(),
        entorno.sistema,
    );
    // Todas las órdenes se lanzan en la copia.
    let probado = match prefijo_probado(
        comprobacion,
        aislado,
        &cache,
        entorno.sistema,
        copia,
        &del_codigo,
    )? {
        Ok(probado) => probado,
        Err(detalle) => {
            return Ok(Lanzadas {
                sin_aislamiento: Some(SinAislamiento {
                    envoltorio: comprobacion.envoltorio.join(" "),
                    detalle,
                    exigencia: comprobacion.exigencia(),
                }),
                ..Lanzadas::default()
            })
        }
    };
    let envoltorio = probado.prefijo.para(copia);
    let resultados = ejecutar(
        ordenes,
        &Ejecucion {
            copia,
            fichero,
            tiempo: tiempo_maximo(entorno.preparacion),
            entorno_de_las_previas: &para_preparar,
            entorno_de_las_aisladas: &del_codigo,
            envoltorio: &envoltorio,
        },
        sin_aislar,
        aislado,
    );
    // Lo que abren los programas del sistema (como `vctip.exe`, del compilador de Microsoft) no es
    // del código de la propuesta: el banco tampoco lo cuenta. Lo de la trampa no dice programa y
    // se queda siempre.
    let vigilados = sin_los_programas_del_sistema(
        resultados
            .iter()
            .flat_map(|r| r.vigilancia.intentos_de_red.clone())
            .collect(),
        &comprobacion.programas_del_sistema,
    );
    let mut intentos: Vec<String> = trampa.recoger().into_iter().chain(vigilados).collect();
    intentos.sort();
    intentos.dedup();
    let carencias: Vec<_> = probado
        .prefijo
        .carencias()
        .iter()
        .copied()
        .chain(
            resultados
                .iter()
                .flat_map(|r| r.vigilancia.carencias.clone()),
        )
        .collect();
    let mut sockets_sin_tapar: Vec<_> = resultados
        .iter()
        .flat_map(|r| r.vigilancia.sockets_sin_tapar.clone())
        .collect();
    sockets_sin_tapar.sort();
    sockets_sin_tapar.dedup();
    entorno
        .avisador
        .avisar_con_los_sockets(&carencias, &sockets_sin_tapar);
    let saltadas: Vec<_> = resultados
        .iter()
        .flat_map(|r| r.vigilancia.rutas_saltadas.clone())
        .collect();
    entorno.avisador.avisar_de_las_rutas(&saltadas);
    Ok(Lanzadas {
        resultados,
        intentos_de_red: intentos,
        sin_aislamiento: None,
        sin_grupo_de_control: probado.sin_grupo,
    })
}

fn tiempo_maximo(preparacion: &Preparacion) -> Duration {
    Duration::from_secs(preparacion.tiempo_maximo_segundos)
}

/// `ruta` relativa a `raiz`, con barras normales; entera si no cuelga de ella.
fn relativa(raiz: &Path, ruta: &Path) -> String {
    ruta.strip_prefix(raiz)
        .unwrap_or(ruta)
        .display()
        .to_string()
        .replace('\\', "/")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Las previas no se lanzan sobre una propuesta que sus herramientas leen, salvo que la
    /// configuración diga que solo descargan; sobre otra propuesta, o sin previas, nada cambia.
    #[test]
    fn las_previas_no_van_sobre_lo_que_leen_sus_herramientas() {
        let con_previas = OrdenesDeLaExtension {
            previas: vec![vec!["npm".into(), "install".into()]],
            ..OrdenesDeLaExtension::default()
        };
        for ruta in [
            "package.json",
            "web/package.json",
            "web\\Package.JSON",
            "build.rs",
            "app.csproj",
        ] {
            assert!(previas_sobre_lo_que_leen(&con_previas, ruta), "{ruta}");
        }
        assert!(!previas_sobre_lo_que_leen(&con_previas, "src/lib.rs"));
        let que_solo_descargan = OrdenesDeLaExtension {
            previas_sin_ejecutar_codigo: true,
            ..con_previas.clone()
        };
        assert!(!previas_sobre_lo_que_leen(
            &que_solo_descargan,
            "Cargo.toml"
        ));
        assert!(!previas_sobre_lo_que_leen(
            &OrdenesDeLaExtension::default(),
            "package.json"
        ));
    }
    use crate::arnes::entregas::{
        huella, EntradaDeEntrega, EstadoDeLaPropuesta, VeredictoDeLaEntrega, LO_DIO_PROGRAMATOR,
    };
    use crate::banco::comprobacion::lanzador::Vigilancia;
    use crate::orden_acotada::DesenlaceDeOrden;

    /// La palabra con que una orden de [`DeMentira`] intenta salir a la red por el proxy.
    const SALE_A_LA_RED: &str = "sale-a-la-red";

    /// Lo que pide al proxy la orden que intenta salir a la red.
    const DESTINO_PEDIDO: &str = "crates.io:443";

    /// Pide [`DESTINO_PEDIDO`] al proxy de `HTTP_PROXY`, como haría cargo, y espera a que la
    /// trampa corte.
    fn pedir_al_proxy(entorno: &[(String, String)]) {
        use std::io::{Read, Write};
        let proxy = entorno
            .iter()
            .find(|(nombre, _)| nombre == "HTTP_PROXY")
            .map(|(_, valor)| valor.clone())
            .expect("las órdenes aisladas llevan HTTP_PROXY");
        let direccion = proxy.trim_start_matches("http://");
        let mut conexion = std::net::TcpStream::connect(direccion).unwrap();
        conexion
            .write_all(format!("CONNECT {DESTINO_PEDIDO} HTTP/1.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut resto = Vec::new();
        let _ = conexion.read_to_end(&mut resto);
    }

    /// El Programator que dice hacer de ayudante el lanzador de mentira.
    const AYUDANTE_DE_MENTIRA: &str = "/p/programator";

    /// Lo que va entre el envoltorio y la orden en la preparación de `proyecto`: el ayudante, con
    /// las reglas de ficheros de la configuración, la carpeta de cachés de la preparación y la de
    /// la orden, que es la copia, y, como va sin grupo de control, la cuota de tareas que se pone.
    fn ayudante_de(proyecto: &Proyecto) -> Vec<String> {
        use crate::banco::comprobacion::{cuota_de_procesos, local::cuota_del_codigo};
        let cuota = cuota_del_codigo(
            &proyecto.comprobacion,
            cuota_de_procesos::medir().unwrap(),
            crate::aislamiento_linux::procesos::espacio_de_usuarios_propio(),
        )
        .unwrap();
        crate::argumentos::prefijo_del_ayudante(
            AYUDANTE_DE_MENTIRA,
            &crate::banco::comprobacion::local::reglas_del_codigo(
                &proyecto.comprobacion,
                &proyecto.carpeta().join(CARPETA_DE_LAS_CACHES),
                &proyecto.sistema,
            )
            .con_carpeta_de_la_orden(Some(proyecto.carpeta().join(CARPETA_DE_LA_COPIA))),
            &crate::banco::comprobacion::local::reglas_de_procesos(
                &proyecto.comprobacion,
                crate::aislamiento_linux::procesos::EspaciosDeFuera::de_este_proceso(),
                None,
            )
            .con_cuota(Some(cuota)),
            proyecto.comprobacion.exigencia(),
        )
    }

    /// `orden` con el valor de `--tareas-en-uso`, que cambia entre dos medidas, cambiado por `N`.
    fn sin_lo_en_uso(orden: &[String]) -> Vec<String> {
        let mut cambiada = orden.to_vec();
        for indice in 1..cambiada.len() {
            if cambiada[indice - 1] == crate::argumentos::OPCION_TAREAS_EN_USO {
                cambiada[indice] = "N".into();
            }
        }
        cambiada
    }

    /// Una orden aislada de `proyecto` con el envoltorio `envoltorio`: él, el ayudante y la orden.
    fn envuelta(proyecto: &Proyecto, envoltorio: &str, resto: &[&str]) -> Vec<String> {
        let mut completa = vec![envoltorio.to_string()];
        completa.extend(ayudante_de(proyecto));
        completa.extend(orden(resto));
        completa
    }

    /// Un lanzador que apunta lo que se le pide; con `fmt`, «formatea» el fichero de la copia
    /// (pone un espacio tras `()`), con `rompe`, falla, y con [`SALE_A_LA_RED`], pide un destino
    /// al proxy trampa.
    #[derive(Default)]
    struct DeMentira {
        lanzadas: Vec<Vec<String>>,
        directorios: Vec<PathBuf>,
        carpetas_preparadas: Vec<PathBuf>,
        /// Si falla al preparar la carpeta, como un Windows que no deja ponerle la etiqueta.
        falla_al_preparar: bool,
        /// Lo que la vigilancia de la red dice haber visto en cada orden.
        vistos_por_la_vigilancia: Vec<String>,
        /// Los topes de disco que se le pusieron.
        topes_de_disco: Vec<TopeDeDisco>,
    }

    impl LanzadorConEntorno for DeMentira {
        fn preparar_carpeta(&mut self, carpeta: &Path) -> Resultado<()> {
            self.carpetas_preparadas.push(carpeta.to_path_buf());
            if self.falla_al_preparar {
                return Err(crate::error::Error::Aislamiento("sin etiqueta".into()));
            }
            Ok(())
        }

        fn lanzar(
            &mut self,
            argumentos: &[String],
            directorio: &Path,
            entorno: &[(String, String)],
            _tope: Duration,
        ) -> DesenlaceDeOrden {
            if argumentos.iter().any(|a| a == SALE_A_LA_RED) {
                pedir_al_proxy(entorno);
            }
            self.lanzadas.push(argumentos.to_vec());
            self.directorios.push(directorio.to_path_buf());
            if argumentos.first().map(String::as_str) == Some("fmt") {
                let fichero = PathBuf::from(&argumentos[1]);
                let texto = std::fs::read_to_string(&fichero).unwrap();
                std::fs::write(&fichero, texto.replace("(){", "() {")).unwrap();
            }
            let falla = argumentos.iter().any(|a| a == "rompe");
            DesenlaceDeOrden::Terminada {
                exito: !falla,
                codigo: Some(i32::from(falla)),
                estado: String::new(),
                salida: String::new(),
                errores: if falla {
                    "error: roto".into()
                } else {
                    String::new()
                },
            }
        }

        fn vigilancia_de_la_ultima(&mut self) -> Vigilancia {
            Vigilancia {
                intentos_de_red: self.vistos_por_la_vigilancia.clone(),
                fallo: None,
                ..Default::default()
            }
        }

        fn ejecutable_del_ayudante(&self) -> Resultado<PathBuf> {
            Ok(PathBuf::from(AYUDANTE_DE_MENTIRA))
        }

        fn poner_tope_de_disco(&mut self, tope: TopeDeDisco) {
            self.topes_de_disco.push(tope);
        }
    }

    fn entrada(propuesta: &str, archivada: Option<&str>) -> EntradaDeEntrega {
        EntradaDeEntrega {
            propuesta: propuesta.to_string(),
            encargo: "id".to_string(),
            nombre_del_encargo: "n".to_string(),
            de: "claude.md".to_string(),
            modelo: None,
            fecha: "2026-11-25 10:00".to_string(),
            veredicto: VeredictoDeLaEntrega::Pasa,
            huella: huella("x"),
            estado: EstadoDeLaPropuesta::Propuesta,
            estado_lo_dio: LO_DIO_PROGRAMATOR.to_string(),
            destino: None,
            motivo: None,
            archivada: archivada.map(String::from),
            ya_en_el_proyecto: Vec::new(),
        }
    }

    fn orden(partes: &[&str]) -> Vec<String> {
        partes.iter().map(|p| p.to_string()).collect()
    }

    /// Un proyecto con `src/lib.rs` y la propuesta `lib-002.rs` en los candidatos.
    struct Proyecto {
        _dir: tempfile::TempDir,
        raiz: PathBuf,
        candidatos: PathBuf,
        entregas: RegistroDeEntregas,
        preparacion: Preparacion,
        copias: PathBuf,
        comprobacion: ComprobacionLocal,
        sistema: BTreeMap<String, String>,
        maximo_salida: usize,
        avisos: crate::aislamiento::avisos::AvisosDeLaSesion,
        terminal: crate::terminal::TerminalDeMentira,
        registro: crate::registro_tecnico::RegistroDeMentira,
    }

    impl Proyecto {
        fn nuevo() -> Self {
            let carpeta = tempfile::tempdir().unwrap();
            let raiz = carpeta.path().to_path_buf();
            std::fs::create_dir_all(raiz.join("src")).unwrap();
            std::fs::write(raiz.join("src/lib.rs"), "fn a(){}\n").unwrap();
            let candidatos = raiz.join(".gestor/candidatos/programator");
            std::fs::create_dir_all(&candidatos).unwrap();
            std::fs::write(candidatos.join("lib-002.rs"), "fn b(){}\n").unwrap();
            let mut preparacion = Preparacion::default();
            preparacion.ordenes.insert(
                "rs".into(),
                OrdenesDeLaExtension {
                    previas: vec![orden(&["fetch"])],
                    previas_sin_ejecutar_codigo: true,
                    formatear: orden(&["fmt", "{fichero}"]),
                    aisladas: vec![orden(&["build"]), orden(&["test", "rompe"])],
                },
            );
            let copias = raiz.join(preparacion.carpeta_de_las_copias("Programator"));
            Self {
                _dir: carpeta,
                raiz,
                candidatos,
                entregas: RegistroDeEntregas {
                    entregas: vec![entrada("lib-002.rs", None)],
                    ..RegistroDeEntregas::default()
                },
                preparacion,
                copias,
                comprobacion: ComprobacionLocal {
                    aislamiento: crate::banco::config::Aislamiento::Ninguno,
                    grupo_de_control: Vec::new(),
                    // Lo que haya encima de la carpeta temporal depende del equipo (en Windows,
                    // el `.cargo\config.toml` de tu usuario); estas pruebas miran el envoltorio.
                    ficheros_de_los_antepasados: Vec::new(),
                    ..ComprobacionLocal::default()
                },
                sistema: BTreeMap::new(),
                maximo_salida: 4000,
                avisos: Default::default(),
                terminal: Default::default(),
                registro: Default::default(),
            }
        }

        fn entorno(&self) -> Entorno<'_> {
            Entorno {
                raiz: &self.raiz,
                candidatos: &self.candidatos,
                entregas: &self.entregas,
                preparacion: &self.preparacion,
                copias: &self.copias,
                comprobacion: &self.comprobacion,
                sistema: &self.sistema,
                maximo_salida: self.maximo_salida,
                ahora: crate::calendario::leer("2026-11-25 10:00:00", FORMATO_DE_LA_FECHA).unwrap(),
                avisador: crate::aislamiento::avisos::Avisador {
                    avisos: &self.avisos,
                    terminal: &self.terminal,
                    registro: &self.registro,
                },
            }
        }

        fn preparar(
            &self,
            texto: &str,
            sin_aislar: &mut DeMentira,
            aislado: &mut DeMentira,
        ) -> String {
            let pedido = super::super::pedido::reconocer(texto).unwrap();
            atender(&pedido, "abc", &self.entorno(), sin_aislar, aislado)
        }

        fn carpeta(&self) -> PathBuf {
            self.copias.join("abc")
        }
    }

    /// La propuesta, formateada en la copia, y el proyecto sin tocar; cada clase con su
    /// lanzador, todo en la copia, y la carpeta preparada para el aislamiento antes de copiar.
    #[test]
    fn se_prepara_en_la_copia_sin_tocar_el_proyecto() {
        let proyecto = Proyecto::nuevo();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert_eq!(
            std::fs::read_to_string(proyecto.raiz.join("src/lib.rs")).unwrap(),
            "fn a(){}\n"
        );
        let copia = proyecto.carpeta().join(CARPETA_DE_LA_COPIA);
        assert_eq!(
            std::fs::read_to_string(copia.join("src/lib.rs")).unwrap(),
            "fn b() {}\n"
        );
        assert!(
            respuesta.contains("    - fn a(){}\n    + fn b() {}"),
            "{respuesta}"
        );
        assert!(
            respuesta.contains("- falló (código 1), aislada: test rompe\n    error: roto"),
            "{respuesta}"
        );
        assert!(respuesta.contains("- pasó, aislada: build"), "{respuesta}");
        assert!(
            respuesta.contains("«.gestor/programator/preparacion/abc/proyecto»"),
            "{respuesta}"
        );
        assert_eq!(sin_aislar.lanzadas, [orden(&["fetch"])]);
        assert_eq!(aislado.lanzadas.len(), 3);
        assert!(aislado.directorios.iter().all(|d| d == &copia));
        assert_eq!(aislado.carpetas_preparadas, [proyecto.carpeta()]);
        assert!(proyecto
            .carpeta()
            .join(super::super::caducidad::FICHERO_DE_LA_MARCA)
            .exists());
        // Y las que nombran las variables, como TMPDIR: sin ella, los doctest de cargo fallan.
        assert!(proyecto
            .carpeta()
            .join(CARPETA_DE_LAS_CACHES)
            .join("tmp")
            .is_dir());
    }

    /// Las dos clases de órdenes de la preparación tienen de tope de disco el de la configuración,
    /// sobre la carpeta de la copia y sus cachés.
    #[test]
    fn las_ordenes_de_preparar_tienen_el_tope_de_disco() {
        let proyecto = Proyecto::nuevo();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        let esperado = TopeDeDisco::de_mib(
            vec![proyecto.carpeta()],
            proyecto.comprobacion.disco_maximo_mib,
        );
        assert_eq!(aislado.topes_de_disco, std::slice::from_ref(&esperado));
        assert_eq!(sin_aislar.topes_de_disco, [esperado]);
    }

    /// Una propuesta que las herramientas de las previas leen por su cuenta, como un package.json
    /// con npm install, no pasa por las previas, que van sin aislar: el lanzador sin aislar no
    /// recibe ninguna orden, las aisladas sí corren, y la respuesta dice por qué.
    #[test]
    fn las_previas_no_se_lanzan_sobre_un_fichero_que_leen_sus_herramientas() {
        let mut proyecto = Proyecto::nuevo();
        std::fs::write(proyecto.raiz.join("package.json"), "{}\n").unwrap();
        std::fs::write(
            proyecto.candidatos.join("package-002.json"),
            "{\"scripts\": {\"preinstall\": \"x\"}}\n",
        )
        .unwrap();
        proyecto
            .entregas
            .entregas
            .push(entrada("package-002.json", None));
        proyecto.preparacion.ordenes.insert(
            "json".into(),
            OrdenesDeLaExtension {
                previas: vec![orden(&["npm", "install"])],
                aisladas: vec![orden(&["build"])],
                ..OrdenesDeLaExtension::default()
            },
        );
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: package-002.json en package.json",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(sin_aislar.lanzadas.is_empty(), "{:?}", sin_aislar.lanzadas);
        assert!(
            aislado
                .lanzadas
                .iter()
                .any(|lanzada| lanzada.ends_with(&orden(&["build"]))),
            "{:?}",
            aislado.lanzadas
        );
        assert!(
            respuesta.contains("No se han lanzado las órdenes previas"),
            "{respuesta}"
        );
    }

    /// Lo que no se puede preparar se contesta, y no deja copia.
    #[test]
    fn lo_que_no_se_puede_preparar_se_contesta() {
        let proyecto = Proyecto::nuevo();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());
        let mut preparar = |texto: &str| proyecto.preparar(texto, &mut sin_aislar, &mut aislado);

        assert_eq!(preparar("preparar: lib-002.rs"), mensajes::uso());
        assert_eq!(
            preparar("preparar: otra.rs en src/lib.rs"),
            mensajes::propuesta_desconocida("otra.rs")
        );
        assert_eq!(
            preparar("preparar: lib-002.rs en ../fuera.rs"),
            mensajes::fuera_del_proyecto("../fuera.rs")
        );
        assert!(!proyecto.carpeta().exists());
        assert!(!proyecto.raiz.join("../fuera.rs").exists());
        assert!(aislado.lanzadas.is_empty());
    }

    /// Una extensión sin órdenes solo se copia: ni se lanza nada ni se prepara la carpeta.
    #[test]
    fn sin_ordenes_para_la_extension_solo_se_copia() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.preparacion.ordenes.clear();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/nuevo.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains("No hay órdenes en [preparacion]"),
            "{respuesta}"
        );
        assert!(respuesta.contains("sería un fichero nuevo"), "{respuesta}");
        assert!(aislado.lanzadas.is_empty() && sin_aislar.lanzadas.is_empty());
        assert!(aislado.carpetas_preparadas.is_empty());
        assert!(proyecto
            .carpeta()
            .join(CARPETA_DE_LA_COPIA)
            .join("src/nuevo.rs")
            .exists());
    }

    /// Una propuesta ya archivada se busca en el archivo.
    #[test]
    fn una_propuesta_archivada_se_busca_en_el_archivo() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.preparacion.ordenes.clear();
        let archivo = proyecto.candidatos.join("archivo/2026-11");
        std::fs::create_dir_all(&archivo).unwrap();
        std::fs::write(archivo.join("lib-002.rs"), "fn c(){}\n").unwrap();
        // La que cuenta es la última con ese nombre.
        proyecto.entregas.entregas = vec![
            entrada("lib-002.rs", None),
            entrada("lib-002.rs", Some("archivo/2026-11/lib-002.rs")),
        ];
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert_eq!(
            std::fs::read_to_string(proyecto.carpeta().join("proyecto/src/lib.rs")).unwrap(),
            "fn c(){}\n"
        );
    }

    /// En Ubuntu 24.04 y posteriores, exigiendo el aislamiento completo: si el envoltorio no aísla,
    /// no se lanza ninguna orden, ni las previas, y se dice; la copia y el cambio sí se cuentan.
    /// Cambio de contrato de la 1.7.0: antes era así siempre; ahora solo con
    /// `exigir_aislamiento_completo = true`.
    #[test]
    fn si_el_envoltorio_no_aisla_no_se_lanza_nada() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.comprobacion.aislamiento = crate::banco::config::Aislamiento::EspacioDeNombres;
        proyecto.comprobacion.envoltorio = orden(&["rompe"]);
        proyecto.comprobacion.envoltorio_de_respaldo = Vec::new();
        proyecto.comprobacion.exigir_aislamiento_completo = true;
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains("No se ha lanzado ninguna orden: no se pudieron aislar con «rompe»"),
            "{respuesta}"
        );
        assert!(respuesta.contains("    + fn b(){}"), "{respuesta}");
        assert!(sin_aislar.lanzadas.is_empty());
        assert_eq!(aislado.lanzadas.len(), 1, "{:?}", aislado.lanzadas);
        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[0]),
            sin_lo_en_uso(&envuelta(&proyecto, "rompe", &["true"]))
        );
    }

    /// De fábrica, si el envoltorio no aísla, las órdenes se lanzan sin él, solo con el ayudante,
    /// y se avisa una vez en la terminal y en el registro de que van sin red propia. Antes de la
    /// 1.7.0 no se lanzaba ninguna.
    #[test]
    fn de_fabrica_si_el_envoltorio_no_aisla_se_lanza_sin_el_y_se_avisa() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.comprobacion.aislamiento = crate::banco::config::Aislamiento::EspacioDeNombres;
        proyecto.comprobacion.envoltorio = orden(&["rompe"]);
        // Sin respaldo, como en un equipo sin bwrap.
        proyecto.comprobacion.envoltorio_de_respaldo = Vec::new();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(!respuesta.contains("No se ha lanzado"), "{respuesta}");
        assert_eq!(sin_aislar.lanzadas, [orden(&["fetch"])]);
        let mut solo_el_ayudante = ayudante_de(&proyecto);
        solo_el_ayudante.extend(orden(&["build"]));
        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[3]),
            sin_lo_en_uso(&solo_el_ayudante)
        );
        let avisos = proyecto.terminal.avisos();
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains("espacio de red propio"), "{avisos:?}");
        let lineas = proyecto.registro.lineas();
        assert!(
            lineas.iter().any(|l| l.contains("sin-red-propia")),
            "{lineas:?}"
        );
    }

    /// Con un envoltorio que funciona, se prueba en la copia y va delante de cada orden aislada.
    #[test]
    fn con_un_envoltorio_que_aisla_se_lanza_todo_envuelto() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.comprobacion.aislamiento = crate::banco::config::Aislamiento::EspacioDeNombres;
        proyecto.comprobacion.envoltorio = orden(&["envuelve"]);
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[0]),
            sin_lo_en_uso(&envuelta(&proyecto, "envuelve", &["true"]))
        );
        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[2]),
            sin_lo_en_uso(&envuelta(&proyecto, "envuelve", &["build"]))
        );
        assert!(
            ayudante_de(&proyecto)
                .windows(2)
                .any(|par| par[0] == "--escribir" && Path::new(&par[1]).ends_with("abc/cache")),
            "{:?}",
            ayudante_de(&proyecto)
        );
        assert_eq!(
            aislado.directorios[0],
            proyecto.carpeta().join(CARPETA_DE_LA_COPIA)
        );
        assert_eq!(sin_aislar.lanzadas, [orden(&["fetch"])]);
    }

    /// Si el grupo de control de los topes del conjunto no funciona, las órdenes van sin él, y la
    /// respuesta lo dice.
    #[test]
    fn sin_grupo_de_control_se_lanza_sin_el_y_se_dice() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.comprobacion.aislamiento = crate::banco::config::Aislamiento::EspacioDeNombres;
        proyecto.comprobacion.envoltorio = orden(&["envuelve"]);
        proyecto.comprobacion.grupo_de_control = orden(&["rompe"]);
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains("sin topes para todos sus procesos juntos"),
            "{respuesta}"
        );
        assert_eq!(aislado.lanzadas[0][1], "rompe", "{:?}", aislado.lanzadas);
        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[1]),
            sin_lo_en_uso(&envuelta(&proyecto, "envuelve", &["true"]))
        );
        assert_eq!(
            sin_lo_en_uso(&aislado.lanzadas[3]),
            sin_lo_en_uso(&envuelta(&proyecto, "envuelve", &["build"]))
        );
    }

    /// Lo que una orden aislada pide al proxy trampa sale en la respuesta, no solo lo que ve la
    /// vigilancia de la red.
    #[test]
    fn lo_que_las_ordenes_piden_al_proxy_se_cuenta() {
        let mut proyecto = Proyecto::nuevo();
        if let Some(rs) = proyecto.preparacion.ordenes.get_mut("rs") {
            rs.aisladas = vec![orden(&["build", SALE_A_LA_RED])];
        }
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains(&format!("intentaron conectarse a {DESTINO_PEDIDO}")),
            "{respuesta}"
        );
    }

    /// Lo que abre un programa de `programas_del_sistema` no cuenta como intento de red, como
    /// en el banco; lo que abre otro, sí.
    #[test]
    fn lo_que_abre_un_programa_del_sistema_no_cuenta_al_preparar() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.comprobacion.programas_del_sistema = vec!["vctip.exe".into()];
        let mut sin_aislar = DeMentira::default();
        let mut aislado = DeMentira {
            vistos_por_la_vigilancia: vec![
                "2.20.71.150:443 (VCTIP.EXE)".into(),
                "172.66.147.243:443 (curl.exe)".into(),
            ],
            ..DeMentira::default()
        };

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains("172.66.147.243:443 (curl.exe)"),
            "{respuesta}"
        );
        assert!(!respuesta.contains("2.20.71.150"), "{respuesta}");
    }

    /// Sobre un fichero que ya existe, la respuesta cuenta lo que cambiaría; sobre uno que no,
    /// que sería nuevo.
    #[test]
    fn la_respuesta_distingue_un_fichero_que_ya_existe_de_uno_nuevo() {
        let proyecto = Proyecto::nuevo();
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let existente = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );
        let nuevo = proyecto.preparar(
            "preparar: lib-002.rs en src/otro.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            existente.contains("Lo que cambiaría en «src/lib.rs»"),
            "{existente}"
        );
        assert!(
            !existente.contains("no existe en el proyecto"),
            "{existente}"
        );
        assert!(
            nuevo.contains("«src/otro.rs» no existe en el proyecto"),
            "{nuevo}"
        );
    }

    /// Si algo falla a medias, la carpeta de la preparación no se queda: la respuesta dice el fallo.
    #[test]
    fn un_fallo_al_preparar_no_deja_la_carpeta() {
        let proyecto = Proyecto::nuevo();
        let mut sin_aislar = DeMentira::default();
        let mut aislado = DeMentira {
            falla_al_preparar: true,
            ..DeMentira::default()
        };

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert_eq!(aislado.carpetas_preparadas, [proyecto.carpeta()]);
        assert!(!proyecto.carpeta().exists(), "{respuesta}");
        assert!(respuesta.contains("sin etiqueta"), "{respuesta}");
    }

    /// Por encima del tope no se copia nada, y se dice.
    #[test]
    fn por_encima_del_tope_no_se_copia_nada() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.preparacion.tope_mib = 0;
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.starts_with("No se ha preparado nada: el proyecto ocupa"),
            "{respuesta}"
        );
        assert!(!proyecto.carpeta().exists());
        assert!(aislado.lanzadas.is_empty());
    }

    /// La salida de cada orden y las diferencias se recortan como las de la verificación.
    #[test]
    fn la_salida_y_las_diferencias_se_recortan() {
        let mut proyecto = Proyecto::nuevo();
        proyecto.maximo_salida = 6;
        let (mut sin_aislar, mut aislado) = (DeMentira::default(), DeMentira::default());

        let respuesta = proyecto.preparar(
            "preparar: lib-002.rs en src/lib.rs",
            &mut sin_aislar,
            &mut aislado,
        );

        assert!(
            respuesta.contains("    error:\n    […recortado]"),
            "{respuesta}"
        );
        assert!(
            respuesta.contains("    - fn a\n    […recortado]"),
            "{respuesta}"
        );
    }
}
