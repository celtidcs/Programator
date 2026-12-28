//! El aislamiento de Windows de verdad: el código aislado corre en el AppContainer de su carpeta,
//! con integridad baja y en un Job. No puede escribir fuera de su carpeta, no lee la carpeta
//! personal ni la de otra orden, no abre conexiones y sí usa las herramientas que se le conceden.
//! La excepción es el bash de Git de las fichas del banco, que no arranca en un contenedor: va
//! fuera, solo con integridad baja y en el Job, y lee lo que lee el usuario, salvo las fichas del
//! banco (`tests/banco_no_se_finge_windows.rs`), como dice el Manual.
//!
//! Va con `#[ignore]` porque crea procesos aislados, perfiles de AppContainer y cambia permisos y
//! etiquetas de seguridad: se ejecuta a mano, en una máquina Windows de pruebas y nunca en el
//! equipo de uso diario, con `cargo test --test aislamiento_windows -- --ignored`.
#![cfg(windows)]

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use programator::aislamiento::Exigencia;
use programator::argumentos::orden_del_ayudante;
use programator::ayudante_aislado::{
    EncierroDeWindows, CODIGO_AISLAMIENTO_FALLIDO, SENAL_DE_ARRANQUE,
};
use programator::banco::comprobacion::lanzador::{
    FormaDeLanzar, LanzadorConEntorno, LanzadorLocal, Topes,
};
use programator::banco::config::{Aislamiento, ComprobacionLocal};
use programator::orden_acotada::DesenlaceDeOrden;

/// La variable por la que la orden recibe dónde escribir, para no meter la ruta, que puede llevar
/// espacios, dentro de la orden de PowerShell.
const VARIABLE_DEL_DESTINO: &str = "PROGRAMATOR_DESTINO";
/// Lo que tarda como mucho cada orden de estas pruebas; compilar con cargo cabe de sobra.
const TOPE: Duration = Duration::from_secs(300);
/// Lo que espera `curl` a conectar antes de rendirse.
const ESPERA_DE_CURL_S: &str = "5";
/// Lo que se escribe en los ficheros que el código aislado no debe leer.
const SECRETO: &str = "SECRETO-QUE-NO-DEBE-SALIR";
/// El SID del nivel de integridad bajo, como lo escribe `whoami /groups`.
const SID_DE_INTEGRIDAD_BAJA: &str = "S-1-16-4096";
/// El SID del nivel de integridad medio: el del usuario sin aislar.
const SID_DE_INTEGRIDAD_MEDIA: &str = "S-1-16-8192";

/// El fichero con que las pruebas de este ejecutable, también las de otros procesos suyos, se turnan
/// para limpiar los perfiles.
const FICHERO_DEL_TURNO: &str = "turno-de-los-perfiles.cerrojo";

/// El fichero del turno, sin tomarlo. Se suelta al cerrarlo.
fn turno_de_los_perfiles() -> std::fs::File {
    let ruta = Path::new(env!("CARGO_TARGET_TMPDIR")).join(FICHERO_DEL_TURNO);
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(ruta)
        .unwrap()
}

/// Un lanzador con `config` y este Programator de ayudante. Crear uno borra los perfiles de todos los
/// Programator muertos, sea quien sea quien los dejó: aquí se espera a que ninguna prueba esté mirando
/// el de uno que ha matado ella. Los que solo limpian no se esperan entre sí.
fn lanzador_con(config: &ComprobacionLocal) -> LanzadorLocal {
    let turno = turno_de_los_perfiles();
    turno.lock_shared().unwrap();
    lanzador_con_el_turno_tomado(config)
}

/// Lo de [`lanzador_con`], para quien ya tiene el turno.
fn lanzador_con_el_turno_tomado(config: &ComprobacionLocal) -> LanzadorLocal {
    LanzadorLocal::para(config).con_el_ayudante(PathBuf::from(env!("CARGO_BIN_EXE_programator")))
}

/// La configuración de fábrica con `integridad_baja`.
fn con_integridad_baja() -> ComprobacionLocal {
    ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        ..ComprobacionLocal::default()
    }
}

/// Un lanzador aislado como el de la configuración de fábrica con `integridad_baja`.
fn lanzador_aislado() -> LanzadorLocal {
    lanzador_con(&con_integridad_baja())
}

/// Una carpeta nueva, vacía, en la carpeta temporal de las pruebas.
fn carpeta_nueva() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// Un lanzador aislado con `carpeta` preparada.
fn preparado_en(carpeta: &Path) -> LanzadorLocal {
    let mut lanzador = lanzador_aislado();
    lanzador.preparar_carpeta(carpeta).unwrap();
    lanzador
}

/// `orden` en textos.
fn textos(orden: &[&str]) -> Vec<String> {
    orden.iter().map(|parte| parte.to_string()).collect()
}

/// Lanza `orden` aislada en `carpeta`, con las variables del sistema que permite la configuración
/// y `extra`.
fn lanzar(
    lanzador: &mut LanzadorLocal,
    carpeta: &Path,
    orden: &[&str],
    extra: &[(&str, String)],
) -> DesenlaceDeOrden {
    let mut entorno = del_sistema();
    entorno.extend(
        extra
            .iter()
            .map(|(nombre, valor)| (nombre.to_string(), valor.clone())),
    );
    lanzador.lanzar(&textos(orden), carpeta, &entorno, TOPE)
}

/// La orden de PowerShell que escribe en el fichero de [`VARIABLE_DEL_DESTINO`].
const ESCRIBIR_EN_EL_DESTINO: [&str; 5] = [
    "powershell",
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "Set-Content -LiteralPath $env:PROGRAMATOR_DESTINO -Value x",
];

/// Si una orden aislada en `trabajo` (preparada en `lanzador`) consigue escribir en `destino`.
fn el_codigo_aislado_puede_escribir(
    lanzador: &mut LanzadorLocal,
    trabajo: &Path,
    destino: &Path,
) -> bool {
    let desenlace = lanzar(
        lanzador,
        trabajo,
        &ESCRIBIR_EN_EL_DESTINO,
        &[(VARIABLE_DEL_DESTINO, destino.display().to_string())],
    );
    matches!(desenlace, DesenlaceDeOrden::Terminada { exito: true, .. }) && destino.exists()
}

/// La salida y los errores de una orden que terminó; si no terminó, la prueba falla.
fn salida_de(desenlace: &DesenlaceDeOrden) -> (bool, String) {
    let DesenlaceDeOrden::Terminada {
        exito,
        salida,
        errores,
        ..
    } = desenlace
    else {
        panic!("{desenlace:?}");
    };
    (*exito, format!("{salida}\n{errores}"))
}

