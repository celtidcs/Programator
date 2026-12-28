//! El ayudante del aislamiento: `programator --lanzar-aislado [--leer R] [--escribir R] -- <orden>`.
//!
//! Lo lanzan la comprobación local del banco y `preparar:`, nunca una persona.
//!
//! **Lo que falta.** Cada capa del aislamiento se aplica por separado. De fábrica, si una falta, el
//! ayudante escribe en su salida de errores la marca de esa carencia
//! (`aislamiento::linea_de_la_marca`), que Programator separa de la salida de la orden y avisa una
//! vez por sesión, y lanza la orden con lo demás. Con `--exigir-aislamiento-completo`, que pone
//! `exigir_aislamiento_completo = true`, la primera que falta impide lanzarla, como antes de la
//! 1.7.0. Lo que no es una capa sino corrección (la orden fuera de su carpeta, sin la señal de
//! arrancar) impide lanzarla siempre.
//!
//! **En Windows** la orden va en uno de tres encierros ([`EncierroDeWindows`]).
//!
//! Con `--contenedor`, corre dos veces, la segunda dentro del AppContainer que Programator creó
//! para la carpeta de la orden, sin red y sin ver lo que no se le concedió:
//!
//! 1. sin `--contenedor`, `--solo-integridad-baja` ni `--solo-job`, no lanza nada;
//! 2. fuera del contenedor, espera un byte por la entrada estándar: es la señal de que
//!    Programator ya lo metió en el Job, y así ningún proceso de la orden nace fuera de él;
//! 3. se relanza a sí mismo, con los mismos argumentos, dentro del contenedor, que corre con
//!    integridad baja, en el mismo Job y con solo la entrada y las salidas estándar
//!    (`aislamiento_windows::relanzarme_en_el_contenedor`), y sale con su código; si no llega a
//!    nacer dentro, sigue como con `--solo-integridad-baja`, con la marca de la carencia;
//! 4. dentro del contenedor, si es el suyo, lanza la orden, que hereda el contenedor, la
//!    entrada y las salidas, y sale con el código de la orden. Si es otro, no la lanza. Las
//!    variables que Windows cambia al cruzar (`LOCALAPPDATA`, `TEMP`, `TMP`) vuelven a las que
//!    Programator dio a la orden (`aislamiento_windows::entorno`).
//!
//! Con `--solo-integridad-baja`, que Programator pone al bash de Git del banco y a todo si no hay
//! contenedor, espera la señal igual, se baja la integridad y lanza la orden fuera de cualquier
//! AppContainer, en el mismo Job y con el entorno que le dio Programator, como en la 1.6. El bash
//! de Git (msys) no arranca dentro de un contenedor: no puede crear ni su directorio de objetos ni
//! su tubería de señales. Ese bash no escribe donde no hay una etiqueta baja, pero lee lo que lee
//! el usuario, salvo las fichas del banco; lo dicen el Manual y `docs/defectos-conocidos.md`.
//!
//! Con `--solo-job`, que Programator pone si no pudo marcar la carpeta de integridad baja, espera
//! la señal y lanza la orden en el Job, sin bajar la integridad.
//!
//! **En Linux** va dentro del envoltorio que quita la red (si el envoltorio funciona en este
//! equipo), y:
//!
//! 1. tapa cada `--tapar` (`/run`, `/var/run`, `/tmp`, `/var/tmp` y `/dev/shm` de fábrica) con
//!    una carpeta vacía, en un espacio de montaje propio, y vuelve a montar en su sitio lo que la
//!    orden necesita de dentro (`aislamiento_linux::tapas`); con bwrap, comprueba que bwrap tapó
//!    cada `--tapada-por-el-envoltorio`; y comprueba que lo que la orden no escribe quedó de solo
//!    lectura;
//! 2. comprueba que está en un espacio de procesos propio, que no es el de Programator
//!    (`--espacio-de-procesos-de-fuera`), con su `/proc`, y en un espacio IPC propio
//!    (`--espacio-ipc-de-fuera`); si Programator lo lanzó en un grupo de control, que este lleva
//!    sus topes (`--tareas-del-grupo`, `--memoria-del-grupo-mib`); y se pone el tope de memoria de
//!    cada proceso (`--memoria-maxima-mib`) y el de tareas (`aislamiento_linux::procesos`);
//!    después se une a un llavero de sesión nuevo y vacío (`aislamiento_linux::llavero`);
//! 3. se aplica las reglas de ficheros de Landlock (`aislamiento_linux`): leer bajo cada `--leer`,
//!    escribir bajo cada `--escribir`, bajo la carpeta en la que lo lanzaron, que es la de trabajo
//!    de la orden, y en cada carpeta tapada que no lleve dentro nada de solo leer; nada más. Una
//!    ruta que no puede abrir se salta, con su marca;
//! 4. carga el filtro de sockets (`aislamiento_linux::sockets`), que no deja a la orden crear
//!    sockets UNIX; si no puede y las carpetas no quedaron tapadas, no la lanza nunca;
//! 5. escribe la marca de cada capa que faltó y de cada ruta que saltó, y se sustituye por la
//!    orden con `exec`, que hereda las reglas, el filtro, el pid, la entrada y las salidas, y que
//!    sale con su propio código.
//!
//! Si no lanza la orden, el motivo va a la salida de errores y el código de salida es
//! [`CODIGO_AISLAMIENTO_FALLIDO`].

use crate::aislamiento::Exigencia;
use crate::aislamiento_linux::procesos::ReglasDeProcesos;
use crate::aislamiento_linux::ReglasDeFicheros;

/// El código con que sale el ayudante si no pudo aislar ni lanzar la orden. 125 es el que usan
/// `env` y `docker run` para «falló el que lanza, no lo lanzado», y no lo devuelve ninguna de las
/// herramientas del banco.
pub const CODIGO_AISLAMIENTO_FALLIDO: i32 = 125;

/// El byte que Programator escribe al ayudante cuando ya está dentro del Job. Su valor no importa,
/// solo que llegue.
pub const SENAL_DE_ARRANQUE: u8 = b'1';

/// Dónde corre la orden en Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncierroDeWindows {
    /// En el AppContainer con este nombre, que Programator ya creó para la carpeta de la orden:
    /// sin red y sin ver lo que no se le concedió.
    Contenedor(String),
    /// Fuera de cualquier AppContainer, solo con integridad baja y en el Job de la orden. Es el
    /// del bash de Git del banco, que no arranca dentro de un contenedor, y el de todo cuando
    /// Windows no da contenedor.
    SoloIntegridadBaja,
    /// Solo en el Job de la orden, sin bajar la integridad: la carpeta no se pudo marcar de
    /// integridad baja, y con ella baja la orden no podría escribir en su carpeta.
    SoloTrabajo,
}

