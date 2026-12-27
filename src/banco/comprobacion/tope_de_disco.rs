//! El tope de lo que puede ocupar en el disco lo que escriben las órdenes del código del modelo.
//!
//! Lo que escribe una orden en su carpeta de trabajo y en sus cachés se queda hasta que termina la
//! comprobación de esa entrega, o la preparación, y sin tope podría llenar el disco y hacer fallar
//! otros programas del equipo. Mientras la orden corre, cada [`CADA_CUANTO_SE_MIDE`] se suma lo que
//! ocupan esas carpetas, sin seguir enlaces, y si pasa del tope la orden se corta con todo lo que
//! lanzó, como al vencer el plazo. Entre una medida y la siguiente, la orden puede escribir algo
//! más: lo que escriba en ese tiempo es el margen sobre el tope.
//!
//! Lo que la orden borra y mantiene abierto ya no está en ninguna carpeta, pero sigue ocupando el
//! disco: 200 MiB así pasaban con un tope de 10 (medido el 19/12/2026 en una máquina Linux de
//! pruebas). Por eso se mide también lo que tiene libre el disco de las carpetas al lanzar la
//! orden, y se corta si lo que ha bajado desde entonces pasa del tope, aunque las carpetas no
//! pasen. Lo que escriba a la vez otro programa del equipo cuenta también; con un tope de gigas,
//! solo corta si el disco de verdad se está llenando. En Linux, además, el ayudante pone a la orden el
//! tope de cada fichero (`RLIMIT_FSIZE`, `aislamiento_linux::procesos`).
//!
//! En Windows, el código con integridad baja escribe también en la carpeta `AppData\LocalLow` del
//! usuario, que puede estar en otro disco que el banco, y lo que deja allí se queda. El libre se
//! mide por eso en cada disco, el de las carpetas y el de esa carpeta, y cuenta la suma de lo que
//! ha bajado en todos ([`libre_por_disco`]).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::orden_acotada::Contencion;
use crate::unidades::BYTES_POR_MIB;

/// Cada cuánto se mide lo que ocupan las carpetas: un segundo. Medir en cada latido de la espera
/// recorrería miles de ficheros varias veces por segundo, y un segundo de escritura es un margen
/// pequeño frente a un tope de gigas.
pub const CADA_CUANTO_SE_MIDE: Duration = Duration::from_secs(1);

/// Las carpetas cuyo tamaño se vigila y lo más que pueden ocupar entre todas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopeDeDisco {
    pub carpetas: Vec<PathBuf>,
    pub bytes: u64,
}

impl TopeDeDisco {
    /// Las `carpetas`, con un tope de `mib` MiB.
    pub fn de_mib(carpetas: Vec<PathBuf>, mib: u64) -> Self {
        Self {
            carpetas,
            bytes: mib.saturating_mul(BYTES_POR_MIB),
        }
    }
}

/// Lo que ocupan los ficheros de `carpetas` y de sus subcarpetas, en bytes, sin seguir enlaces.
/// Lo que desaparece mientras se mide no cuenta. Lo que no se puede leer es un error, con la ruta y
/// la causa, nunca un 0: la orden es dueña de lo que crea y puede quitarle los permisos
/// (`chmod 000`), y así lo que escribiera dentro no contaría para el tope.
pub fn ocupado(carpetas: &[PathBuf]) -> Result<u64, String> {
    carpetas.iter().try_fold(0u64, |suma, carpeta| {
        Ok(suma.saturating_add(ocupado_en(carpeta)?))
    })
}

fn ocupado_en(carpeta: &Path) -> Result<u64, String> {
    let entradas = match std::fs::read_dir(carpeta) {
        Ok(entradas) => entradas,
        Err(fallo) if fallo.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(fallo) => return Err(motivo_sin_medir(carpeta, &fallo)),
    };
    let mut suma = 0u64;
    for entrada in entradas {
        let datos = match entrada.and_then(|entrada| {
            // `DirEntry::metadata` no sigue los enlaces.
            entrada.metadata().map(|datos| (entrada.path(), datos))
        }) {
            Ok(datos) => datos,
            Err(fallo) if fallo.kind() == std::io::ErrorKind::NotFound => continue,
            Err(fallo) => return Err(motivo_sin_medir(carpeta, &fallo)),
        };
        match datos {
            (ruta, datos) if datos.is_dir() => suma = suma.saturating_add(ocupado_en(&ruta)?),
            (_, datos) if datos.is_file() => suma = suma.saturating_add(datos.len()),
            // Un enlace no cuenta: lo que ocupa es de otro sitio.
            _ => {}
        }
    }
    Ok(suma)
}