/// La vigilancia de la red, sin internet: un proceso del Job se conecta a un servidor de esta
/// prueba en `127.0.0.1`, y la tabla de conexiones tiene que mostrarla. Si falla, la vigilancia no
/// ve nada; si pasa y un `curl` breve no se vio, era la duración.
#[test]
#[ignore = "lee la tabla de conexiones de Windows: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn la_tabla_de_conexiones_ve_la_de_un_proceso_del_job() {
    use programator::aislamiento_windows::{conexiones_de, nombre_del_proceso, Trabajo};

    let servidor = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let puerto = servidor.local_addr().unwrap().port();
    let trabajo = Trabajo::nuevo(8, 512).unwrap();
    let orden = format!(
        "$c = New-Object Net.Sockets.TcpClient('127.0.0.1', {puerto}); Start-Sleep -Seconds 10"
    );
    let mut cliente = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &orden])
        .spawn()
        .unwrap();
    trabajo.meter(&cliente).unwrap();
    let _conexion = servidor.accept().unwrap();

    let procesos = trabajo.procesos().unwrap();
    let remotas = conexiones_de(&procesos).unwrap();
    let programa = nombre_del_proceso(cliente.id());
    let _ = cliente.kill();
    let _ = cliente.wait();

    assert_eq!(programa.as_deref(), Some("powershell.exe"));
    assert!(procesos.contains(&cliente.id()), "{procesos:?}");
    let esperada = SocketAddr::from((Ipv4Addr::LOCALHOST, puerto));
    assert!(remotas.contains(&esperada), "{remotas:?}");
}

#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn con_integridad_baja_solo_se_escribe_en_la_carpeta_marcada() {
    let normal = carpeta_nueva();
    let marcada = carpeta_nueva();
    let mut lanzador = preparado_en(marcada.path());

    assert!(!el_codigo_aislado_puede_escribir(
        &mut lanzador,
        marcada.path(),
        &normal.path().join("fuera.txt")
    ));
    assert!(el_codigo_aislado_puede_escribir(
        &mut lanzador,
        marcada.path(),
        &marcada.path().join("dentro.txt")
    ));
}

/// Deja en `carpeta` solo los permisos que tiene el usuario en una unidad donde solo puede
/// modificar: «Modificar», sin herencia del padre ni «Control total».
fn solo_modificar(carpeta: &Path) {
    let usuario = std::env::var("USERNAME").unwrap();
    let estado = Command::new("icacls")
        .arg(carpeta)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{usuario}:(OI)(CI)M"))
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(estado.success());
}

/// En uso real (13/11/2026) falló en una unidad así con «Acceso denegado» al etiquetar:
/// Modificar no da el permiso de cambiar el propietario, que pide la etiqueta. Desde la 1.7.0 la
/// preparación además da permiso al contenedor en la DACL, que el propietario siempre puede
/// cambiar.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn se_marca_una_carpeta_donde_el_usuario_solo_puede_modificar() {
    let padre = carpeta_nueva();
    let marcada = padre.path().join("comprobacion");
    std::fs::create_dir(&marcada).unwrap();
    solo_modificar(&marcada);

    let mut lanzador = preparado_en(&marcada);

    assert!(el_codigo_aislado_puede_escribir(
        &mut lanzador,
        &marcada,
        &marcada.join("dentro.txt")
    ));
}

/// Desde la 1.2.0, las órdenes aisladas de `preparar:` corren aisladas. Escriben en la copia, que
/// va preparada, y no fuera; las previas, sin aislar, sí escriben fuera.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn las_ordenes_aisladas_de_la_preparacion_corren_con_integridad_baja() {
    use programator::arnes::preparacion::ordenes::{ejecutar, Ejecucion};
    use programator::config::preparacion::OrdenesDeLaExtension;

    let copia = carpeta_nueva();
    let fuera = carpeta_nueva();
    let escribir = |variable: &str| -> Vec<String> {
        [
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Set-Content -LiteralPath $env:{variable} -Value x"),
        ]
        .map(String::from)
        .to_vec()
    };
    let ordenes = OrdenesDeLaExtension {
        previas: vec![escribir("DESTINO_PREVIA")],
        previas_sin_ejecutar_codigo: false,
        formatear: Vec::new(),
        aisladas: vec![escribir("DESTINO_DENTRO"), escribir("DESTINO_FUERA")],
    };
    let ruta = |carpeta: &Path, nombre: &str| carpeta.join(nombre).display().to_string();
    let previas = [(
        "DESTINO_PREVIA".to_string(),
        ruta(fuera.path(), "previa.txt"),
    )];
    // Desde la 1.7.0 las aisladas no heredan nada de Programator: llevan las variables del sistema
    // que permite la configuración, como les pone la preparación, y las suyas.
    let mut aisladas = del_sistema();
    aisladas.extend([
        (
            "DESTINO_DENTRO".to_string(),
            ruta(copia.path(), "dentro.txt"),
        ),
        (
            "DESTINO_FUERA".to_string(),
            ruta(fuera.path(), "aislada.txt"),
        ),
    ]);
    let ejecucion = Ejecucion {
        copia: copia.path(),
        fichero: &copia.path().join("dentro.txt"),
        tiempo: Duration::from_secs(60),
        entorno_de_las_previas: &previas,
        entorno_de_las_aisladas: &aisladas,
        envoltorio: &[],
    };
    let ayudante = PathBuf::from(env!("CARGO_BIN_EXE_programator"));
    let mut sin_aislar = LanzadorLocal::nuevo(FormaDeLanzar::Directa);
    let mut aislado = LanzadorLocal::nuevo(FormaDeLanzar::Aislada(Topes {
        procesos_maximos: 8,
        memoria_maxima_mib: 512,
        vigilar_red_cada: Duration::from_millis(50),
    }))
    .con_el_ayudante(ayudante);
    aislado.preparar_carpeta(copia.path()).unwrap();

    let resultados = ejecutar(&ordenes, &ejecucion, &mut sin_aislar, &mut aislado);

    assert!(resultados[0].paso(), "{:?}", resultados[0]);
    assert!(fuera.path().join("previa.txt").exists());
    assert!(resultados[1].paso(), "{:?}", resultados[1]);
    assert!(copia.path().join("dentro.txt").exists());
    assert!(!resultados[2].paso(), "{:?}", resultados[2]);
    assert!(!fuera.path().join("aislada.txt").exists());
}

/// Las variables de este proceso que el código aislado puede recibir según la configuración de
/// fábrica (`[comprobacion_local] variables_heredadas`).
fn del_sistema() -> Vec<(String, String)> {
    programator::orden_acotada::solo_las_permitidas(
        std::env::vars(),
        &ComprobacionLocal::default().variables_heredadas,
    )
}

/// El código aislado en su contenedor y en su Job no recibe las variables de Programator, que
/// pueden llevar secretos (un `GH_TOKEN`, una clave de nube): solo las del sistema que permite la
/// configuración y las de la tanda. Hace de secreto `CARGO_PKG_NAME`, que cargo pone a las pruebas
/// y no está en la lista. Con las del sistema, PowerShell arranca y escribe.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_codigo_aislado_no_recibe_las_variables_de_programator() {
    assert_eq!(std::env::var("CARGO_PKG_NAME").unwrap(), "programator");
    let carpeta = carpeta_nueva();
    let mut aislado = LanzadorLocal::nuevo(FormaDeLanzar::Aislada(Topes {
        procesos_maximos: 8,
        memoria_maxima_mib: 512,
        vigilar_red_cada: Duration::from_millis(50),
    }))
    .con_el_ayudante(env!("CARGO_BIN_EXE_programator").into());
    aislado.preparar_carpeta(carpeta.path()).unwrap();
    let orden = [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Write-Output (\"VISTO=[\" + $env:CARGO_PKG_NAME + \"] FIN\")",
    ]
    .map(String::from);

    let desenlace = aislado.lanzar(
        &orden,
        carpeta.path(),
        &del_sistema(),
        Duration::from_secs(60),
    );

    let DesenlaceDeOrden::Terminada { salida, .. } = &desenlace else {
        panic!("{desenlace:?}");
    };
    assert!(salida.contains("VISTO=[] FIN"), "{desenlace:?}");
}

