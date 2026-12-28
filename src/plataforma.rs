//! Lo que cambia de un sistema operativo a otro y el usuario ve escrito en la terminal.
//!
//! **Por qué existe este módulo.** Programator nació en Windows y sus mensajes decían
//! «programator.exe» en trece sitios distintos. En Linux el programa no se llama así, de modo que
//! cada uno de esos trece sitios habría pasado a dar una instrucción que no funciona. Eso no es un
//! detalle cosmético: es el arnés contando de sí mismo algo que no es cierto, que es justo el
//! defecto que persigue esta versión.
//!
//! La norma de la casa ya lo pedía por otra vía: las cadenas que ve el usuario se componen en un
//! solo sitio, no repartidas en literales gemelos. Aquí está ese sitio para lo que depende de la
//! plataforma.

/// Cómo se escribe el nombre del programa al decirle a alguien que lo ejecute.
///
/// En Windows el ejecutable lleva su extensión y se invoca tal cual. En cualquier otro sistema no
/// hay extensión, y quien esté en la carpeta tendrá que escribir `./programator`; el prefijo no se
/// pone aquí porque el nombre también aparece en frases donde no se está invocando nada.
#[cfg(windows)]
pub const NOMBRE_DEL_EJECUTABLE: &str = "programator.exe";

/// Cómo se escribe el nombre del programa fuera de Windows.
#[cfg(not(windows))]
pub const NOMBRE_DEL_EJECUTABLE: &str = "programator";

/// El vigilante del canal de Gestor Agentes, que el paquete lleva junto a Programator
/// (`src/arranque/vigilante.rs`).
#[cfg(windows)]
pub const NOMBRE_DEL_VIGILANTE: &str = "gestor-vigilante.exe";

/// El vigilante del canal fuera de Windows.
#[cfg(not(windows))]
pub const NOMBRE_DEL_VIGILANTE: &str = "gestor-vigilante";

/// La extensión de los ejecutables en este sistema, con su punto (`.exe` en Windows), o vacía si
/// no llevan. Sale de la biblioteca estándar (`std::env::consts::EXE_SUFFIX`).
pub const EXTENSION_DE_LOS_EJECUTABLES: &str = std::env::consts::EXE_SUFFIX;

/// Una ruta de ejemplo con la forma que tienen las rutas en este sistema.
///
/// Sale en los mensajes que enseñan a usar «--ruta». Un ejemplo con letra de unidad en Linux, o
/// uno que empieza por barra en Windows, le dice a quien lo lee que el programa no sabe dónde
/// está, y a partir de ahí ya no se fía del resto.
#[cfg(windows)]
pub const EJEMPLO_DE_RUTA: &str = "C:/ruta/a/tu/proyecto";

/// Una ruta de ejemplo fuera de Windows.
#[cfg(not(windows))]
pub const EJEMPLO_DE_RUTA: &str = "/ruta/a/tu/proyecto";

pub mod alias_de_la_tienda;
pub mod cuadros_de_error;
pub mod ejecutable_danado;
pub mod ejecutable_de_linux;
pub mod nombres;

/// El prefijo con que `canonicalize` marca en Windows las rutas extendidas.
const PREFIJO_EXTENDIDO: &str = r"\\?\";

/// El prefijo extendido de una ruta de red: `\\?\UNC\servidor\recurso\…`. Sin el prefijo, la misma
/// ruta es `\\servidor\recurso\…`: «To specify such a path using UNC, use the "\\?\UNC\" prefix.
/// For example, "\\?\UNC\server\share"», y «These prefixes are not used as part of the path
/// itself» (<https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation>).
const PREFIJO_EXTENDIDO_DE_RED: &str = r"\\?\UNC\";

/// Con lo que empieza una ruta de red sin el prefijo extendido.
const PREFIJO_DE_RED: &str = r"\\";

/// Una ruta sin el prefijo extendido `\\?\` que añade `canonicalize` en Windows.
///
/// Sigue siendo absoluta y válida sin él, y muchos programas no lo digieren: `cmd` no acepta un
/// directorio de trabajo así, y hay compiladores que no encuentran un fichero escrito de esa forma.
/// Una ruta de red (`\\?\UNC\srv\rec\p`) queda `\\srv\rec\p`: quitando solo `\\?\` quedaría
/// `UNC\srv\rec\p`, que es relativa.
pub fn sin_prefijo_extendido(ruta: &std::path::Path) -> std::path::PathBuf {
    let texto = ruta.to_string_lossy();
    if let Some(resto) = texto.strip_prefix(PREFIJO_EXTENDIDO_DE_RED) {
        return std::path::PathBuf::from(format!("{PREFIJO_DE_RED}{resto}"));
    }
    match texto.strip_prefix(PREFIJO_EXTENDIDO) {
        Some(resto) => std::path::PathBuf::from(resto),
        None => ruta.to_path_buf(),
    }
}

