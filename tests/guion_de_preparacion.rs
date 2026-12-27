//! Los guiones que preparan la carpeta portable, `preparar-portable.sh` y `preparar-portable.ps1`:
//! cómo ponen el motor. Sin red y sin el modelo: los paquetes son de mentira, con la forma de los de
//! llama.cpp para cada sistema, y donde el guion los descarga hay un `curl` que los copia desde el byte
//! en que se quedó, y anota qué se le pide.
//!
//! Los de Linux traen cada uno su carpeta (`llama-b13368/` y `cudart-llama-b13368-…/`), y el del
//! motor, enlaces en cadena (`libggml.so` → `libggml.so.1` → `libggml.so.1.3.0`); los de Windows son
//! planos. Mirado en los de la b13368 el 26/12/2026 y el 27/12/2026.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use programator::ficheros::huella_sha256_de_bytes;

/// La compilación de fábrica de mentira.
const FABRICA: &str = "b200";

/// Donde el guion desempaqueta antes de poner el motor; Programator mira el mismo nombre.
const PREPARACION: &str = programator::motor::puesta_al_dia::carpetas::CARPETA_DE_LA_PREPARACION;

/// La marca de un cambio del motor a medias.
const MARCA: &str = programator::motor::puesta_al_dia::cambio::NOMBRE_DE_LA_MARCA;

/// Lo que contiene cada fichero de un motor viejo o ajeno.
const DE_ANTES: &str = "de antes";

/// Lo que dice el `nvidia-smi` de mentira cuando hay tarjeta.
const TARJETA: &str = "Tarjeta de mentira, 8192 MiB";

/// Donde el guion espera el modelo de fábrica.
const MODELO: &str = "modelos/devstral-small-2-24b-Q4_K_M.gguf";

/// El modelo de fábrica mientras se descarga.
const MODELO_A_MEDIAS: &str = "modelos/Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf";

const BYTES_POR_GIB: u64 = 1 << 30;

/// Lo que tarda en volver un `nvidia-smi` colgado, y lo que se le da al guion para no esperarlo.
const SEGUNDOS_COLGADO: u64 = 60;
const PLAZO_CON_UNO_COLGADO: Duration = Duration::from_secs(30);

/// Lo que se espera a que desaparezca un proceso al que ya se ha matado.
const PLAZO_PARA_MORIR: Duration = Duration::from_secs(10);

/// Donde aparta el guion las bibliotecas de otra compilación.
const APARTADO: &str = "motor-apartado";

/// Dos bibliotecas de llama.cpp que el motor de fábrica no trae: con una sola no habría corte entre
/// apartar la primera y apartar la última.
const LAS_DE_OTRA: [&str; 2] = [sistema::DE_OTRA, sistema::DE_OTRA_TAMBIEN];

/// Una de las veces que se lanza el guion: sus opciones y lo que encuentra en el sistema.
struct Vez {
    rehacer: bool,
    con_modelo: bool,
    corte: Option<Corte>,
    /// Lo que dice `nvidia-smi` y el código con que termina.
    tarjeta: (&'static str, i32),
    /// Los GiB que dice el sistema que quedan libres; `None`, los de verdad.
    libres: Option<u32>,
    /// El servidor no deja reanudar una descarga.
    sin_reanudar: bool,
    /// Se va la conexión tras bajar un byte.
    se_corta: bool,
    /// El disco no deja ejecutar nada de lo que se ponga en él.
    #[cfg(unix)]
    noexec: bool,
    /// Los programas que fallan siempre.
    #[cfg(unix)]
    fallan: &'static [&'static str],
    /// Los que terminan bien sin hacer nada.
    #[cfg(unix)]
    sin_efecto: &'static [&'static str],
}

impl Default for Vez {
    fn default() -> Self {
        Self {
            rehacer: false,
            con_modelo: false,
            corte: None,
            tarjeta: (TARJETA, 0),
            libres: None,
            sin_reanudar: false,
            se_corta: false,
            #[cfg(unix)]
            noexec: false,
            #[cfg(unix)]
            fallan: &[],
            #[cfg(unix)]
            sin_efecto: &[],
        }
    }
}

/// Un paquete de mentira: su nombre y sus ficheros, con su contenido.
struct Paquete {
    nombre: &'static str,
    ficheros: &'static [(&'static str, &'static str)],
    /// Los enlaces, con su destino.
    enlaces: &'static [(&'static str, &'static str)],
}

/// Una carpeta portable con su guion, la lista de compilaciones y los paquetes ya descargados.
struct Portable {
    /// Se borra al acabar la prueba.
    _temporal: tempfile::TempDir,
    raiz: PathBuf,
}

impl Portable {
    fn nueva() -> Self {
        Self::con(&sistema::PAQUETES)
    }

    fn con(paquetes: &[Paquete]) -> Self {
        Self::en("portable", paquetes)
    }

    /// Una en una carpeta que se llama `nombre`.
    fn en(nombre: &str, paquetes: &[Paquete]) -> Self {
        let temporal = tempfile::tempdir().unwrap();
        let raiz = temporal.path().join(nombre);
        std::fs::create_dir(&raiz).unwrap();
        let portable = Self {
            _temporal: temporal,
            raiz,
        };
        let en = |ruta: &str| portable.raiz.join(ruta);
        for carpeta in ["motor", "descargas", "publicados", "herramientas"] {
            std::fs::create_dir(en(carpeta)).unwrap();
        }
        let guion = Path::new(env!("CARGO_MANIFEST_DIR")).join(sistema::GUION);
        std::fs::copy(guion, en(sistema::GUION)).unwrap();
        std::fs::write(en("programator.ejemplo.toml"), "").unwrap();
        let mut lista = format!("fabrica = \"{FABRICA}\"\n\n[[compilacion]]\n");
        lista.push_str(&format!("version = \"{FABRICA}\"\n"));
        for paquete in paquetes {
            let ruta = en("publicados").join(paquete.nombre);
            empaquetar(paquete, &ruta);
            let bytes = std::fs::read(&ruta).unwrap();
            lista.push_str(&format!(
                "\n[[compilacion.paquete]]\nvariante = \"{}\"\nnombre = \"{}\"\nsha256 = \"{}\"\n\
                 bytes = {}\n",
                sistema::VARIANTE,
                paquete.nombre,
                huella_sha256_de_bytes(&bytes),
                bytes.len()
            ));
            std::fs::copy(&ruta, en("descargas").join(paquete.nombre)).unwrap();
        }
        std::fs::write(en("motor/compatibles.toml"), lista).unwrap();
        portable
    }

    fn herramientas(&self) -> PathBuf {
        self.raiz.join("herramientas")
    }

    /// El segundo paquete, el de CUDA: dónde lo deja el guion al bajarlo y lo que tiene publicado.
    fn el_de_cuda(&self) -> (PathBuf, Vec<u8>) {
        let nombre = sistema::PAQUETES[1].nombre;
        let publicado = std::fs::read(self.raiz.join("publicados").join(nombre)).unwrap();
        (self.raiz.join("descargas").join(nombre), publicado)
    }

    /// Lo que se le ha pedido al servidor desde la última vez que se miró: el nombre del fichero y
    /// desde qué byte.
    fn pedidos(&self) -> Vec<String> {
        let ruta = self.raiz.join("publicados/pedidos");
        let hay = std::fs::read_to_string(&ruta).unwrap_or_default();
        let _ = std::fs::remove_file(&ruta);
        hay.lines().map(str::to_owned).collect()
    }

    /// Escribe `ruta`, dentro de la carpeta, con `bytes` ceros que no llegan a ocupar su sitio.
    fn escribir_vacio(&self, ruta: &str, bytes: u64) {
        let ruta = self.raiz.join(ruta);
        std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        let fichero = std::fs::File::create(&ruta).unwrap();
        fichero.set_len(bytes).unwrap();
    }

    /// Lanza el guion sin el modelo y devuelve si terminó bien y lo que dijo.
    fn preparar(&self, rehacer: bool, corte: Option<Corte>) -> (bool, String) {
        self.lanzar(&Vez {
            rehacer,
            corte,
            ..Vez::default()
        })
    }

    /// Lanza el guion como dice `vez`. El `nvidia-smi` es siempre de mentira: el de la máquina, si lo
    /// hay, puede tardar un segundo en fallar.
    fn lanzar(&self, vez: &Vez) -> (bool, String) {
        let mut orden = sistema::orden(&self.raiz, vez);
        self.terminar_con_tarjeta(&mut orden, vez.tarjeta)
    }

    /// Lanza `orden` como `terminar`, con un `nvidia-smi` que dice `tarjeta`.
    fn terminar_con_tarjeta(&self, orden: &mut Command, tarjeta: (&str, i32)) -> (bool, String) {
        let carpeta = self.raiz.join("nvidia");
        std::fs::create_dir_all(&carpeta).unwrap();
        sistema::escribir_nvidia_smi(&carpeta, tarjeta);
        self.terminar(orden)
    }