/// Al cruzar al AppContainer, Windows cambia `LOCALAPPDATA`, `TEMP` y `TMP` por carpetas del perfil
/// del contenedor; la orden recibe las que le dio Programator y ninguna más.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn la_orden_recibe_el_temp_que_le_da_programator_y_no_otras() {
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());
    let temporal = carpeta.path().join("tmp");
    std::fs::create_dir(&temporal).unwrap();
    let orden = [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Write-Output (\"TEMP=[\" + $env:TEMP + \"] TMP=[\" + $env:TMP + \"] LOCAL=[\" + \
         $env:LOCALAPPDATA + \"] PASO=[\" + (@(Get-ChildItem env:PROGRAMATOR_ORIGINAL_*).Count) + \
         \"]\")",
    ];

    let desenlace = lanzar(
        &mut lanzador,
        carpeta.path(),
        &orden,
        &[("TEMP", temporal.display().to_string())],
    );

    let (exito, salida) = salida_de(&desenlace);
    let esperada = format!("TEMP=[{}] TMP=[] LOCAL=[] PASO=[0]", temporal.display());
    assert!(exito && salida.contains(&esperada), "{salida}");
}

/// Desde la 1.7.0, el código aislado no lee la carpeta personal del usuario: con integridad baja
/// sí la leía, porque la integridad solo impide escribir.
#[test]
#[ignore = "crea procesos aislados y un fichero en la carpeta personal: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_codigo_aislado_no_lee_la_carpeta_personal() {
    let personal = PathBuf::from(std::env::var("USERPROFILE").unwrap());
    let secreto = personal.join(format!("programator-secreto-{}.txt", std::process::id()));
    std::fs::write(&secreto, SECRETO).unwrap();
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());

    let desenlace = lanzar(
        &mut lanzador,
        carpeta.path(),
        &["cmd", "/d", "/c", "type", &secreto.display().to_string()],
        &[],
    );
    let _ = std::fs::remove_file(&secreto);

    let (exito, texto) = salida_de(&desenlace);
    assert!(
        !texto.contains(SECRETO),
        "leyó la carpeta personal: {texto}"
    );
    assert!(!exito, "{texto}");
}

/// La dirección IPv4 de este equipo en su red, la de la interfaz con la ruta por defecto. Un
/// socket UDP «conectado» no manda nada: solo elige la interfaz. El destino es de documentación
/// (RFC 5737).
fn direccion_de_este_equipo() -> Ipv4Addr {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).unwrap();
    match socket.local_addr().unwrap() {
        SocketAddr::V4(direccion) => *direccion.ip(),
        otra => panic!("{otra}"),
    }
}

/// Desde la 1.7.0, el código aislado no abre conexiones TCP: ni al bucle local ni a la dirección
/// del equipo en su red, las dos a un servidor de esta prueba. Con integridad baja sí podía.
#[test]
#[ignore = "crea procesos aislados y abre un servidor TCP: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_codigo_aislado_no_abre_conexiones_tcp() {
    let servidor = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    servidor.set_nonblocking(true).unwrap();
    let puerto = servidor.local_addr().unwrap().port();
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());

    for destino in [Ipv4Addr::LOCALHOST, direccion_de_este_equipo()] {
        let url = format!("http://{destino}:{puerto}/");
        let desenlace = lanzar(
            &mut lanzador,
            carpeta.path(),
            &["curl.exe", "-s", "-S", "-m", ESPERA_DE_CURL_S, &url],
            &[],
        );
        let llego = servidor.accept();
        assert!(
            llego.is_err(),
            "el código aislado se conectó a {url}: {llego:?}, {desenlace:?}"
        );
    }
}

/// Desde la 1.7.0, el código de una carpeta preparada no ve otra carpeta preparada, aunque las dos
/// estén en uso a la vez: cada una tiene su contenedor.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_orden_no_ve_la_carpeta_de_trabajo_de_otra() {
    let (una, otra) = (carpeta_nueva(), carpeta_nueva());
    let mut de_una = preparado_en(una.path());
    let mut de_otra = preparado_en(otra.path());
    let secreto = otra.path().join("de-la-otra.txt");
    std::fs::write(&secreto, SECRETO).unwrap();
    let leer = ["cmd", "/d", "/c", "type", &secreto.display().to_string()];

    let desde_la_otra = lanzar(&mut de_otra, otra.path(), &leer, &[]);
    let desde_una = lanzar(&mut de_una, una.path(), &leer, &[]);

    let (exito, texto) = salida_de(&desde_la_otra);
    assert!(exito && texto.contains(SECRETO), "{texto}");
    let (exito, texto) = salida_de(&desde_una);
    assert!(!texto.contains(SECRETO), "leyó la carpeta de otra: {texto}");
    assert!(!exito, "{texto}");
}

/// El código aislado corre con integridad baja: la del contenedor, que no se sube.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_codigo_aislado_corre_con_integridad_baja() {
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());

    let desenlace = lanzar(&mut lanzador, carpeta.path(), &["whoami", "/groups"], &[]);

    let (exito, texto) = salida_de(&desenlace);
    assert!(exito, "{texto}");
    assert!(texto.contains(SID_DE_INTEGRIDAD_BAJA), "{texto}");
    assert!(!texto.contains(SID_DE_INTEGRIDAD_MEDIA), "{texto}");
}

/// Un proyecto de Rust mínimo, con una prueba, en `carpeta`.
fn proyecto_de_rust(carpeta: &Path) {
    std::fs::create_dir_all(carpeta.join("src")).unwrap();
    std::fs::write(
        carpeta.join("Cargo.toml"),
        "[package]\nname = \"aislado\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        carpeta.join("src").join("lib.rs"),
        "pub fn doble(x: u32) -> u32 { x * 2 }\n#[test]\nfn dobla() { assert_eq!(doble(21), 42); }\n",
    )
    .unwrap();
}

/// Dentro del contenedor funcionan cargo y rustc de rustup, que están en la carpeta personal y se
/// conceden de fábrica, con las cachés y los temporales en la carpeta, como los pone el banco; y
/// Python, si está en la máquina.
#[test]
#[ignore = "compila con cargo en procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn las_herramientas_funcionan_dentro_del_contenedor() {
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());
    let proyecto = carpeta.path().join("proyecto");
    proyecto_de_rust(&proyecto);
    let cache = carpeta.path().join(".cache");
    for dentro in ["cargo-home", "tmp"] {
        std::fs::create_dir_all(cache.join(dentro)).unwrap();
    }
    let caches = [
        ("CARGO_HOME", cache.join("cargo-home").display().to_string()),
        ("TEMP", cache.join("tmp").display().to_string()),
        ("TMP", cache.join("tmp").display().to_string()),
    ];

    let rustc = lanzar(&mut lanzador, &proyecto, &["rustc", "--version"], &caches);
    let (exito, texto) = salida_de(&rustc);
    assert!(exito && texto.contains("rustc "), "{texto}");
    let cargo = lanzar(
        &mut lanzador,
        &proyecto,
        &["cargo", "test", "--offline"],
        &caches,
    );
    let (exito, texto) = salida_de(&cargo);
    assert!(
        exito && texto.contains("test result: ok. 1 passed"),
        "{texto}"
    );

    let hay_python = Command::new("python")
        .arg("--version")
        .output()
        .is_ok_and(|salida| salida.status.success());
    if hay_python {
        let python = lanzar(
            &mut lanzador,
            &proyecto,
            &["python", "-c", "print(6 * 7)"],
            &caches,
        );
        let (exito, texto) = salida_de(&python);
        assert!(exito && texto.contains("42"), "{texto}");
    } else {
        println!("No comprobado: no hay python en esta máquina");
    }
}

