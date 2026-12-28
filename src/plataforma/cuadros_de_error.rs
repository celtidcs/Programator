//! Que Windows no abra un cuadro de error en medio de un lanzamiento.
//!
//! **Qué resuelve.** Con un ejecutable dañado (cortado, o con la cabecera a cero), Windows abre un
//! cuadro dentro de la propia llamada que lanza el proceso, y la llamada no vuelve hasta que
//! alguien lo cierra. El tiempo máximo de una orden todavía no cuenta, porque aún no hay proceso, y
//! la biblioteca estándar no deja lanzar otro mientras tanto. En una tarea programada o por SSH no
//! hay nadie que vea el cuadro. Si lo que falta es una biblioteca, el cuadro lo abre el proceso ya
//! lanzado, que se queda esperando.
//!
//! **Cómo.** Con `SEM_FAILCRITICALERRORS`, «The system does not display the critical-error-handler
//! message box. Instead, the system sends the error to the calling process», y Microsoft lo
//! recomienda para todos los programas: «Best practice is that all applications call the
//! process-wide SetErrorMode function with a parameter of SEM_FAILCRITICALERRORS at startup. This
//! is to prevent error mode dialogs from hanging the application»
//! (<https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode>).
//!
//! **Lo heredan los hijos.** «A child process inherits the error mode of its parent process» (la
//! misma página): el motor, las órdenes del proyecto y las pruebas aisladas del banco tampoco abren
//! el cuadro y terminan con el código del error. No se toca `SEM_NOGPFAULTERRORBOX`: el informe de
//! errores de Windows sigue como estuviera para un programa que se cae.

/// Quita los cuadros de error de este proceso y de los que lance, sin cambiar lo demás del modo de
/// error. Solo hace algo la primera vez: el modo es de todo el proceso, y la documentación pide que
/// los hilos no lo cambien cada uno por su lado. Se llama al empezar el programa y también donde se
/// prepara cada orden, por si quien la lanza no es el programa, como en las pruebas de la
/// biblioteca. Fuera de Windows no hay nada que quitar.
pub fn quitar() {
    #[cfg(windows)]
    {
        use std::sync::Once;
        use windows_sys::Win32::System::Diagnostics::Debug::{
            GetErrorMode, SetErrorMode, SEM_FAILCRITICALERRORS,
        };

        static UNA_VEZ: Once = Once::new();
        // SAFETY: ninguna de las dos recibe punteros ni tiene condiciones que cumplir: leen y
        // cambian un número del proceso. `SetErrorMode` pone el modo entero, así que se le pasa el
        // que ya había con este añadido.
        UNA_VEZ.call_once(|| unsafe {
            SetErrorMode(GetErrorMode() | SEM_FAILCRITICALERRORS);
        });
    }
}

#[cfg(all(test, windows))]
mod pruebas {
    use crate::motor::clave::ClaveDelMotor;
    use crate::motor::encaje::{CapasPedidas, EnCpu};
    use crate::motor::proceso::{Reparto, ServidorLocal};
    use crate::orden_acotada::{ejecutar_con_tope, DesenlaceDeOrden};
    use crate::plataforma::ejecutable_danado::pruebas_apoyo::ejecutables_danados;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;

    /// Le dice al hijo de estas pruebas qué ejecutable dañado tiene que lanzar.
    const VARIABLE_DEL_HIJO: &str = "PROGRAMATOR_PRUEBA_EJECUTABLE_DANADO";
    /// Le dice al hijo por dónde lo lanza: [`COMO_ORDEN`] o [`COMO_MOTOR`].
    const VARIABLE_DEL_CAMINO: &str = "PROGRAMATOR_PRUEBA_CAMINO";
    const COMO_ORDEN: &str = "orden";
    const COMO_MOTOR: &str = "motor";
    /// Lo que escribe el hijo cuando el lanzamiento vuelve con su error.
    const AVISO_DEL_HIJO: &str = "el lanzamiento ha vuelto: ";
    /// Lo que se espera al hijo. Sin cuadro tarda menos de un segundo; con él no termina nunca.
    const PLAZO_DEL_HIJO: Duration = Duration::from_secs(60);

    /// El cuerpo del hijo de [`un_ejecutable_danado_no_deja_colgado_el_lanzamiento`]: sin la
    /// variable, no hace nada.
    #[test]
    fn hijo_que_lanza_un_ejecutable_danado() {
        let Ok(danado) = std::env::var(VARIABLE_DEL_HIJO) else {
            return;
        };
        let motivo = match std::env::var(VARIABLE_DEL_CAMINO).as_deref() {
            Ok(COMO_ORDEN) => lanzar_como_orden(&danado),
            Ok(COMO_MOTOR) => lanzar_como_motor(Path::new(&danado)),
            otro => panic!("{otro:?}"),
        };
        println!("{AVISO_DEL_HIJO}{motivo}");
    }

    fn lanzar_como_orden(danado: &str) -> String {
        match ejecutar_con_tope(danado, &[], Path::new("."), Duration::from_secs(5)) {
            DesenlaceDeOrden::NoSeLanzo(motivo) => motivo,
            otro => panic!("{otro:?}"),
        }
    }

    fn lanzar_como_motor(danado: &Path) -> String {
        let config: crate::config::Config =
            toml::from_str("[motor]\nmodelo = \"m.gguf\"\n").unwrap();
        ServidorLocal::arrancar(
            &config.motor,
            danado,
            Path::new("m.gguf"),
            Reparto {
                capas_gpu: CapasPedidas::Fijas(0),
                en_cpu: EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &ClaveDelMotor::de_texto("c"),
            std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap_err()
        .to_string()
    }

    /// Espera al hijo hasta `plazo`; si no termina, lo mata, y con él se cierra su cuadro.
    fn termina_a_tiempo(hijo: &mut Child, plazo: Duration) -> bool {
        let limite = Instant::now() + plazo;
        while Instant::now() < limite {
            if hijo.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        hijo.kill().unwrap();
        hijo.wait().unwrap();
        false
    }

    /// El hijo empieza con el modo de error por defecto, el que abre los cuadros, aunque quien
    /// lanza las pruebas los tenga quitados: es lo que pide `CREATE_DEFAULT_ERROR_MODE`
    /// (<https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags>).
    #[test]
    fn un_ejecutable_danado_no_deja_colgado_el_lanzamiento() {
        let carpeta = tempfile::tempdir().unwrap();
        let danados = ejecutables_danados(carpeta.path());
        let casos = danados
            .iter()
            .flat_map(|danado| [COMO_ORDEN, COMO_MOTOR].map(|camino| (danado, camino)));
        for (danado, camino) in casos {
            let mut hijo = Command::new(std::env::current_exe().unwrap())
                .args([
                    "plataforma::cuadros_de_error::pruebas::hijo_que_lanza_un_ejecutable_danado",
                    "--exact",
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .env(VARIABLE_DEL_HIJO, danado)
                .env(VARIABLE_DEL_CAMINO, camino)
                .creation_flags(CREATE_DEFAULT_ERROR_MODE)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let a_tiempo = termina_a_tiempo(&mut hijo, PLAZO_DEL_HIJO);
            let salida = std::io::read_to_string(hijo.stdout.take().unwrap()).unwrap();
            assert!(
                a_tiempo,
                "«{}» dejó colgado el lanzamiento ({camino})",
                danado.display()
            );
            assert!(salida.contains(AVISO_DEL_HIJO), "{salida}");
            assert!(salida.contains("dañado o incompleto"), "{salida}");
        }
    }
}
