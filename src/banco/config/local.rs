//! `[comprobacion_local]`: las pruebas ocultas en una carpeta de este equipo, el único donde corre
//! Programator.
//!
//! Todo lo que depende del equipo —la shell, cómo se llaman los programas, dónde escriben sus
//! cachés— es configuración, con valores por defecto que funcionan en Windows con Git for Windows
//! y en Linux.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{herramientas_por_defecto, orden_de_herramienta_por_defecto};
use crate::banco::ficha::{Encargo, Herramienta};
use crate::banco::rastro::Alcance;

/// El nombre con que los resultados de una tanda dicen que se comprobó en este equipo, en
/// `maquina_de_comprobacion`. Las tandas anteriores al 13/11/2026 pueden traer ahí el nombre de la
/// máquina aparte que se usaba entonces.
pub const MAQUINA_LOCAL: &str = "local";
/// El marcador de la carpeta de cachés en los valores de `variables`. En las órdenes del código
/// del modelo es la suya, nueva para cada entrega, que puede escribir; en las de `[preparar]`, la de
/// `[preparar]` ([`MARCADOR_CACHE_DE_PREPARAR`]).
pub const MARCADOR_CACHE: &str = "{cache}";
/// El marcador de la carpeta de cachés de `[preparar]` en los valores de `variables`, también
/// nueva para cada entrega. El código del modelo no la puede escribir: en Linux solo la lee, y lo
/// que se ejecuta sin aislar no lee nada que él haya podido escribir. Es para lo que descarga
/// `[preparar]` y usa después el código, como los paquetes de NuGet o los crates de cargo.
pub const MARCADOR_CACHE_DE_PREPARAR: &str = "{cache_de_preparar}";
/// El marcador del puerto del proxy trampa en los valores de `variables`. El puerto lo elige el
/// sistema al abrir la trampa, así que no se puede escribir de antemano.
pub const MARCADOR_PROXY: &str = "{proxy}";
/// El valor que pone una variable vacía, a diferencia de `""`, que no la pone. Una vacía es como
/// se anula lo que el sistema configura: cargo deja de usar el `rustc-wrapper` de su configuración
/// solo si `CARGO_BUILD_RUSTC_WRAPPER` está puesta y vacía.
pub const MARCADOR_VACIO: &str = "{vacio}";
/// Las órdenes de las fichas están escritas para bash; en Windows, el de Git for Windows, en su
/// carpeta de instalación por defecto. Git solo pone `git\cmd` en el PATH, no `bash`: en
/// una máquina Windows de pruebas, recién instalado con winget, «bash» no se encontraba (12/11/2026).
#[cfg(windows)]
const INTERPRETE_POR_DEFECTO: [&str; 2] = ["C:/Program Files/Git/bin/bash.exe", "-c"];
#[cfg(not(windows))]
const INTERPRETE_POR_DEFECTO: [&str; 2] = ["bash", "-c"];
/// La comprobación más lenta del 10/11/2026 (E06, `dotnet build`) no llegó al minuto.
const TIEMPO_MAXIMO_COMPROBACION_POR_DEFECTO: u64 = 300;
/// Dónde se guarda, dentro de la carpeta del banco, la copia de Git que usa la comprobación con
/// `integridad_baja`. El bash de Git comparte un objeto de Windows entre todos los procesos de
/// una misma instalación: si lo creó un bash normal, uno de integridad baja no puede abrirlo y
/// muere al arrancar. Una copia en otra carpeta tiene el suyo (medido en una máquina Windows de
/// pruebas, 13/11/2026).
const COPIA_DEL_INTERPRETE_POR_DEFECTO: &str = "interprete-aislado";
/// Las pruebas ocultas, encendidas salvo que se apaguen: el
/// banco existe para medir si el código funciona, y para eso hay que ejecutarlo.
const PRUEBAS_OCULTAS_ACTIVAS_POR_DEFECTO: bool = true;
/// En Linux, con las carpetas de los sockets tapadas, el código del modelo puede crear sockets UNIX
/// salvo que se apague: Programator tiene que funcionar sin configurar nada, y sin
/// ellos fallan el `multiprocessing.Pool`, el `ProcessPoolExecutor` y el `Manager` de Python 3.14
/// (medido el 18/12/2026 en una máquina de pruebas con Ubuntu 26.04.1, Linux 7.0 y Python 3.14.4).
/// Sin tapas, o con alguna carpeta de los sockets sin tapar, el filtro los niega siempre, valga lo
/// que valga.
pub const PERMITIR_SOCKETS_UNIX_CON_TAPAS_POR_DEFECTO: bool = true;
/// La clave de `[comprobacion_local]` que enciende o apaga las pruebas ocultas, para los mensajes
/// que dicen cómo apagarlas.
pub const CLAVE_ACTIVA: &str = "activa";

/// Las variables de entorno que llevan cachés y temporales a la carpeta de la tanda. Cada una,
/// con la herramienta que, sin ella, escribiría en el perfil del usuario.
///
/// Lo que se compila no se desvía: `target/` de cargo y `__pycache__` de Python caen ya dentro de
/// la copia de cada entrega, que se borra con `comprobacion/`. Llevarlos a una carpeta común
/// mezcló entregas en una máquina Windows de pruebas (12/11/2026): cargo reconoce dos copias del mismo paquete como
/// iguales, y `fs::copy` en Windows conserva la fecha del fuente, así que la semilla 44 de E03
/// heredó lo compilado para la 43. `PYTHONPYCACHEPREFIX`, además, repite la ruta entera del
/// fuente bajo el prefijo y pasó de los 260 caracteres de Windows.
const VARIABLES_POR_DEFECTO: [(&str, &str); 20] = [
    // La configuración que se guarda por usuario en Windows: dotnet dejó %APPDATA%\NuGet\NuGet.Config
    // en una máquina Windows de pruebas aun con las variables de NuGet desviadas (12/11/2026). En Linux no se usa.
    ("APPDATA", "{cache}/appdata"),
    // Temporales de compiladores y herramientas: TEMP y TMP en Windows, TMPDIR en Linux.
    ("TEMP", "{cache}/tmp"),
    ("TMP", "{cache}/tmp"),
    ("TMPDIR", "{cache}/tmp"),
    // npm guarda los paquetes descargados en %LOCALAPPDATA%\npm-cache o ~/.npm.
    ("npm_config_cache", "{cache}/npm"),
    // dotnet guarda los paquetes de NuGet en ~/.nuget/packages y su estado en ~/.dotnet.
    // Los paquetes que restaura `[preparar]` y lee después `dotnet build --no-restore`.
    ("NUGET_PACKAGES", "{cache_de_preparar}/nuget"),
    ("DOTNET_CLI_HOME", "{cache}/dotnet"),
    // Sin esto, el primer `dotnet` escribe su bienvenida y su telemetría en el perfil.
    ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
    ("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1"),
    ("DOTNET_NOLOGO", "1"),
    // Sin esto, cada `dotnet` con un `DOTNET_CLI_HOME` nuevo, que es cada entrega, añade su
    // carpeta de herramientas al PATH del usuario, guardado en el registro, y no lo quita nunca:
    // medido el 20/12/2026 en una máquina Windows de pruebas, 169 carpetas de tandas ya borradas
    // y 22 276 caracteres, y con tanto PATH `npx` ya no encontraba `tsc` en E04. Y el primer
    // `dotnet` crearía además un certificado de ASP.NET Core en el almacén del usuario.
    // https://learn.microsoft.com/dotnet/core/tools/dotnet-environment-variables
    ("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false"),
    ("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false"),
    // Sin esto, `dotnet build` pregunta a api.nuget.org si hay workloads nuevos, aunque vaya con
    // `--no-restore`: en una máquina Windows de pruebas (12/11/2026) contó como intento de red del código de E06.
    ("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "true"),
    // cargo descarga el registro de paquetes en ~/.cargo/registry: lo que baja `cargo fetch` en
    // `[preparar]` lo lee después `cargo build --offline`.
    ("CARGO_HOME", "{cache_de_preparar}/cargo-home"),
    // pip guarda su caché en el perfil.
    ("PIP_CACHE_DIR", "{cache}/pip"),
    // Python en Windows escribe por una tubería en la página de códigos del sistema, no en UTF-8,
    // y lo observado con tildes ya no casa con la «esperada» de la ficha, que es UTF-8: la
    // referencia de E05 sacaba 6 de 9 en una máquina Windows de pruebas (auditoría del
    // 19/12/2026). Con esto, Python usa UTF-8 en sus salidas y al leer ficheros
    // (https://docs.python.org/3/using/cmdline.html#envvar-PYTHONUTF8).
    ("PYTHONUTF8", "1"),
    // npm escribe también su registro de errores en la caché; con esto queda en la de la tanda.
    ("npm_config_logs_dir", "{cache}/npm-logs"),
    // Sin esto, cualquier `npm`, también `npm --version` al mirar las herramientas, pregunta al
    // registro si hay una versión nueva: una conexión que no hace falta.
    ("npm_config_update_notifier", "false"),
    // Puestas vacías, apagan sccache. Si el sistema compila con él, el código de una entrega no
    // puede pasar por él: compartiría lo compilado entre entregas, como la carpeta común de cargo,
    // y en Linux, sin red, ni siquiera llega a su servidor. En una máquina Linux de pruebas (12/11/2026) la
    // semilla 43 de E03 salió «no compila» por eso. Quitarlas no basta: cargo encuentra el
    // `rustc-wrapper` en el `.cargo/config.toml` de una carpeta superior a la de la tanda.
    ("RUSTC_WRAPPER", MARCADOR_VACIO),
    ("CARGO_BUILD_RUSTC_WRAPPER", MARCADOR_VACIO),
];

/// Las que solo hacen falta en Linux. .NET guarda su almacén de certificados en
/// `$HOME/.dotnet/corefx`, sin otra variable que lo desvíe: en una máquina Linux de pruebas (12/11/2026) quedó
/// ese rastro. Con `HOME` en la tanda, todo lo que va al perfil se queda dentro; y rustup, que
/// busca sus toolchains en `$HOME/.rustup`, recibe la ruta de verdad. Esa cita `{HOME}` del
/// sistema, así que no se pone si el sistema ya tiene su propio `RUSTUP_HOME`. En Windows no hacen
/// falta: allí .NET y rustup usan el perfil, no `HOME`, y `APPDATA` ya va a la tanda.
#[cfg(not(windows))]
const VARIABLES_DE_LA_PLATAFORMA: [(&str, &str); 2] =
    [("HOME", "{cache}/home"), ("RUSTUP_HOME", "{HOME}/.rustup")];
#[cfg(windows)]
const VARIABLES_DE_LA_PLATAFORMA: [(&str, &str); 0] = [];

/// El proxy al que se manda la red del encargo: la trampa, en el bucle local. `{proxy}` es su
/// puerto, que se elige al abrirla.
const PROXY_TRAMPA: &str = "http://127.0.0.1:{proxy}";

/// Lo que nunca pasa por el proxy: este mismo equipo, por nombre y por dirección.
const LOCALES_SIN_PROXY: &str = "127.0.0.1,localhost,::1";

/// Las variables que cortan las descargas: el código del modelo no tiene nada que bajar, y un
/// intento de hacerlo es lo que el detector de red quiere ver.
const VARIABLES_DE_RED_POR_DEFECTO: [(&str, &str); 11] = [
    // Primero, los gestores de paquetes, que así ni lo intentan.
    ("CARGO_NET_OFFLINE", "true"),
    ("PIP_NO_INDEX", "1"),
    ("npm_config_offline", "true"),
    // Y lo que respete el proxy va a la trampa, que anota el destino y corta. curl solo lee
    // `http_proxy` en minúsculas; en Windows da igual, porque las variables no distinguen.
    ("HTTP_PROXY", PROXY_TRAMPA),
    ("HTTPS_PROXY", PROXY_TRAMPA),
    ("ALL_PROXY", PROXY_TRAMPA),
    ("http_proxy", PROXY_TRAMPA),
    ("https_proxy", PROXY_TRAMPA),
    ("all_proxy", PROXY_TRAMPA),
    // Lo de este mismo equipo no va al proxy: las pruebas de un encargo con red levantan su
    // servidor en 127.0.0.1, y con el proxy puesto su cliente acababa en la trampa
    // (máquina Linux de pruebas, 12/11/2026, que tuvo que saltárselo a mano).
    ("NO_PROXY", LOCALES_SIN_PROXY),
    ("no_proxy", LOCALES_SIN_PROXY),
];

/// Donde escriben esas herramientas cuando nadie las redirige, para mirar si quedó rastro.
#[cfg(windows)]
const VIGILAR_POR_DEFECTO: [&str; 6] = [
    "{LOCALAPPDATA}/npm-cache",
    "{USERPROFILE}/.nuget/packages",
    "{USERPROFILE}/.dotnet",
    "{APPDATA}/NuGet",
    "{USERPROFILE}/.cargo/registry",
    "{LOCALAPPDATA}/pip/cache",
];
#[cfg(not(windows))]
const VIGILAR_POR_DEFECTO: [&str; 6] = [
    "{HOME}/.npm",
    "{HOME}/.nuget/packages",
    "{HOME}/.dotnet",
    // El NuGet.Config de dotnet en Linux, el equivalente de %APPDATA%\NuGet.
    "{HOME}/.config/NuGet",
    "{HOME}/.cargo/registry",
    "{HOME}/.cache/pip",
];

/// Cómo se aísla cada orden de las fichas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aislamiento {
    /// Windows: un AppContainer por carpeta de trabajo, sin red y sin leer lo que no se le
    /// concede; integridad baja, que no puede escribir fuera de `comprobacion/`, y un Job que
    /// limita procesos y memoria y mata el árbol entero. El nombre se conserva por compatibilidad.
    IntegridadBaja,
    /// Linux: un espacio de nombres de usuario y de red nuevos, sin red.
    EspacioDeNombres,
    /// Sin aislar: el código del modelo corre con todos los permisos del usuario.
    Ninguno,
}