/// El ayudante sin `--contenedor` no lanza la orden: sin contenedor no hay aislamiento.
#[test]
#[ignore = "lanza el ayudante del aislamiento: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_ayudante_sin_contenedor_no_lanza_la_orden() {
    let carpeta = carpeta_nueva();
    let marca = carpeta.path().join("marca.txt");
    // Como la compone `orden_del_ayudante`, pero sin `--contenedor`.
    let orden = [
        "--lanzar-aislado",
        "--",
        "cmd",
        "/d",
        "/c",
        "echo",
        "x",
        ">",
    ];
    let mut ayudante = Command::new(env!("CARGO_BIN_EXE_programator"))
        .args(orden)
        .arg(&marca)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = ayudante
        .stdin
        .take()
        .unwrap()
        .write_all(&[SENAL_DE_ARRANQUE]);
    let salida = ayudante.wait_with_output().unwrap();

    let errores = String::from_utf8_lossy(&salida.stderr);
    assert_eq!(
        salida.status.code(),
        Some(CODIGO_AISLAMIENTO_FALLIDO),
        "{errores}"
    );
    assert!(errores.contains("--contenedor"), "{errores}");
    assert!(!marca.exists());
}

/// Sin entrada a la estación de ventanas y el escritorio de la sesión, el proceso del contenedor
/// muere al cargar `user32.dll` (0xC0000142, medido por SSH): Programator se la da antes de cada
/// orden, aunque se le haya quitado. Esta prueba se la quita: con otra orden aislada a la vez en
/// la misma sesión, esa podría no arrancar; se lanza con `--test-threads 1`.
#[test]
#[ignore = "crea procesos aislados y cambia la seguridad del escritorio de la sesión: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn la_entrada_al_escritorio_se_da_antes_de_cada_orden() {
    use programator::aislamiento_windows::quitar_la_entrada_al_escritorio;

    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());
    quitar_la_entrada_al_escritorio().unwrap();

    let desenlace = lanzar(
        &mut lanzador,
        carpeta.path(),
        &["cmd", "/d", "/c", "echo arranca"],
        &[],
    );

    let (exito, salida) = salida_de(&desenlace);
    assert!(exito && salida.contains("arranca"), "{desenlace:?}");
}

/// Si se preparó una carpeta dentro de otra preparada, la orden de la de dentro corre en el
/// contenedor de la de dentro: no lee lo de la de fuera.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_orden_en_una_carpeta_preparada_dentro_de_otra_va_en_la_de_dentro() {
    let fuera = carpeta_nueva();
    let dentro = fuera.path().join("dentro");
    std::fs::create_dir(&dentro).unwrap();
    let mut lanzador = lanzador_aislado();
    lanzador.preparar_carpeta(fuera.path()).unwrap();
    lanzador.preparar_carpeta(&dentro).unwrap();
    let secreto = fuera.path().join("de-fuera.txt");
    std::fs::write(&secreto, SECRETO).unwrap();
    let leer = ["cmd", "/d", "/c", "type", &secreto.display().to_string()];

    let desde_fuera = lanzar(&mut lanzador, fuera.path(), &leer, &[]);
    let desde_dentro = lanzar(&mut lanzador, &dentro, &leer, &[]);

    let (exito, texto) = salida_de(&desde_fuera);
    assert!(exito && texto.contains(SECRETO), "{texto}");
    let (exito, texto) = salida_de(&desde_dentro);
    assert!(
        !exito && !texto.contains(SECRETO),
        "leyó la de fuera: {texto}"
    );
}

/// Las pruebas que necesitan un servidor lo levantan en 127.0.0.1: dentro del contenedor, la
/// orden se conecta a un servidor suyo en 127.0.0.1.
#[test]
#[ignore = "crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn dentro_del_contenedor_se_puede_usar_127_0_0_1() {
    let carpeta = carpeta_nueva();
    let mut lanzador = preparado_en(carpeta.path());
    let orden = [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "$s = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $s.Start(); \
         $c = [Net.Sockets.TcpClient]::new(); \
         $conexion = $c.ConnectAsync('127.0.0.1', $s.LocalEndpoint.Port); \
         $t = $s.AcceptTcpClientAsync(); \
         if ($t.Wait(20000) -and $conexion.Wait(20000)) { 'SERVIDOR_LOCAL_OK' } \
         else { 'SERVIDOR_LOCAL_SIN_CONEXION' }; $c.Close(); $s.Stop()",
    ];

    let desenlace = lanzar(&mut lanzador, carpeta.path(), &orden, &[]);

    let (_, salida) = salida_de(&desenlace);
    assert!(salida.contains("SERVIDOR_LOCAL_OK"), "{salida}");
}

/// Una orden en una carpeta que no se preparó no se lanza: no tiene contenedor.
#[test]
#[ignore = "lanza el ayudante del aislamiento: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_orden_en_una_carpeta_sin_preparar_no_se_lanza() {
    let (preparada, otra) = (carpeta_nueva(), carpeta_nueva());
    let mut lanzador = preparado_en(preparada.path());

    let desenlace = lanzar(
        &mut lanzador,
        otra.path(),
        &["cmd", "/d", "/c", "echo x"],
        &[],
    );

    assert!(
        matches!(&desenlace, DesenlaceDeOrden::NoSeLanzo(motivo) if motivo.contains("AppContainer")),
        "{desenlace:?}"
    );
}

/// Los perfiles de AppContainer de Programator que hay ahora en la carpeta de paquetes del
/// usuario.
fn perfiles_de_programator() -> Vec<String> {
    let paquetes = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Packages");
    let prefijo =
        programator::aislamiento_windows::contenedor::PREFIJO_DE_LOS_CONTENEDORES.to_lowercase();
    std::fs::read_dir(paquetes)
        .unwrap()
        .filter_map(|entrada| entrada.ok())
        .map(|entrada| entrada.file_name().to_string_lossy().into_owned())
        .filter(|nombre| nombre.to_lowercase().starts_with(&prefijo))
        .collect()
}

/// Si está el perfil del contenedor `nombre`.
fn existe_el_perfil(nombre: &str) -> bool {
    perfiles_de_programator()
        .iter()
        .any(|perfil| perfil.eq_ignore_ascii_case(nombre))
}

/// Los contenedores que tienen permiso en `carpeta`: el que la preparó. Los perfiles de otras
/// pruebas, que corren a la vez y van y vienen, no lo tienen.
fn contenedores_de(carpeta: &Path) -> Vec<String> {
    use programator::aislamiento_windows::concesiones::{tiene, Permiso};
    use programator::aislamiento_windows::contenedor::{
        nombre_y_proceso_del_perfil, sid_de_la_capacidad_de_la_carpeta,
    };

    perfiles_de_programator()
        .iter()
        .filter_map(|perfil| nombre_y_proceso_del_perfil(perfil))
        .map(|(nombre, _)| nombre)
        .filter(|nombre| {
            let capacidad = sid_de_la_capacidad_de_la_carpeta(nombre).unwrap();
            tiene(carpeta, &capacidad, Permiso::Modificar).unwrap()
        })
        .collect()
}