/// Lo que el ayudante escribe en la salida de errores si no pudo lanzar la orden. Llega al
/// informe de la comprobación como la salida de errores de esa orden.
pub fn mensaje_del_fallo(motivo: &str) -> String {
    format!("Programator no pudo aislar la orden, y no la lanzó: {motivo}")
}

/// El ayudante se lanzó sin orden detrás.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn mensaje_sin_orden() -> String {
    "no hay orden que lanzar".to_string()
}

/// En Windows, el ayudante se lanzó sin decir en qué encierro corre la orden.
#[cfg_attr(not(windows), allow(dead_code))]
fn mensaje_sin_contenedor() -> String {
    "no se dijo en qué AppContainer va la orden (--contenedor), ni que vaya solo con integridad \
     baja (--solo-integridad-baja) o solo en el Job (--solo-job)"
        .to_string()
}

/// La señal de arranque no llegó por la entrada estándar.
#[cfg_attr(not(windows), allow(dead_code))]
fn mensaje_sin_senal(causa: &dyn std::fmt::Display) -> String {
    format!("no llegó la señal de arranque: {causa}")
}

/// La orden aislada no se pudo lanzar.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn mensaje_no_se_lanzo(programa: &str, causa: &dyn std::fmt::Display) -> String {
    format!("no se pudo lanzar «{programa}»: {causa}")
}

/// No se supo en qué carpeta lo lanzaron, que es la que la orden puede escribir.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mensaje_sin_carpeta(causa: &dyn std::fmt::Display) -> String {
    format!("no se supo cuál es la carpeta de trabajo: {causa}")
}

/// Fuera de Windows y de Linux no hay ayudante aislado.
#[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
fn mensaje_sin_ayudante() -> String {
    "--lanzar-aislado solo existe en Windows y en Linux".to_string()
}

/// El motivo de no lanzar la orden porque falta una capa y se exige el aislamiento completo.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn mensaje_por_la_exigencia(motivo: &str) -> String {
    format!(
        "{motivo} (lo pide exigir_aislamiento_completo = true; con false, se ejecuta con lo que \
         haya y se avisa de lo que falta)"
    )
}

/// Escribe en la salida de errores la marca de cada carencia y de cada ruta saltada de `marcas`,
/// antes de lanzar la orden. Si no se puede escribir, la orden se lanza igual: solo se pierde el
/// aviso.
#[cfg(any(windows, target_os = "linux"))]
fn contar_las_carencias(marcas: &crate::aislamiento::Marcas) {
    use std::io::Write;

    let mut errores = std::io::stderr().lock();
    for carencia in &marcas.carencias {
        let _ = writeln!(
            errores,
            "{}",
            crate::aislamiento::linea_de_la_marca(*carencia)
        );
    }
    for saltada in &marcas.rutas_saltadas {
        let _ = writeln!(
            errores,
            "{}",
            crate::aislamiento::linea_de_la_ruta_saltada(saltada)
        );
    }
    for carpeta in &marcas.sockets_sin_tapar {
        let _ = writeln!(
            errores,
            "{}",
            crate::aislamiento::linea_de_los_sockets_sin_tapar(std::path::Path::new(carpeta))
        );
    }
    let _ = errores.flush();
}

/// Hace el trabajo del ayudante y devuelve el código con que debe salir, o el motivo del fallo. En
/// Windows no hay reglas de ficheros: lo que la orden ve lo decide su encierro.
#[cfg(windows)]
pub fn lanzar_aislado(
    orden: &[String],
    _reglas: &ReglasDeFicheros,
    _procesos: &ReglasDeProcesos,
    encierro: Option<&EncierroDeWindows>,
    exigencia: Exigencia,
) -> Result<i32, String> {
    let Some((programa, argumentos)) = orden.split_first() else {
        return Err(mensaje_sin_orden());
    };
    match encierro {
        None => Err(mensaje_sin_contenedor()),
        Some(EncierroDeWindows::Contenedor(nombre)) => {
            lanzar_en_el_contenedor(programa, argumentos, nombre, exigencia)
        }
        Some(EncierroDeWindows::SoloIntegridadBaja) => {
            esperar_la_senal()?;
            lanzar_con_integridad_baja(programa, argumentos, exigencia, Vec::new())
        }
        Some(EncierroDeWindows::SoloTrabajo) => {
            esperar_la_senal()?;
            lanzar_y_esperar(std::process::Command::new(programa), programa, argumentos)
        }
    }
}

/// Se baja la integridad y lanza la orden. Si no puede bajarla, con exigencia completa no la lanza;
/// si no, la lanza igual. Antes, escribe la marca de cada carencia: `ya` y, si no la bajó, la de
/// la integridad baja.
#[cfg(windows)]
fn lanzar_con_integridad_baja(
    programa: &str,
    argumentos: &[String],
    exigencia: Exigencia,
    mut ya: Vec<crate::aislamiento::Carencia>,
) -> Result<i32, String> {
    if let Err(fallo) = crate::aislamiento_windows::bajar_mi_integridad() {
        if exigencia.es_completa() {
            return Err(mensaje_por_la_exigencia(&fallo.to_string()));
        }
        ya.push(crate::aislamiento::Carencia::SinIntegridadBaja);
    }
    contar_las_carencias(&crate::aislamiento::Marcas {
        carencias: ya,
        ..Default::default()
    });
    lanzar_y_esperar(std::process::Command::new(programa), programa, argumentos)
}

/// Espera la señal de arranque por la entrada estándar: llega cuando Programator ya metió al
/// ayudante en el Job.
#[cfg(windows)]
fn esperar_la_senal() -> Result<(), String> {
    use std::io::Read;

    let mut senal = [0u8; 1];
    std::io::stdin()
        .read_exact(&mut senal)
        .map_err(|causa| mensaje_sin_senal(&causa))
}

/// Lanza `comando`, que es `programa`, con `argumentos`, espera y devuelve su código.
#[cfg(windows)]
fn lanzar_y_esperar(
    mut comando: std::process::Command,
    programa: &str,
    argumentos: &[String],
) -> Result<i32, String> {
    let estado = comando.args(argumentos).status().map_err(|causa| {
        let motivo = crate::plataforma::ejecutable_danado::motivo_de_no_lanzarse(&causa);
        mensaje_no_se_lanzo(programa, &motivo)
    })?;
    Ok(estado.code().unwrap_or(CODIGO_AISLAMIENTO_FALLIDO))
}