impl Aislamiento {
    /// Todas las maneras, para reconocer un nombre guardado.
    const TODOS: [Self; 3] = [Self::IntegridadBaja, Self::EspacioDeNombres, Self::Ninguno];

    /// La manera que se guardó con `nombre`, o `None` si es otra cosa.
    pub fn desde_nombre(nombre: &str) -> Option<Self> {
        Self::TODOS
            .into_iter()
            .find(|manera| manera.nombre() == nombre)
    }

    /// Como se escribe en `banco.toml` y se guarda en la tanda.
    pub fn nombre(self) -> &'static str {
        match self {
            Self::IntegridadBaja => "integridad_baja",
            Self::EspacioDeNombres => "espacio_de_nombres",
            Self::Ninguno => "ninguno",
        }
    }

    /// El sistema donde tiene sentido, como lo llama `std::env::consts::OS`; `None` en todos.
    fn sistema_donde_funciona(self) -> Option<&'static str> {
        match self {
            Self::IntegridadBaja => Some("windows"),
            Self::EspacioDeNombres => Some("linux"),
            Self::Ninguno => None,
        }
    }
}

/// El aislamiento de cada plataforma.
#[cfg(windows)]
const AISLAMIENTO_POR_DEFECTO: Aislamiento = Aislamiento::IntegridadBaja;
#[cfg(target_os = "linux")]
const AISLAMIENTO_POR_DEFECTO: Aislamiento = Aislamiento::EspacioDeNombres;
#[cfg(not(any(windows, target_os = "linux")))]
const AISLAMIENTO_POR_DEFECTO: Aislamiento = Aislamiento::Ninguno;
/// Procesos a la vez dentro del Job. Una comprobación lanza bash, cargo o dotnet y sus
/// compiladores en paralelo, unas decenas como mucho; 64 deja trabajar y para una bomba de
/// procesos.
const PROCESOS_MAXIMOS_POR_DEFECTO: u32 = 64;
/// Memoria de todo el Job, en MiB. `dotnet build`, lo más pesado del banco, no llega a 2 GiB; 8 GiB
/// dejan holgura y paran un programa desbocado antes de que se coma el equipo. En Linux es el tope
/// de todos los procesos juntos del código del modelo, en su grupo de control, y además el de cada
/// uno (`aislamiento_linux::procesos`).
const MEMORIA_MAXIMA_MIB_POR_DEFECTO: u64 = 8192;
/// Tareas (hilos) a la vez del código del modelo en Linux, contando todos sus procesos, en su grupo
/// de control (`pids.max`), donde el núcleo cuenta cada hilo: «Note that PIDs used in this
/// controller refer to TIDs, process IDs as used by the kernel.» (la documentación de cgroup v2,
/// <https://docs.kernel.org/admin-guide/cgroup-v2.html>), y un compilador usa muchos: `cargo` y
/// `rustc` lanzan uno por núcleo y por tarea, varios cientos en un equipo de 64 núcleos. 4096
/// deja trabajar a esos equipos y para una bomba de procesos muy por debajo del máximo del sistema
/// (24928 procesos por usuario en la máquina Linux de pruebas de 10 GiB, 17/12/2026).
const HILOS_MAXIMOS_POR_DEFECTO: u64 = 4096;
/// De lo libre de la cuota de procesos de tu usuario en Linux, la parte que se deja al código del
/// modelo: `1 / 2`, la mitad. La otra mitad se queda para tus programas mientras corre. Decisión de
/// diseño de la 1.7.0: los dos lados reciben lo mismo, y con la cuota del caso medido (628) los 450
/// procesos de fuera ya no fallan si lo de dentro no pasa de la mitad de lo libre
/// (`banco::comprobacion::cuota_de_procesos`).
const DIVISOR_DE_LO_LIBRE_POR_DEFECTO: u64 = 2;
/// Las tareas por debajo de las cuales el código va con un aviso en Linux, o no se lanza si se exige
/// el aislamiento completo: con menos, un `cargo test`
/// o una compilación con varios trabajos no arrancan. Es el mismo número que el tope de procesos de
/// fábrica del Job de Windows ([`PROCESOS_MAXIMOS_POR_DEFECTO`]), para que los dos sistemas pidan
/// lo mismo.
const TAREAS_MINIMAS_DEL_CODIGO_POR_DEFECTO: u64 = PROCESOS_MAXIMOS_POR_DEFECTO as u64;
/// El marcador del tope de tareas en [`GRUPO_DE_CONTROL_POR_DEFECTO`]: se cambia por
/// `hilos_maximos`.
pub const MARCADOR_TAREAS_DEL_GRUPO: &str = "{hilos_maximos}";
/// El marcador del tope de memoria, en MiB: se cambia por `memoria_maxima_mib`.
pub const MARCADOR_MEMORIA_DEL_GRUPO: &str = "{memoria_maxima_mib}";
/// Lo que se antepone al envoltorio en Linux para que todos los procesos del código del modelo
/// juntos tengan un tope de tareas y uno de memoria, como el Job de Windows: un grupo de control
/// (cgroup v2) de systemd, que se crea sin privilegios donde el sistema lo delega al usuario (en
/// la máquina Linux de pruebas, Ubuntu 26.04 con systemd 259, `user@.service` delega `cpu`,
/// `memory` y `pids`, 17/12/2026). De systemd-run(1),
/// <https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html>:
///
/// - `--user`: «Talk to the service manager of the calling user, rather than the service manager
///   of the system.»;
/// - `--scope`: «Create a transient .scope unit instead of the default transient .service unit»,
///   y «If a command is run as transient scope unit, it will be executed by systemd-run itself as
///   parent process and will thus inherit the execution environment of the caller.» (medido: la
///   orden conserva el número de proceso, así que el vigía, el corte del árbol y el reenvío del
///   Ctrl+C siguen igual);
/// - `--collect`: «Unload the transient unit after it completed, even if it failed.»;
/// - `--expand-environment=no`: sin ella, «environment variables specified as "${VARIABLE}" will
///   be expanded», y systemd-run cambiaba los `$` de la orden («Added in version 254»: con un
///   systemd anterior, la opción no existe, systemd-run falla, y la orden va sin grupo, con aviso);
/// - `TasksMax` («Specify the maximum number of tasks that may be created in the unit.») y
///   `MemoryMax` («Specify the absolute limit on memory usage of the executed processes in this
///   unit.»), los topes, y `MemorySwapMax=0` («Specify the absolute limit on swap usage of the
///   executed processes in this unit.»), para que lo que no cabe en la memoria no se vaya a la de
///   intercambio (systemd.resource-control(5),
///   <https://www.freedesktop.org/software/systemd/man/latest/systemd.resource-control.html>).
///
/// Con `MemoryMax`, si el conjunto pasa del tope, el núcleo mata procesos del grupo; medido: cuatro
/// procesos de 200 MiB con 256 MiB de tope no terminan, y con 1024 MiB sí.
#[cfg(target_os = "linux")]
const GRUPO_DE_CONTROL_POR_DEFECTO: [&str; 9] = [
    "systemd-run",
    "--user",
    "--scope",
    "--quiet",
    "--collect",
    "--expand-environment=no",
    "--property=TasksMax={hilos_maximos}",
    "--property=MemoryMax={memoria_maxima_mib}M",
    "--property=MemorySwapMax=0",
];
/// Fuera de Linux no hay grupo: en Windows, los topes los pone el Job.
#[cfg(not(target_os = "linux"))]
const GRUPO_DE_CONTROL_POR_DEFECTO: [&str; 0] = [];
/// Lo que puede ocupar cada carpeta tapada en Linux, en MiB. Son `tmpfs`, que viven en la memoria:
/// sin tope, cada una podría llenar la mitad de la RAM («The default, when neither size nor
/// nr_blocks is specified, is size=50%.», tmpfs(5), <https://man7.org/linux/man-pages/man5/tmpfs.5.html>). Ahí solo dejan algo los
/// sockets y lo que el código escriba a propósito en `/tmp` o `/dev/shm`: sus temporales van a la
/// carpeta de cachés de la tanda (`TMPDIR`), en el disco. 512 MiB sobran para eso.
const TAMANO_DE_LAS_TAPADAS_MIB_POR_DEFECTO: u64 = 512;
/// Lo que pueden ocupar en el disco, en MiB, la carpeta de comprobación del banco o la de una
/// preparación, con sus cachés, mientras corre una orden del código del modelo
/// (`banco::comprobacion::tope_de_disco`). La compilación de depuración de Programator entero, sus
/// pruebas y sus dependencias, mucho más que cualquier encargo del banco, ocupa 3154 MiB en una
/// máquina Linux de pruebas (`du -sm` del directorio `target`, 19/12/2026): 20 GiB dejan holgura y paran
/// a un programa que escribe sin fin antes de llenar el disco.
const DISCO_MAXIMO_MIB_POR_DEFECTO: u64 = 20 * 1024;
/// Las variables de entorno de quien usa Programator que reciben, además de las de comprobación,
/// las órdenes aisladas del código del modelo en Windows. Ninguna lleva secretos: dicen dónde está
/// el sistema y sus programas. Las herramientas las usan para encontrar lo instalado
/// (`ProgramFiles` y compañía, la carpeta de Windows), los datos de todos los usuarios
/// (`ProgramData`) y cuántos procesadores hay. En Linux no existen y no pasan. Fuentes de Microsoft:
///
/// - `SystemDrive`, `windir`, `ProgramFiles`, `ProgramFiles(x86)`, `CommonProgramFiles` y
///   `CommonProgramFiles(x86)`: la lista de variables de USMT,
///   <https://learn.microsoft.com/en-us/windows/deployment/usmt/usmt-recognized-environment-variables>
///   (por ejemplo, SYSTEMDRIVE: «The drive that holds the Windows folder.»);
/// - `ProgramW6432` y `PROCESSOR_ARCHITECTURE`: las que pone WOW64 a cada proceso (la tabla de
///   «Environment Variables», con «PROCESSOR_ARCHITECTURE=AMD64» y «ProgramW6432=%ProgramFiles%»),
///   <https://learn.microsoft.com/en-us/windows/win32/winprog64/wow64-implementation-details>;
/// - `ProgramData`: la ruta de FOLDERID_ProgramData, «%ALLUSERSPROFILE% (%ProgramData%,
///   %SystemDrive%\ProgramData)», <https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid>;
/// - `NUMBER_OF_PROCESSORS`: «The %NUMBER_OF_PROCESSORS% environment variable reflects the number
///   of processors in the assigned processor group for a process»,
///   <https://learn.microsoft.com/en-us/troubleshoot/windows-server/setup-upgrade-and-drivers/number-of-processors-environment-variable-show-incorrect-values>;
/// - `OS`: no se encontró una página de Microsoft que la documente; está en el entorno de todo
///   proceso de Windows con el valor `Windows_NT` (medido en la máquina Windows de pruebas), y la
///   usan guiones y herramientas de compilación para saber que corren en Windows.
const VARIABLES_DEL_SISTEMA_WINDOWS: [&str; 11] = [
    "SystemDrive",
    "windir",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "ProgramData",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];