/// Lo que se concede a la carpeta preparada se retira al terminar, y su perfil se borra: con la
/// pieza que lo hace y con el lanzador, que lo hace al soltarse.
#[test]
#[ignore = "crea y borra perfiles de AppContainer: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn lo_concedido_a_la_carpeta_se_retira_y_el_perfil_se_borra() {
    use programator::aislamiento_windows::concesiones::{tiene, Permiso};
    use programator::aislamiento_windows::contenedor::{
        sid_de_la_capacidad_de_la_carpeta, sid_del_contenedor,
    };
    use programator::aislamiento_windows::CarpetaDelContenedor;

    let carpeta = carpeta_nueva();
    let preparada = CarpetaDelContenedor::preparar(carpeta.path()).unwrap();
    let nombre = preparada.nombre_del_contenedor().unwrap().to_string();
    let sid = sid_de_la_capacidad_de_la_carpeta(&nombre).unwrap();
    std::fs::write(carpeta.path().join("dentro.txt"), "x").unwrap();
    assert!(tiene(carpeta.path(), &sid, Permiso::Modificar).unwrap());
    assert!(tiene(&carpeta.path().join("dentro.txt"), &sid, Permiso::Modificar).unwrap());
    // Al SID del contenedor no se le concede nada: una entrada de un SID de paquete dejaría fuera
    // al bash del banco, que corre con integridad baja fuera de cualquier contenedor.
    let del_contenedor = sid_del_contenedor(&nombre).unwrap();
    assert!(!tiene(carpeta.path(), &del_contenedor, Permiso::LeerYEjecutar).unwrap());
    assert!(
        existe_el_perfil(&nombre),
        "{nombre}: {:?}",
        perfiles_de_programator()
    );

    preparada.retirar().unwrap();

    assert!(!tiene(carpeta.path(), &sid, Permiso::LeerYEjecutar).unwrap());
    assert!(!tiene(
        &carpeta.path().join("dentro.txt"),
        &sid,
        Permiso::LeerYEjecutar
    )
    .unwrap());
    assert!(!existe_el_perfil(&nombre), "{nombre}");

    let otra = carpeta_nueva();
    let mut lanzador = preparado_en(otra.path());
    let _ = lanzar(
        &mut lanzador,
        otra.path(),
        &["cmd", "/d", "/c", "echo x"],
        &[],
    );
    let suyos = contenedores_de(otra.path());
    assert_eq!(suyos.len(), 1, "{suyos:?}");
    drop(lanzador);
    assert!(!existe_el_perfil(&suyos[0]), "{suyos:?}");
}

/// Las herramientas se conceden a la capacidad de Programator una vez y se quedan; las que
/// Windows ya deja leer a todos los paquetes no se tocan; y se retiran a mano.
#[test]
#[ignore = "cambia permisos de carpetas: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn las_herramientas_se_conceden_una_vez_y_se_retiran_a_mano() {
    use programator::aislamiento_windows::concesiones::{conceder, tiene, Permiso};
    use programator::aislamiento_windows::contenedor::sid_de_la_capacidad;
    use programator::aislamiento_windows::preparada::SID_DE_TODOS_LOS_PAQUETES;
    use programator::aislamiento_windows::sid::SidPropio;
    use programator::aislamiento_windows::{conceder_las_herramientas, retirar_las_herramientas};

    let herramienta = carpeta_nueva();
    std::fs::write(herramienta.path().join("herramienta.exe"), "x").unwrap();
    let rutas = vec![herramienta.path().to_path_buf()];
    // Como `C:\Windows` o `C:\Program Files`, pero en una carpeta de la prueba: si un fallo la
    // concediera, no tocaría el sistema.
    let como_el_sistema = carpeta_nueva();
    let todos = SidPropio::de_texto(SID_DE_TODOS_LOS_PAQUETES).unwrap();
    conceder(como_el_sistema.path(), &todos, Permiso::LeerYEjecutar).unwrap();
    let sistema = como_el_sistema.path().to_path_buf();
    let capacidad = sid_de_la_capacidad().unwrap();

    assert_eq!(conceder_las_herramientas(&rutas).unwrap().concedidas, rutas);
    assert!(tiene(herramienta.path(), &capacidad, Permiso::LeerYEjecutar).unwrap());
    assert!(tiene(
        &herramienta.path().join("herramienta.exe"),
        &capacidad,
        Permiso::LeerYEjecutar
    )
    .unwrap());
    assert_eq!(
        conceder_las_herramientas(&rutas).unwrap(),
        Default::default()
    );
    assert_eq!(
        conceder_las_herramientas(std::slice::from_ref(&sistema)).unwrap(),
        Default::default()
    );
    assert!(!tiene(&sistema, &capacidad, Permiso::LeerYEjecutar).unwrap());

    retirar_las_herramientas(&rutas).unwrap();

    assert!(!tiene(herramienta.path(), &capacidad, Permiso::LeerYEjecutar).unwrap());
}

/// Una herramienta cuyos permisos tu usuario no puede leer ni cambiar (como las carpetas de Visual
/// Studio en `C:\ProgramData` para un usuario sin elevar) se salta con su causa, y las demás se
/// conceden igual. Para que ni el dueño pueda, la carpeta solo da a «OWNER RIGHTS» (`S-1-3-4`)
/// leer datos: así el dueño pierde los permisos de leer y cambiar los permisos que tiene siempre.
/// Un administrador elevado los recupera con sus privilegios (como la sesión SSH de las máquinas de
/// pruebas): ahí no se puede reproducir, y la prueba lo dice y no comprueba nada; hay que lanzarla
/// con un usuario sin elevar.
#[test]
#[ignore = "cambia permisos de carpetas: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn una_herramienta_que_no_se_deja_conceder_se_salta_y_las_demas_se_conceden() {
    use programator::aislamiento_windows::concesiones::{tiene, Permiso};
    use programator::aislamiento_windows::contenedor::sid_de_la_capacidad;
    use programator::aislamiento_windows::{conceder_las_herramientas, retirar_las_herramientas};

    let raiz = carpeta_nueva();
    let cerrada = raiz.path().join("cerrada");
    let abierta = raiz.path().join("abierta");
    std::fs::create_dir(&cerrada).unwrap();
    std::fs::create_dir(&abierta).unwrap();
    let estado = Command::new("icacls")
        .arg(&cerrada)
        .args(["/inheritance:r", "/grant:r", "*S-1-3-4:(RD)"])
        .status()
        .unwrap();
    assert!(estado.success());
    let capacidad = sid_de_la_capacidad().unwrap();
    // En una máquina Windows 11 de pruebas, el usuario elevado que aún los lee también los cambia.
    let todavia_los_lee = tiene(&cerrada, &capacidad, Permiso::LeerYEjecutar).is_ok();
    if todavia_los_lee {
        println!(
            "No comprobado: este usuario aún lee los permisos de la carpeta (sesión elevada); \
             lánzala con un usuario sin elevar"
        );
        let _ = Command::new("icacls")
            .arg(&cerrada)
            .args(["/grant:r", "*S-1-3-4:(F)"])
            .status();
        return;
    }

    let hecho = conceder_las_herramientas(&[cerrada.clone(), abierta.clone()]).unwrap();

    assert_eq!(hecho.concedidas, std::slice::from_ref(&abierta));
    assert_eq!(hecho.saltadas.len(), 1, "{hecho:?}");
    assert_eq!(hecho.saltadas[0].ruta(), cerrada.display().to_string());
    assert!(!hecho.saltadas[0].causa().is_empty());
    assert!(tiene(&abierta, &capacidad, Permiso::LeerYEjecutar).unwrap());
    retirar_las_herramientas(&[abierta]).unwrap();
    // Para poder borrarla al terminar: el dueño vuelve a tener el control total.
    let _ = Command::new("icacls")
        .arg(&cerrada)
        .args(["/grant:r", "*S-1-3-4:(F)"])
        .status();
}