/// La señal que terminó un proceso. Solo existe en Linux (`ExitStatusExt::signal`); en Windows un
/// proceso termina siempre con un código.
pub fn senal_de_salida(estado: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        estado.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = estado;
        None
    }
}

/// Órdenes de consola equivalentes en cada sistema, para las pruebas que necesitan un
/// comprobador de mentira.
///
/// **Por qué está aquí y no en cada prueba.** La puerta de verificación ejecuta la orden que diga
/// el TOML, sea cual sea: esa parte es agnóstica y no hay nada que arreglar en ella. Lo que no era
/// agnóstico eran las pruebas, que llamaban a `cmd /C` directamente y por tanto solo podían
/// ejecutarse en Windows. Se descubrió al pasar la suite dentro de un Linux de verdad: siete
/// pruebas fallaban, todas por lo mismo.
///
/// Vive en este módulo porque es exactamente su asunto —lo que cambia de un sistema a otro—, y
/// solo se compila al construir las pruebas, así que no entra en el binario de nadie.
#[cfg(test)]
pub mod ordenes_de_prueba {
    /// Una orden que escribe ese texto y termina con ese código de salida.
    ///
    /// Es el comprobador de mentira que usan las pruebas de la puerta: con código cero simula uno
    /// que acepta el fichero, y con cualquier otro uno que lo rechaza devolviendo su salida.
    pub fn eco_y_codigo(texto: &str, codigo: i32) -> Vec<String> {
        #[cfg(windows)]
        {
            vec![
                "cmd".into(),
                "/C".into(),
                format!("echo {texto} & exit {codigo}"),
            ]
        }
        #[cfg(not(windows))]
        {
            vec![
                "sh".into(),
                "-c".into(),
                format!("echo '{texto}'; exit {codigo}"),
            ]
        }
    }

    /// Una orden que escribe el valor de una variable de entorno y termina con 0.
    pub fn eco_de_variable(nombre: &str) -> Vec<String> {
        #[cfg(windows)]
        {
            vec!["cmd".into(), "/C".into(), format!("echo %{nombre}%")]
        }
        #[cfg(not(windows))]
        {
            vec!["sh".into(), "-c".into(), format!("echo \"${nombre}\"")]
        }
    }

    /// Una orden que escribe su directorio de trabajo y su carpeta de temporales, y falla para que
    /// la puerta devuelva esa salida.
    pub fn donde_trabaja_y_sus_temporales() -> Vec<String> {
        #[cfg(windows)]
        {
            vec![
                "cmd".into(),
                "/C".into(),
                "cd & echo %TEMP% & echo %TMP% & exit 1".into(),
            ]
        }
        #[cfg(not(windows))]
        {
            vec![
                "sh".into(),
                "-c".into(),
                "pwd; echo \"$TMPDIR\"; echo \"$TMPDIR\"; exit 1".into(),
            ]
        }
    }

    /// Una orden que vuelca el fichero que se le pase, y falla si no existe.
    ///
    /// Sirve para comprobar que el marcador `{fichero}` se sustituye de verdad: si no se
    /// sustituyera, la orden buscaría uno llamado literalmente «{fichero}» y fallaría.
    pub fn volcar_fichero() -> Vec<String> {
        #[cfg(windows)]
        {
            vec!["cmd".into(), "/C".into(), "type".into(), "{fichero}".into()]
        }
        #[cfg(not(windows))]
        {
            vec!["cat".into(), "{fichero}".into()]
        }
    }

    /// Una orden que vuelca el fichero que se le pase y termina con 1, para que la puerta devuelva
    /// lo que leyó: dice qué fichero recibió de verdad el comprobador.
    pub fn volcar_fichero_y_rechazar() -> Vec<String> {
        #[cfg(windows)]
        {
            ["cmd", "/C", "type", "{fichero}", "&", "exit", "1"]
                .map(String::from)
                .to_vec()
        }
        #[cfg(not(windows))]
        {
            ["sh", "-c", "cat \"$0\"; exit 1", "{fichero}"]
                .map(String::from)
                .to_vec()
        }
    }