/// Dentro de la carpeta del usuario en Windows, la que lleva la etiqueta de integridad baja y en
/// la que escribe el código del modelo. Ruta por defecto de `FOLDERID_LocalAppDataLow`,
/// «%USERPROFILE%\AppData\LocalLow»:
/// <https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid>.
#[cfg(windows)]
const CARPETA_DE_LA_INTEGRIDAD_BAJA: [&str; 2] = ["AppData", "LocalLow"];

/// Las carpetas de fuera de las vigiladas donde el código del modelo puede dejar ficheros que se
/// quedan: en Windows, `AppData\LocalLow` del usuario; en los demás sistemas, ninguna (Landlock
/// solo le deja escribir en su carpeta y sus cachés).
pub fn donde_mas_escribe_el_codigo() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .map(|perfil| {
                CARPETA_DE_LA_INTEGRIDAD_BAJA
                    .iter()
                    .fold(PathBuf::from(perfil), |ruta, parte| ruta.join(parte))
            })
            .into_iter()
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Qué disco tiene `ruta`, para no medir dos veces el mismo: en Windows, la letra de la unidad o
/// el comienzo de la ruta de red; en los demás, el dispositivo del sistema de ficheros.
fn clave_del_disco(ruta: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(ruta)
            .ok()
            .map(|datos| datos.dev().to_string())
    }
    #[cfg(not(unix))]
    {
        clave_por_el_prefijo(ruta)
    }
}

/// La unidad de una ruta de Windows, la misma con `C:` que con `\\?\C:`.
#[cfg_attr(unix, allow(dead_code))]
fn clave_por_el_prefijo(ruta: &Path) -> Option<String> {
    match ruta.components().next()? {
        Component::Prefix(prefijo) => Some(match prefijo.kind() {
            Prefix::Disk(letra) | Prefix::VerbatimDisk(letra) => {
                char::from(letra).to_ascii_uppercase().to_string()
            }
            _ => prefijo.as_os_str().to_string_lossy().to_uppercase(),
        }),
        _ => None,
    }
}

/// Lo que tiene libre, en bytes, cada disco de las `rutas` que existen, una vez por disco. Lo que
/// no se puede saber falta, y entonces solo cuenta lo que ocupan las carpetas.
pub fn libre_por_disco(rutas: &[PathBuf]) -> BTreeMap<String, u64> {
    let mut libres = BTreeMap::new();
    for ruta in rutas.iter().filter(|ruta| ruta.is_dir()) {
        let Some(clave) = clave_del_disco(ruta) else {
            continue;
        };
        if libres.contains_key(&clave) {
            continue;
        }
        if let Ok(libre) = fs4::available_space(ruta) {
            libres.insert(clave, libre);
        }
    }
    libres
}

/// Lo que los discos tienen libre de menos desde que se lanzó la orden: por cada uno, lo de
/// `al_empezar` menos lo de `ahora`, sumado; un disco sin las dos medidas, o con más libre que al
/// empezar, no suma.
pub fn gastado_desde_el_principio(
    al_empezar: &BTreeMap<String, u64>,
    ahora: &BTreeMap<String, u64>,
) -> u64 {
    al_empezar
        .iter()
        .filter_map(|(disco, antes)| ahora.get(disco).map(|ahora| antes.saturating_sub(*ahora)))
        .fold(0u64, u64::saturating_add)
}

/// Dónde se mide el libre con un tope: sus carpetas y [`donde_mas_escribe_el_codigo`].
fn donde_se_mide_el_libre(tope: &TopeDeDisco) -> Vec<PathBuf> {
    let mut rutas = tope.carpetas.clone();
    rutas.extend(donde_mas_escribe_el_codigo());
    rutas
}

/// El motivo para cortar, si lo hay: lo que ocupan las carpetas, `ocupado`, o lo que bajó el libre
/// del disco, `gastado`, el mayor, si pasa de `tope`.
pub fn motivo_si_pasa(ocupado: u64, gastado: u64, tope: u64) -> Option<String> {
    if ocupado > tope {
        Some(motivo_del_corte(ocupado, tope))
    } else if gastado > tope {
        Some(motivo_del_corte_por_el_libre(gastado, tope))
    } else {
        None
    }
}