/// La orden en el AppContainer `contenedor`: fuera, espera la señal y se relanza dentro; dentro,
/// devuelve el entorno al que le dio Programator y lanza la orden.
///
/// Si no se sabe si está dentro, o el relanzado no llega a nacer dentro, con exigencia completa no
/// lanza la orden; si no, la lanza fuera del contenedor, con integridad baja, y marca la carencia.
/// Si nació dentro y no se supo cómo terminó, no la repite: la orden pudo correr.
#[cfg(windows)]
fn lanzar_en_el_contenedor(
    programa: &str,
    argumentos: &[String],
    contenedor: &str,
    exigencia: Exigencia,
) -> Result<i32, String> {
    use crate::aislamiento::Carencia;
    use crate::aislamiento_windows::{
        entorno, estoy_en_el_contenedor, relanzarme_en_el_contenedor, NoSeRelanzo,
    };

    let sin_contenedor = |fallo: &dyn std::fmt::Display| {
        if exigencia.es_completa() {
            Err(mensaje_por_la_exigencia(&fallo.to_string()))
        } else {
            Ok(())
        }
    };
    let dentro = match estoy_en_el_contenedor(contenedor) {
        Ok(dentro) => dentro,
        Err(fallo) => {
            sin_contenedor(&fallo)?;
            esperar_la_senal()?;
            return lanzar_con_integridad_baja(
                programa,
                argumentos,
                exigencia,
                vec![Carencia::SinAppContainer],
            );
        }
    };
    if dentro {
        let mut comando = std::process::Command::new(programa);
        let devolucion = entorno::devolver(&std::env::vars_os().collect::<Vec<_>>());
        for nombre in &devolucion.quitar {
            comando.env_remove(nombre);
        }
        comando.envs(devolucion.poner);
        return lanzar_y_esperar(comando, programa, argumentos);
    }
    esperar_la_senal()?;
    match relanzarme_en_el_contenedor(contenedor) {
        // El código de salida de Windows es un `DWORD`; el de Rust, un `i32` con los mismos bits.
        Ok(codigo) => Ok(i32::from_ne_bytes(codigo.to_ne_bytes())),
        Err(NoSeRelanzo::SinNacer(fallo)) => {
            sin_contenedor(&fallo)?;
            lanzar_con_integridad_baja(
                programa,
                argumentos,
                exigencia,
                vec![Carencia::SinAppContainer],
            )
        }
        Err(otro @ NoSeRelanzo::SinCodigo(_)) => Err(otro.to_string()),
    }
}

/// En Linux, tapa las carpetas, comprueba su espacio de procesos, se pone los topes, se aísla con
/// Landlock y se sustituye por la orden: si vuelve, es que algo falló, y devuelve el motivo.
#[cfg(target_os = "linux")]
pub fn lanzar_aislado(
    orden: &[String],
    reglas: &ReglasDeFicheros,
    procesos: &ReglasDeProcesos,
    _encierro: Option<&EncierroDeWindows>,
    exigencia: Exigencia,
) -> Result<i32, String> {
    lanzar_aislado_con(
        orden,
        reglas,
        exigencia,
        crate::aislamiento_linux::tapas::tapar,
        |reglas, con_tapas| aislar_procesos_y_ficheros(procesos, reglas, exigencia, con_tapas),
        sustituirse,
    )
}

/// Escribe las marcas de lo que falta y se sustituye por `programa` con `argumentos`. Solo vuelve
/// si no pudo, con el motivo.
#[cfg(target_os = "linux")]
fn sustituirse(
    marcas: &crate::aislamiento::Marcas,
    programa: &str,
    argumentos: &[String],
) -> std::io::Error {
    use std::os::unix::process::CommandExt;

    contar_las_carencias(marcas);
    std::process::Command::new(programa).args(argumentos).exec()
}

/// Los procesos y el llavero antes que Landlock, que no deja leer `/proc` a gusto, y el filtro de
/// sockets el último, con las carpetas tapadas o no (`con_tapas`). Con exigencia completa, si no
/// quedan aislados, ni se intenta lo siguiente; si no, cada paso se intenta aunque falle el
/// anterior, y se devuelve todo lo que faltó. Sin filtro ni tapas no se tolera nunca.
#[cfg(target_os = "linux")]
fn aislar_procesos_y_ficheros(
    procesos: &ReglasDeProcesos,
    reglas: &ReglasDeFicheros,
    exigencia: Exigencia,
    con_tapas: bool,
) -> Result<Vec<FalloLinux>, FalloLinux> {
    use crate::aislamiento_linux::sockets;

    let niega = sockets::lo_que_se_niega(con_tapas, reglas.sockets_unix_con_tapas());
    aislar_por_pasos(
        exigencia,
        || crate::aislamiento_linux::procesos::aislar(procesos, exigencia),
        crate::aislamiento_linux::llavero::unirse_a_uno_nuevo,
        || crate::aislamiento_linux::aplicar(reglas),
        || sockets::aplicar(niega, con_tapas),
    )
}

/// Los pasos de [`aislar_procesos_y_ficheros`], en su orden, con lo que falta de cada uno pasado
/// por la exigencia: los procesos (que ya la aplican), el llavero, Landlock (que da las rutas que
/// saltó, o por qué no se aplicó) y el filtro de sockets. Separados para que las pruebas vean qué
/// pasa cuando falla uno de verdad, como Landlock al aplicarse.
#[cfg(target_os = "linux")]
fn aislar_por_pasos(
    exigencia: Exigencia,
    procesos: impl FnOnce() -> Result<Vec<FalloLinux>, FalloLinux>,
    llavero: impl FnOnce() -> Result<(), FalloLinux>,
    landlock: impl FnOnce() -> Result<Vec<FalloLinux>, FalloLinux>,
    filtro: impl FnOnce() -> Result<(), FalloLinux>,
) -> Result<Vec<FalloLinux>, FalloLinux> {
    use crate::aislamiento_linux::tolerados;

    let mut falta = procesos()?;
    falta.extend(tolerados(exigencia, llavero().err().into_iter().collect())?);
    let landlock = match landlock() {
        Ok(saltadas) => saltadas,
        Err(fallo) => vec![fallo],
    };
    falta.extend(tolerados(exigencia, landlock)?);
    falta.extend(tolerados(exigencia, filtro().err().into_iter().collect())?);
    Ok(falta)
}