    /// Lanza `orden` con el `nvidia-smi` que haya en la carpeta `nvidia`, y devuelve si terminó bien y
    /// lo que dijo.
    fn terminar(&self, orden: &mut Command) -> (bool, String) {
        let antes = std::env::var_os("PATH").unwrap_or_default();
        let rutas = std::iter::once(self.raiz.join("nvidia")).chain(std::env::split_paths(&antes));
        orden.env("PATH", std::env::join_paths(rutas).unwrap());
        let salida = orden.current_dir(&self.raiz).output().unwrap();
        let dicho = [salida.stdout, salida.stderr]
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .concat();
        (salida.status.success(), dicho)
    }

    /// Un motor viejo en `carpeta`, dentro de las herramientas, con su ficha o sin ella.
    fn poner_uno_de_antes(&self, carpeta: &str, con_ficha: bool) {
        let carpeta = self.herramientas().join(carpeta);
        std::fs::create_dir_all(&carpeta).unwrap();
        for nombre in [sistema::MOTOR, sistema::BIBLIOTECA] {
            let ruta = carpeta.join(nombre);
            std::fs::write(&ruta, DE_ANTES).unwrap();
            sistema::hacer_ejecutable(&ruta);
        }
        if con_ficha {
            std::fs::write(carpeta.join("motor.toml"), ficha("b100")).unwrap();
        }
    }

    /// Comprueba que el motor de fábrica está entero, suelto en las herramientas, con su ficha y sin
    /// que quede nada de la preparación.
    fn comprobar_el_de_fabrica(&self, caso: &str) {
        let h = self.herramientas();
        for (nombre, contenido) in lo_de_los_paquetes() {
            let leido = std::fs::read_to_string(h.join(&nombre));
            assert_eq!(leido.ok(), Some(contenido), "{caso}: {nombre}");
        }
        let escrita = std::fs::read_to_string(h.join("motor.toml")).unwrap();
        assert!(
            escrita.contains(&format!("compilacion = \"{FABRICA}\"")),
            "{caso}"
        );
        assert!(!h.join(PREPARACION).exists(), "{caso}");
    }
}

/// Dónde se corta el guion: al lanzar `orden` por la vez que hace `vez`.
#[derive(Debug, Clone, Copy)]
struct Corte {
    orden: &'static str,
    vez: usize,
    como: Como,
}

#[derive(Debug, Clone, Copy)]
enum Como {
    /// El guion muere ahí.
    Muere,
    /// La orden falla, como con el disco lleno o un fichero en uso.
    Falla,
}

fn ficha(numero: &str) -> String {
    format!(
        "compilacion = \"{numero}\"\nvariante = \"{}\"\n",
        sistema::VARIANTE
    )
}

/// El nombre de un fichero sin la carpeta de su paquete.
fn suelto(ruta: &str) -> String {
    ruta.rsplit('/').next().unwrap().to_string()
}

/// Los ficheros y enlaces de los dos paquetes, sueltos, con lo que se lee en cada uno.
fn lo_de_los_paquetes() -> BTreeMap<String, String> {
    let mut hay = BTreeMap::new();
    for paquete in &sistema::PAQUETES {
        for (ruta, contenido) in paquete.ficheros {
            hay.insert(suelto(ruta), contenido.to_string());
        }
        for (enlace, _) in paquete.enlaces {
            hay.insert(suelto(enlace), "biblioteca".to_string());
        }
    }
    hay
}

/// Escribe `paquete` en `destino` con el `tar` del sistema, que en Windows también hace zip.
fn empaquetar(paquete: &Paquete, destino: &Path) {
    let dentro = tempfile::tempdir().unwrap();
    for (ruta, contenido) in paquete.ficheros {
        let ruta = dentro.path().join(ruta);
        std::fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        std::fs::write(&ruta, contenido).unwrap();
        sistema::hacer_ejecutable(&ruta);
    }
    for (enlace, a) in paquete.enlaces {
        sistema::enlazar(a, &dentro.path().join(enlace));
    }
    let lo_de_arriba: Vec<_> = std::fs::read_dir(dentro.path())
        .unwrap()
        .map(|entrada| entrada.unwrap().file_name())
        .collect();
    let hecho = Command::new(sistema::tar())
        .args(["-a", "-c", "-f"])
        .arg(destino)
        .arg("-C")
        .arg(dentro.path())
        .args(lo_de_arriba)
        .status()
        .unwrap();
    assert!(hecho.success(), "{}", paquete.nombre);
}

/// Una instalación nueva deja todo lo de los dos paquetes junto al motor.
#[test]
fn una_instalacion_nueva_pone_el_motor_entero() {
    let portable = Portable::nueva();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("nueva");
    let carpetas: Vec<_> = std::fs::read_dir(portable.herramientas())
        .unwrap()
        .map(|entrada| entrada.unwrap().path())
        .filter(|ruta| ruta.is_dir())
        .collect();
    assert!(carpetas.is_empty(), "{carpetas:?}");

    // Ya puesto, la vez siguiente no lo toca, y quita lo que quedara de una preparación.
    std::fs::create_dir(portable.herramientas().join(PREPARACION)).unwrap();
    std::fs::remove_dir_all(portable.raiz.join("descargas")).unwrap();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien && dicho.contains("ya esta"), "{dicho}");
    assert!(!dicho.contains("permiso"), "{dicho}");
    portable.comprobar_el_de_fabrica("la vez siguiente");
}

/// Rehacer cambia de verdad el motor que hubiera, y lo descarga si sus paquetes ya no están.
#[test]
fn rehacer_cambia_el_motor_que_hay() {
    let portable = Portable::nueva();
    portable.poner_uno_de_antes("", true);
    std::fs::remove_dir_all(portable.raiz.join("descargas")).unwrap();
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("rehacer");
}

/// Rehacer pone otra vez el motor, pero no tira lo que ya está bajado: lo que está bien no se pide, y
/// lo que está a medias sigue por donde iba.
#[test]
fn rehacer_aprovecha_lo_que_ya_esta_bajado() {
    let portable = Portable::nueva();
    portable.poner_uno_de_antes("", true);
    let (bajado, publicado) = portable.el_de_cuda();
    let mitad = publicado.len() / 2;
    std::fs::write(&bajado, &publicado[..mitad]).unwrap();
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("con uno a medias");
    let nombre = sistema::PAQUETES[1].nombre;
    assert_eq!(portable.pedidos(), [format!("{nombre} {mitad}")]);

    portable.poner_uno_de_antes("", true);
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("con los dos bajados");
    assert_eq!(portable.pedidos(), [""; 0]);
}

/// Lo bajado que no vale se borra y se baja entero en la misma vez, también si estaba a medias y no se
/// nota hasta reanudarlo.
#[test]
fn lo_bajado_que_no_vale_se_baja_otra_vez() {
    let nombre = sistema::PAQUETES[1].nombre;
    for rehacer in [false, true] {
        for (de_mas, desde) in [(-1, true), (0, false), (1, false)] {
            let portable = Portable::nueva();
            let (bajado, publicado) = portable.el_de_cuda();
            let bytes = publicado.len().checked_add_signed(de_mas).unwrap();
            std::fs::write(&bajado, vec![b'x'; bytes]).unwrap();
            let caso = format!("rehacer {rehacer}, {de_mas} bytes de más");
            let (bien, dicho) = portable.preparar(rehacer, None);
            assert!(bien, "{caso}: {dicho}");
            portable.comprobar_el_de_fabrica(&caso);
            let mut esperados = vec![format!("{nombre} 0")];
            if desde {
                esperados.insert(0, format!("{nombre} {bytes}"));
            }
            assert_eq!(portable.pedidos(), esperados, "{caso}");
        }
    }
}

/// Si la suma no se puede calcular no se sabe si lo bajado vale: el guion para, lo dice y no lo borra.
/// En Windows lo tiene abierto otro programa; en Linux falla `sha256sum`.
#[test]
fn si_la_suma_no_se_puede_calcular_no_se_borra_lo_bajado() {
    let portable = Portable::nueva();
    #[cfg(windows)]
    let abierto = {
        use std::os::windows::fs::OpenOptionsExt;
        let (bajado, _) = portable.el_de_cuda();
        let mut opciones = std::fs::OpenOptions::new();
        opciones.read(true).share_mode(0).open(&bajado).unwrap()
    };
    let (bien, dicho) = portable.lanzar(&Vez {
        #[cfg(unix)]
        fallan: &["sha256sum"],
        ..Vez::default()
    });
    #[cfg(windows)]
    drop(abierto);
    assert!(
        !bien && dicho.contains("no se ha podido calcular la suma"),
        "{dicho}"
    );
    for paquete in &sistema::PAQUETES {
        let esta = |donde| std::fs::read(portable.raiz.join(donde).join(paquete.nombre)).unwrap();
        assert_eq!(esta("descargas"), esta("publicados"), "{dicho}");
    }
    assert!(portable.pedidos().is_empty(), "{dicho}");
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("cuando ya se puede");
}