/// Por qué no se pudo medir lo que hay en `ruta`.
fn motivo_sin_medir(ruta: &Path, fallo: &std::io::Error) -> String {
    format!("no se pudo leer «{}»: {fallo}", ruta.display())
}

/// Lo que se dice al cortar una orden porque no se pudo medir lo que escribió (`detalle`).
pub fn motivo_del_corte_sin_medida(detalle: &str) -> String {
    format!(
        "se cortó porque no se pudo medir lo que ocupaba lo que escribió, y sin medirlo no se \
         puede vigilar el tope de disco (disco_maximo_mib): {detalle}"
    )
}

/// `medido` y `tope`, para decir que uno pasa del otro: en MiB enteras si así ya se ve la
/// diferencia; si no (10 MiB y un byte contra 10 MiB), en bytes, para que el texto no diga que
/// 10 MiB pasan de 10 MiB.
fn frente_al_tope(medido: u64, tope: u64) -> (String, String) {
    if medido / BYTES_POR_MIB > tope / BYTES_POR_MIB {
        (
            format!("{} MiB", medido / BYTES_POR_MIB),
            format!("{} MiB", tope / BYTES_POR_MIB),
        )
    } else {
        (format!("{medido} bytes"), format!("{tope} bytes"))
    }
}

/// Lo que se dice al cortar una orden que pasó del tope.
pub fn motivo_del_corte(ocupado: u64, tope: u64) -> String {
    let (ocupado, tope) = frente_al_tope(ocupado, tope);
    format!(
        "se cortó porque lo que escribió ocupaba {ocupado}, más del tope de {tope} \
         (disco_maximo_mib)"
    )
}

/// Lo que se dice al cortar una orden porque el disco tiene menos libre que al lanzarla.
pub fn motivo_del_corte_por_el_libre(gastado: u64, tope: u64) -> String {
    let (gastado, tope) = frente_al_tope(gastado, tope);
    format!(
        "se cortó porque el disco tenía {gastado} menos libres que al lanzarla, más del tope de \
         {tope} (disco_maximo_mib), aunque no estuvieran en su carpeta: lo que se borra y se \
         mantiene abierto sigue ocupando"
    )
}

/// Una contención con el tope de disco encima de otra: hace lo que haga la de dentro y, además,
/// pide cortar si las carpetas, o lo que bajó el libre del disco, pasan del tope. Sin tope, es la
/// de dentro tal cual.
pub struct ConTopeDeDisco<'a> {
    dentro: &'a mut dyn Contencion,
    tope: Option<&'a TopeDeDisco>,
    medida: Option<Instant>,
    motivo: Option<String>,
    /// Lo que tenía libre cada disco al lanzar la orden; `None` si aún no se midió.
    libre_al_empezar: Option<BTreeMap<String, u64>>,
}

impl<'a> ConTopeDeDisco<'a> {
    pub fn nueva(dentro: &'a mut dyn Contencion, tope: Option<&'a TopeDeDisco>) -> Self {
        Self {
            dentro,
            tope,
            medida: None,
            motivo: None,
            libre_al_empezar: None,
        }
    }

    /// Toma lo que tiene libre el disco, si hay tope y no se tomó ya.
    fn tomar_el_libre_al_empezar(&mut self) {
        if let (Some(tope), None) = (self.tope, &self.libre_al_empezar) {
            self.libre_al_empezar = Some(libre_por_disco(&donde_se_mide_el_libre(tope)));
        }
    }

    /// Mide si toca, y anota el motivo si pasa del tope.
    fn medir(&mut self, ahora: Instant) {
        let Some(tope) = self.tope else {
            return;
        };
        if self.motivo.is_some()
            || self
                .medida
                .is_some_and(|antes| ahora.duration_since(antes) < CADA_CUANTO_SE_MIDE)
        {
            return;
        }
        self.medida = Some(ahora);
        let gastado = self.libre_al_empezar.as_ref().map_or(0, |al_empezar| {
            gastado_desde_el_principio(al_empezar, &libre_por_disco(&donde_se_mide_el_libre(tope)))
        });
        self.motivo = match ocupado(&tope.carpetas) {
            Ok(ocupado) => motivo_si_pasa(ocupado, gastado, tope.bytes),
            Err(detalle) => Some(motivo_del_corte_sin_medida(&detalle)),
        };
    }
}