/// Lo que falla al aislar en Linux.
#[cfg(target_os = "linux")]
type FalloLinux = crate::aislamiento_linux::FalloDelAislamiento;

/// Lo de [`lanzar_aislado`], con quien tapa las carpetas, quien aplica las reglas (y el filtro de
/// sockets, que recibe si las carpetas quedaron tapadas) y quien se sustituye por la orden
/// inyectados: las pruebas simulan así un sistema que no deja montar o un núcleo sin Landlock, y
/// ven si la orden se lanzaría sin que el proceso de pruebas se sustituya. Tapa antes que Landlock,
/// que no deja montar después, y deja escribir en lo que de verdad quedó tapado
/// (`tapas::escritura_en_las_tapadas`).
///
/// Con `exigencia` completa, lo primero que falta impide lanzar la orden, y si es al tapar, ni se
/// aplican las reglas. Si no, lo que falta se pasa a `sustituirse` como marcas (carencias y rutas
/// saltadas) y la orden se lanza igual. La carpeta de la orden se comprueba siempre: fuera de ella
/// no se lanza. Solo vuelve si no lanzó la orden.
#[cfg(target_os = "linux")]
pub fn lanzar_aislado_con(
    orden: &[String],
    reglas: &ReglasDeFicheros,
    exigencia: Exigencia,
    tapar: impl FnOnce(
        &ReglasDeFicheros,
        &std::path::Path,
    ) -> Result<crate::aislamiento_linux::tapas::Tapado, FalloLinux>,
    aislar: impl FnOnce(&ReglasDeFicheros, bool) -> Result<Vec<FalloLinux>, FalloLinux>,
    sustituirse: impl FnOnce(&crate::aislamiento::Marcas, &str, &[String]) -> std::io::Error,
) -> Result<i32, String> {
    use crate::aislamiento_linux::tolerados;

    let Some((programa, argumentos)) = orden.split_first() else {
        return Err(mensaje_sin_orden());
    };
    let por_la_exigencia = |fallo: FalloLinux| match fallo.carencia() {
        Some(_) => mensaje_por_la_exigencia(&fallo.to_string()),
        None => fallo.to_string(),
    };
    let actual = std::env::current_dir().map_err(|causa| mensaje_sin_carpeta(&causa))?;
    let carpeta = carpeta_comprobada(reglas.carpeta_de_la_orden(), actual)
        .map_err(|fallo| fallo.to_string())?;
    let reglas = reglas.clone().con_escritura_en(carpeta.clone());
    let (tapado, sin_tapar) = match tapar(&reglas, &carpeta) {
        Ok(tapado) => (tapado, None),
        Err(fallo) => (Default::default(), Some(fallo)),
    };
    let sin_montar = sin_tapar.is_some();
    // Una lista propia de `carpetas_tapadas` puede dejar a la vista alguna carpeta de los
    // sockets del equipo: sin todas tapadas, para el filtro no hay tapas.
    let con_tapas = !sin_montar && tapado.sockets_a_la_vista.is_empty();
    let sockets_sin_tapar = (!tapado.sockets_a_la_vista.is_empty()).then(|| {
        crate::aislamiento_linux::FalloDelAislamiento::SocketsSinTapar {
            carpetas: tapado.sockets_a_la_vista.clone(),
        }
    });
    let mut falta = tolerados(
        exigencia,
        sin_tapar
            .into_iter()
            .chain(sockets_sin_tapar)
            .chain(tapado.sin_solo_lectura)
            .collect(),
    )
    .map_err(por_la_exigencia)?;
    let reglas =
        crate::aislamiento_linux::tapas::escritura_en_las_tapadas(&tapado.tapadas, &reglas)
            .into_iter()
            .fold(reglas, ReglasDeFicheros::con_escritura_en);
    falta.extend(aislar(&reglas, con_tapas).map_err(por_la_exigencia)?);
    let mut marcas = marcas_de(&falta);
    if sin_montar {
        // Sin montar, tampoco se volvió a montar nada de solo lectura.
        marcas
            .carencias
            .push(crate::aislamiento::Carencia::SinSoloLectura);
    }
    let fallo = sustituirse(&marcas, programa, argumentos);
    Err(mensaje_no_se_lanzo(programa, &fallo))
}

/// Las carencias y las rutas saltadas de `fallos`, sin repetir y en su orden.
#[cfg(target_os = "linux")]
fn marcas_de(fallos: &[FalloLinux]) -> crate::aislamiento::Marcas {
    let mut marcas = crate::aislamiento::Marcas::default();
    for carencia in fallos.iter().filter_map(FalloLinux::carencia) {
        if !marcas.carencias.contains(&carencia) {
            marcas.carencias.push(carencia);
        }
    }
    for saltada in fallos.iter().filter_map(FalloLinux::ruta_saltada) {
        if !marcas.rutas_saltadas.contains(&saltada) {
            marcas.rutas_saltadas.push(saltada);
        }
    }
    for carpeta in fallos.iter().flat_map(FalloLinux::sockets_sin_tapar) {
        let carpeta = carpeta.display().to_string();
        if !marcas.sockets_sin_tapar.contains(&carpeta) {
            marcas.sockets_sin_tapar.push(carpeta);
        }
    }
    marcas
}

/// La carpeta de trabajo de la orden, la única que puede escribir además de las de las reglas: la
/// que dijo Programator (`esperada`), si el ayudante está en ella (`actual`, canónica, como la da
/// el sistema). Si no lo dijo, o si el envoltorio cambió de carpeta (bwrap con `--chdir`, o una
/// carpeta tapada encima de la de la orden, que hace a bwrap volver a la carpeta personal), la
/// orden no se lanza: escribiría donde no debe.
#[cfg(target_os = "linux")]
fn carpeta_comprobada(
    esperada: Option<&std::path::Path>,
    actual: std::path::PathBuf,
) -> Result<std::path::PathBuf, FalloLinux> {
    let esperada = esperada.ok_or(FalloLinux::SinCarpetaDeLaOrden)?;
    let canonica = std::fs::canonicalize(esperada).unwrap_or_else(|_| esperada.to_path_buf());
    if canonica == actual {
        Ok(actual)
    } else {
        Err(FalloLinux::OtraCarpeta {
            esperada: esperada.to_path_buf(),
            actual,
        })
    }
}