/// Si el servidor no deja reanudar, se baja desde cero.
#[test]
fn si_no_se_puede_reanudar_se_baja_desde_cero() {
    let portable = Portable::nueva();
    let (bajado, publicado) = portable.el_de_cuda();
    std::fs::write(&bajado, &publicado[..1]).unwrap();
    let (bien, dicho) = portable.lanzar(&Vez {
        sin_reanudar: true,
        ..Vez::default()
    });
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("sin reanudar");
    let nombre = sistema::PAQUETES[1].nombre;
    assert_eq!(
        portable.pedidos(),
        [format!("{nombre} 1"), format!("{nombre} 0")]
    );
}

/// Si se va la conexión, se dice que es eso y lo bajado se queda: la vez siguiente sigue desde ahí.
#[test]
fn si_se_corta_la_conexion_la_vez_siguiente_sigue() {
    let portable = Portable::nueva();
    let (bajado, publicado) = portable.el_de_cuda();
    std::fs::remove_file(&bajado).unwrap();
    let (bien, dicho) = portable.lanzar(&Vez {
        se_corta: true,
        ..Vez::default()
    });
    assert!(!bien && dicho.contains("la conexion se corto"), "{dicho}");
    assert_eq!(std::fs::read(&bajado).unwrap(), publicado[..1]);
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("tras el corte");
    let nombre = sistema::PAQUETES[1].nombre;
    assert_eq!(
        portable.pedidos(),
        [format!("{nombre} 0"), format!("{nombre} 1")]
    );
}

/// Una descarga que acaba bien y no es lo que debía ser, como la página de un portal que pide la
/// clave, no se queda: la vez siguiente se reanudaría detrás de ella.
#[test]
fn una_descarga_que_acaba_y_no_cuadra_no_se_queda() {
    let portable = Portable::nueva();
    let (bajado, publicado) = portable.el_de_cuda();
    let nombre = sistema::PAQUETES[1].nombre;
    let en_el_servidor = portable.raiz.join("publicados").join(nombre);
    std::fs::remove_file(&bajado).unwrap();
    std::fs::write(&en_el_servidor, "un portal").unwrap();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(!bien && dicho.contains("no coincide"), "{dicho}");
    assert!(dicho.contains("con las mismas opciones: se"), "{dicho}");
    assert!(!bajado.exists(), "{dicho}");
    assert_eq!(portable.pedidos(), [format!("{nombre} 0")]);

    std::fs::write(&en_el_servidor, publicado).unwrap();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("con el servidor bien");
}

/// Solo se dice que hay tarjeta NVIDIA si `nvidia-smi` termina bien y nombra una. Si está y falla, o
/// no nombra ninguna, se avisa, y el guion sigue y acaba bien.
#[test]
fn la_tarjeta_se_da_por_detectada_solo_si_nvidia_smi_la_nombra() {
    for (dice, codigo, la_hay) in [
        (TARJETA, 0, true),
        // Dos tarjetas, y de una no sabe la memoria.
        (
            "Tarjeta de mentira, 8192 MiB\nOtra de mentira, [N/A]",
            0,
            true,
        ),
        ("Otra de mentira, [N/A]", 0, true),
        // El código manda aunque nombre una.
        (TARJETA, 9, false),
        ("No devices were found", 0, false),
        // Como su queja cuando no habla con el controlador, que también lleva una coma.
        (
            "Failed: not the primary display, and in WDDM mode",
            0,
            false,
        ),
    ] {
        let caso = format!("«{dice}» con el código {codigo}");
        let portable = Portable::nueva();
        let (bien, dicho) = portable.lanzar(&Vez {
            tarjeta: (dice, codigo),
            ..Vez::default()
        });
        assert!(bien, "{caso}: {dicho}");
        assert_eq!(
            dicho.contains("Tarjeta NVIDIA detectada"),
            la_hay,
            "{caso}: {dicho}"
        );
        for linea in dice.lines() {
            assert_eq!(dicho.contains(linea), la_hay, "{caso}: {dicho}");
        }
        assert_eq!(
            dicho.contains("no nombra ninguna tarjeta"),
            !la_hay,
            "{caso}: {dicho}"
        );
        portable.comprobar_el_de_fabrica(&caso);
    }
}

/// Un `nvidia-smi` que no vuelve, como con el controlador estropeado, no deja el guion colgado: se deja
/// de esperar, se le mata, se avisa y se sigue. Tampoco se atasca con sus salidas llenas.
#[test]
fn un_nvidia_smi_colgado_no_cuelga_el_guion() {
    let portable = Portable::nueva();
    let guion = portable.raiz.join(sistema::GUION);
    let texto = std::fs::read_to_string(&guion).unwrap();
    // Un segundo de espera en lugar de diez.
    let con_menos = texto.replace(sistema::TOPE, sistema::TOPE_DE_UN_SEGUNDO);
    std::fs::write(&guion, con_menos).unwrap();
    let carpeta = portable.raiz.join("nvidia");
    std::fs::create_dir(&carpeta).unwrap();
    sistema::escribir_uno_colgado(&carpeta, SEGUNDOS_COLGADO);

    let empieza = Instant::now();
    let (bien, dicho) = portable.terminar(&mut sistema::orden(&portable.raiz, &Vez::default()));
    let ha_tardado = empieza.elapsed();
    assert!(
        ha_tardado < PLAZO_CON_UNO_COLGADO,
        "{ha_tardado:?}: {dicho}"
    );
    assert!(bien && dicho.contains("no contesta"), "{dicho}");
    assert!(!dicho.contains("Tarjeta NVIDIA detectada"), "{dicho}");
    portable.comprobar_el_de_fabrica("con uno colgado");
    let limite = Instant::now() + PLAZO_PARA_MORIR;
    while sistema::sigue_vivo(&carpeta) {
        assert!(Instant::now() < limite, "sigue vivo");
        std::thread::sleep(Duration::from_millis(100));
    }
    sistema::recoger_lo_que_dejo(&carpeta);
}

/// Si los paquetes no traen el motor, no se cambia nada: ni se toma el de otra carpeta ni se quita
/// el que hubiera.
#[test]
fn sin_el_motor_en_los_paquetes_no_se_cambia_nada() {
    let portable = Portable::con(&sistema::PAQUETES[1..]);
    for carpeta in ["", "motor-anterior"] {
        portable.poner_uno_de_antes(carpeta, true);
    }
    let (bien, dicho) = portable.preparar(true, None);
    assert!(!bien, "{dicho}");
    for carpeta in ["", "motor-anterior"] {
        let carpeta = portable.herramientas().join(carpeta);
        for (nombre, contenido) in [
            (sistema::MOTOR, DE_ANTES),
            (sistema::BIBLIOTECA, DE_ANTES),
            ("motor.toml", &ficha("b100")),
        ] {
            let leido = std::fs::read_to_string(carpeta.join(nombre));
            assert_eq!(leido.ok().as_deref(), Some(contenido), "{carpeta:?}");
        }
    }
    assert!(!portable.herramientas().join(PREPARACION).exists());
}

/// Los motores de las carpetas de Programator no se tocan ni se toman por el que se instala.
#[test]
fn los_motores_de_programator_no_se_tocan() {
    let portable = Portable::nueva();
    let carpetas = ["motor-anterior", "motor-intercambio", "motor-b150"];
    for carpeta in carpetas {
        portable.poner_uno_de_antes(carpeta, true);
    }
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("con otros motores");
    for carpeta in carpetas {
        let carpeta = portable.herramientas().join(carpeta);
        for nombre in [sistema::MOTOR, sistema::BIBLIOTECA] {
            let leido = std::fs::read_to_string(carpeta.join(nombre));
            assert_eq!(leido.ok().as_deref(), Some(DE_ANTES), "{carpeta:?}");
        }
        assert_eq!(
            std::fs::read_to_string(carpeta.join("motor.toml")).unwrap(),
            ficha("b100")
        );
    }
}