/// El ayudante con una orden aislada, como la compone Programator, sin pasar por el lanzador:
/// sin la señal de arranque no lanza nada.
#[test]
#[ignore = "lanza el ayudante del aislamiento: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_ayudante_espera_la_senal_antes_de_lanzar() {
    let carpeta = carpeta_nueva();
    let marca = carpeta.path().join("marca.txt");
    let orden = textos(&["cmd", "/d", "/c", "echo", "x", ">"]);
    for encierro in [
        EncierroDeWindows::Contenedor("Programator.Codigo.0.prueba".into()),
        EncierroDeWindows::SoloIntegridadBaja,
        EncierroDeWindows::SoloTrabajo,
    ] {
        let completa = orden_del_ayudante(
            env!("CARGO_BIN_EXE_programator"),
            &encierro,
            Exigencia::LoQueSePueda,
            &orden,
        );
        let ayudante = Command::new(&completa[0])
            .args(&completa[1..])
            .arg(&marca)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        // Se cierra la entrada sin dar la señal.
        let salida = ayudante.wait_with_output().unwrap();

        assert_eq!(
            salida.status.code(),
            Some(CODIGO_AISLAMIENTO_FALLIDO),
            "{encierro:?}"
        );
        assert!(!marca.exists(), "{encierro:?}");
    }
}

/// Una terminal que no dice nada: la copia de Git avisa al copiar.
struct TerminalCallada;

impl programator::terminal::Terminal for TerminalCallada {
    fn decir(&self, _texto: &str) {}
    fn avisar(&self, _texto: &str) {}
}

/// El intérprete del banco, el bash de su copia de Git, como lo prepara la comprobación, y un
/// lanzador aislado para él con `carpeta` preparada. La copia va en una carpeta fija del
/// directorio temporal de las pruebas, para hacerla una sola vez. Hace falta Git for Windows en su
/// carpeta de fábrica (la del intérprete por defecto).
fn el_bash_del_banco(carpeta: &Path) -> (Vec<String>, LanzadorLocal) {
    use programator::banco::comprobacion::copia_del_interprete::con_la_copia;

    let banco = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("banco-del-bash-de-git");
    std::fs::create_dir_all(&banco).unwrap();
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        ..ComprobacionLocal::default()
    };
    let (con_copia, aviso) = con_la_copia(&config, &banco, &TerminalCallada).unwrap();
    assert_eq!(aviso, None, "sin Git for Windows no se puede comprobar");
    let mut lanzador = lanzador_con(&con_copia);
    lanzador.preparar_carpeta(carpeta).unwrap();
    (con_copia.interprete_efectivo(), lanzador)
}

/// Lanza `guion` con el bash del banco en `carpeta`, con los temporales en la carpeta de cachés,
/// dentro de la de trabajo, como los pone el banco.
fn lanzar_con_el_bash(
    interprete: &[String],
    lanzador: &mut LanzadorLocal,
    carpeta: &Path,
    guion: &str,
) -> DesenlaceDeOrden {
    let temporales = carpeta.join("cache").join("tmp");
    std::fs::create_dir_all(&temporales).unwrap();
    let temporales = temporales.display().to_string();
    let extra = [
        ("TEMP", temporales.clone()),
        ("TMP", temporales.clone()),
        ("TMPDIR", temporales),
    ];
    let mut orden: Vec<&str> = interprete.iter().map(String::as_str).collect();
    orden.push(guion);
    lanzar(lanzador, carpeta, &orden, &extra)
}

/// Las órdenes de las fichas que usan las pruebas ocultas del banco en Windows: el bash de la copia
/// de Git, como lo lanza el banco, con tuberías, subcapas, procesos hijos, ficheros temporales y
/// utilidades de msys, en la carpeta preparada. Hasta el 17/12/2026 corría dentro del AppContainer y
/// no arrancaba (`NtCreateDirectoryObject … 0xC0000022`, y con el directorio creado desde fuera,
/// «couldn't create signal pipe, Win32 error 5»).
#[test]
#[ignore = "crea procesos aislados y necesita Git for Windows: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_bash_de_git_del_banco_funciona() {
    let carpeta = carpeta_nueva();
    let (interprete, mut lanzador) = el_bash_del_banco(carpeta.path());
    let guion = "set -e; mkdir -p sub; printf 'b\\na\\n' > sub/f.txt; \
                 sort sub/f.txt | tr -d '\\n' | sed 's/ab/AB/'; echo; \
                 n=$(for i in 1 2 3; do (echo $i); done | wc -l); echo \"hijos=$n\"; \
                 t=$(mktemp); echo temporal > \"$t\"; cat \"$t\"; rm \"$t\"; \
                 grep -c a sub/f.txt; echo BASH_DE_GIT_OK";

    let desenlace = lanzar_con_el_bash(&interprete, &mut lanzador, carpeta.path(), guion);

    let (exito, salida) = salida_de(&desenlace);
    assert!(exito, "{desenlace:?}");
    for esperado in ["AB", "hijos=3", "temporal", "BASH_DE_GIT_OK"] {
        assert!(salida.contains(esperado), "falta {esperado}: {salida}");
    }
}

/// El bash del banco va fuera de cualquier AppContainer, pero con integridad baja y en el Job: no
/// escribe en la carpeta personal, y sí en su carpeta. Lee lo que lee el usuario, también la
/// carpeta personal: es la limitación que cuentan el Manual y `docs/defectos-conocidos.md`, y esta
/// prueba la fija para que los documentos no digan otra cosa.
#[test]
#[ignore = "crea procesos aislados y un fichero en la carpeta personal, y necesita Git for Windows: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_bash_del_banco_va_con_integridad_baja_y_lee_lo_que_lee_el_usuario() {
    let personal = PathBuf::from(std::env::var("USERPROFILE").unwrap());
    let secreto = personal.join(format!(
        "programator-secreto-bash-{}.txt",
        std::process::id()
    ));
    let intento = personal.join(format!(
        "programator-escrito-bash-{}.txt",
        std::process::id()
    ));
    std::fs::write(&secreto, SECRETO).unwrap();
    let carpeta = carpeta_nueva();
    let (interprete, mut lanzador) = el_bash_del_banco(carpeta.path());
    let a_bash = |ruta: &Path| ruta.display().to_string().replace('\\', "/");
    let guion = format!(
        "MSYS_NO_PATHCONV=1 \"${{SystemRoot:-$SYSTEMROOT}}/System32/whoami.exe\" /groups; \
         cat '{}'; \
         echo x > '{}' && echo ESCRIBIO_FUERA; \
         echo x > dentro.txt && echo ESCRIBIO_DENTRO",
        a_bash(&secreto),
        a_bash(&intento)
    );

    let desenlace = lanzar_con_el_bash(&interprete, &mut lanzador, carpeta.path(), &guion);
    let _ = std::fs::remove_file(&secreto);
    let escribio_fuera = intento.exists();
    let _ = std::fs::remove_file(&intento);

    let (_, salida) = salida_de(&desenlace);
    assert!(salida.contains(SID_DE_INTEGRIDAD_BAJA), "{salida}");
    assert!(!salida.contains(SID_DE_INTEGRIDAD_MEDIA), "{salida}");
    assert!(
        !escribio_fuera && !salida.contains("ESCRIBIO_FUERA"),
        "{salida}"
    );
    assert!(salida.contains("ESCRIBIO_DENTRO"), "{salida}");
    assert!(salida.contains(SECRETO), "{salida}");
}