    /// Mata sin contemplaciones el proceso con ese identificador.
    ///
    /// Se usa como red de seguridad: si una prueba entra en pánico a mitad, su proceso auxiliar
    /// se queda colgado en la máquina de quien ejecutó la suite. No devuelve si lo consiguió,
    /// porque lo normal es que ya estuviera muerto y eso no es un fallo.
    pub fn matar_proceso(identificador: u32) {
        #[cfg(windows)]
        let mut orden = {
            let mut o = std::process::Command::new("taskkill");
            o.args(["/F", "/PID", &identificador.to_string()]);
            o
        };
        #[cfg(not(windows))]
        let mut orden = {
            let mut o = std::process::Command::new("kill");
            o.args(["-9", &identificador.to_string()]);
            o
        };
        let _ = orden.output();
    }

    /// ¿Sigue vivo el proceso con ese identificador?
    ///
    /// Se apoya en programas del sistema en vez de en llamadas de bajo nivel, para no tener que
    /// escribir interfaz nativa a mano en una ayuda de pruebas. En Windows se pregunta a
    /// `tasklist`; fuera de Windows se manda la señal cero, que no hace nada salvo fallar si el
    /// proceso ya no está.
    ///
    /// **Cuidado con los procesos zombi.** En los sistemas de tipo Unix, un hijo muerto al que
    /// nadie ha recogido sigue existiendo para la señal cero. Aquí no molesta porque quien lo mata
    /// es `matar_y_esperar`, que espera por él y por tanto lo recoge; si alguna vez esta ayuda se
    /// usa en otro sitio, conviene recordarlo.
    pub fn proceso_vive(identificador: u32) -> bool {
        #[cfg(windows)]
        {
            let salida = std::process::Command::new("tasklist")
                .args(["/FI", &format!("PID eq {identificador}"), "/NH"])
                .output();
            match salida {
                Ok(salida) => {
                    String::from_utf8_lossy(&salida.stdout).contains(&identificador.to_string())
                }
                Err(_) => false,
            }
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("kill")
                .args(["-0", &identificador.to_string()])
                .output()
                .map(|salida| salida.status.success())
                .unwrap_or(false)
        }
    }