/// Las que reciben además las órdenes que preparan y descargan con red (el `[preparar]` de las
/// fichas): el proxy de quien usa Programator, con el que se sale a la red, y dónde están sus
/// certificados. Las credenciales de un registro privado no van de fábrica, porque son secretos:
/// quien las necesite las añade aquí.
const VARIABLES_HEREDADAS_PARA_PREPARAR_POR_DEFECTO: [&str; 10] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];
/// La orden que mete cada orden de las fichas en un espacio de nombres sin red, en Linux: el
/// `unshare` de util-linux, que traen todas las distribuciones. El espacio nace con `lo` apagada, y
/// entonces ni `127.0.0.1` funciona (máquina Linux de pruebas, 12/11/2026): las pruebas de un encargo con
/// red usan un servidor ahí. Se enciende antes de la orden, y si no se puede, el envoltorio falla
/// y se dice al empezar, en vez de fallar cada prueba por su lado.
///
/// La ruta por defecto hacia `lo` es para que un intento de conexión hacia fuera quede a la vista:
/// sin ella, `connect` falla al instante y no deja rastro; con ella, queda en SYN_SENT (o el UDP,
/// conectado) en la tabla del espacio, donde lo ve el lanzador (medido en Ubuntu 26.04,
/// 28/11/2026). El paquete vuelve por `lo` y se descarta: no sale.
///
/// Además, un espacio de procesos propio con su `/proc` (`aislamiento_linux::procesos`): «--pid:
/// Create a new PID namespace», «--fork: Fork the specified program as a child process of unshare
/// rather than running it directly. This is useful when creating a new PID namespace»,
/// «--mount-proc: Just before running the program, mount the proc filesystem» y «--kill-child:
/// When unshare terminates, have signame be sent to the forked child process. Combined with --pid
/// this allows for an easy and reliable killing of the entire process tree below unshare»
/// (unshare(1), <https://man7.org/linux/man-pages/man1/unshare.1.html>). `sh` lanza el ayudante
/// sin `exec`: así queda él como primer proceso del espacio, que no atiende las señales para las
/// que no tiene manejador, y la orden recibe el Ctrl+C reenviado como siempre.
///
/// Y un espacio IPC propio (`aislamiento_linux::procesos`): de `--ipc`, «Create a new IPC namespace.»
/// (la misma página), para que el código no alcance la memoria compartida, las colas ni los
/// semáforos de System V de los programas del usuario.
const ENVOLTORIO_POR_DEFECTO: [&str; 14] = [
    "unshare",
    "--user",
    "--map-root-user",
    "--net",
    "--pid",
    "--fork",
    "--kill-child",
    "--mount-proc",
    "--ipc",
    "--",
    "sh",
    "-c",
    r#"ip link set lo up && ip route add default dev lo && "$@""#,
    "envoltorio",
];
/// El envoltorio que se prueba, en Linux, si el de `envoltorio` no funciona en este equipo: el de
/// bwrap del ejemplo de la configuración, con la marca de las tapas (`{tapar_con_bwrap}`,
/// `aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP`). Ubuntu 24.04 y posteriores no dejan a los
/// usuarios normales crear espacios de nombres con `unshare`, pero bwrap trae su propio permiso de
/// AppArmor: en una máquina Ubuntu de pruebas con `kernel.apparmor_restrict_unprivileged_userns=1`,
/// con él el código quedó sin red, con sus carpetas tapadas, su espacio de procesos e IPC y lo
/// demás de solo lectura, sin ninguna carencia (18/12/2026). Sin bwrap instalado, no funciona y se
/// sigue como antes.
const ENVOLTORIO_DE_RESPALDO_POR_DEFECTO: [&str; 10] = [
    "bwrap",
    "--ro-bind",
    "/",
    "/",
    "--dev",
    "/dev",
    "--unshare-net",
    "--die-with-parent",
    "{tapar_con_bwrap}",
    "--",
];
/// Lo que el código del modelo puede leer y ejecutar en Linux, con `espacio_de_nombres`: lo que
/// necesitan el intérprete, las toolchains y las bibliotecas del sistema para ejecutarse, y nada
/// del perfil del usuario salvo las toolchains que se instalan en él. Las rutas que no existen se
/// saltan. `{HOME}` es la carpeta personal de verdad, no la de la tanda.
///
/// - `/usr`, y `/bin`, `/sbin`, `/lib`, `/lib32`, `/lib64` y `/libx32`, que en las distribuciones
///   con `/usr` fusionado son enlaces a `/usr` (en la máquina Linux de pruebas, Ubuntu 26.04,
///   17/12/2026) y en las demás llevan las bibliotecas y los programas básicos;
/// - `/etc`, con `ld.so.cache`, `passwd`, los certificados y las alternativas de los programas;
/// - `/opt`, donde se instalan a mano Node, .NET y otras toolchains;
/// - `/proc` y `/sys`: bash, rustc y Python leen `/proc/self` y el número de procesadores; lo de
///   otros procesos de fuera lo guarda además Landlock, que no deja a un proceso aislado mirar
///   («ptrace») a uno que no lo está (<https://docs.kernel.org/userspace-api/landlock.html>);
/// - `/dev/random` y `/dev/urandom`, para los números al azar, y nada más de `/dev`;
/// - las toolchains del perfil: rustup (`.rustup` y los lanzadores de `.cargo/bin`), .NET
///   (`.dotnet`), nvm (`.nvm`) y lo instalado con `pip --user` (`.local/bin` y `.local/lib`).
#[cfg(not(windows))]
const LECTURA_DEL_CODIGO_POR_DEFECTO: [&str; 24] = [
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/etc",
    "/opt",
    "/proc",
    "/sys",
    "/dev/random",
    "/dev/urandom",
    "{HOME}/.rustup",
    "{HOME}/.cargo/bin",
    "{HOME}/.dotnet",
    "{HOME}/.nvm",
    "{HOME}/.local/bin",
    "{HOME}/.local/lib",
    // Las toolchains de pyenv, donde las deja su instalador.
    "{HOME}/.pyenv",
    // La configuración de cargo de tu usuario: «$CARGO_HOME/config.toml which defaults to: [...]
    // Unix: $HOME/.cargo/config.toml», y también sin la extensión
    // (<https://doc.rust-lang.org/cargo/reference/config.html>, «Hierarchical structure»). Solo
    // esos ficheros, no la carpeta.
    "{CARGO_HOME}/config.toml",
    "{CARGO_HOME}/config",
    "{HOME}/.cargo/config.toml",
    "{HOME}/.cargo/config",
];
/// En Windows, lo que pueden leer y ejecutar los AppContainer en que corre el código del modelo,
/// además de lo que Windows ya deja leer a todos los paquetes de aplicaciones (`C:\Windows`,
/// `C:\Program Files`): las herramientas que se instalan en la carpeta del usuario. Los
/// toolchains de rustup («RUSTUP_HOME (default: ~/.rustup or %USERPROFILE%/.rustup)»,
/// <https://rust-lang.github.io/rustup/environment-variables.html>) y sus programas («On Unix it is
/// located at $HOME/.cargo/bin and on Windows at %USERPROFILE%\.cargo\bin»,
/// <https://rust-lang.github.io/rustup/installation/index.html>), y Python instalado solo para
/// el usuario, que va a `%LOCALAPPDATA%\Programs\Python\PythonXY`
/// (<https://docs.python.org/3/using/windows.html>, «Installing without UI»: la carpeta por
/// defecto de `DefaultJustForMeTargetDir`). Y lo que rustc necesita para encontrar el enlazador de
/// MSVC: lo busca con el API de configuración de Visual Studio («The Setup Configuration API
/// provides interfaces for developers who want to build their own utilities for interrogating
/// Visual Studio instances»,
/// <https://learn.microsoft.com/en-us/visualstudio/install/tools-for-managing-visual-studio-instances>),
/// cuya biblioteca está en `%ProgramData%\Microsoft\VisualStudio\Setup` y que lee las
/// instalaciones de `Packages\_Instances`; las dos, legibles por todos los usuarios pero no por
/// los paquetes de aplicaciones. Sin ellas, «linker `link.exe` not found» (medido en una máquina
/// Windows de pruebas el 17/12/2026: la ruta del registro `InprocServer32` del API y las
/// instancias). Se conceden a la capacidad de Programator una vez y se quedan
/// (`aislamiento_windows::preparada`).
#[cfg(windows)]
const LECTURA_DEL_CODIGO_POR_DEFECTO: [&str; 7] = [
    "{RUSTUP_HOME}",
    "{USERPROFILE}/.rustup",
    "{CARGO_HOME}/bin",
    "{USERPROFILE}/.cargo/bin",
    "{LOCALAPPDATA}/Programs/Python",
    "{ProgramData}/Microsoft/VisualStudio/Setup",
    "{ProgramData}/Microsoft/VisualStudio/Packages/_Instances",
];
/// Los ficheros que el código del modelo puede leer en cada carpeta que contiene a la de su orden
/// (`aislamiento::antepasados`): los que cargo busca subiendo de carpeta. Su configuración, «in
/// the current directory and all parent directories», también sin la extensión
/// (<https://doc.rust-lang.org/cargo/reference/config.html>, «Hierarchical structure»), y el
/// `Cargo.toml` del workspace: «Cargo will automatically search the parent directories for a
/// `Cargo.toml` file with a `[workspace]` definition»
/// (<https://doc.rust-lang.org/cargo/reference/workspaces.html>, «The `members` and `exclude` fields»).
const FICHEROS_DE_LOS_ANTEPASADOS_POR_DEFECTO: [&str; 3] =
    ["Cargo.toml", ".cargo/config.toml", ".cargo/config"];