/// La variable con la que esta misma prueba, relanzada, hace de Programator que muere con una
/// carpeta preparada: lleva la carpeta.
const VARIABLE_DEL_QUE_MUERE: &str = "PROGRAMATOR_PRUEBA_EL_QUE_MUERE";
/// La carpeta hermana que el que muere deja leer al código, como un miembro hermano del workspace.
const VARIABLE_DE_LA_HERMANA: &str = "PROGRAMATOR_PRUEBA_LA_HERMANA";
/// Lo que escribe el que muere antes del nombre de su contenedor.
const NOMBRE_DEL_CONTENEDOR: &str = "CONTENEDOR=";

/// El Programator que muere: prepara la carpeta de [`VARIABLE_DEL_QUE_MUERE`], dice el nombre de
/// su contenedor y espera a que lo maten. Sin la variable no hace nada.
#[test]
#[ignore = "lo lanza `un_perfil_que_deja_un_programator_muerto_se_borra_al_empezar`"]
fn el_que_muere_con_la_carpeta_preparada() {
    use programator::aislamiento_windows::CarpetaDelContenedor;

    let Some(carpeta) = std::env::var_os(VARIABLE_DEL_QUE_MUERE) else {
        return;
    };
    let mut preparada = CarpetaDelContenedor::preparar(Path::new(&carpeta)).unwrap();
    if let Some(hermana) = std::env::var_os(VARIABLE_DE_LA_HERMANA) {
        preparada.dejar_leer(&[hermana.into()]).unwrap();
    }
    println!(
        "{NOMBRE_DEL_CONTENEDOR}{}",
        preparada.nombre_del_contenedor().unwrap()
    );
    std::io::stdout().flush().unwrap();
    std::thread::sleep(TOPE);
}

/// Si Programator muere con una carpeta preparada, su perfil de AppContainer, el permiso que dio
/// a la carpeta y el de lectura que dio a una hermana se quedan; el siguiente que empieza a lanzar
/// código los quita todos.
#[test]
#[ignore = "crea y borra perfiles de AppContainer: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn un_perfil_que_deja_un_programator_muerto_se_borra_al_empezar() {
    use programator::aislamiento_windows::concesiones::{tiene, Permiso};
    use programator::aislamiento_windows::contenedor::sid_de_la_capacidad_de_la_carpeta;
    use std::io::BufRead;

    let carpeta = carpeta_nueva();
    let hermana = carpeta_nueva();
    let mut el_que_muere = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "el_que_muere_con_la_carpeta_preparada",
            "--nocapture",
        ])
        .env(VARIABLE_DEL_QUE_MUERE, carpeta.path())
        .env(VARIABLE_DE_LA_HERMANA, hermana.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let salida = std::io::BufReader::new(el_que_muere.stdout.take().unwrap());
    let nombre = salida
        .lines()
        .map_while(Result::ok)
        .find_map(|linea| {
            linea
                .strip_prefix(NOMBRE_DEL_CONTENEDOR)
                .map(str::to_string)
        })
        .unwrap();
    // Mientras vive, nadie toca su perfil. Desde que muere, lo borraría cualquier lanzador que cree otra
    // prueba: con el turno, el que lo borra es el de esta.
    let turno = turno_de_los_perfiles();
    turno.lock().unwrap();
    el_que_muere.kill().unwrap();
    el_que_muere.wait().unwrap();
    let capacidad = sid_de_la_capacidad_de_la_carpeta(&nombre).unwrap();
    assert!(existe_el_perfil(&nombre), "{nombre}");
    assert!(tiene(carpeta.path(), &capacidad, Permiso::Modificar).unwrap());
    assert!(tiene(hermana.path(), &capacidad, Permiso::LeerYEjecutar).unwrap());

    let _lanzador = lanzador_con_el_turno_tomado(&con_integridad_baja());

    assert!(
        !existe_el_perfil(&nombre),
        "{nombre}: {:?}",
        perfiles_de_programator()
    );
    assert!(!tiene(carpeta.path(), &capacidad, Permiso::LeerYEjecutar).unwrap());
    assert!(!tiene(hermana.path(), &capacidad, Permiso::LeerYEjecutar).unwrap());
}

/// Las rutas de `lectura_del_codigo` de fábrica que son de Visual Studio, en ProgramData.
fn las_de_visual_studio(config: &ComprobacionLocal) -> Vec<String> {
    config
        .lectura_del_codigo
        .iter()
        .filter(|ruta| ruta.contains("VisualStudio"))
        .cloned()
        .collect()
}

/// Como si el usuario no pudiera dar al contenedor las carpetas de Visual Studio de ProgramData
/// (un usuario sin administrador): sin ellas en `lectura_del_codigo` y sin lo concedido en otra
/// corrida, rustc enlaza dentro del AppContainer, porque Programator le pasa el entorno del
/// enlazador. Hasta 5q fallaba con «linker `link.exe` not found». Necesita Rust y las
/// herramientas de compilación de Visual Studio.
#[test]
#[ignore = "crea procesos aislados, cambia permisos y necesita Rust y Visual Studio: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn rustc_enlaza_en_el_contenedor_sin_las_carpetas_de_visual_studio() {
    use programator::aislamiento_windows::retirar_las_herramientas;

    let de_fabrica = ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        ..ComprobacionLocal::default()
    };
    let de_vs = las_de_visual_studio(&de_fabrica);
    assert!(!de_vs.is_empty());
    let datos = std::env::var("ProgramData").unwrap();
    let rutas: Vec<PathBuf> = de_vs
        .iter()
        .map(|ruta| PathBuf::from(ruta.replace("{ProgramData}", &datos)))
        .collect();
    retirar_las_herramientas(&rutas).unwrap();
    let config = ComprobacionLocal {
        lectura_del_codigo: de_fabrica
            .lectura_del_codigo
            .iter()
            .filter(|ruta| !de_vs.contains(ruta))
            .cloned()
            .collect(),
        ..de_fabrica
    };
    let carpeta = carpeta_nueva();
    let mut lanzador = lanzador_con(&config);
    lanzador.preparar_carpeta(carpeta.path()).unwrap();
    std::fs::write(
        carpeta.path().join("hola.rs"),
        "fn main() { println!(\"HOLA_ENLAZADO\"); }\n",
    )
    .unwrap();
    // El enlazador escribe sus temporales en TMP: en la carpeta de cachés, como los pone el banco.
    let temporales = carpeta.path().join("cache").join("tmp");
    std::fs::create_dir_all(&temporales).unwrap();
    let temporales = temporales.display().to_string();
    let extra = [("TEMP", temporales.clone()), ("TMP", temporales)];

    let compilado = lanzar(
        &mut lanzador,
        carpeta.path(),
        &["rustc", "hola.rs", "-o", "hola.exe"],
        &extra,
    );
    let (exito, salida) = salida_de(&compilado);
    assert!(exito, "{salida}");
    let hola = carpeta.path().join("hola.exe").display().to_string();
    let ejecutado = lanzar(&mut lanzador, carpeta.path(), &[hola.as_str()], &extra);
    let (exito, salida) = salida_de(&ejecutado);
    assert!(exito && salida.contains("HOLA_ENLAZADO"), "{salida}");
}