/// Fuera de Windows y de Linux no hay aislamiento: la configuración ya lo rechaza antes de llegar
/// aquí.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn lanzar_aislado(
    _orden: &[String],
    _reglas: &ReglasDeFicheros,
    _procesos: &ReglasDeProcesos,
    _encierro: Option<&EncierroDeWindows>,
    _exigencia: Exigencia,
) -> Result<i32, String> {
    Err(mensaje_sin_ayudante())
}

#[cfg(all(test, target_os = "linux"))]
mod pruebas {
    use super::*;
    use crate::aislamiento::{Carencia, Marcas};
    use crate::aislamiento_linux::procesos::EspaciosDeFuera;
    use crate::aislamiento_linux::tapas::Tapado;
    use crate::aislamiento_linux::FalloDelAislamiento;

    /// Las reglas de una orden lanzada en la carpeta en que corren las pruebas.
    fn aqui(reglas: ReglasDeFicheros) -> ReglasDeFicheros {
        reglas.con_carpeta_de_la_orden(Some(std::env::current_dir().unwrap()))
    }

    /// Una orden que deja `marca` y termina con error: si el ayudante la lanzara, sustituiría a este
    /// proceso de pruebas, que acabaría con error en vez de seguir.
    fn orden_que_delata(marca: &std::path::Path) -> Vec<String> {
        ["sh", "-c", "touch \"$0\"; exit 1"]
            .map(String::from)
            .into_iter()
            .chain([marca.display().to_string()])
            .collect()
    }

    /// Quien se sustituye en las pruebas que no deben llegar a lanzar la orden: si se le llama,
    /// la prueba falla.
    fn no_se_sustituye(_: &Marcas, programa: &str, _: &[String]) -> std::io::Error {
        panic!("la orden «{programa}» se iba a lanzar");
    }

    /// Lo que vio quien se sustituye: las carencias y la orden.
    type Lanzada = Option<(Marcas, String, Vec<String>)>;