/// Lo que el código del modelo puede escribir en Linux además de su carpeta de trabajo y la de
/// cachés: los dispositivos a los que las órdenes mandan lo que no quieren (`> /dev/null`), que no
/// guardan nada.
#[cfg(not(windows))]
const ESCRITURA_DEL_CODIGO_POR_DEFECTO: [&str; 3] = ["/dev/null", "/dev/zero", "/dev/full"];
#[cfg(windows)]
const ESCRITURA_DEL_CODIGO_POR_DEFECTO: [&str; 0] = [];
/// Las carpetas que se tapan al código del modelo en Linux con una vacía: las de los sockets del
/// equipo (`aislamiento_linux::sockets::CARPETAS_DE_LOS_SOCKETS`, que cuenta por qué cada una).
#[cfg(not(windows))]
const CARPETAS_TAPADAS_POR_DEFECTO: [&str; 8] =
    crate::aislamiento_linux::sockets::CARPETAS_DE_LOS_SOCKETS;
/// En Windows no se tapa nada: aísla la integridad baja.
#[cfg(windows)]
const CARPETAS_TAPADAS_POR_DEFECTO: [&str; 0] = [];
/// Cada cuánto se mira la tabla de conexiones: en cada latido de la espera de `orden_acotada`, que
/// es lo más a menudo que se puede. Con 100 no se vio un `curl` directo en una máquina
/// Windows de pruebas (12/11/2026); la tabla sí ve una conexión que dura. Una más breve que esto
/// puede no verse.
const VIGILAR_RED_CADA_MS_POR_DEFECTO: u64 = 50;
/// Programas que lanzan las herramientas por su cuenta y se conectan fuera sin que el código del
/// modelo lo pida. `vctip.exe` es la telemetría del enlazador de MSVC, que `rustc` usa en Windows:
/// en una máquina Windows de pruebas (12/11/2026) hizo perder la nota a una entrega de E03 que compila en cuatro de
/// nueve tandas, siempre hacia Akamai.
const PROGRAMAS_DEL_SISTEMA_POR_DEFECTO: [&str; 1] = ["vctip.exe"];

/// Cuántos niveles se miran dentro de cada carpeta vigilada. Con uno solo no se veía lo que npm
/// añade dentro de subcarpetas que ya existían; cuatro llegan a los paquetes de las cachés de
/// npm, NuGet y cargo.
const PROFUNDIDAD_RASTRO_POR_DEFECTO: usize = 4;
/// Las entradas que se miran como mucho por carpeta. Una caché de NuGet con unos cientos de
/// paquetes no llega a 20000 entradas a cuatro niveles; pasado eso, recorrerla tardaría más que
/// la comprobación y se dice que no se vigiló entera.
const ENTRADAS_MAXIMAS_RASTRO_POR_DEFECTO: usize = 20_000;

/// El temporal del sistema, que también usan otros programas: lo que aparezca ahí se dice como
/// «puede ser de otro programa».
#[cfg(windows)]
const TEMPORALES_DEL_SISTEMA_POR_DEFECTO: [&str; 1] = ["{TEMP}"];
#[cfg(not(windows))]
const TEMPORALES_DEL_SISTEMA_POR_DEFECTO: [&str; 1] = ["/tmp"];