    /// Espera, como mucho `plazo`, a que el proceso `identificador` deje de existir. Devuelve si
    /// dejó de existir. Un proceso al que se acaba de matar puede tardar un momento en
    /// desaparecer: en Linux, hasta que quien lo hereda lo recoge.
    pub fn esperar_a_que_muera(identificador: u32, plazo: std::time::Duration) -> bool {
        let limite = std::time::Instant::now() + plazo;
        loop {
            if !proceso_vive(identificador) {
                return true;
            }
            if std::time::Instant::now() >= limite {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    /// Una orden que lanza un proceso hijo que tarda mucho (el nieto de quien la lance), escribe
    /// su identificador en `fichero` y espera a que termine. El fichero aparece entero de una
    /// vez: se escribe al lado y se renombra.
    ///
    /// Sirve para ver si al cortar una orden queda vivo lo que ella lanzó.
    pub fn lanzar_un_nieto_que_tarda(fichero: &std::path::Path) -> Vec<String> {
        let ruta = fichero.display().to_string();
        #[cfg(windows)]
        {
            vec![
                "powershell".into(),
                "-NoProfile".into(),
                "-Command".into(),
                format!(
                    "$p = Start-Process -FilePath ping -ArgumentList '-n','30','127.0.0.1' \
                     -NoNewWindow -PassThru; Set-Content -Path '{ruta}.tmp' -Value $p.Id; \
                     Move-Item -Path '{ruta}.tmp' -Destination '{ruta}'; Wait-Process -Id $p.Id"
                ),
            ]
        }
        #[cfg(not(windows))]
        {
            vec![
                "sh".into(),
                "-c".into(),
                "sleep 30 & echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0\"; wait".into(),
                ruta,
            ]
        }
    }

    /// Un guion, en `carpeta`, que hace lo mismo que [`lanzar_un_nieto_que_tarda`]: para lanzarlo
    /// como si fuera el binario del motor.
    pub fn guion_que_lanza_un_nieto(
        carpeta: &std::path::Path,
        fichero: &std::path::Path,
    ) -> std::path::PathBuf {
        let orden = lanzar_un_nieto_que_tarda(fichero);
        #[cfg(windows)]
        let (ruta, guion) = (
            carpeta.join("motor.cmd"),
            format!(
                "@{} {} {} \"{}\"\r\n",
                orden[0], orden[1], orden[2], orden[3]
            ),
        );
        #[cfg(not(windows))]
        let (ruta, guion) = (
            carpeta.join("motor.sh"),
            format!(
                "#!/bin/sh\nexec {} {} '{}' '{}'\n",
                orden[0], orden[1], orden[2], orden[3]
            ),
        );
        escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// El identificador que dejó en `fichero` [`lanzar_un_nieto_que_tarda`].
    pub fn nieto_anotado(fichero: &std::path::Path) -> u32 {
        std::fs::read_to_string(fichero)
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    /// Una orden que tarda mucho más de lo que ninguna prueba va a esperar.
    ///
    /// Es la que comprueba que el plazo de la puerta se respeta y que un comprobador colgado no
    /// deja el ciclo parado para siempre. También sirve para lanzar un proceso de mentira que
    /// siga vivo el rato suficiente: el primer elemento es el programa y el resto sus argumentos.
    ///
    /// Es un solo proceso, sin hijos, para que las pruebas que solo matan a lo que lanzaron no
    /// dejen nada vivo: un `cmd /C ping` dejaba el `ping` corriendo al matar el `cmd`.
    pub fn tardar_mucho() -> Vec<String> {
        #[cfg(windows)]
        {
            vec![
                "powershell".into(),
                "-NoProfile".into(),
                "-Command".into(),
                "Start-Sleep -Seconds 30".into(),
            ]
        }
        #[cfg(not(windows))]
        {
            vec!["sleep".into(), "30".into()]
        }
    }

    /// Escribe en `ruta` un guion que una prueba va a lanzar como programa: en Windows, un `.cmd`
    /// tal cual; fuera de Windows, con permiso de ejecución.
    ///
    /// **Por qué fuera de Windows no lo escribe este proceso.** Linux no deja ejecutar un fichero
    /// que alguien tiene abierto para escribir (`ETXTBSY`, «Text file busy»). Si este proceso lo
    /// escribiera, otra prueba que lanza un programa a la vez podría heredar el descriptor en el
    /// instante entre su `fork` y su `exec`, y el lanzamiento del guion fallaría. Se vio en Linux
    /// con la suite en paralelo: «no se pudo lanzar «…/motor.sh»: Text file busy (os error
    /// 26)». Lo escribe un `sh` aparte, que lo cierra al terminar, y este proceso nunca lo abre.
    pub fn escribir_guion_ejecutable(ruta: &std::path::Path, contenido: &str) {
        #[cfg(windows)]
        {
            std::fs::write(ruta, contenido).unwrap();
        }
        #[cfg(not(windows))]
        {
            use std::io::Write;
            let mut escritor = std::process::Command::new("sh")
                .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
                .arg(ruta)
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut entrada = escritor.stdin.take().unwrap();
            entrada.write_all(contenido.as_bytes()).unwrap();
            drop(entrada);
            assert!(escritor.wait().unwrap().success(), "{}", ruta.display());
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_nombre_del_ejecutable_nunca_esta_vacio_ni_lleva_espacios() {
        // Se compone dentro de frases y se le pegan argumentos detrás. Un nombre vacío dejaría
        // instrucciones sin verbo, y uno con espacios las partiría en dos.
        assert!(!NOMBRE_DEL_EJECUTABLE.is_empty());
        assert!(!NOMBRE_DEL_EJECUTABLE.contains(' '));
    }

    /// El guion queda con lo que se le dio y se puede lanzar como programa.
    #[test]
    fn el_guion_escrito_se_lanza_y_lleva_lo_que_se_le_dio() {
        let carpeta = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let (ruta, contenido) = (carpeta.path().join("guion.cmd"), "@echo hola\r\n");
        #[cfg(not(windows))]
        let (ruta, contenido) = (carpeta.path().join("guion.sh"), "#!/bin/sh\necho hola\n");

        ordenes_de_prueba::escribir_guion_ejecutable(&ruta, contenido);

        let salida = std::process::Command::new(&ruta).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&salida.stdout).trim(), "hola");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), contenido);
    }

    #[test]
    #[cfg(windows)]
    fn en_windows_lleva_su_extension() {
        assert_eq!(NOMBRE_DEL_EJECUTABLE, "programator.exe");
    }

    #[test]
    #[cfg(not(windows))]
    fn fuera_de_windows_no_lleva_extension() {
        assert_eq!(NOMBRE_DEL_EJECUTABLE, "programator");
        assert!(!NOMBRE_DEL_EJECUTABLE.ends_with(".exe"));
    }
}