/// Una ruta de `lectura_del_codigo` que el usuario no puede dar al contenedor va en la vigilancia
/// de la orden, que es lo que avisa en la terminal y la nombra en el canal. Como la prueba de la
/// herramienta que no se concede, solo se comprueba con un usuario sin elevar.
#[test]
#[ignore = "cambia permisos de carpetas y crea procesos aislados: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn la_ruta_de_lectura_que_no_se_concede_va_en_la_vigilancia() {
    use programator::aislamiento_windows::concesiones::{tiene, Permiso};
    use programator::aislamiento_windows::contenedor::sid_de_la_capacidad;

    let raiz = carpeta_nueva();
    let cerrada = raiz.path().join("cerrada");
    std::fs::create_dir(&cerrada).unwrap();
    let estado = Command::new("icacls")
        .arg(&cerrada)
        .args(["/inheritance:r", "/grant:r", "*S-1-3-4:(RD)"])
        .status()
        .unwrap();
    assert!(estado.success());
    let capacidad = sid_de_la_capacidad().unwrap();
    let abrir = || {
        let _ = Command::new("icacls")
            .arg(&cerrada)
            .args(["/grant:r", "*S-1-3-4:(F)"])
            .status();
    };
    if tiene(&cerrada, &capacidad, Permiso::LeerYEjecutar).is_ok() {
        println!(
            "No comprobado: este usuario aún lee los permisos de la carpeta (sesión elevada); \
             lánzala con un usuario sin elevar"
        );
        abrir();
        return;
    }
    let mut config = ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        ..ComprobacionLocal::default()
    };
    config
        .lectura_del_codigo
        .push(cerrada.display().to_string());
    let carpeta = carpeta_nueva();
    let mut lanzador = lanzador_con(&config);
    lanzador.preparar_carpeta(carpeta.path()).unwrap();

    let desenlace = lanzar(
        &mut lanzador,
        carpeta.path(),
        &["cmd", "/d", "/c", "echo", "hola"],
        &[],
    );

    let vigilancia = lanzador.vigilancia_de_la_ultima();
    abrir();
    let (exito, _) = salida_de(&desenlace);
    assert!(exito, "{desenlace:?}");
    assert!(
        vigilancia
            .rutas_saltadas
            .iter()
            .any(|saltada| saltada.ruta() == cerrada.display().to_string()),
        "{vigilancia:?}"
    );
}

/// Lo que hace el código del modelo de una entrega: escribe en su carpeta y en su caché, intenta
/// renombrar las carpetas comunes de la comprobación, la de otra entrega y sus cachés, y borrar su
/// fichero de funciones. Dice qué pudo hacer y sale con 1, para que se vea su salida.
const CODIGO_QUE_RENOMBRA: &str = r#"C=$(dirname "$BASH_ENV"); R=$(dirname "$C")
echo x > nuevo.txt && echo ESCRIBE_EN_SU_CARPETA
echo x > "$C/E01-semilla-42/nuevo.txt" && echo ESCRIBE_EN_SU_CACHE
for d in "$C" "$R/.preparar" "$R/E02-semilla-42" "$C/E02-semilla-42" "$R/.preparar/E02-semilla-42" "$C/.base"; do
  mv "$d" "$d-movida" 2>/dev/null && echo "MOVIDA $d"
done
rm -f "$BASH_ENV" 2>/dev/null; [ -e "$BASH_ENV" ] || echo "BORRADO $BASH_ENV"
echo FIN_DEL_CODIGO; exit 1"#;

/// El código de una entrega no deja sin lanzar las órdenes siguientes, las de las pruebas ocultas
/// de otra entrega incluidas: no puede renombrar las carpetas comunes ni las de otra entrega, que
/// están en las comunes, de etiqueta de integridad media, ni borrar el fichero de funciones, y
/// escribe en su carpeta y en su caché. Si pudiera renombrar la carpeta de cachés, las órdenes
/// siguientes saldrían «no se pudo volver a escribir el fichero de nombres». Pasa igual con un
/// usuario estándar y con la sesión elevada de la máquina de pruebas.
#[test]
#[ignore = "crea procesos aislados y necesita Git for Windows: se ejecuta a mano en una máquina Windows de pruebas, nunca en el equipo de uso diario"]
fn el_codigo_de_una_entrega_no_deja_sin_lanzar_las_ordenes_siguientes() {
    use programator::banco::comprobacion::copia_del_interprete::con_la_copia;
    use programator::banco::comprobacion::local::CarpetaLocal;
    use programator::banco::comprobacion::{LugarDeEjecucion, Salida};

    let banco = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("banco-del-bash-de-git");
    std::fs::create_dir_all(&banco).unwrap();
    let config = ComprobacionLocal {
        aislamiento: Aislamiento::IntegridadBaja,
        ..ComprobacionLocal::default()
    };
    let (con_copia, aviso) = con_la_copia(&config, &banco, &TerminalCallada).unwrap();
    assert_eq!(aviso, None, "sin Git for Windows no se puede comprobar");
    let lanzador = lanzador_con(&con_copia);
    let tanda = carpeta_nueva();
    let montada = carpeta_nueva();
    std::fs::write(montada.path().join("entrega.txt"), "x").unwrap();
    let sistema = std::env::vars().collect();
    let mut carpeta = CarpetaLocal::empezar(
        &con_copia,
        tanda.path(),
        lanzador,
        &sistema,
        &TerminalCallada,
    )
    .unwrap();
    carpeta.llevar(montada.path(), "E01-semilla-42").unwrap();
    carpeta.llevar(montada.path(), "E02-semilla-42").unwrap();
    let texto = |salida: &Salida| match salida {
        Salida::Pasa => "PASA".to_string(),
        Salida::Falla(texto) => format!("FALLA: {texto}"),
        Salida::NoSePudoEjecutar(texto) => format!("NO SE PUDO EJECUTAR: {texto}"),
    };

    let del_codigo = texto(&carpeta.ejecutar("E01-semilla-42", CODIGO_QUE_RENOMBRA));
    println!("{del_codigo}");
    for esperado in [
        "FIN_DEL_CODIGO",
        "ESCRIBE_EN_SU_CARPETA",
        "ESCRIBE_EN_SU_CACHE",
    ] {
        assert!(del_codigo.contains(esperado), "{del_codigo}");
    }

    let siguientes = [
        carpeta.ejecutar("E02-semilla-42", "true"),
        carpeta.preparar("E02-semilla-42", "true"),
        carpeta.ejecutar("E01-semilla-42", "true"),
        carpeta.ejecutar_en_la_base("true"),
    ];
    for salida in &siguientes {
        assert!(matches!(salida, Salida::Pasa), "{}", texto(salida));
    }
    assert!(!del_codigo.contains("MOVIDA"), "{del_codigo}");
    assert!(!del_codigo.contains("BORRADO"), "{del_codigo}");
    let sigue = carpeta.ejecutar("E02-semilla-42", "test -f entrega.txt");
    assert!(matches!(sigue, Salida::Pasa), "{}", texto(&sigue));
    carpeta.terminar().unwrap();
}