/// Los enlaces de las carpetas de Programator, aunque lleven a una biblioteca de las que hay arriba,
/// no hacen que se ponga otra vez el motor, y al rehacer no se borran, tampoco si no hay nada más.
/// La carpeta de un paquete que ya estaba antes de la primera instalación es de la persona.
#[cfg(target_os = "linux")]
#[test]
fn las_carpetas_que_no_son_del_guion_se_quedan() {
    let portable = Portable::nueva();
    let h = portable.herramientas();
    let suya = h.join("cudart-de-la-persona");
    std::fs::create_dir(&suya).unwrap();
    std::fs::write(suya.join("libcudart.so.12"), "de la persona").unwrap();
    // Con solo enlaces, como la del paquete del motor, pero con otro nombre o a otra cosa.
    let con_enlaces = [
        ("mis-bibliotecas", "libmia.so"),
        ("llama-mis-modelos", "mio.gguf"),
    ];
    for (carpeta, enlace) in con_enlaces {
        std::fs::create_dir(h.join(carpeta)).unwrap();
        sistema::enlazar("/no/esta", &h.join(carpeta).join(enlace));
    }
    let vacia = h.join("llama-vacia");
    std::fs::create_dir(&vacia).unwrap();
    let a_medias = h.join("motor-b150");
    std::fs::create_dir(&a_medias).unwrap();
    sistema::enlazar(sistema::BIBLIOTECA, &a_medias.join("libotra.so"));
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    assert!(suya.is_dir());
    let (bien, dicho) = portable.preparar(false, None);
    assert!(
        bien && dicho.contains("ya esta. Se salta el motor"),
        "{dicho}"
    );
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien, "{dicho}");
    assert!(std::fs::symlink_metadata(a_medias.join("libotra.so")).is_ok());
    assert!(vacia.is_dir());
    for (carpeta, enlace) in con_enlaces {
        let enlace = h.join(carpeta).join(enlace);
        assert!(std::fs::symlink_metadata(&enlace).is_ok(), "{enlace:?}");
    }
}

/// Un motor sin permiso de ejecución, que se pierde al copiarlo desde otro sistema, no se cambia por
/// el de fábrica: puede ser de la persona. Se le pone el permiso, y si no se puede, se dice.
#[cfg(target_os = "linux")]
#[test]
fn un_motor_sin_permiso_de_ejecucion_no_se_sustituye() {
    use std::os::unix::fs::PermissionsExt;
    for fallan in [&[][..], &["chmod"]] {
        let portable = Portable::nueva();
        portable.poner_uno_de_antes("", false);
        let h = portable.herramientas();
        let motor = h.join(sistema::MOTOR);
        std::fs::set_permissions(&motor, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (bien, dicho) = portable.lanzar(&Vez {
            fallan,
            ..Vez::default()
        });
        assert!(bien, "{dicho}");
        for nombre in [sistema::MOTOR, sistema::BIBLIOTECA] {
            let leido = std::fs::read_to_string(h.join(nombre));
            assert_eq!(leido.ok().as_deref(), Some(DE_ANTES), "{dicho}");
        }
        assert!(!h.join("motor.toml").exists());
        let permisos = std::fs::metadata(&motor).unwrap().permissions().mode();
        assert_eq!(permisos & 0o100 != 0, fallan.is_empty(), "{dicho}");
        assert_eq!(dicho.contains("se le ha puesto"), fallan.is_empty());
        assert_eq!(dicho.contains("no se le ha podido"), !fallan.is_empty());
    }
}

/// Si el motor es un enlace, el fichero está en otro sitio, y el guion no toca nada de fuera de su
/// carpeta: ni le cambia el permiso.
#[cfg(target_os = "linux")]
#[test]
fn si_el_motor_es_un_enlace_no_se_toca_el_fichero_de_fuera() {
    use std::os::unix::fs::PermissionsExt;
    let portable = Portable::nueva();
    let fuera = tempfile::tempdir().unwrap();
    let suyo = fuera.path().join("llama-server");
    std::fs::write(&suyo, "de la persona").unwrap();
    std::fs::set_permissions(&suyo, std::fs::Permissions::from_mode(0o644)).unwrap();
    let motor = portable.herramientas().join(sistema::MOTOR);
    sistema::enlazar(suyo.to_str().unwrap(), &motor);
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien && dicho.contains("Es un enlace"), "{dicho}");
    let permisos = std::fs::metadata(&suyo).unwrap().permissions().mode();
    assert_eq!(permisos & 0o777, 0o644, "{dicho}");
    assert!(std::fs::symlink_metadata(&motor).unwrap().is_symlink());
}

/// Si el permiso se puede poner y el motor sigue sin poderse ejecutar, el que no deja es el disco, y no
/// se manda repetir un `chmod` que no sirve. Aquí hace de disco un `chmod` que no hace nada.
#[cfg(target_os = "linux")]
#[test]
fn si_el_disco_no_deja_ejecutar_se_dice_que_es_eso() {
    use std::os::unix::fs::PermissionsExt;
    let portable = Portable::nueva();
    portable.poner_uno_de_antes("", false);
    let motor = portable.herramientas().join(sistema::MOTOR);
    std::fs::set_permissions(&motor, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (bien, dicho) = portable.lanzar(&Vez {
        sin_efecto: &["chmod"],
        ..Vez::default()
    });
    assert!(bien && dicho.contains("noexec"), "{dicho}");
    assert!(!dicho.contains("chmod +x"), "{dicho}");
}

/// En una instalación nueva en un disco así se dice a la primera, y de un `programator` que está y no se
/// puede ejecutar no se dice que falta.
#[cfg(target_os = "linux")]
#[test]
fn una_instalacion_nueva_en_un_disco_que_no_deja_ejecutar_lo_dice() {
    let portable = Portable::nueva();
    std::fs::write(portable.raiz.join("programator"), "").unwrap();
    let (bien, dicho) = portable.lanzar(&Vez {
        noexec: true,
        ..Vez::default()
    });
    assert!(bien && dicho.contains("Motor colocado"), "{dicho}");
    assert!(
        dicho.contains("Tiene permiso de ejecucion, pero este disco"),
        "{dicho}"
    );
    assert!(dicho.contains("pero no se puede ejecutar"), "{dicho}");
    assert!(!dicho.contains("No se ha encontrado el eje"), "{dicho}");
}

/// Si no se puede desempaquetar porque el disco no admite enlaces, no se culpa a la falta de sitio,
/// aunque con el disco lleno tampoco se puedan crear y por eso se nombre.
#[cfg(target_os = "linux")]
#[test]
fn sin_enlaces_en_el_disco_se_dice_que_es_eso() {
    for fallan in [&["tar"][..], &["tar", "ln"]] {
        let portable = Portable::nueva();
        let (bien, dicho) = portable.lanzar(&Vez {
            fallan,
            ..Vez::default()
        });
        assert!(!bien, "{dicho}");
        assert_eq!(dicho.contains("exFAT"), fallan.len() == 2, "{dicho}");
        assert_eq!(dicho.contains("esta lleno"), fallan.len() == 2, "{dicho}");
        assert_eq!(
            dicho.contains("sitio en el disco"),
            fallan.len() == 1,
            "{dicho}"
        );
    }
}

/// Un motor con ficha al que le faltan las bibliotecas de CUDA, aunque no estén en ninguna carpeta,
/// se repara. Es como lo dejaba Programator 1.6.0. Sin ficha es de la persona y se queda, y uno que no
/// es de CUDA no las necesita.
#[cfg(target_os = "linux")]
#[test]
fn el_que_no_tiene_las_de_cuda_se_repara() {
    for (tambien_falta, se_repara) in [
        (None, true),
        (Some("motor.toml"), false),
        (Some("libggml-cuda.so"), false),
    ] {
        let portable = Portable::nueva();
        let h = portable.herramientas();
        assert!(portable.preparar(false, None).0);
        for falta in ["libcudart.so.12"].into_iter().chain(tambien_falta) {
            std::fs::remove_file(h.join(falta)).unwrap();
        }
        // Las que la persona tenga en una carpeta suya no le sirven al motor.
        std::fs::create_dir(h.join("mias")).unwrap();
        std::fs::write(h.join("mias/libcudart.so.12"), "de la persona").unwrap();
        // Repararlo es ponerlo: pide su sitio en el disco.
        let (cabe, dicho) = portable.lanzar(&Vez {
            libres: Some(1),
            ..Vez::default()
        });
        assert_eq!(cabe, !se_repara, "{dicho}");
        let (bien, dicho) = portable.preparar(false, None);
        assert!(bien, "{dicho}");
        assert_eq!(h.join("libcudart.so.12").exists(), se_repara, "{dicho}");
        let dice_cual = dicho.contains(&format!("el de fabrica, {FABRICA}"));
        assert_eq!(dice_cual, se_repara, "{dicho}");
    }
}

/// PowerShell toma los corchetes de una ruta por comodines: el guion dice que es eso y no cambia
/// nada. Se lanza con `-File`, porque desde esa carpeta PowerShell tampoco encuentra el guion.
#[cfg(windows)]
#[test]
fn con_corchetes_en_la_ruta_se_dice_que_son_ellos() {
    // Con solo el que abre, PowerShell ni siquiera llega a lanzar el guion.
    for nombre in ["Programator [otra]", "Programator otra]"] {
        let portable = Portable::en(nombre, &sistema::PAQUETES);
        let salida = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(portable.raiz.join(sistema::GUION))
            .arg(sistema::SIN_MODELO)
            .output()
            .unwrap();
        let dicho = String::from_utf8_lossy(&salida.stdout);
        assert!(
            !salida.status.success() && dicho.contains("corchetes"),
            "{nombre}: {dicho}"
        );
        assert!(!portable.herramientas().join(sistema::MOTOR).exists());
    }
}

/// Un PowerShell 5.1 que hereda por delante los módulos de un PowerShell 7, como le pasa al lanzarlo un
/// programa lanzado desde el 7, prepara la carpeta igual.
#[cfg(windows)]
#[test]
fn con_los_modulos_de_otro_powershell_delante_se_instala_igual() {
    let portable = Portable::nueva();
    let modulos = sistema::escribir_modulos_de_otro_powershell(&portable.raiz);
    // Con ellos delante, las dos órdenes que usa el guion de esos módulos no sirven. La política de
    // ejecución se fija porque decide si PowerShell carga el módulo, y sin «Stop» un error escrito
    // sale con código 0.
    let paquete = sistema::PAQUETES[0].nombre;
    for sola in [
        format!("Get-FileHash './{}' -ErrorAction Stop", sistema::GUION),
        format!(
            "Expand-Archive -LiteralPath './publicados/{paquete}' -DestinationPath abierto \
             -ErrorAction Stop"
        ),
    ] {
        let hecho = Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &sola,
            ])
            .env("PSModulePath", &modulos)
            .current_dir(&portable.raiz)
            .output()
            .unwrap();
        assert!(!hecho.status.success(), "{sola}: {hecho:?}");
    }
    let mut orden = sistema::orden(&portable.raiz, &Vez::default());
    let (bien, dicho) =
        portable.terminar_con_tarjeta(orden.env("PSModulePath", modulos), (TARJETA, 0));
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("con los módulos de otro PowerShell");
}