/// El contenido de `[comprobacion_local]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComprobacionLocal {
    /// Si se ejecutan las pruebas ocultas. Con `false` no se ejecuta código del modelo en este
    /// equipo: el modelo escribe igual, y lo que se puntúa ejecutando sale «no evaluado».
    #[serde(default = "activa_por_defecto")]
    pub activa: bool,
    /// La shell con que se lanza cada orden de las fichas, seguida de la orden como último
    /// argumento. Sin escribir, la de por defecto; en Windows, si no está en su sitio, se busca
    /// junto a `git.exe` (`banco::comprobacion::interprete`).
    #[serde(default)]
    pub interprete: Option<Vec<String>>,
    /// La carpeta, relativa a la del banco, donde se copia Git para comprobar con
    /// `integridad_baja`. Vacía, no se copia y se usa el intérprete tal cual.
    #[serde(default = "copia_del_interprete_por_defecto")]
    pub copia_del_interprete: String,
    #[serde(default = "tiempo_maximo_comprobacion_por_defecto")]
    pub tiempo_maximo_comprobacion_segundos: u64,
    /// Los programas que las fichas llaman por su nombre de Linux, y cómo se llaman aquí
    /// (`python3 = "python"`).
    #[serde(default)]
    pub nombres: BTreeMap<String, String>,
    /// La orden que comprueba cada herramienta. Las de serie que no se escriban toman el valor de
    /// [`orden_de_herramienta_por_defecto`]; una que no sea de serie, como `php`, se añade aquí.
    #[serde(default)]
    pub herramientas: BTreeMap<Herramienta, String>,
    /// Las variables de entorno que cambian respecto a [`VARIABLES_POR_DEFECTO`]. Un valor vacío
    /// quita esa variable. Van a todas las órdenes, también a la preparación de las fichas.
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
    /// Las que cambian respecto a [`VARIABLES_DE_RED_POR_DEFECTO`]: solo van a las órdenes que
    /// ejecutan el código del modelo, no a la preparación, que descarga con red. Mandan sobre
    /// `variables`.
    #[serde(default)]
    pub variables_de_red: BTreeMap<String, String>,
    /// Las carpetas donde mirar el rastro, con las variables del entorno entre llaves.
    #[serde(default = "vigilar_por_defecto")]
    pub vigilar: Vec<String>,
    #[serde(default = "temporales_del_sistema_por_defecto")]
    pub temporales_del_sistema: Vec<String>,
    /// Cuántos niveles se miran dentro de cada carpeta vigilada.
    #[serde(default = "profundidad_rastro_por_defecto")]
    pub profundidad_rastro: usize,
    /// Cuántas entradas como mucho por carpeta vigilada.
    #[serde(default = "entradas_maximas_rastro_por_defecto")]
    pub entradas_maximas_rastro: usize,
    #[serde(default = "aislamiento_por_defecto")]
    pub aislamiento: Aislamiento,
    /// Procesos a la vez dentro del Job (Windows).
    #[serde(default = "procesos_maximos_por_defecto")]
    pub procesos_maximos: u32,
    /// Memoria de todo el Job, en MiB (Windows); en Linux, la de todos los procesos del código del
    /// modelo juntos, en su grupo de control (`grupo_de_control`), y además la de cada uno
    /// (`RLIMIT_DATA`).
    #[serde(default = "memoria_maxima_mib_por_defecto")]
    pub memoria_maxima_mib: u64,
    /// Tareas (hilos) a la vez del código del modelo, contando todos sus procesos (Linux, en su
    /// grupo de control).
    #[serde(default = "hilos_maximos_por_defecto")]
    pub hilos_maximos: u64,
    /// De lo libre de la cuota de procesos de tu usuario (Linux), el código se queda con
    /// `1 / divisor_de_lo_libre`; el resto, para tus programas.
    #[serde(default = "divisor_de_lo_libre_por_defecto")]
    pub divisor_de_lo_libre: u64,
    /// Si la parte del código no llega a estas tareas (o a `hilos_maximos`, si es menor), se
    /// lanza con la parte que haya y se avisa; con `exigir_aislamiento_completo`, no se lanza
    /// (Linux).
    #[serde(default = "tareas_minimas_del_codigo_por_defecto")]
    pub tareas_minimas_del_codigo: u64,
    /// Lo que puede ocupar cada carpeta tapada, en MiB (Linux).
    #[serde(default = "tamano_de_las_tapadas_mib_por_defecto")]
    pub tamano_de_las_tapadas_mib: u64,
    /// Lo que pueden ocupar en el disco, en MiB, la carpeta de comprobación y sus cachés mientras
    /// corre una orden del código del modelo: si pasa, la orden se corta.
    #[serde(default = "disco_maximo_mib_por_defecto")]
    pub disco_maximo_mib: u64,
    /// Lo más que se guarda de cada salida de una orden del código del modelo, en MiB: los
    /// últimos; lo de antes se descarta y se dice. Sin tope, el código hacía crecer la memoria de
    /// Programator escribiendo sin parar.
    #[serde(default = "salida_maxima_mib_por_defecto")]
    pub salida_maxima_mib: u64,
    /// Las únicas variables de entorno de quien usa Programator que recibe el código del modelo
    /// aislado; encima van las de `variables` y `variables_de_red`. Lo demás no le llega: ni un
    /// `GH_TOKEN` ni una clave de nube. Por defecto, las del comprobador
    /// (`config::VARIABLES_DEL_COMPROBADOR_POR_DEFECTO`) y, en Windows, las del sistema
    /// ([`VARIABLES_DEL_SISTEMA_WINDOWS`]).
    #[serde(default = "variables_heredadas_por_defecto")]
    pub variables_heredadas: Vec<String>,
    /// Las que reciben además las órdenes que preparan con red, el `[preparar]` de las fichas.
    /// Por defecto, el proxy y los certificados
    /// ([`VARIABLES_HEREDADAS_PARA_PREPARAR_POR_DEFECTO`]).
    #[serde(default = "variables_heredadas_para_preparar_por_defecto")]
    pub variables_heredadas_para_preparar: Vec<String>,
    /// Lo que se antepone a cada orden con `espacio_de_nombres` (Linux).
    #[serde(default = "envoltorio_por_defecto")]
    pub envoltorio: Vec<String>,
    /// Lo que se prueba en lugar de `envoltorio` si este no funciona en el equipo, antes de ir sin
    /// envoltorio (Linux): de fábrica, el de bwrap con su marca
    /// ([`ENVOLTORIO_DE_RESPALDO_POR_DEFECTO`]). Vacío, no se prueba ninguno.
    #[serde(default = "envoltorio_de_respaldo_por_defecto")]
    pub envoltorio_de_respaldo: Vec<String>,
    /// Lo que se antepone al envoltorio para que el código del modelo corra en un grupo de control
    /// con los topes del conjunto, con [`MARCADOR_TAREAS_DEL_GRUPO`] y
    /// [`MARCADOR_MEMORIA_DEL_GRUPO`] (Linux). Vacío, no hay grupo ni topes del conjunto. Si no
    /// funciona en este equipo, la orden va sin él y se avisa.
    #[serde(default = "grupo_de_control_por_defecto")]
    pub grupo_de_control: Vec<String>,
    /// Lo que el código del modelo puede leer y ejecutar, con las variables del entorno entre
    /// llaves: con `espacio_de_nombres` en Linux (Landlock), y con `integridad_baja` en Windows
    /// (se concede a la capacidad de los AppContainer de Programator, una vez y para siempre; se
    /// retira a mano). Lo demás no lo ve.
    #[serde(default = "lectura_del_codigo_por_defecto")]
    pub lectura_del_codigo: Vec<String>,
    /// Los ficheros, con su ruta relativa, que el código del modelo puede leer en cada carpeta que
    /// contiene a la de su orden, si existen, sin poder leer nada más de esas carpetas: de fábrica,
    /// los que cargo busca subiendo de carpeta ([`FICHEROS_DE_LOS_ANTEPASADOS_POR_DEFECTO`]). Solo
    /// en Linux, con `espacio_de_nombres` (Landlock). En Windows no hace falta: cargo, en el
    /// AppContainer, se salta los que no puede leer y sigue (medido el 18/12/2026 en una máquina de
    /// pruebas con Windows 11); para que los lea, se añaden a `lectura_del_codigo`.
    #[serde(default = "ficheros_de_los_antepasados_por_defecto")]
    pub ficheros_de_los_antepasados: Vec<String>,
    /// Lo que puede además escribir, aparte de su carpeta de trabajo y la de cachés de la tanda.
    #[serde(default = "escritura_del_codigo_por_defecto")]
    pub escritura_del_codigo: Vec<String>,
    /// Las carpetas que el código del modelo ve vacías con `espacio_de_nombres` (Linux), con las
    /// variables del entorno entre llaves: lo que haya dentro, como los sockets de los servicios
    /// del equipo, no lo alcanza. Lo que la orden necesita de dentro se le deja. Una lista propia
    /// sustituye a la de fábrica: si deja sin tapar alguna de las carpetas de los sockets del
    /// equipo que existen, el filtro niega los sockets UNIX y se avisa (`SocketsSinTapar`).
    #[serde(default = "carpetas_tapadas_por_defecto")]
    pub carpetas_tapadas: Vec<String>,
    /// Cada cuántos milisegundos se mira si algún proceso de la orden tiene una conexión abierta
    /// (Windows, con `integridad_baja`).
    #[serde(default = "vigilar_red_cada_ms_por_defecto")]
    pub vigilar_red_cada_ms: u64,
    /// Los programas cuyas conexiones no cuentan como intento del código del modelo, porque los
    /// lanza una herramienta por su cuenta, como la telemetría del enlazador de MSVC (Windows, con
    /// `integridad_baja`). Se compara el nombre del ejecutable, sin distinguir mayúsculas.
    #[serde(default = "programas_del_sistema_por_defecto")]
    pub programas_del_sistema: Vec<String>,
    /// Si falta una capa del aislamiento del código del modelo (en Linux, el envoltorio, Landlock,
    /// los espacios de procesos, IPC o montaje, el grupo de control o la cuota de procesos; en
    /// Windows, el AppContainer, la integridad baja o el Job): con `false`, de fábrica, se ejecuta
    /// con lo que haya y se avisa una vez por sesión de lo que falta y de cómo reforzarlo; con
    /// `true`, no se ejecuta y se dice por qué.
    #[serde(default)]
    pub exigir_aislamiento_completo: bool,
    /// En Linux, si el código del modelo puede crear sockets UNIX cuando las carpetas de los
    /// sockets del equipo (`carpetas_tapadas`) quedan tapadas. Con `true`, de fábrica
    /// ([`PERMITIR_SOCKETS_UNIX_CON_TAPAS_POR_DEFECTO`]), funcionan el `multiprocessing.Pool`, el
    /// `ProcessPoolExecutor` y el `Manager` de Python donde se pueden tapar las carpetas, y el
    /// código puede conectarse a los sockets que vea: los de su carpeta y los que algún programa
    /// deje fuera de las tapadas, como en tu carpeta personal. Con `false`, el filtro de sockets no
    /// le deja crear ninguno, y esos tres fallan. Sin tapas, o con una de las carpetas de los
    /// sockets del equipo sin tapar, no se le dejan nunca: llegaría al bus de tu sesión.
    #[serde(default = "permitir_sockets_unix_con_tapas_por_defecto")]
    pub permitir_sockets_unix_con_tapas: bool,
}

impl ComprobacionLocal {
    /// Lo que se hace si falta una capa del aislamiento: `exigir_aislamiento_completo`.
    pub fn exigencia(&self) -> crate::aislamiento::Exigencia {
        crate::aislamiento::Exigencia::de(self.exigir_aislamiento_completo)
    }

