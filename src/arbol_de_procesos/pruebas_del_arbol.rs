//! Ayudas de las pruebas que comprueban que no queda vivo nada del árbol de una orden o del motor:
//! órdenes que lanzan procesos con su pid anotado, y la espera a que mueran.

use crate::plataforma::ordenes_de_prueba::{
    escribir_guion_ejecutable, matar_proceso, proceso_vive,
};
use std::path::Path;
use std::time::{Duration, Instant};

/// Los pids anotados en `fichero`, uno por línea.
pub(crate) fn pids_anotados(fichero: &Path) -> Vec<u32> {
    std::fs::read_to_string(fichero)
        .unwrap_or_default()
        .lines()
        .filter_map(|linea| linea.trim().parse().ok())
        .collect()
}

/// Espera, como mucho `plazo`, a que mueran los de `lista`; devuelve los que siguen vivos y los
/// mata, para no dejar nada en la máquina aunque la prueba falle.
pub(crate) fn vivos_tras(lista: &[u32], plazo: Duration) -> Vec<u32> {
    let limite = Instant::now() + plazo;
    loop {
        let vivos: Vec<u32> = lista.iter().copied().filter(|p| proceso_vive(*p)).collect();
        if vivos.is_empty() || Instant::now() >= limite {
            for proceso in &vivos {
                matar_proceso(*proceso);
            }
            return vivos;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Espera, como mucho `plazo`, a que `fichero` tenga `cuantos` pids anotados.
pub(crate) fn esperar_anotados(fichero: &Path, cuantos: usize, plazo: Duration) {
    let limite = Instant::now() + plazo;
    while pids_anotados(fichero).len() < cuantos && Instant::now() < limite {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Lo que vive, en segundos, el nieto de [`deja_un_nieto_y_termina`]. Las pruebas miden con él si
/// una orden volvió sin esperarlo: con 64 hilos de pruebas en Windows, solo arrancar `powershell`
/// llegó a tardar casi 19 s (medido el 19/12/2026 en una máquina Windows 11 de pruebas), así que
/// un tope fijo pequeño fallaba a veces sin que la orden esperara al nieto.
pub(crate) const VIDA_DEL_NIETO_S: u64 = 120;

/// Una orden que lanza un nieto que tarda [`VIDA_DEL_NIETO_S`], anota su pid en `fichero` y
/// termina enseguida, dejándolo vivo con la salida abierta. El fichero aparece entero de una vez.
pub(crate) fn deja_un_nieto_y_termina(fichero: &Path) -> Vec<String> {
    let ruta = fichero.display().to_string();
    #[cfg(windows)]
    {
        vec![
            "powershell".into(),
            "-NoProfile".into(),
            "-Command".into(),
            format!(
                "$p = Start-Process -FilePath ping -ArgumentList '-n','{VIDA_DEL_NIETO_S}',\
                 '127.0.0.1' -NoNewWindow -PassThru; Set-Content -Path '{ruta}.tmp' -Value $p.Id; \
                 Move-Item -Path '{ruta}.tmp' -Destination '{ruta}'"
            ),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![
            "sh".into(),
            "-c".into(),
            format!("sleep {VIDA_DEL_NIETO_S} & echo $! > \"$0.tmp\" && mv \"$0.tmp\" \"$0\""),
            ruta,
        ]
    }
}

/// Lo que viven, en segundos, los procesos que tardan de [`arbol_con_un_huerfano`]: mucho más que
/// [`PLAZO_PARA_EL_ARBOL`], para que el árbol no termine solo antes de que la prueba lo corte.
const VIDA_DEL_ARBOL_S: u32 = 600;

/// Lo que una prueba espera, como mucho, a que el árbol de [`arbol_con_un_huerfano`] esté entero.
/// En Windows, con 64 hilos de pruebas a la vez, cada `powershell` anidado tarda segundos en
/// arrancar: con 60 s de plazo, el árbol a veces no llegaba a estar entero. Normalmente está en
/// menos de un segundo en Linux y en unos pocos en Windows, y la prueba no espera más.
pub(crate) const PLAZO_PARA_EL_ARBOL: Duration = Duration::from_secs(300);

/// Un árbol de tres niveles, escrito en `carpeta`: n1 lanza n2, y n2 lanza dos procesos que tardan
/// (uno con `setsid` en Linux, que sale del grupo), un tercer nivel que lanza otro, y un proceso
/// que queda huérfano mientras la orden sigue viva, cuyo pid va a `huerfano`. Los demás anotan su
/// pid en `pids`. Devuelve la orden de n1 y cuántos pids anota. El huérfano es el de
/// `( sleep 63 & )`, que en Linux se escapaba del recorrido.
pub(crate) fn arbol_con_un_huerfano(
    carpeta: &Path,
    pids: &Path,
    huerfano: &Path,
) -> (Vec<String>, usize) {
    let (f, h) = (pids.display(), huerfano.display());
    let v = VIDA_DEL_ARBOL_S;
    #[cfg(not(windows))]
    {
        let n2 = carpeta.join("n2.sh");
        escribir_guion_ejecutable(
            &n2,
            &format!(
                "#!/bin/sh\necho $$ >> '{f}'\nsleep {v} &\necho $! >> '{f}'\nsetsid sleep {v} &\n\
                 echo $! >> '{f}'\nsh -c 'echo $$ >> \"$0\"; sleep {v} & echo $! >> \"$0\"; wait' \
                 '{f}' &\n( sleep {v} & echo $! > '{h}' )\nwait\n"
            ),
        );
        let n1 = carpeta.join("n1.sh");
        escribir_guion_ejecutable(
            &n1,
            &format!("#!/bin/sh\necho $$ >> '{f}'\n'{}' &\nwait\n", n2.display()),
        );
        (vec![n1.display().to_string()], 6)
    }
    #[cfg(windows)]
    {
        // Varios procesos anotan a la vez en el mismo fichero, y en Windows `Add-Content` falla si
        // otro lo tiene abierto: cada anotación se reintenta hasta que entra.
        let anotar = format!(
            "function Anotar($valor) {{ for ($i = 0; $i -lt 600; $i++) {{ try {{ Add-Content \
             -Path '{f}' -Value $valor -ErrorAction Stop; return }} catch {{ Start-Sleep \
             -Milliseconds 50 }} }} }}\r\n"
        );
        let lanzar_guion = |guion: &Path| {
            format!(
                "Start-Process powershell -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass',\
                 '-File','{}' -NoNewWindow -PassThru",
                guion.display()
            )
        };
        let tercero = carpeta.join("n3.ps1");
        escribir_guion_ejecutable(
            &tercero,
            &format!(
                "{anotar}$x = Start-Process ping -ArgumentList '-n','{v}','127.0.0.1' -NoNewWindow \
                 -PassThru\r\nAnotar $x.Id\r\nAnotar $PID\r\nWait-Process -Id $x.Id\r\n"
            ),
        );
        let deja_huerfano = carpeta.join("huerfano.ps1");
        escribir_guion_ejecutable(
            &deja_huerfano,
            &format!(
                "$y = Start-Process ping -ArgumentList '-n','{v}','127.0.0.1' -NoNewWindow \
                 -PassThru\r\nSet-Content -Path '{h}' -Value $y.Id\r\n"
            ),
        );
        let n2 = carpeta.join("n2.ps1");
        escribir_guion_ejecutable(
            &n2,
            &format!(
                "{anotar}Anotar $PID\r\n\
                 $a = Start-Process ping -ArgumentList '-n','{v}','127.0.0.1' -NoNewWindow -PassThru\r\n\
                 Anotar $a.Id\r\n\
                 $b = Start-Process cmd -ArgumentList '/c','ping -n {v} 127.0.0.1 >NUL' -NoNewWindow -PassThru\r\n\
                 Anotar $b.Id\r\n\
                 $c = {}\r\n\
                 $o = {}\r\n\
                 Wait-Process -Id $a.Id\r\n",
                lanzar_guion(&tercero),
                lanzar_guion(&deja_huerfano)
            ),
        );
        let n1 = carpeta.join("n1.ps1");
        escribir_guion_ejecutable(
            &n1,
            &format!(
                "{anotar}Anotar $PID\r\n$p = {}\r\nWait-Process -Id $p.Id\r\n",
                lanzar_guion(&n2)
            ),
        );
        (
            vec![
                "powershell".into(),
                "-NoProfile".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                n1.display().to_string(),
            ],
            6,
        )
    }
}

/// Lo que se comprueba tras cortar el árbol de [`arbol_con_un_huerfano`]: los pids que se
/// anotaron, los que siguen vivos y si el huérfano sigue vivo. Mata lo que quede.
pub(crate) fn lo_que_queda(pids: &Path, huerfano: &Path) -> (Vec<u32>, Vec<u32>, bool) {
    let anotados = pids_anotados(pids);
    let vivos = vivos_tras(&anotados, Duration::from_secs(8));
    let huerfano = pids_anotados(huerfano);
    let huerfano_vivo =
        !huerfano.is_empty() && !vivos_tras(&huerfano, Duration::from_secs(3)).is_empty();
    (anotados, vivos, huerfano_vivo)
}