/// Si los primeros módulos que encontraría PowerShell son los suyos, el guion no cambia la variable: la
/// consola desde la que se lanza se queda como estaba, aunque delante haya carpetas con otros módulos.
#[cfg(windows)]
#[test]
fn con_sus_modulos_los_primeros_la_variable_no_se_toca() {
    let portable = Portable::nueva();
    portable.poner_uno_de_antes("", true);
    let texto = format!(
        "$env:PSModulePath = (Get-Location).Path + ';' + $PSHOME + '\\Modules'; \
         $antes = $env:PSModulePath; & './{}' {}; \
         if ($env:PSModulePath -ne $antes) {{ $env:PSModulePath; exit 3 }}; exit $LASTEXITCODE",
        sistema::GUION,
        sistema::SIN_MODELO
    );
    let mut orden = Command::new("powershell");
    orden.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &texto,
    ]);
    let (bien, dicho) = portable.terminar_con_tarjeta(&mut orden, (TARJETA, 0));
    assert!(bien && dicho.contains("ya esta"), "{dicho}");
}

/// Las bibliotecas de otra compilación que el motor nuevo no trae no se quedan a su lado, porque las
/// cargaría: se apartan, sin borrar lo apartado otra vez. Las que no son de llama.cpp no se tocan.
#[test]
fn rehacer_aparta_las_bibliotecas_de_otra_compilacion() {
    let portable = Portable::nueva();
    let h = portable.herramientas();
    std::fs::write(h.join(sistema::AJENA), "de la persona").unwrap();
    let abajo = h.join("mias").join(sistema::DE_OTRA);
    std::fs::create_dir(h.join("mias")).unwrap();
    std::fs::write(&abajo, "de la persona").unwrap();
    #[cfg(unix)]
    sistema::enlazar(sistema::DE_OTRA, &h.join("libggml-enlace.so"));
    for apartado in [APARTADO.to_string(), format!("{APARTADO}-2")] {
        portable.poner_uno_de_antes("", true);
        std::fs::write(h.join(sistema::DE_OTRA), &apartado).unwrap();
        let (bien, dicho) = portable.preparar(true, None);
        assert!(bien, "{dicho}");
        portable.comprobar_el_de_fabrica(&apartado);
        assert!(!h.join(sistema::DE_OTRA).exists(), "{dicho}");
        assert!(dicho.contains(&format!("{apartado}/")), "{dicho}");
        let guardada = std::fs::read_to_string(h.join(&apartado).join(sistema::DE_OTRA));
        assert_eq!(guardada.ok(), Some(apartado));
        assert!(h.join(sistema::AJENA).exists());
        assert!(abajo.exists(), "{dicho}");
        assert!(std::fs::symlink_metadata(h.join("libggml-enlace.so")).is_err());
    }
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien && !dicho.contains(APARTADO), "{dicho}");
}

/// Si no se puede poner el motor, se manda repetir con las mismas opciones, no rehacer, que bajaría
/// otra vez los paquetes y el modelo. Quien ya estaba rehaciendo se entera de cómo no bajarlo.
#[test]
fn al_fallar_se_manda_repetir_y_no_rehacer() {
    for rehacer in [false, true] {
        let portable = Portable::nueva();
        let modelo = portable.raiz.join(MODELO);
        std::fs::create_dir(modelo.parent().unwrap()).unwrap();
        std::fs::write(&modelo, "").unwrap();
        let (bien, dicho) = portable.lanzar(&Vez {
            rehacer,
            con_modelo: true,
            corte: Some(Corte {
                orden: sistema::ORDENES_QUE_SE_CORTAN[0],
                vez: 1,
                como: Como::Falla,
            }),
            libres: Some(100),
            ..Vez::default()
        });
        assert!(!bien, "{dicho}");
        assert!(dicho.contains("mismas opciones"), "{dicho}");
        assert!(!dicho.to_lowercase().contains("rehacer"), "{dicho}");
        assert_eq!(dicho.contains(sistema::SIN_MODELO), rehacer, "{dicho}");
    }
}

/// El modelo cuenta en el sitio que hace falta solo si se va a bajar.
#[test]
fn el_modelo_ya_puesto_no_pide_sitio_en_el_disco() {
    for (puesto, rehacer, con_modelo, cabe) in [
        (true, false, true, true),
        (false, false, true, false),
        (true, true, true, false),
        (false, false, false, true),
    ] {
        let caso = format!("puesto {puesto}, rehacer {rehacer}, con modelo {con_modelo}");
        let portable = Portable::nueva();
        let modelo = portable.raiz.join(MODELO);
        std::fs::create_dir(modelo.parent().unwrap()).unwrap();
        if puesto {
            std::fs::write(&modelo, "").unwrap();
        }
        let (bien, dicho) = portable.lanzar(&Vez {
            rehacer,
            con_modelo,
            libres: Some(10),
            ..Vez::default()
        });
        assert_eq!(bien, cabe, "{caso}: {dicho}");
        assert_eq!(dicho.contains("no hay sitio"), !cabe, "{caso}: {dicho}");
        if cabe {
            portable.comprobar_el_de_fabrica(&caso);
        }
    }
}

/// En el disco solo se pide sitio para lo que falta: lo que queda por bajar de cada pieza, y el motor
/// solo si se va a poner. Con todo puesto no se niega.
#[test]
fn solo_se_pide_sitio_para_lo_que_falta() {
    // Del modelo de 13,35 GiB faltan 11,35; con el margen de 3, son 14,35.
    let dos_gib = Some((MODELO_A_MEDIAS, 2 * BYTES_POR_GIB));
    let puesto = Some((MODELO, 0));
    for (motor, modelo, con_modelo, rehacer, libres, cabe) in [
        (true, puesto, true, false, 1, true),
        (true, None, false, false, 0, true),
        (false, None, false, false, 1, false),
        (false, None, false, false, 3, true),
        (false, puesto, true, false, 1, false),
        (true, puesto, true, true, 1, false),
        (true, dos_gib, true, false, 15, true),
        (true, dos_gib, true, false, 13, false),
        (true, dos_gib, true, true, 15, true),
    ] {
        let caso = format!(
            "motor {motor}, modelo {modelo:?} {con_modelo}, rehacer {rehacer}, {libres} GiB"
        );
        let portable = Portable::nueva();
        if motor {
            portable.poner_uno_de_antes("", false);
        }
        if let Some((ruta, bytes)) = modelo {
            portable.escribir_vacio(ruta, bytes);
        }
        let (bien, dicho) = portable.lanzar(&Vez {
            rehacer,
            con_modelo,
            libres: Some(libres),
            ..Vez::default()
        });
        assert_eq!(dicho.contains("no hay sitio"), !cabe, "{caso}: {dicho}");
        // El modelo a medias no está publicado: si cabe, falla al bajarlo.
        assert_eq!(bien, cabe && modelo != dos_gib, "{caso}: {dicho}");
    }
}