impl Contencion for ConTopeDeDisco<'_> {
    fn antes_de_lanzar(&mut self, orden: &mut Command) {
        self.tomar_el_libre_al_empezar();
        self.dentro.antes_de_lanzar(orden);
    }
    fn tras_lanzar(&mut self, hijo: &mut Child) -> Result<(), String> {
        self.dentro.tras_lanzar(hijo)
    }
    fn cortar(&mut self, hijo: &mut Child) {
        self.dentro.cortar(hijo);
    }
    fn al_terminar(&mut self) {
        self.dentro.al_terminar();
    }
    fn mientras_espera(&mut self) {
        self.dentro.mientras_espera();
        self.medir(Instant::now());
    }
    fn motivo_para_cortar(&self) -> Option<String> {
        self.motivo
            .clone()
            .or_else(|| self.dentro.motivo_para_cortar())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::orden_acotada::{
        ejecutar_con_tope_entorno_y_contencion, DesenlaceDeOrden, EntornoDeLaOrden, TodoElArbol,
    };
    use crate::plataforma::ordenes_de_prueba;

    /// Corta lo que pasa del tope: lo ocupado, o lo que bajó el libre del disco, aunque no esté
    /// en las carpetas. Sin una de las dos medidas del libre, no cuenta.
    #[test]
    fn se_corta_por_lo_ocupado_o_por_lo_que_bajo_el_libre() {
        let discos = |pares: &[(&str, u64)]| -> BTreeMap<String, u64> {
            pares.iter().map(|(d, b)| (d.to_string(), *b)).collect()
        };
        let gastado = |antes: &[(&str, u64)], ahora: &[(&str, u64)]| {
            gastado_desde_el_principio(&discos(antes), &discos(ahora))
        };
        assert_eq!(gastado(&[("C", 1000)], &[("C", 400)]), 600);
        assert_eq!(gastado(&[("C", 400)], &[("C", 1000)]), 0);
        assert_eq!(gastado(&[], &[("C", 1)]), 0);
        assert_eq!(gastado(&[("C", 1)], &[]), 0);
        // Lo que baja en el otro disco suma con lo del primero.
        assert_eq!(
            gastado(&[("C", 1000), ("D", 500)], &[("C", 900), ("D", 200)]),
            400
        );
        assert_eq!(motivo_si_pasa(10, 10, 10), None);
        let por_lo_ocupado = motivo_si_pasa(11 * BYTES_POR_MIB, 0, 10 * BYTES_POR_MIB).unwrap();
        assert!(
            por_lo_ocupado.contains("ocupaba 11 MiB"),
            "{por_lo_ocupado}"
        );
        let por_el_libre = motivo_si_pasa(0, 200 * BYTES_POR_MIB, 10 * BYTES_POR_MIB).unwrap();
        assert!(
            por_el_libre.contains("200 MiB menos libres"),
            "{por_el_libre}"
        );
        assert!(por_el_libre.contains("disco_maximo_mib"), "{por_el_libre}");
    }

    /// Con un byte de más, el motivo no dice que 10 MiB pasan de 10 MiB: da los bytes.
    #[test]
    fn el_motivo_no_se_contradice_con_un_byte_de_mas() {
        let tope = 10 * BYTES_POR_MIB;
        let por_lo_ocupado = motivo_del_corte(tope + 1, tope);
        assert!(
            por_lo_ocupado.contains("ocupaba 10485761 bytes, más del tope de 10485760 bytes"),
            "{por_lo_ocupado}"
        );
        let por_el_libre = motivo_del_corte_por_el_libre(tope + 1, tope);
        assert!(
            por_el_libre.contains("10485761 bytes menos libres"),
            "{por_el_libre}"
        );
        assert!(
            por_el_libre.contains("del tope de 10485760 bytes"),
            "{por_el_libre}"
        );
    }

    /// Lo ocupado suma los ficheros de las subcarpetas y no sigue enlaces.
    #[test]
    fn lo_ocupado_suma_las_subcarpetas_sin_seguir_enlaces() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(carpeta.path().join("a/b")).unwrap();
        std::fs::write(carpeta.path().join("uno"), vec![0u8; 100]).unwrap();
        std::fs::write(carpeta.path().join("a/b/dos"), vec![0u8; 50]).unwrap();
        let fuera = tempfile::tempdir().unwrap();
        std::fs::write(fuera.path().join("grande"), vec![0u8; 10_000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(fuera.path(), carpeta.path().join("enlace")).unwrap();

        assert_eq!(ocupado(&[carpeta.path().to_path_buf()]), Ok(150));
        assert_eq!(ocupado(&[carpeta.path().join("no-existe")]), Ok(0));
    }

    /// Deja `carpeta` sin permisos para su dueño, como puede hacer el código del modelo: en Unix
    /// con `chmod 000`; en Windows quitándole la herencia y negándole todo a «Todos» (`icacls
    /// /inheritance:r /deny`): solo sin la herencia, la sesión elevada de las máquinas de pruebas
    /// aún la listaba.
    fn cerrar(carpeta: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(carpeta, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        #[cfg(windows)]
        {
            let salida = Command::new("icacls")
                .arg(carpeta)
                .args(["/inheritance:r", "/deny", "*S-1-1-0:(F)"])
                .output()
                .unwrap();
            assert!(salida.status.success(), "{salida:?}");
        }
    }

    /// Lo que no se puede listar no cuenta como vacío: no se puede medir, y la orden se corta
    /// diciéndolo. Aquí, una de las carpetas del tope que la orden cambió por un fichero, que falla
    /// igual en todos los sistemas y con cualquier sesión.
    #[test]
    fn lo_que_no_se_puede_listar_no_cuenta_como_vacio_y_se_corta() {
        let carpeta = tempfile::tempdir().unwrap();
        let cambiada = carpeta.path().join("cache");
        std::fs::write(&cambiada, vec![0u8; 10_000]).unwrap();

        let medido = ocupado(std::slice::from_ref(&cambiada));
        let tope = TopeDeDisco {
            carpetas: vec![cambiada.clone()],
            bytes: 1 << 20,
        };
        let mut dentro = TodoElArbol::default();
        let mut contencion = ConTopeDeDisco::nueva(&mut dentro, Some(&tope));
        contencion.mientras_espera();
        let motivo = contencion.motivo_para_cortar();

        assert!(
            medido.as_ref().is_err_and(|detalle| detalle.contains("«")),
            "{medido:?}"
        );
        assert!(
            motivo
                .as_ref()
                .is_some_and(|m| m.contains("no se pudo medir")),
            "{motivo:?}"
        );
    }

    /// Una carpeta que la orden dejó sin permisos no cuenta como vacía: no se puede medir, y la
    /// orden se corta diciéndolo. Después se borra entera. En Windows, una sesión elevada con el
    /// privilegio de copia de seguridad, como la de las máquinas de pruebas, la sigue listando a
    /// pesar de la DACL: ahí se mide bien, no hay nada que cortar, y solo se comprueba el borrado.
    #[test]
    fn una_carpeta_sin_permisos_no_cuenta_como_vacia_y_se_corta() {
        let carpeta = tempfile::tempdir().unwrap();
        let cerrada = carpeta.path().join("d");
        std::fs::create_dir(&cerrada).unwrap();
        std::fs::write(cerrada.join("grande"), vec![0u8; 10_000]).unwrap();
        cerrar(&cerrada);
        let se_puede_listar = std::fs::read_dir(&cerrada).is_ok();

        let medido = ocupado(&[carpeta.path().to_path_buf()]);
        let tope = TopeDeDisco {
            carpetas: vec![carpeta.path().to_path_buf()],
            bytes: 1 << 20,
        };
        let mut dentro = TodoElArbol::default();
        let mut contencion = ConTopeDeDisco::nueva(&mut dentro, Some(&tope));
        contencion.mientras_espera();
        let motivo = contencion.motivo_para_cortar();
        crate::ficheros::borrar_si_existe(&cerrada).unwrap();
        assert!(std::fs::symlink_metadata(&cerrada).is_err());

        // En Unix, chmod 000 la cierra siempre: si se pudiera listar, fallan las de abajo.
        if se_puede_listar && cfg!(windows) {
            eprintln!("esta sesión lista la carpeta a pesar de la DACL: solo se prueba el borrado");
            assert_eq!(medido, Ok(10_000));
            return;
        }
        assert!(
            medido.as_ref().is_err_and(|detalle| detalle.contains("«")),
            "{medido:?}"
        );
        assert!(
            motivo
                .as_ref()
                .is_some_and(|m| m.contains("no se pudo medir")),
            "{motivo:?}"
        );
    }

    /// El libre se mide una vez por disco: dos carpetas del mismo dan una medida. En Windows, la
    /// unidad sale del comienzo de la ruta, igual con `C:` que con `\\?\C:`, y el libre se mide
    /// también en `AppData\LocalLow`.
    #[test]
    fn el_libre_se_mide_una_vez_por_disco() {
        let carpeta = tempfile::tempdir().unwrap();
        let (a, b) = (carpeta.path().join("a"), carpeta.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        let libres = libre_por_disco(&[a, b, carpeta.path().join("no-existe")]);
        assert_eq!(libres.len(), 1, "{libres:?}");
        assert_eq!(
            clave_por_el_prefijo(Path::new(r"c:\x")),
            clave_por_el_prefijo(Path::new(r"\\?\C:\y"))
        );
        if cfg!(windows) {
            assert_eq!(clave_por_el_prefijo(Path::new(r"D:\x")), Some("D".into()));
            let fuera = donde_mas_escribe_el_codigo();
            assert!(
                fuera.len() == 1 && fuera[0].ends_with(Path::new("AppData").join("LocalLow")),
                "{fuera:?}"
            );
        } else {
            assert!(donde_mas_escribe_el_codigo().is_empty());
        }
    }

    /// El libre se mide en las carpetas del tope y, además, donde más escribe el código.
    #[test]
    fn el_libre_se_mide_tambien_donde_mas_escribe_el_codigo() {
        let tope = TopeDeDisco::de_mib(vec![PathBuf::from("a"), PathBuf::from("b")], 1);
        let mut esperadas = tope.carpetas.clone();
        esperadas.extend(donde_mas_escribe_el_codigo());
        assert_eq!(donde_se_mide_el_libre(&tope), esperadas);
    }

    /// Sin tope, nada pide cortar; con uno ya superado, la primera medida lo pide, y no se vuelve
    /// a medir antes de tiempo.
    #[test]
    fn pide_cortar_al_pasar_del_tope() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("f"), vec![0u8; 2048]).unwrap();
        let mut dentro = TodoElArbol::default();
        let mut sin_tope = ConTopeDeDisco::nueva(&mut dentro, None);
        sin_tope.mientras_espera();
        assert_eq!(sin_tope.motivo_para_cortar(), None);

        let holgado = TopeDeDisco {
            carpetas: vec![carpeta.path().to_path_buf()],
            bytes: 4096,
        };
        let mut dentro = TodoElArbol::default();
        let mut con_holgura = ConTopeDeDisco::nueva(&mut dentro, Some(&holgado));
        con_holgura.mientras_espera();
        assert_eq!(con_holgura.motivo_para_cortar(), None);

        let justo = TopeDeDisco {
            bytes: 1024,
            ..holgado.clone()
        };
        let mut dentro = TodoElArbol::default();
        let mut pasado = ConTopeDeDisco::nueva(&mut dentro, Some(&justo));
        let ahora = Instant::now();
        pasado.medida = Some(ahora);
        pasado.medir(ahora);
        assert_eq!(pasado.motivo_para_cortar(), None, "midió antes de tiempo");
        pasado.medir(ahora + CADA_CUANTO_SE_MIDE);
        assert!(pasado
            .motivo_para_cortar()
            .is_some_and(|motivo| motivo.contains("disco_maximo_mib")));
    }

    /// Una orden de verdad que escribe más del tope en su carpeta se corta, con el motivo.
    #[test]
    fn una_orden_que_escribe_de_mas_se_corta() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("ya"), vec![0u8; 4096]).unwrap();
        let tope = TopeDeDisco {
            carpetas: vec![carpeta.path().to_path_buf()],
            bytes: 1024,
        };
        let orden = ordenes_de_prueba::tardar_mucho();
        let (programa, argumentos) = orden.split_first().unwrap();
        let mut dentro = TodoElArbol::default();
        let mut contencion = ConTopeDeDisco::nueva(&mut dentro, Some(&tope));
        let desenlace = ejecutar_con_tope_entorno_y_contencion(
            programa,
            argumentos,
            carpeta.path(),
            Duration::from_secs(30),
            EntornoDeLaOrden::EncimaDelHeredado(&[]),
            &mut contencion,
            crate::orden_acotada::en_bytes(crate::orden_acotada::SALIDA_MAXIMA_MIB_POR_DEFECTO),
        );
        assert!(
            matches!(&desenlace, DesenlaceDeOrden::Cortada(motivo) if motivo.contains("disco_maximo_mib")),
            "{desenlace:?}"
        );
    }
}