    /// La orden que comprueba `herramienta`: la configurada, o la de serie. Ninguna si el banco no
    /// la trae de serie y nadie la ha declarado.
    pub fn orden_de_herramienta(&self, herramienta: &Herramienta) -> Option<&str> {
        self.herramientas
            .get(herramienta)
            .map(String::as_str)
            .or_else(|| orden_de_herramienta_por_defecto(herramienta))
    }

    /// Todas las herramientas que este banco sabe comprobar, con su orden: las de serie, con la
    /// orden cambiada si `[comprobacion_local.herramientas]` la cambia, y las que esa sección
    /// añade. En orden alfabético.
    pub fn ordenes_de_herramientas(&self) -> Vec<(Herramienta, String)> {
        let mut todas: BTreeMap<Herramienta, String> =
            herramientas_por_defecto().into_iter().collect();
        todas.extend(self.herramientas.clone());
        todas.into_iter().collect()
    }

    /// Las herramientas que piden los encargos y que este banco no sabe comprobar, como
    /// (encargo, herramienta). Vacío si todas tienen orden.
    pub fn herramientas_sin_orden(&self, encargos: &[Encargo]) -> Vec<(String, String)> {
        encargos
            .iter()
            .flat_map(|encargo| {
                encargo
                    .ficha
                    .herramientas
                    .iter()
                    .filter(|h| self.orden_de_herramienta(h).is_none())
                    .map(|h| (encargo.ficha.id.clone(), h.nombre().to_string()))
            })
            .collect()
    }

    /// Las variables de entorno que se pasan a las órdenes que ejecutan el código del modelo: las
    /// de [`Self::variables_para_preparar`] con las de red encima. `{cache}` y `{proxy}` siguen
    /// sin sustituir.
    pub fn variables_efectivas(&self) -> BTreeMap<String, String> {
        sin_vacias(self.entorno_del_codigo())
    }

    /// Las de la preparación de las fichas, que descarga con red: las de por defecto con los
    /// cambios de `variables` encima, sin las de red y sin las que se dejaron vacías.
    pub fn variables_para_preparar(&self) -> BTreeMap<String, String> {
        sin_vacias(self.entorno_de_la_preparacion())
    }

    /// Las del código del modelo, con las que se dejaron vacías.
    fn entorno_del_codigo(&self) -> BTreeMap<String, String> {
        let mut variables = self.entorno_de_la_preparacion();
        variables.extend(con_cambios(
            &VARIABLES_DE_RED_POR_DEFECTO,
            &self.variables_de_red,
        ));
        variables
    }

    /// Las de `[preparar]`, sin las de red y con las que se dejaron vacías.
    fn entorno_de_la_preparacion(&self) -> BTreeMap<String, String> {
        let por_defecto: Vec<(&str, &str)> = VARIABLES_POR_DEFECTO
            .iter()
            .chain(VARIABLES_DE_LA_PLATAFORMA.iter())
            .copied()
            .collect();
        con_cambios(&por_defecto, &self.variables)
    }

    /// El intérprete escrito, o el de por defecto.
    pub fn interprete_efectivo(&self) -> Vec<String> {
        self.interprete
            .clone()
            .unwrap_or_else(interprete_por_defecto)
    }

    /// Hasta dónde se mira dentro de las carpetas vigiladas.
    pub fn alcance_del_rastro(&self) -> Alcance {
        Alcance {
            profundidad: self.profundidad_rastro,
            entradas_maximas: self.entradas_maximas_rastro,
        }
    }

    /// Lo que no tiene sentido y se rechaza al leer `banco.toml`, o `None`.
    pub fn problema(&self) -> Option<String> {
        if self.interprete.as_ref().is_some_and(Vec::is_empty) {
            return Some(crate::banco::mensajes::interprete_vacio());
        }
        let mayores_que_cero = [
            (
                "tiempo_maximo_comprobacion_segundos",
                self.tiempo_maximo_comprobacion_segundos == 0,
            ),
            ("profundidad_rastro", self.profundidad_rastro == 0),
            ("entradas_maximas_rastro", self.entradas_maximas_rastro == 0),
            ("procesos_maximos", self.procesos_maximos == 0),
            ("memoria_maxima_mib", self.memoria_maxima_mib == 0),
            ("hilos_maximos", self.hilos_maximos == 0),
            ("divisor_de_lo_libre", self.divisor_de_lo_libre == 0),
            (
                "tareas_minimas_del_codigo",
                self.tareas_minimas_del_codigo == 0,
            ),
            (
                "tamano_de_las_tapadas_mib",
                self.tamano_de_las_tapadas_mib == 0,
            ),
            ("disco_maximo_mib", self.disco_maximo_mib == 0),
            ("salida_maxima_mib", self.salida_maxima_mib == 0),
            ("vigilar_red_cada_ms", self.vigilar_red_cada_ms == 0),
        ];
        mayores_que_cero
            .iter()
            .find(|(_, es_cero)| *es_cero)
            .map(|(clave, _)| crate::banco::mensajes::tiene_que_ser_mayor_que_cero(clave))
            .or_else(|| self.problema_del_aislamiento(std::env::consts::OS))
    }

    /// Un aislamiento que no existe en `sistema`, o un envoltorio vacío que no aislaría nada.
    fn problema_del_aislamiento(&self, sistema: &str) -> Option<String> {
        let aislamiento = self.aislamiento;
        if let Some(donde) = aislamiento.sistema_donde_funciona() {
            if donde != sistema {
                return Some(crate::banco::mensajes::aislamiento_de_otro_sistema(
                    aislamiento.nombre(),
                    donde,
                    sistema,
                ));
            }
        }
        if aislamiento == Aislamiento::EspacioDeNombres && self.envoltorio.is_empty() {
            return Some(crate::banco::mensajes::envoltorio_vacio());
        }
        None
    }
}

impl Default for ComprobacionLocal {
    fn default() -> Self {
        Self {
            activa: activa_por_defecto(),
            interprete: None,
            copia_del_interprete: copia_del_interprete_por_defecto(),
            tiempo_maximo_comprobacion_segundos: tiempo_maximo_comprobacion_por_defecto(),
            nombres: BTreeMap::new(),
            herramientas: BTreeMap::new(),
            variables: BTreeMap::new(),
            variables_de_red: BTreeMap::new(),
            vigilar: vigilar_por_defecto(),
            temporales_del_sistema: temporales_del_sistema_por_defecto(),
            profundidad_rastro: profundidad_rastro_por_defecto(),
            entradas_maximas_rastro: entradas_maximas_rastro_por_defecto(),
            aislamiento: aislamiento_por_defecto(),
            procesos_maximos: procesos_maximos_por_defecto(),
            memoria_maxima_mib: memoria_maxima_mib_por_defecto(),
            hilos_maximos: hilos_maximos_por_defecto(),
            divisor_de_lo_libre: divisor_de_lo_libre_por_defecto(),
            tareas_minimas_del_codigo: tareas_minimas_del_codigo_por_defecto(),
            tamano_de_las_tapadas_mib: tamano_de_las_tapadas_mib_por_defecto(),
            disco_maximo_mib: disco_maximo_mib_por_defecto(),
            salida_maxima_mib: salida_maxima_mib_por_defecto(),
            variables_heredadas: variables_heredadas_por_defecto(),
            variables_heredadas_para_preparar: variables_heredadas_para_preparar_por_defecto(),
            envoltorio: envoltorio_por_defecto(),
            envoltorio_de_respaldo: envoltorio_de_respaldo_por_defecto(),
            grupo_de_control: grupo_de_control_por_defecto(),
            lectura_del_codigo: lectura_del_codigo_por_defecto(),
            ficheros_de_los_antepasados: ficheros_de_los_antepasados_por_defecto(),
            escritura_del_codigo: escritura_del_codigo_por_defecto(),
            carpetas_tapadas: carpetas_tapadas_por_defecto(),
            vigilar_red_cada_ms: vigilar_red_cada_ms_por_defecto(),
            programas_del_sistema: programas_del_sistema_por_defecto(),
            exigir_aislamiento_completo: false,
            permitir_sockets_unix_con_tapas: PERMITIR_SOCKETS_UNIX_CON_TAPAS_POR_DEFECTO,
        }
    }
}

/// Una tabla de variables por defecto con `cambios` encima. Las vacías se quedan, para que quiten
/// también lo que venga de otra tabla.
fn con_cambios(
    por_defecto: &[(&str, &str)],
    cambios: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut variables: BTreeMap<String, String> = por_defecto
        .iter()
        .map(|(nombre, valor)| (nombre.to_string(), valor.to_string()))
        .collect();
    variables.extend(cambios.clone());
    variables
}

fn sin_vacias(mut variables: BTreeMap<String, String>) -> BTreeMap<String, String> {
    variables.retain(|_, valor| !valor.is_empty());
    variables
}

fn aislamiento_por_defecto() -> Aislamiento {
    AISLAMIENTO_POR_DEFECTO
}
fn procesos_maximos_por_defecto() -> u32 {
    PROCESOS_MAXIMOS_POR_DEFECTO
}
fn memoria_maxima_mib_por_defecto() -> u64 {
    MEMORIA_MAXIMA_MIB_POR_DEFECTO
}
fn hilos_maximos_por_defecto() -> u64 {
    HILOS_MAXIMOS_POR_DEFECTO
}
fn divisor_de_lo_libre_por_defecto() -> u64 {
    DIVISOR_DE_LO_LIBRE_POR_DEFECTO
}
fn tareas_minimas_del_codigo_por_defecto() -> u64 {
    TAREAS_MINIMAS_DEL_CODIGO_POR_DEFECTO
}
fn tamano_de_las_tapadas_mib_por_defecto() -> u64 {
    TAMANO_DE_LAS_TAPADAS_MIB_POR_DEFECTO
}