/// De los paquetes del motor se pide lo que falta por bajar y lo que ocupan descomprimidos. Uno que
/// pesa de más no descuenta nada.
#[test]
fn el_sitio_del_motor_cuenta_lo_ya_bajado_y_lo_que_ocupa_descomprimido() {
    // Con 2 GiB bajados de uno de 10: 8 por bajar, lo que ocupa descomprimido y 3 de margen. Con 2 de
    // uno que no llega a pesar nada: solo el margen.
    let de_diez = (
        Some(10 * BYTES_POR_GIB),
        8 + 10 * sistema::VECES_EL_PESO + 3,
    );
    for (pesa, hacen_falta) in [de_diez, (None, 3)] {
        for (libres, cabe) in [(hacen_falta, true), (hacen_falta - 1, false)] {
            let portable = Portable::nueva();
            let (bajado, publicado) = portable.el_de_cuda();
            let lista = portable.raiz.join("motor/compatibles.toml");
            let texto = std::fs::read_to_string(&lista).unwrap();
            let peso = format!("bytes = {}\n", publicado.len());
            assert_eq!(texto.matches(&peso).count(), 1);
            if let Some(pesa) = pesa {
                let grande = format!("bytes = {pesa}\n");
                std::fs::write(&lista, texto.replace(&peso, &grande)).unwrap();
            }
            let bajado = bajado.strip_prefix(&portable.raiz).unwrap();
            portable.escribir_vacio(bajado.to_str().unwrap(), 2 * BYTES_POR_GIB);
            let (_, dicho) = portable.lanzar(&Vez {
                libres: Some(libres),
                ..Vez::default()
            });
            assert_eq!(
                dicho.contains("no hay sitio"),
                !cabe,
                "{pesa:?}, {libres}: {dicho}"
            );
        }
    }
}

/// Lo que dejó una preparación cortada se borra al poner el motor, así que su sitio cuenta como libre.
#[test]
fn lo_de_una_preparacion_cortada_no_pide_mas_sitio() {
    // Los paquetes no llegan a pesar nada: del margen de 3 GiB, 2 los ocupa lo que se va a borrar.
    for rehacer in [false, true] {
        for (libres, cabe) in [(1, true), (0, false)] {
            let portable = Portable::nueva();
            let quedo = format!("herramientas/{PREPARACION}/uno/biblioteca");
            portable.escribir_vacio(&quedo, 2 * BYTES_POR_GIB);
            let (bien, dicho) = portable.lanzar(&Vez {
                rehacer,
                libres: Some(libres),
                ..Vez::default()
            });
            assert_eq!(bien, cabe, "rehacer {rehacer}, {libres}: {dicho}");
            assert_eq!(dicho.contains("no hay sitio"), !cabe, "{dicho}");
        }
    }
}

/// Cortado al desempaquetar o al mover un fichero, o si eso falla, si queda un motor es el de antes
/// sin tocar o el nuevo entero, y la vez siguiente, sin pedir que se rehaga, no da por puesto uno a
/// medias.
#[test]
fn cortado_al_desempaquetar_o_al_mover_la_vez_siguiente_queda_entero() {
    for rehacer in [false, true] {
        for como in [Como::Muere, Como::Falla] {
            let cortes: usize = sistema::ORDENES_QUE_SE_CORTAN
                .into_iter()
                .map(|orden| cortar_en_cada_vez(rehacer, orden, como))
                .sum();
            assert!(cortes > 3, "{como:?}: {cortes}");
        }
    }
}

/// Corta el guion en cada una de las veces que lanza `orden`, comprueba cómo queda y devuelve
/// cuántas han sido.
fn cortar_en_cada_vez(rehacer: bool, orden: &'static str, como: Como) -> usize {
    for vez in 1.. {
        let corte = Corte { orden, vez, como };
        let caso = format!("rehacer {rehacer}, {corte:?}");
        let portable = Portable::nueva();
        if rehacer {
            portable.poner_uno_de_antes("", true);
            for nombre in LAS_DE_OTRA {
                std::fs::write(portable.herramientas().join(nombre), DE_ANTES).unwrap();
            }
        }
        let (bien, _) = portable.preparar(rehacer, Some(corte));
        if bien {
            portable.comprobar_el_de_fabrica(&caso);
            return vez - 1;
        }
        let leer = |nombre| std::fs::read_to_string(portable.herramientas().join(nombre)).ok();
        let el_de_antes = leer(sistema::MOTOR).as_deref() == Some(DE_ANTES);
        if el_de_antes {
            // Con todas sus bibliotecas: se apartan después de quitarlo a él.
            for nombre in LAS_DE_OTRA.into_iter().chain([sistema::BIBLIOTECA]) {
                assert_eq!(leer(nombre).as_deref(), Some(DE_ANTES), "{caso}: {nombre}");
            }
        } else {
            assert_ne!(leer("motor.toml"), Some(ficha("b100")), "{caso}");
        }
        let (bien, dicho) = portable.preparar(el_de_antes, None);
        assert!(bien, "{caso}: {dicho}");
        portable.comprobar_el_de_fabrica(&caso);
        for nombre in LAS_DE_OTRA {
            assert_eq!(leer(nombre), None, "{caso}: {nombre}");
        }
    }
    unreachable!("el guion acaba alguna vez");
}

/// Con un cambio del motor de Programator a medias y sin motor, el guion no lo toca: lo termina
/// Programator. Al rehacer sí lo pone, y deja la marca para que Programator recoja lo demás. Y si es
/// el guion el que se cortó, sigue.
#[test]
fn con_un_cambio_a_medias_el_guion_deja_el_motor_a_programator() {
    let portable = Portable::nueva();
    let h = portable.herramientas();
    portable.poner_uno_de_antes("motor-anterior", true);
    let marca = "fase = \"subir\"\nadopta = \"b300\"\n";
    std::fs::write(h.join(MARCA), marca).unwrap();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien && dicho.contains("a medias"), "{dicho}");
    assert!(dicho.contains(sistema::REHACER_SOLO_EL_MOTOR), "{dicho}");
    assert!(!h.join(sistema::MOTOR).exists(), "{dicho}");
    assert!(!h.join("motor.toml").exists());

    std::fs::create_dir(h.join(PREPARACION)).unwrap();
    std::fs::write(h.join(PREPARACION).join("resto.txt"), "de otra vez").unwrap();
    let (bien, dicho) = portable.preparar(false, None);
    assert!(bien, "{dicho}");
    assert!(!h.join("resto.txt").exists());
    portable.comprobar_el_de_fabrica("tras cortarse el guion");

    std::fs::remove_file(h.join(sistema::MOTOR)).unwrap();
    let (bien, dicho) = portable.preparar(true, None);
    assert!(bien, "{dicho}");
    portable.comprobar_el_de_fabrica("rehacer");
    assert_eq!(std::fs::read_to_string(h.join(MARCA)).unwrap(), marca);
}

/// Una instalación del guion anterior, que dejaba los enlaces y las bibliotecas de CUDA en las
/// carpetas de sus paquetes, se repara sola. Con el motor puesto por la persona, sin ficha, no.
#[cfg(target_os = "linux")]
#[test]
fn la_que_dejo_a_medias_el_guion_anterior_se_repara() {
    for (falta, con_ficha) in [
        ("enlaces", true),
        ("cuda", true),
        ("enlaces", false),
        ("cuda", false),
    ] {
        let caso = format!("{falta}, ficha {con_ficha}");
        let portable = Portable::nueva();
        let h = portable.herramientas();
        assert!(portable.preparar(false, None).0);
        let abajo = if falta == "enlaces" {
            h.join("llama-b200")
        } else {
            h.join("cudart-llama-b200-x64")
        };
        std::fs::create_dir(&abajo).unwrap();
        let bajan: &[&str] = if falta == "enlaces" {
            &["libggml.so", "libggml.so.1"]
        } else {
            &["libcudart.so.12"]
        };
        for nombre in bajan {
            std::fs::rename(h.join(nombre), abajo.join(nombre)).unwrap();
        }
        if !con_ficha {
            std::fs::remove_file(h.join("motor.toml")).unwrap();
        }
        let (bien, dicho) = portable.preparar(false, None);
        assert!(bien, "{caso}: {dicho}");
        if con_ficha {
            portable.comprobar_el_de_fabrica(&caso);
            assert!(!abajo.exists(), "{caso}");
        } else {
            assert!(std::fs::symlink_metadata(h.join(bajan[0])).is_err());
            assert!(abajo.is_dir(), "{caso}");
        }
    }
}

/// Lo que la persona tenga en una carpeta suya de las herramientas no se borra ni hace que se vuelva
/// a poner el motor: aquí, otra variante del motor con sus enlaces.
#[cfg(target_os = "linux")]
#[test]
fn otro_motor_de_la_persona_en_su_carpeta_no_se_toca() {
    let portable = Portable::nueva();
    let h = portable.herramientas();
    assert!(portable.preparar(false, None).0);
    let suya = h.join("llama-b200-rocm");
    std::fs::create_dir(&suya).unwrap();
    for nombre in ["libggml.so.1.3.0", "librocm.so.7.1", sistema::MOTOR] {
        std::fs::write(suya.join(nombre), "de la persona").unwrap();
    }
    for (enlace, a) in [
        ("libggml.so.1", "libggml.so.1.3.0"),
        ("librocm.so", "librocm.so.7.1"),
    ] {
        sistema::enlazar(a, &suya.join(enlace));
    }
    for rehacer in [false, true] {
        let (bien, dicho) = portable.preparar(rehacer, None);
        assert!(bien, "{dicho}");
        assert_eq!(dicho.contains("ya esta. Se salta el motor"), !rehacer);
        assert_eq!(std::fs::read_dir(&suya).unwrap().count(), 5);
        portable.comprobar_el_de_fabrica("con otro de la persona");
    }
}