    /// Quien se sustituye de mentira: anota lo que recibe y devuelve un fallo, como un `exec` que
    /// no pudo, para que el ayudante vuelva.
    fn anota_en(
        lanzada: &mut Lanzada,
    ) -> impl FnOnce(&Marcas, &str, &[String]) -> std::io::Error + '_ {
        move |marcas, programa, argumentos| {
            *lanzada = Some((marcas.clone(), programa.to_string(), argumentos.to_vec()));
            std::io::Error::other("de mentira")
        }
    }

    /// Con exigencia completa y un núcleo sin Landlock (simulado), el ayudante no lanza la orden y
    /// dice por qué.
    #[test]
    fn sin_landlock_y_exigiendo_la_orden_no_se_lanza_y_se_dice_por_que() {
        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_bien,
            |_, _| Err(FalloDelAislamiento::SinLandlock),
            no_se_sustituye,
        );

        let motivo = resultado.unwrap_err();
        assert!(motivo.contains("no tiene Landlock"), "{motivo}");
        assert!(motivo.contains("no lo ejecuta"), "{motivo}");
        assert!(
            motivo.contains("exigir_aislamiento_completo = true"),
            "{motivo}"
        );
    }

    /// Con una ABI de Landlock anterior a la mínima y exigiendo, tampoco.
    #[test]
    fn con_landlock_antiguo_y_exigiendo_la_orden_no_se_lanza() {
        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_bien,
            |_, _| Err(FalloDelAislamiento::LandlockAntiguo { abi: 2 }),
            no_se_sustituye,
        );

        assert!(resultado.unwrap_err().contains("versión 2"));
    }

    /// De fábrica, sin Landlock ni espacios propios (simulado), la orden se lanza igual, con cada
    /// carencia una vez y en su orden.
    #[test]
    fn de_fabrica_sin_landlock_ni_espacios_la_orden_se_lanza_con_sus_carencias() {
        let mut lanzada = None;
        let orden = ["sh", "-c", "exit 0"].map(String::from);

        let resultado = lanzar_aislado_con(
            &orden,
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            tapa_bien,
            |_, _| {
                Ok(vec![
                    FalloDelAislamiento::SinEspacioDeProcesos,
                    FalloDelAislamiento::SinEspacioIpc,
                    FalloDelAislamiento::ProcDeFuera,
                    FalloDelAislamiento::SinLandlock,
                ])
            },
            anota_en(&mut lanzada),
        );

        assert!(resultado.unwrap_err().contains("de mentira"));
        let (marcas, programa, argumentos) = lanzada.expect("la orden no se lanzó");
        assert_eq!(
            marcas.carencias,
            [
                Carencia::SinEspacioDeProcesos,
                Carencia::SinEspacioIpc,
                Carencia::SinLandlock
            ]
        );
        assert_eq!(programa, "sh");
        assert_eq!(argumentos, ["-c", "exit 0"]);
    }

    /// De fábrica, si no se pueden tapar las carpetas, Landlock se aplica igual, sin escribir en las
    /// que no se taparon, y la orden se lanza con la carencia de las tapas.
    #[test]
    fn de_fabrica_sin_poder_tapar_se_aplica_landlock_y_se_lanza() {
        let mut lanzada = None;
        let mut aplicadas = None;
        let reglas = aqui(ReglasDeFicheros::default().con_tapadas(vec!["/run".into()]));

        let _ = lanzar_aislado_con(
            &["true".to_string()],
            &reglas,
            Exigencia::LoQueSePueda,
            |_, _| Err(FalloDelAislamiento::SinEspacioDeMontaje("EPERM".into())),
            |r, _| {
                aplicadas = Some(r.clone());
                Ok(Vec::new())
            },
            anota_en(&mut lanzada),
        );

        assert_eq!(
            aplicadas,
            Some(reglas.con_escritura_en(std::env::current_dir().unwrap()))
        );
        assert_eq!(
            lanzada.map(|l| l.0.carencias),
            Some(vec![Carencia::SinTapas, Carencia::SinSoloLectura])
        );
    }

    /// De fábrica, si se tapa pero algo no quedó de solo lectura, se escribe en lo tapado igual y
    /// la orden se lanza con esa carencia.
    #[test]
    fn de_fabrica_sin_solo_lectura_se_lanza_y_se_escribe_en_lo_tapado() {
        let guarda = tempfile::tempdir().unwrap();
        let libre = std::fs::canonicalize(guarda.path()).unwrap();
        let mut lanzada = None;
        let mut aplicadas = None;
        let reglas = aqui(ReglasDeFicheros::default());

        let _ = lanzar_aislado_con(
            &["true".to_string()],
            &reglas,
            Exigencia::LoQueSePueda,
            |_, _| {
                Ok(Tapado {
                    tapadas: vec![libre.clone()],
                    sin_solo_lectura: Some(FalloDelAislamiento::SeEscribeFuera {
                        punto: "/home".into(),
                    }),
                    ..Default::default()
                })
            },
            |r, _| {
                aplicadas = Some(r.clone());
                Ok(Vec::new())
            },
            anota_en(&mut lanzada),
        );

        let esperadas = reglas
            .con_escritura_en(std::env::current_dir().unwrap())
            .con_escritura_en(libre.clone());
        assert_eq!(aplicadas, Some(esperadas));
        assert_eq!(
            lanzada.map(|l| l.0.carencias),
            Some(vec![Carencia::SinSoloLectura])
        );
    }

    /// Exigiendo, si algo no quedó de solo lectura, la orden no se lanza y ni se aplica Landlock.
    #[test]
    fn exigiendo_sin_solo_lectura_la_orden_no_se_lanza() {
        let mut landlock_intentado = false;

        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            |_, _| {
                Ok(Tapado {
                    tapadas: Vec::new(),
                    sin_solo_lectura: Some(FalloDelAislamiento::SeEscribeFuera {
                        punto: "/home".into(),
                    }),
                    ..Default::default()
                })
            },
            |_, _| {
                landlock_intentado = true;
                Ok(Vec::new())
            },
            no_se_sustituye,
        );

        assert!(resultado.unwrap_err().contains("«/home»"));
        assert!(!landlock_intentado);
    }

    /// Las reglas que se aplican son las recibidas más la carpeta actual para escribir.
    #[test]
    fn se_aplican_las_reglas_con_la_carpeta_actual_para_escribir() {
        let reglas = aqui(ReglasDeFicheros::nuevas(
            vec!["/usr".into()],
            vec!["/cache".into()],
        ));
        let mut vistas = None;

        let _ = lanzar_aislado_con(
            &["false".to_string()],
            &reglas,
            Exigencia::Completa,
            tapa_bien,
            |aplicadas, _| {
                vistas = Some(aplicadas.clone());
                Err(FalloDelAislamiento::SinLandlock)
            },
            no_se_sustituye,
        );

        let esperadas = reglas.con_escritura_en(std::env::current_dir().unwrap());
        assert_eq!(vistas, Some(esperadas));
    }

    #[test]
    fn sin_orden_no_hay_nada_que_lanzar() {
        let resultado = lanzar_aislado_con(
            &[],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            tapa_bien,
            |_, _| Ok(Vec::new()),
            no_se_sustituye,
        );
        assert_eq!(resultado, Err(mensaje_sin_orden()));
    }

    /// Exigiendo, en el espacio de procesos de Programator, como el de estas pruebas, la orden no se
    /// lanza: el ayudante lo comprueba de verdad, sin simular nada, y ni siquiera intenta Landlock.
    #[test]
    fn exigiendo_en_el_espacio_de_procesos_de_programator_la_orden_no_se_lanza() {
        let carpeta = tempfile::tempdir().unwrap();
        let marca = carpeta.path().join("marca");
        let orden = orden_que_delata(&marca);
        let del_mismo = ReglasDeProcesos::nuevas(EspaciosDeFuera::de_este_proceso(), None, None);

        let resultado = lanzar_aislado_con(
            &orden,
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_bien,
            |r, con_tapas| {
                aislar_procesos_y_ficheros(&del_mismo, r, Exigencia::Completa, con_tapas)
            },
            sustituirse,
        );

        let motivo = resultado.unwrap_err();
        assert!(motivo.contains("espacio de procesos propio"), "{motivo}");
        assert!(!marca.exists(), "la orden corrió sin aislar sus procesos");
    }

    /// Exigiendo, en el espacio IPC de Programator, como el de estas pruebas, la orden no se lanza,
    /// aunque el de procesos sea otro: el ayudante lo comprueba de verdad, sin simular el IPC.
    #[test]
    fn exigiendo_en_el_espacio_ipc_de_programator_la_orden_no_se_lanza() {
        let carpeta = tempfile::tempdir().unwrap();
        let marca = carpeta.path().join("marca");
        let orden = orden_que_delata(&marca);
        // Un espacio de procesos de fuera que no es el de estas pruebas, que así pasa esa
        // comprobación: la de su `/proc` también, porque es el del equipo y numera igual.
        let otro_de_procesos = EspaciosDeFuera {
            procesos: crate::aislamiento_linux::procesos::espacio_de_procesos_propio()
                .map(|propio| propio + 1),
            ..EspaciosDeFuera::de_este_proceso()
        };
        let del_mismo_ipc = ReglasDeProcesos::nuevas(otro_de_procesos, None, None);

        let resultado = lanzar_aislado_con(
            &orden,
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_bien,
            |r, con_tapas| {
                aislar_procesos_y_ficheros(&del_mismo_ipc, r, Exigencia::Completa, con_tapas)
            },
            sustituirse,
        );

        let motivo = resultado.unwrap_err();
        assert!(motivo.contains("espacio IPC propio"), "{motivo}");
        assert!(
            !marca.exists(),
            "la orden corrió en el espacio IPC de Programator"
        );
    }

    /// Si el ayudante no está en la carpeta de la orden, porque el envoltorio la cambió, o si
    /// Programator no la dijo, la orden no se lanza y no se tapa ni se aísla nada: también de
    /// fábrica, porque no es una capa del aislamiento sino corrección.
    #[test]
    fn fuera_de_la_carpeta_de_la_orden_no_se_lanza_con_ninguna_exigencia() {
        let carpeta = tempfile::tempdir().unwrap();
        let otra = ReglasDeFicheros::default().con_carpeta_de_la_orden(Some(carpeta.path().into()));
        let mut intentado = false;

        for exigencia in [Exigencia::LoQueSePueda, Exigencia::Completa] {
            for reglas in [otra.clone(), ReglasDeFicheros::default()] {
                let resultado = lanzar_aislado_con(
                    &["true".to_string()],
                    &reglas,
                    exigencia,
                    |_, _| {
                        intentado = true;
                        Ok(Tapado::default())
                    },
                    |_, _| Ok(Vec::new()),
                    no_se_sustituye,
                );
                let motivo = resultado.unwrap_err();
                assert!(motivo.contains("no la ejecuta"), "{motivo}");
                assert!(!motivo.contains("exigir_aislamiento_completo"), "{motivo}");
            }
        }
        assert!(!intentado, "se tapó sin estar en la carpeta de la orden");
    }

    /// La carpeta dicha por otro camino (un enlace) es la misma.
    #[test]
    fn la_carpeta_de_la_orden_se_compara_canonica() {
        let raiz = tempfile::tempdir().unwrap();
        let de_verdad = std::fs::canonicalize(raiz.path()).unwrap().join("trabajo");
        std::fs::create_dir(&de_verdad).unwrap();
        let enlace = raiz.path().join("enlace");
        std::os::unix::fs::symlink(&de_verdad, &enlace).unwrap();

        assert_eq!(
            carpeta_comprobada(Some(&enlace), de_verdad.clone()),
            Ok(de_verdad.clone())
        );
        assert_eq!(
            carpeta_comprobada(Some(raiz.path()), de_verdad.clone()),
            Err(FalloDelAislamiento::OtraCarpeta {
                esperada: raiz.path().to_path_buf(),
                actual: de_verdad
            })
        );
    }

    /// Quien tapa en las pruebas que no van de tapar: no hace nada.
    fn tapa_bien(_: &ReglasDeFicheros, _: &std::path::Path) -> Result<Tapado, FalloDelAislamiento> {
        Ok(Tapado::default())
    }

    /// Quien tapa de mentira con montajes que funcionan pero dejan `/run` a la vista, como una
    /// lista propia de `carpetas_tapadas` sin ella.
    fn tapa_sin_run(
        _: &ReglasDeFicheros,
        _: &std::path::Path,
    ) -> Result<Tapado, FalloDelAislamiento> {
        Ok(Tapado {
            tapadas: vec!["/tmp".into()],
            sockets_a_la_vista: vec!["/run".into()],
            ..Default::default()
        })
    }

    /// Con una carpeta de los sockets a la vista, el filtro recibe que no hay tapas (niega los
    /// sockets UNIX), la orden se lanza y las marcas dicen la carencia y la carpeta.
    #[test]
    fn con_una_carpeta_de_los_sockets_a_la_vista_el_filtro_niega_y_se_avisa() {
        let mut con_tapas_visto = None;
        let mut lanzada = None;

        let _ = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            tapa_sin_run,
            |_, con_tapas| {
                con_tapas_visto = Some(con_tapas);
                Ok(Vec::new())
            },
            anota_en(&mut lanzada),
        );

        assert_eq!(con_tapas_visto, Some(false));
        let (marcas, _, _) = lanzada.unwrap();
        assert_eq!(marcas.carencias, [Carencia::SocketsSinTapar]);
        assert_eq!(marcas.sockets_sin_tapar, ["/run"]);
        // Con todas tapadas, el filtro sí recibe las tapas.
        let mut con_tapas_visto = None;
        let _ = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            tapa_bien,
            |_, con_tapas| {
                con_tapas_visto = Some(con_tapas);
                Ok(Vec::new())
            },
            anota_en(&mut None),
        );
        assert_eq!(con_tapas_visto, Some(true));
    }

    /// Exigiendo, con una carpeta de los sockets a la vista la orden no se lanza, ni se aplica
    /// nada más, y la negativa nombra la carpeta.
    #[test]
    fn exigiendo_con_una_carpeta_de_los_sockets_a_la_vista_no_se_lanza() {
        let mut aislado = false;

        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_sin_run,
            |_, _| {
                aislado = true;
                Ok(Vec::new())
            },
            no_se_sustituye,
        );

        let negativa = resultado.unwrap_err();
        assert!(negativa.contains("/run, de las carpetas"), "{negativa}");
        assert!(!aislado);
    }

    /// Lo que quedó tapado se puede escribir, salvo la tapada que lleva dentro algo de solo leer.
    #[test]
    fn se_escribe_en_lo_que_quedo_tapado_sin_nada_de_solo_leer() {
        let (libre, con_lectura) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (libre, con_lectura) = (
            std::fs::canonicalize(libre.path()).unwrap(),
            std::fs::canonicalize(con_lectura.path()).unwrap(),
        );
        let herramienta = con_lectura.join("herramienta");
        std::fs::create_dir(&herramienta).unwrap();
        let reglas = aqui(ReglasDeFicheros::nuevas(vec![herramienta], vec![]));
        let tapadas = vec![libre.clone(), con_lectura.clone()];
        let mut vistas = None;

        let _ = lanzar_aislado_con(
            &["false".to_string()],
            &reglas,
            Exigencia::Completa,
            |_, _| Ok(tapadas.into()),
            |aplicadas, _| {
                vistas = Some(aplicadas.clone());
                Err(FalloDelAislamiento::SinLandlock)
            },
            no_se_sustituye,
        );

        let esperadas = reglas
            .con_escritura_en(std::env::current_dir().unwrap())
            .con_escritura_en(libre);
        assert_eq!(vistas, Some(esperadas));
    }

    /// Exigiendo, si no se pueden tapar las carpetas, la orden no se lanza, se dice por qué y
    /// Landlock ni se intenta; quien tapa recibe las reglas con la carpeta de trabajo para escribir,
    /// y esa carpeta.
    #[test]
    fn exigiendo_sin_poder_tapar_la_orden_no_se_lanza_y_se_dice_por_que() {
        let reglas = aqui(ReglasDeFicheros::default().con_tapadas(vec!["/run".into()]));
        let mut vistas = None;
        let mut landlock_intentado = false;

        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &reglas,
            Exigencia::Completa,
            |recibidas, trabajo| {
                vistas = Some((recibidas.clone(), trabajo.to_path_buf()));
                Err(FalloDelAislamiento::SinEspacioDeMontaje("EPERM".into()))
            },
            |_, _| {
                landlock_intentado = true;
                Ok(Vec::new())
            },
            no_se_sustituye,
        );

        let motivo = resultado.unwrap_err();
        assert!(motivo.contains("espacio de montaje"), "{motivo}");
        assert!(!landlock_intentado);
        let actual = std::env::current_dir().unwrap();
        assert_eq!(
            vistas,
            Some((reglas.con_escritura_en(actual.clone()), actual))
        );
    }

    #[test]
    fn las_carencias_no_se_repiten_y_lo_de_correccion_no_cuenta() {
        let ilegible = || FalloDelAislamiento::RutaIlegible {
            ruta: "/root/x".into(),
            causa: "Permission denied".into(),
        };
        let marcas = marcas_de(&[
            FalloDelAislamiento::NoSeAplico("x".into()),
            FalloDelAislamiento::SinLandlock,
            FalloDelAislamiento::NoSeAplico("y".into()),
            FalloDelAislamiento::SinCarpetaDeLaOrden,
            ilegible(),
            FalloDelAislamiento::SinTopes("x".into()),
            ilegible(),
        ]);
        assert_eq!(
            marcas.carencias,
            [
                Carencia::LandlockSinAplicar,
                Carencia::SinLandlock,
                Carencia::SinTopes
            ]
        );
        assert_eq!(
            marcas.rutas_saltadas,
            [crate::aislamiento::RutaSaltada::nueva(
                std::path::Path::new("/root/x"),
                "Permission denied"
            )]
        );
    }

    /// Quien aplica las reglas y el filtro sabe si las carpetas quedaron tapadas: sí si se taparon,
    /// no si no se pudo.
    #[test]
    fn el_filtro_sabe_si_las_carpetas_quedaron_tapadas() {
        for (tapa, esperado) in [(true, true), (false, false)] {
            let mut visto = None;
            let _ = lanzar_aislado_con(
                &["true".to_string()],
                &aqui(ReglasDeFicheros::default()),
                Exigencia::LoQueSePueda,
                |_, _| {
                    if tapa {
                        Ok(Tapado::default())
                    } else {
                        Err(FalloDelAislamiento::SinEspacioDeMontaje("EPERM".into()))
                    }
                },
                |_, con_tapas| {
                    visto = Some(con_tapas);
                    Ok(Vec::new())
                },
                |_: &Marcas, _: &str, _: &[String]| std::io::Error::other("de mentira"),
            );
            assert_eq!(visto, Some(esperado), "tapa={tapa}");
        }
    }

    /// De fábrica, sin filtro de sockets ni tapas, la orden no se lanza, y lo que se dice no habla
    /// de la exigencia, porque no depende de ella.
    #[test]
    fn de_fabrica_sin_filtro_ni_tapas_la_orden_no_se_lanza() {
        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            |_, _| Err(FalloDelAislamiento::SinEspacioDeMontaje("EPERM".into())),
            |_, _| Err(FalloDelAislamiento::SinFiltroNiTapas("EINVAL".into())),
            no_se_sustituye,
        );

        let motivo = resultado.unwrap_err();
        assert!(motivo.contains("bus de tu sesión"), "{motivo}");
        assert!(!motivo.contains("lo pide exigir"), "{motivo}");
    }

    /// De fábrica, una ruta saltada no impide lanzar la orden y llega en sus marcas; exigiendo, sí
    /// lo impide.
    #[test]
    fn una_ruta_saltada_se_lanza_de_fabrica_con_su_marca_y_exigiendo_no() {
        let ilegible = || FalloDelAislamiento::RutaIlegible {
            ruta: "/root/x".into(),
            causa: "Permission denied".into(),
        };
        let mut lanzada = None;
        let _ = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::LoQueSePueda,
            tapa_bien,
            |_, _| Ok(vec![ilegible()]),
            anota_en(&mut lanzada),
        );
        let (marcas, ..) = lanzada.expect("la orden no se lanzó");
        assert!(marcas.carencias.is_empty(), "{marcas:?}");
        assert_eq!(marcas.rutas_saltadas.len(), 1);
        assert_eq!(marcas.rutas_saltadas[0].ruta(), "/root/x");

        let exigiendo = aislar_procesos_y_ficheros_de_mentira(ilegible());
        let resultado = lanzar_aislado_con(
            &["true".to_string()],
            &aqui(ReglasDeFicheros::default()),
            Exigencia::Completa,
            tapa_bien,
            exigiendo,
            no_se_sustituye,
        );
        assert!(resultado.unwrap_err().contains("«/root/x»"));
    }

    /// Si Landlock falla al aplicarse, de fábrica se cuenta como carencia y lo siguiente se aplica
    /// igual; exigiendo, es el motivo de no lanzar, y el filtro ni se intenta. Lo mismo con el
    /// filtro de sockets que falla con tapas; y sin filtro ni tapas, ni de fábrica.
    #[test]
    fn cada_paso_que_falla_se_cuenta_o_niega_por_la_exigencia() {
        let no_se_aplico = || FalloDelAislamiento::NoSeAplico("EINVAL".into());
        let sin_filtro = || FalloDelAislamiento::SinFiltroDeSockets("EINVAL".into());
        let pasos = |exigencia,
                     landlock: Option<FalloDelAislamiento>,
                     filtro: Option<FalloDelAislamiento>| {
            let mut filtro_intentado = false;
            let resultado = aislar_por_pasos(
                exigencia,
                || Ok(Vec::new()),
                || Ok(()),
                || landlock.map_or(Ok(Vec::new()), Err),
                || {
                    filtro_intentado = true;
                    filtro.map_or(Ok(()), Err)
                },
            );
            (resultado, filtro_intentado)
        };

        let (de_fabrica, filtro_intentado) =
            pasos(Exigencia::LoQueSePueda, Some(no_se_aplico()), None);
        assert_eq!(de_fabrica, Ok(vec![no_se_aplico()]));
        assert!(filtro_intentado);
        assert_eq!(
            marcas_de(&de_fabrica.unwrap()).carencias,
            [Carencia::LandlockSinAplicar]
        );
        let (exigiendo, filtro_intentado) = pasos(Exigencia::Completa, Some(no_se_aplico()), None);
        assert_eq!(exigiendo, Err(no_se_aplico()));
        assert!(!filtro_intentado);

        assert_eq!(
            pasos(Exigencia::LoQueSePueda, None, Some(sin_filtro())).0,
            Ok(vec![sin_filtro()])
        );
        assert_eq!(
            pasos(Exigencia::Completa, None, Some(sin_filtro())).0,
            Err(sin_filtro())
        );
        let sin_nada = FalloDelAislamiento::SinFiltroNiTapas("EINVAL".into());
        assert_eq!(
            pasos(Exigencia::LoQueSePueda, None, Some(sin_nada.clone())).0,
            Err(sin_nada)
        );
        assert_eq!(pasos(Exigencia::Completa, None, None).0, Ok(Vec::new()));
    }

    /// Quien aplica las reglas de mentira y falla con `fallo`, como lo haría exigiendo.
    fn aislar_procesos_y_ficheros_de_mentira(
        fallo: FalloDelAislamiento,
    ) -> impl FnOnce(&ReglasDeFicheros, bool) -> Result<Vec<FalloDelAislamiento>, FalloDelAislamiento>
    {
        move |_, _| crate::aislamiento_linux::tolerados(Exigencia::Completa, vec![fallo])
    }
}