fn disco_maximo_mib_por_defecto() -> u64 {
    DISCO_MAXIMO_MIB_POR_DEFECTO
}
fn salida_maxima_mib_por_defecto() -> u64 {
    crate::orden_acotada::SALIDA_MAXIMA_MIB_POR_DEFECTO
}
/// Las del comprobador y, en Windows, las del sistema.
fn variables_heredadas_por_defecto() -> Vec<String> {
    let del_sistema: &[&str] = if cfg!(windows) {
        &VARIABLES_DEL_SISTEMA_WINDOWS
    } else {
        &[]
    };
    crate::config::variables_del_comprobador_por_defecto()
        .into_iter()
        .chain(del_sistema.iter().map(|nombre| nombre.to_string()))
        .collect()
}
fn variables_heredadas_para_preparar_por_defecto() -> Vec<String> {
    VARIABLES_HEREDADAS_PARA_PREPARAR_POR_DEFECTO
        .iter()
        .map(|nombre| nombre.to_string())
        .collect()
}
fn programas_del_sistema_por_defecto() -> Vec<String> {
    PROGRAMAS_DEL_SISTEMA_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn vigilar_red_cada_ms_por_defecto() -> u64 {
    VIGILAR_RED_CADA_MS_POR_DEFECTO
}
fn lectura_del_codigo_por_defecto() -> Vec<String> {
    LECTURA_DEL_CODIGO_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn ficheros_de_los_antepasados_por_defecto() -> Vec<String> {
    FICHEROS_DE_LOS_ANTEPASADOS_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn escritura_del_codigo_por_defecto() -> Vec<String> {
    ESCRITURA_DEL_CODIGO_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn carpetas_tapadas_por_defecto() -> Vec<String> {
    CARPETAS_TAPADAS_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn envoltorio_por_defecto() -> Vec<String> {
    ENVOLTORIO_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn envoltorio_de_respaldo_por_defecto() -> Vec<String> {
    ENVOLTORIO_DE_RESPALDO_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn grupo_de_control_por_defecto() -> Vec<String> {
    GRUPO_DE_CONTROL_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn profundidad_rastro_por_defecto() -> usize {
    PROFUNDIDAD_RASTRO_POR_DEFECTO
}
fn entradas_maximas_rastro_por_defecto() -> usize {
    ENTRADAS_MAXIMAS_RASTRO_POR_DEFECTO
}

fn interprete_por_defecto() -> Vec<String> {
    INTERPRETE_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn copia_del_interprete_por_defecto() -> String {
    COPIA_DEL_INTERPRETE_POR_DEFECTO.to_string()
}
/// El valor de fábrica de `permitir_sockets_unix_con_tapas`, aquí y en `[preparacion]`.
pub fn permitir_sockets_unix_con_tapas_por_defecto() -> bool {
    PERMITIR_SOCKETS_UNIX_CON_TAPAS_POR_DEFECTO
}
fn activa_por_defecto() -> bool {
    PRUEBAS_OCULTAS_ACTIVAS_POR_DEFECTO
}
fn tiempo_maximo_comprobacion_por_defecto() -> u64 {
    TIEMPO_MAXIMO_COMPROBACION_POR_DEFECTO
}
fn vigilar_por_defecto() -> Vec<String> {
    VIGILAR_POR_DEFECTO.iter().map(|s| s.to_string()).collect()
}
fn temporales_del_sistema_por_defecto() -> Vec<String> {
    TEMPORALES_DEL_SISTEMA_POR_DEFECTO
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_proxy_trampa_escucha_donde_se_abre_la_trampa() {
        let local = std::net::Ipv4Addr::LOCALHOST.to_string();
        assert!(PROXY_TRAMPA.starts_with(&format!("http://{local}:")));
        assert!(LOCALES_SIN_PROXY.split(',').any(|d| d == local));
    }

    fn leer(texto: &str) -> ComprobacionLocal {
        toml::from_str(texto).unwrap()
    }

    /// De fábrica, el código lee de cada carpeta que contiene a la suya lo que cargo busca
    /// subiendo, y en Linux, de tu usuario, su configuración de cargo; la lista se cambia en la
    /// sección. En Windows, cargo se salta lo que no puede leer.
    #[test]
    fn de_fabrica_se_leen_la_configuracion_y_el_workspace_de_cargo() {
        let de_fabrica = leer("");
        assert_eq!(
            de_fabrica.ficheros_de_los_antepasados,
            ["Cargo.toml", ".cargo/config.toml", ".cargo/config"]
        );
        for ruta in ["{CARGO_HOME}/config.toml", "{HOME}/.cargo/config.toml"] {
            assert_eq!(
                de_fabrica.lectura_del_codigo.iter().any(|r| r == ruta),
                cfg!(not(windows)),
                "{ruta}"
            );
        }
        assert!(leer("ficheros_de_los_antepasados = []")
            .ficheros_de_los_antepasados
            .is_empty());
    }

    /// De fábrica no se exige el aislamiento completo: se ejecuta con lo que haya y se avisa.
    #[test]
    fn exigir_el_aislamiento_completo_es_opcional_y_no_viene_de_fabrica() {
        assert!(!leer("").exigir_aislamiento_completo);
        assert!(leer("exigir_aislamiento_completo = true").exigir_aislamiento_completo);
        assert!(!leer("exigir_aislamiento_completo = false").exigir_aislamiento_completo);
    }

    #[test]
    fn sin_nada_escrito_valen_los_valores_por_defecto() {
        let local = leer("");

        assert_eq!(local, ComprobacionLocal::default());
        assert_eq!(local.interprete, None);
        assert_eq!(local.copia_del_interprete, COPIA_DEL_INTERPRETE_POR_DEFECTO);
        assert_eq!(local.interprete_efectivo(), INTERPRETE_POR_DEFECTO);
        assert_eq!(local.interprete_efectivo()[1], "-c");
        assert_eq!(local.variables_efectivas()["APPDATA"], "{cache}/appdata");
        assert_eq!(local.tiempo_maximo_comprobacion_segundos, 300);
        assert_eq!(
            local.orden_de_herramienta(&herramienta("python")),
            Some("python3 --version")
        );
        let variables = local.variables_efectivas();
        assert_eq!(variables["npm_config_cache"], "{cache}/npm");
        assert_eq!(variables["TEMP"], "{cache}/tmp");
        assert!(local.problema().is_none());
    }

    /// Python escribe en UTF-8 en las órdenes del código y en las de `[preparar]`, también en
    /// Windows; y se puede quitar como cualquier otra.
    #[test]
    fn python_escribe_en_utf8_en_las_dos_clases_de_ordenes() {
        let local = ComprobacionLocal::default();
        assert_eq!(local.variables_efectivas()["PYTHONUTF8"], "1");
        assert_eq!(local.variables_para_preparar()["PYTHONUTF8"], "1");
        let sin_ella = ComprobacionLocal {
            variables: BTreeMap::from([("PYTHONUTF8".to_string(), String::new())]),
            ..ComprobacionLocal::default()
        };
        assert!(!sin_ella.variables_efectivas().contains_key("PYTHONUTF8"));
    }

    #[test]
    fn ninguna_variable_por_defecto_comparte_lo_compilado_entre_entregas() {
        let variables = ComprobacionLocal::default().variables_efectivas();

        // Una carpeta de compilación común mezcla entregas: en una máquina Windows de pruebas (12/11/2026) la
        // semilla 44 de E03 heredó lo compilado para la 43 y sacó su nota.
        assert!(!variables.contains_key("CARGO_TARGET_DIR"));
        // El prefijo repite la ruta entera del fuente y pasa de 260 caracteres en Windows.
        assert!(!variables.contains_key("PYTHONPYCACHEPREFIX"));
    }

    #[test]
    fn una_variable_se_cambia_se_anade_o_se_quita() {
        let local = leer(
            "[variables]\nnpm_config_cache = \"{cache}/otra\"\nNUEVA = \"1\"\nCARGO_HOME = \"\"\n",
        );

        let variables = local.variables_efectivas();

        assert_eq!(variables["npm_config_cache"], "{cache}/otra");
        assert_eq!(variables["NUEVA"], "1");
        assert!(!variables.contains_key("CARGO_HOME"));
        assert_eq!(variables["TEMP"], "{cache}/tmp");
    }

    #[test]
    fn la_preparacion_lleva_las_variables_generales_pero_no_las_de_red() {
        let local = leer(
            "[variables]\nHTTPS_PROXY = \"http://proxy.empresa:3128\"\n\
             [variables_de_red]\nPIP_NO_INDEX = \"\"\nYARN_ENABLE_OFFLINE_MODE = \"1\"\n",
        );

        let preparar = local.variables_para_preparar();
        let efectivas = local.variables_efectivas();

        assert_eq!(preparar["npm_config_cache"], "{cache}/npm");
        // dotnet no busca workloads nuevos al compilar.
        assert_eq!(
            efectivas["DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE"],
            "true"
        );
        // sccache se apaga, también al preparar.
        assert_eq!(preparar["RUSTC_WRAPPER"], MARCADOR_VACIO);
        assert_eq!(efectivas["CARGO_BUILD_RUSTC_WRAPPER"], MARCADOR_VACIO);
        // npm no pregunta por versiones nuevas ni al mirar las herramientas ni al preparar.
        assert_eq!(preparar["npm_config_update_notifier"], "false");
        assert!(!preparar.contains_key("npm_config_offline"));
        // Un proxy de verdad, para descargar, va a la preparación; el código del modelo sigue
        // apuntando a la trampa.
        assert_eq!(preparar["HTTPS_PROXY"], "http://proxy.empresa:3128");
        assert_eq!(efectivas["HTTPS_PROXY"], "http://127.0.0.1:{proxy}");
        assert_eq!(efectivas["npm_config_offline"], "true");
        assert_eq!(efectivas["no_proxy"], "127.0.0.1,localhost,::1");
        assert_eq!(efectivas["YARN_ENABLE_OFFLINE_MODE"], "1");
        assert!(!efectivas.contains_key("PIP_NO_INDEX"));
        assert_eq!(efectivas["TEMP"], "{cache}/tmp");
    }

    /// Ni al preparar ni en el código, dotnet toca el PATH del usuario ni su almacén de
    /// certificados.
    #[test]
    fn dotnet_no_cambia_el_path_ni_los_certificados_del_usuario() {
        let local = leer("");
        for variables in [local.variables_para_preparar(), local.variables_efectivas()] {
            assert_eq!(variables["DOTNET_ADD_GLOBAL_TOOLS_TO_PATH"], "false");
            assert_eq!(variables["DOTNET_GENERATE_ASPNET_CERTIFICATE"], "false");
        }
    }

    /// Solo en Linux: .NET deja su almacén de certificados en `$HOME` (máquina Linux de pruebas, 12/11/2026).
    #[cfg(not(windows))]
    #[test]
    fn en_linux_home_va_a_la_tanda_y_rustup_sigue_encontrando_lo_suyo() {
        let entorno = ComprobacionLocal::default().variables_para_preparar();

        assert_eq!(entorno["HOME"], "{cache}/home");
        assert_eq!(entorno["RUSTUP_HOME"], "{HOME}/.rustup");
    }

    #[test]
    fn los_nombres_y_las_herramientas_se_leen() {
        let local = leer(
            "[nombres]\npython3 = \"python\"\n\"lua5.4\" = \"lua\"\n\
             [herramientas]\nlua = \"lua -v\"\n",
        );

        assert_eq!(local.nombres["python3"], "python");
        assert_eq!(local.nombres["lua5.4"], "lua");
        assert_eq!(
            local.orden_de_herramienta(&herramienta("lua")),
            Some("lua -v")
        );
        assert_eq!(
            local.orden_de_herramienta(&herramienta("rust")),
            Some("cargo --version")
        );
    }

    fn herramienta(nombre: &str) -> Herramienta {
        Herramienta::nueva(nombre).unwrap()
    }

    #[test]
    fn un_lenguaje_nuevo_se_declara_con_su_orden_y_se_suma_a_los_de_serie() {
        let local = leer("[herramientas]\nphp = \"php --version\"\nlua = \"lua -v\"\n");

        assert_eq!(
            local.orden_de_herramienta(&herramienta("php")),
            Some("php --version")
        );
        let ordenes = local.ordenes_de_herramientas();
        let nombres: Vec<&str> = ordenes.iter().map(|(h, _)| h.nombre()).collect();
        assert_eq!(
            nombres,
            ["dotnet", "lua", "node", "php", "python", "rust", "sqlite"]
        );
        assert!(ordenes.contains(&(herramienta("lua"), "lua -v".to_string())));
    }

    #[test]
    fn sin_declararlo_un_lenguaje_nuevo_no_tiene_orden() {
        assert_eq!(leer("").orden_de_herramienta(&herramienta("php")), None);
        assert_eq!(leer("").ordenes_de_herramientas().len(), 6);
    }

    #[test]
    fn un_nombre_no_valido_en_las_herramientas_no_se_lee() {
        let texto = "[herramientas]\nPHP = \"php --version\"\n";
        assert!(toml::from_str::<ComprobacionLocal>(texto).is_err());
    }

    #[test]
    fn un_interprete_vacio_o_un_tiempo_cero_son_un_problema() {
        assert!(leer("interprete = []\n").problema().is_some());
        assert!(leer("tiempo_maximo_comprobacion_segundos = 0\n")
            .problema()
            .is_some());
    }

    #[test]
    fn el_alcance_del_rastro_se_lee_y_no_puede_ser_cero() {
        let local = leer("profundidad_rastro = 2\nentradas_maximas_rastro = 50\n");

        assert_eq!(
            local.alcance_del_rastro(),
            Alcance {
                profundidad: 2,
                entradas_maximas: 50
            }
        );
        assert_eq!(
            ComprobacionLocal::default()
                .alcance_del_rastro()
                .profundidad,
            4
        );
        let problema = leer("profundidad_rastro = 0\n").problema().unwrap();
        assert!(problema.contains("profundidad_rastro"));
        assert!(leer("entradas_maximas_rastro = 0\n").problema().is_some());
    }

    #[test]
    fn por_defecto_se_cortan_las_descargas_y_el_proxy_va_a_la_trampa() {
        let variables = ComprobacionLocal::default().variables_efectivas();

        assert_eq!(variables["CARGO_NET_OFFLINE"], "true");
        assert_eq!(variables["PIP_NO_INDEX"], "1");
        assert_eq!(variables["npm_config_offline"], "true");
        for proxy in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
        ] {
            assert!(variables[proxy].contains(MARCADOR_PROXY), "{proxy}");
        }
    }

    #[test]
    fn el_aislamiento_se_lee_y_por_defecto_es_el_de_la_plataforma() {
        let local = leer(
            "aislamiento = \"ninguno\"\nprocesos_maximos = 8\nmemoria_maxima_mib = 512\n\
             envoltorio = [\"bwrap\", \"--\"]\nvigilar_red_cada_ms = 250\n",
        );

        assert_eq!(local.aislamiento, Aislamiento::Ninguno);
        assert_eq!(local.procesos_maximos, 8);
        assert_eq!(local.memoria_maxima_mib, 512);
        assert_eq!(local.envoltorio, ["bwrap", "--"]);
        assert_eq!(local.vigilar_red_cada_ms, 250);
        assert_eq!(
            ComprobacionLocal::default().aislamiento,
            AISLAMIENTO_POR_DEFECTO
        );
        assert!(ComprobacionLocal::default().problema().is_none());
    }

    #[test]
    fn cada_aislamiento_solo_vale_en_su_sistema() {
        let integridad = leer("aislamiento = \"integridad_baja\"\n");
        let espacio = leer("aislamiento = \"espacio_de_nombres\"\n");
        let ninguno = leer("aislamiento = \"ninguno\"\n");

        assert!(integridad.problema_del_aislamiento("windows").is_none());
        assert!(integridad
            .problema_del_aislamiento("linux")
            .unwrap()
            .contains("solo existe en windows"));
        assert!(espacio.problema_del_aislamiento("linux").is_none());
        assert!(espacio.problema_del_aislamiento("windows").is_some());
        assert!(ninguno.problema_del_aislamiento("windows").is_none());
        assert!(ninguno.problema_del_aislamiento("macos").is_none());
    }

    #[test]
    fn un_envoltorio_vacio_o_un_tope_cero_son_un_problema() {
        let vacio = leer("aislamiento = \"espacio_de_nombres\"\nenvoltorio = []\n");

        assert!(vacio
            .problema_del_aislamiento("linux")
            .unwrap()
            .contains("envoltorio"));
        assert!(leer("procesos_maximos = 0\n").problema().is_some());
        assert!(leer("memoria_maxima_mib = 0\n").problema().is_some());
        assert!(leer("vigilar_red_cada_ms = 0\n").problema().is_some());
    }

    /// El código del modelo hereda solo lo que no lleva secretos: el `PATH`, la carpeta del
    /// usuario y las del sistema; al preparar, además el proxy. Se cambian en el TOML.
    #[test]
    fn las_variables_heredadas_por_defecto_no_llevan_secretos_y_se_cambian() {
        let local = ComprobacionLocal::default();
        assert!(local.variables_heredadas.contains(&"PATH".to_string()));
        assert!(local
            .variables_heredadas_para_preparar
            .contains(&"HTTPS_PROXY".to_string()));
        let no_se_heredan = [
            "GH_TOKEN",
            "HF_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "HTTPS_PROXY",
        ];
        let de_mas: Vec<_> = local
            .variables_heredadas
            .iter()
            .filter(|nombre| no_se_heredan.contains(&nombre.as_str()))
            .collect();
        assert!(de_mas.is_empty(), "{de_mas:?}");
        assert_eq!(
            local
                .variables_heredadas
                .iter()
                .any(|v| v == "ProgramFiles"),
            cfg!(windows)
        );
        let cambiada =
            leer("variables_heredadas = [\"PATH\"]\nvariables_heredadas_para_preparar = []\n");
        assert_eq!(cambiada.variables_heredadas, ["PATH"]);
        assert!(cambiada.variables_heredadas_para_preparar.is_empty());
    }

    #[test]
    fn los_topes_de_linux_se_leen_y_no_pueden_ser_cero() {
        let local = leer("hilos_maximos = 100\ntamano_de_las_tapadas_mib = 16\n");
        assert_eq!(
            (local.hilos_maximos, local.tamano_de_las_tapadas_mib),
            (100, 16)
        );
        assert_eq!(ComprobacionLocal::default().hilos_maximos, 4096);
        assert_eq!(ComprobacionLocal::default().tamano_de_las_tapadas_mib, 512);
        assert!(leer("hilos_maximos = 0\n").problema().is_some());
        let reparto = leer("divisor_de_lo_libre = 3\ntareas_minimas_del_codigo = 10\n");
        assert_eq!(
            (
                reparto.divisor_de_lo_libre,
                reparto.tareas_minimas_del_codigo
            ),
            (3, 10)
        );
        assert_eq!(
            (
                ComprobacionLocal::default().divisor_de_lo_libre,
                ComprobacionLocal::default().tareas_minimas_del_codigo
            ),
            (2, 64)
        );
        assert!(leer("divisor_de_lo_libre = 0\n").problema().is_some());
        assert!(leer("tareas_minimas_del_codigo = 0\n").problema().is_some());
        assert!(leer("tamano_de_las_tapadas_mib = 0\n").problema().is_some());
        assert!(leer("disco_maximo_mib = 0\n").problema().is_some());
        assert_eq!(leer("disco_maximo_mib = 7\n").disco_maximo_mib, 7);
        assert_eq!(ComprobacionLocal::default().disco_maximo_mib, 20 * 1024);
    }

    #[test]
    fn una_clave_que_no_existe_se_rechaza() {
        assert!(toml::from_str::<ComprobacionLocal>("maquina = \"x\"\n").is_err());
    }
}