#[cfg(unix)]
mod sistema {
    use super::{Como, Corte, Paquete, Vez, TARJETA};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    pub const GUION: &str = "preparar-portable.sh";
    pub const VARIANTE: &str = "linux-cuda-12.8-x64";
    pub const MOTOR: &str = "llama-server";
    pub const BIBLIOTECA: &str = "libggml.so.1.3.0";
    pub const DE_OTRA: &str = "libggml-vulkan.so";
    pub const DE_OTRA_TAMBIEN: &str = "libllama-de-otra.so";
    pub const AJENA: &str = "libajena.so.1";
    pub const SIN_MODELO: &str = "--sin-modelo";
    pub const REHACER_SOLO_EL_MOTOR: &str = "--rehacer --sin-modelo";
    pub const TOPE: &str = "TOPE_DE_NVIDIA_SMI_S=10";
    pub const TOPE_DE_UN_SEGUNDO: &str = "TOPE_DE_NVIDIA_SMI_S=1";
    /// Las veces que cuenta el guion que ocupa el motor descomprimido.
    pub const VECES_EL_PESO: u32 = 2;
    pub const ORDENES_QUE_SE_CORTAN: [&str; 2] = ["tar", "mv"];
    pub const PAQUETES: [Paquete; 2] = [
        Paquete {
            nombre: "llama-b200-bin-x64.tar.gz",
            ficheros: &[
                ("llama-b200/llama-server", "motor"),
                ("llama-b200/libggml.so.1.3.0", "biblioteca"),
                ("llama-b200/libggml-cuda.so", "la que usa CUDA"),
                ("llama-b200/LICENSE", "licencia"),
            ],
            enlaces: &[
                ("llama-b200/libggml.so", "libggml.so.1"),
                ("llama-b200/libggml.so.1", "libggml.so.1.3.0"),
            ],
        },
        Paquete {
            nombre: "cudart-llama-b200-bin-x64.tar.gz",
            ficheros: &[("cudart-llama-b200-x64/libcudart.so.12", "de CUDA")],
            enlaces: &[],
        },
    ];

    pub fn tar() -> &'static str {
        "tar"
    }

    pub fn hacer_ejecutable(ruta: &Path) {
        std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub fn enlazar(a: &str, enlace: &Path) {
        std::os::unix::fs::symlink(a, enlace).unwrap();
    }

    /// El `curl` de mentira: anota lo que se le pide y copia el paquete publicado, desde donde se quedó.
    const CURL: &str = r#"
        local destino url publicado hay=0
        while [ $# -gt 0 ]; do
            case "$1" in -o) destino="$2"; shift ;; https:*) url="$1" ;; esac
            shift
        done
        publicado="$PUBLICADOS/$(basename "$url")"
        [ ! -f "$destino" ] || hay=$(stat -c%s "$destino")
        echo "$(basename "$url") $hay" >> "$PUBLICADOS/pedidos"
        [ -f "$publicado" ] || return 22
        [ "$hay" -eq 0 ] || [ "$SIN_REANUDAR" = false ] || return 33
        if [ "$SE_CORTA" = true ]; then
            tail -c "+$((hay + 1))" "$publicado" | head -c 1 >> "$destino"
            return 56
        fi
        tail -c "+$((hay + 1))" "$publicado" >> "$destino"
    "#;

    /// El guion con las funciones de bash que hacen de `curl` y de la orden que se corta: las
    /// exportadas valen antes que los programas.
    pub fn orden(raiz: &Path, una: &Vez) -> Command {
        let mut orden = Command::new("bash");
        orden.arg(GUION);
        if !una.con_modelo {
            orden.arg(SIN_MODELO);
        }
        if una.rehacer {
            orden.arg("--rehacer");
        }
        if let Some(libres) = una.libres {
            orden.env(
                "BASH_FUNC_df%%",
                format!("() {{ echo Avail; echo {libres}G; }}"),
            );
        }
        for falla in una.fallan {
            orden.env(format!("BASH_FUNC_{falla}%%"), "() { return 1; }");
        }
        if una.noexec {
            orden.env("BASH_FUNC_chmod%%", "() { return 0; }").env(
                "BASH_FUNC_tar%%",
                "() { command tar \"$@\" && command chmod -R a-x+X \"${!#}\"; }",
            );
        }
        for nada in una.sin_efecto {
            orden.env(format!("BASH_FUNC_{nada}%%"), "() { return 0; }");
        }
        orden
            .env("PUBLICADOS", raiz.join("publicados"))
            .env("SIN_REANUDAR", una.sin_reanudar.to_string())
            .env("SE_CORTA", una.se_corta.to_string())
            .env("BASH_FUNC_curl%%", format!("() {{ {CURL} }}"));
        if let Some(Corte {
            orden: cual,
            vez,
            como,
        }) = una.corte
        {
            let fin = match como {
                Como::Muere => "kill -KILL $$",
                Como::Falla => "return 1",
            };
            let cuerpo = format!(
                "VAN=$((${{VAN:-0}} + 1)); [ \"$VAN\" -ne {vez} ] || {fin}; command {cual} \"$@\";"
            );
            orden.env(format!("BASH_FUNC_{cual}%%"), format!("() {{ {cuerpo} }}"));
        }
        orden
    }

    /// Escribe en `carpeta` un `nvidia-smi` que dice eso, se queja por la salida de errores y termina
    /// con `codigo`.
    pub fn escribir_nvidia_smi(carpeta: &Path, (dice, codigo): (&str, i32)) {
        escribir_programa(
            &carpeta.join("nvidia-smi"),
            &format!("echo '{dice}'\necho queja >&2\nexit {codigo}\n"),
        );
    }

    /// Escribe en `carpeta` un `nvidia-smi` que nombra una tarjeta, llena sus dos salidas y no termina
    /// hasta pasados `segundos`. Deja al lado su número de proceso, y el de otro, fuera de su grupo,
    /// que tiene abierta su salida: hace de proceso al que no se puede matar.
    pub fn escribir_uno_colgado(carpeta: &Path, segundos: u64) {
        escribir_programa(
            &carpeta.join("nvidia-smi"),
            &format!(
                "echo $$ > \"$(dirname \"$0\")/pid\"\necho '{TARJETA}'\n\
                 for salida in 1 2; do head -c 200000 /dev/zero | tr '\\0' x >&$salida; done\n\
                 setsid sleep {segundos} &\n\
                 echo $! > \"$(dirname \"$0\")/otro\"\nexec sleep {segundos}\n"
            ),
        );
    }

    /// Si sigue corriendo el de `escribir_uno_colgado`.
    pub fn sigue_vivo(carpeta: &Path) -> bool {
        let pid = std::fs::read_to_string(carpeta.join("pid")).unwrap();
        let estado = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()));
        // Uno muerto que nadie ha recogido todavía es un zombi.
        estado.is_ok_and(|estado| !estado.contains(") Z "))
    }

    /// Mata al que `escribir_uno_colgado` deja fuera del alcance del guion.
    pub fn recoger_lo_que_dejo(carpeta: &Path) {
        let pid = std::fs::read_to_string(carpeta.join("otro")).unwrap();
        let matado = Command::new("kill").arg(pid.trim()).status().unwrap();
        assert!(matado.success());
    }

    /// Escribe un programa de shell. Lo escribe otro proceso: si este lo tuviera abierto mientras otra
    /// prueba lanza un programa, no se podría lanzar.
    fn escribir_programa(ruta: &Path, cuerpo: &str) {
        let escrito = Command::new("sh")
            .args([
                "-c",
                "printf '#!/bin/sh\\n%s' \"$1\" > \"$2\" && chmod 755 \"$2\"",
                "sh",
            ])
            .arg(cuerpo)
            .arg(ruta)
            .status()
            .unwrap();
        assert!(escrito.success());
    }
}

#[cfg(windows)]
mod sistema {
    use super::{Como, Corte, Paquete, Vez, TARJETA};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub const GUION: &str = "preparar-portable.ps1";
    pub const VARIANTE: &str = "windows-cuda-12.4-x64";
    pub const MOTOR: &str = "llama-server.exe";
    pub const BIBLIOTECA: &str = "ggml.dll";
    pub const DE_OTRA: &str = "ggml-vulkan.dll";
    pub const DE_OTRA_TAMBIEN: &str = "llama-de-otra.dll";
    pub const AJENA: &str = "msvcp140.dll";
    pub const SIN_MODELO: &str = "-SinModelo";
    pub const REHACER_SOLO_EL_MOTOR: &str = "-Rehacer -SinModelo";
    pub const TOPE: &str = "$TopeDeNvidiaSmiS = 10";
    pub const TOPE_DE_UN_SEGUNDO: &str = "$TopeDeNvidiaSmiS = 1";
    /// Las veces que cuenta el guion que ocupa el motor descomprimido.
    pub const VECES_EL_PESO: u32 = 2;
    pub const ORDENES_QUE_SE_CORTAN: [&str; 2] = ["Expand-Archive", "Move-Item"];
    pub const PAQUETES: [Paquete; 2] = [
        Paquete {
            nombre: "llama-b200-bin-x64.zip",
            ficheros: &[
                ("llama-server.exe", "motor"),
                ("ggml.dll", "biblioteca"),
                ("LICENSE", "licencia"),
                // Va detrás de `llama-server.exe` por nombre, como en el de la b13368.
                ("mtmd.dll", "otra biblioteca"),
            ],
            enlaces: &[],
        },
        Paquete {
            nombre: "cudart-llama-b200-bin-x64.zip",
            ficheros: &[("cublas64_12.dll", "de CUDA")],
            enlaces: &[],
        },
    ];

    /// El `tar` del sistema, que hace zip; otro que esté antes en el PATH puede no hacerlo.
    pub fn tar() -> PathBuf {
        Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe")
    }

    pub fn hacer_ejecutable(_: &Path) {}

    pub fn enlazar(_: &str, _: &Path) {
        unreachable!("los paquetes de Windows no traen enlaces");
    }

    /// El guion con las funciones de PowerShell que hacen de `curl.exe`, que anota lo que se le pide y
    /// copia el paquete publicado desde donde se quedó, y de la orden que se corta: valen antes que los
    /// programas y las órdenes.
    pub fn orden(raiz: &Path, una: &Vez) -> Command {
        let publicados = raiz.join("publicados");
        let mut texto = format!(
            "function curl.exe {{ $o = $args[[array]::IndexOf($args, '-o') + 1]; \
             $n = [IO.Path]::GetFileName($args[-1]); $p = Join-Path '{0}' $n; $hay = 0; \
             if (Test-Path -LiteralPath $o) {{ $hay = (Get-Item -LiteralPath $o).Length }}; \
             [IO.File]::AppendAllText('{0}\\pedidos', $n + ' ' + $hay + [char]10); \
             if (-not (Test-Path -LiteralPath $p)) {{ $global:LASTEXITCODE = 22; return }}; \
             if (${1} -and $hay -gt 0) {{ $global:LASTEXITCODE = 33; return }}; \
             $b = [IO.File]::ReadAllBytes($p); $f = [IO.File]::Open($o, 'Append'); \
             if (${2}) {{ $f.Write($b, $hay, 1); $f.Close(); $global:LASTEXITCODE = 56; return }}; \
             if ($b.Length -gt $hay) {{ $f.Write($b, $hay, $b.Length - $hay) }}; $f.Close(); \
             $global:LASTEXITCODE = 0 }}; ",
            publicados.display(),
            una.sin_reanudar,
            una.se_corta
        );
        if let Some(Corte {
            orden: cual,
            vez,
            como,
        }) = una.corte
        {
            let fin = match como {
                Como::Muere => "[Environment]::Exit(9)",
                // La orden de verdad, con un fichero que no está: así falla como fallan ellas.
                Como::Falla => "$args[1] = 'C:\\no\\esta'",
            };
            let modulo = match cual {
                "Expand-Archive" => "Microsoft.PowerShell.Archive",
                _ => "Microsoft.PowerShell.Management",
            };
            texto.push_str(&format!(
                "$global:van = 0; function {cual} {{ $global:van++; \
                 if ($global:van -eq {vez}) {{ {fin} }}; \
                 {modulo}\\{cual} @args }}; "
            ));
        }
        if let Some(libres) = una.libres {
            texto.push_str(&format!(
                "function Get-PSDrive {{ [pscustomobject]@{{ Free = {libres}GB }} }}; "
            ));
        }
        let sin_modelo = if una.con_modelo { "" } else { SIN_MODELO };
        let rehacer = if una.rehacer { "-Rehacer" } else { "" };
        // Con «-Rehacer» sin la carpeta de las descargas, la crea el guion antes de bajar nada.
        texto.push_str(&format!(
            "& '.\\{GUION}' {sin_modelo} {rehacer}; exit $LASTEXITCODE"
        ));
        let mut orden = Command::new("powershell");
        orden.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &texto,
        ]);
        orden
    }

    /// Escribe en `carpeta` un `nvidia-smi` que dice eso, se queja por la salida de errores y termina
    /// con `codigo`.
    pub fn escribir_nvidia_smi(carpeta: &Path, (dice, codigo): (&str, i32)) {
        // Con más de lo que cabe en una tubería: si nadie la lee, no termina.
        let queja = format!(
            "for /l %%i in (1,1,200) do echo {} 1>&2\r\n",
            "queja".repeat(20)
        );
        let dice: String = dice.lines().map(|l| format!("echo {l}\r\n")).collect();
        std::fs::write(
            carpeta.join("nvidia-smi.cmd"),
            format!("@echo off\r\n{dice}{queja}exit /b {codigo}\r\n"),
        )
        .unwrap();
    }

    /// Escribe en `raiz` dos módulos que, para un PowerShell 5.1, hacen lo que los de PowerShell 7
    /// (medido con el 7.7.1 en una máquina Windows de pruebas el 27/12/2026): el de utilidades anuncia
    /// `Get-FileHash`, pero la busca en la biblioteca del 5.1, que no la trae, y `Expand-Archive` llama
    /// a una función de .NET que el 5.1 no tiene. Devuelve el `PSModulePath` que los pone delante.
    pub fn escribir_modulos_de_otro_powershell(raiz: &Path) -> std::ffi::OsString {
        let modulos = raiz.join("modulos-de-otro");
        let utilidades = "@{ ModuleVersion = '7.0.0.0'; \
             NestedModules = 'Microsoft.PowerShell.Commands.Utility.dll'; FunctionsToExport = @(); \
             CmdletsToExport = 'Get-FileHash', 'Write-Host', 'New-Object', 'Select-Object', \
             'Measure-Object', 'Add-Type' }";
        let de_archivar = "function Expand-Archive { [CmdletBinding()] param($LiteralPath, \
             $DestinationPath, [switch]$Force) [IO.Compression.ZipFile]::ExtractToDirectory(1, 2, 3) }";
        for (modulo, extension, texto) in [
            ("Microsoft.PowerShell.Utility", "psd1", utilidades),
            ("Microsoft.PowerShell.Archive", "psm1", de_archivar),
        ] {
            let carpeta = modulos.join(modulo);
            std::fs::create_dir_all(&carpeta).unwrap();
            std::fs::write(carpeta.join(format!("{modulo}.{extension}")), texto).unwrap();
        }
        let de_antes = std::env::var_os("PSModulePath").unwrap_or_default();
        std::env::join_paths(std::iter::once(modulos).chain(std::env::split_paths(&de_antes)))
            .unwrap()
    }

    /// Escribe en `carpeta` un `nvidia-smi` que nombra una tarjeta, llena sus dos salidas y no termina
    /// hasta pasados `segundos`. Es un ejecutable: de un `.cmd` quedaría vivo lo que lanzara.
    pub fn escribir_uno_colgado(carpeta: &Path, segundos: u64) {
        let codigo = format!(
            "using System; class Colgado {{ static void Main() {{ \
             Console.WriteLine(\"{TARJETA}\"); \
             Console.Write(new string('x', 200000)); \
             Console.Error.Write(new string('x', 200000)); \
             System.Threading.Thread.Sleep({segundos} * 1000); }} }}"
        );
        let escrito = Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg(
                "Add-Type -TypeDefinition $env:CODIGO -OutputType ConsoleApplication \
                 -OutputAssembly $env:DESTINO -ErrorAction Stop",
            )
            .env("CODIGO", codigo)
            .env("DESTINO", el_colgado(carpeta))
            .status()
            .unwrap();
        assert!(escrito.success());
    }

    /// Si sigue corriendo el de `escribir_uno_colgado`: Windows no deja borrar un programa en marcha.
    pub fn sigue_vivo(carpeta: &Path) -> bool {
        std::fs::remove_file(el_colgado(carpeta)).is_err()
    }

    /// El de `escribir_uno_colgado` no deja nada más en marcha.
    pub fn recoger_lo_que_dejo(_: &Path) {}

    fn el_colgado(carpeta: &Path) -> PathBuf {
        carpeta.join("nvidia-smi.exe")
    }
}
