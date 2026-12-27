//! Las carpetas `motor-bNNNNN` de la carpeta de las herramientas, que son de la puesta al día del
//! motor: cuáles tienen una descarga completa, cuáles una a medias y cómo se borran.
//!
//! Una descarga está completa si su carpeta tiene el motor y una ficha que dice esa compilación. La
//! ficha se escribe la última al bajarla y se quita la primera al borrarla: si cualquiera de las
//! dos cosas se corta, lo que queda es una descarga a medias, y nunca una que parece completa. La
//! excepción son las que dejó la 1.6.0 ([`super::incompletas`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::incompletas::le_falta_subir;
use crate::error::Resultado;
use crate::ficheros;
use crate::motor::compilacion::{NumeroDeCompilacion, Variante};
use crate::motor::ficha::{ficha_junto_a, ruta_de_la_ficha, FichaDelMotor};
use crate::plataforma::EXTENSION_DE_LOS_EJECUTABLES;

/// Donde se guarda la compilación anterior al adoptar otra.
pub const CARPETA_DEL_MOTOR_ANTERIOR: &str = "motor-anterior";

/// Donde se apartan un momento los ficheros del motor al volver atrás.
pub const CARPETA_DEL_INTERCAMBIO: &str = "motor-intercambio";

/// Lo que precede al número en el nombre de la carpeta de una compilación descargada.
const PREFIJO_DE_LA_CARPETA: &str = "motor-";

/// El nombre del motor sin la extensión del sistema, como lo publica llama.cpp.
const NOMBRE_DEL_MOTOR: &str = "llama-server";

/// El nombre del motor en este sistema.
pub fn nombre_del_motor_en_este_sistema() -> String {
    format!("{NOMBRE_DEL_MOTOR}{EXTENSION_DE_LOS_EJECUTABLES}")
}

/// La carpeta de la compilación `numero` dentro de la de las herramientas.
pub fn carpeta_de_la_descarga(herramientas: &Path, numero: NumeroDeCompilacion) -> PathBuf {
    herramientas.join(nombre_de_la_carpeta(numero))
}

fn nombre_de_la_carpeta(numero: NumeroDeCompilacion) -> String {
    format!("{PREFIJO_DE_LA_CARPETA}{numero}")
}

/// La compilación de `carpeta` si se llama como la crea Programator, `motor-bNNNNN`; `None` con
/// cualquier otro nombre, también con ceros delante del número: `motor-b00200` no es la carpeta de
/// la b200, y borrarla o adoptarla tocaría `motor-b200`.
fn compilacion_de_la_carpeta(carpeta: &Path) -> Option<NumeroDeCompilacion> {
    let nombre = carpeta.file_name()?.to_str()?;
    let numero = NumeroDeCompilacion::desde_texto(nombre.strip_prefix(PREFIJO_DE_LA_CARPETA)?)?;
    (nombre == nombre_de_la_carpeta(numero)).then_some(numero)
}

/// Lo que hay en la carpeta de una compilación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contenido {
    /// El motor y su ficha: una descarga completa.
    Completa(FichaDelMotor),
    /// El motor y su ficha, pero con parte del paquete todavía en su subcarpeta: la dejaba así la
    /// 1.6.0 ([`super::incompletas`]).
    Incompleta(FichaDelMotor),
    /// La ficha de esta compilación sin el motor de este sistema: se quitó después de bajarlo (un
    /// antivirus, por ejemplo), o es de otro sistema que comparte la carpeta.
    SinMotor(FichaDelMotor),
    /// Sin ficha que se entienda: una bajada o un borrado que no terminaron.
    SinFicha,
    /// La ficha dice otra compilación que la de la carpeta: alguien la cambió a mano.
    DeOtraCompilacion,
}

/// Lo que hay en `carpeta`, la de la compilación `numero`.
pub fn contenido(carpeta: &Path, numero: NumeroDeCompilacion) -> Contenido {
    let motor = carpeta.join(nombre_del_motor_en_este_sistema());
    match ficha_junto_a(&motor) {
        None => Contenido::SinFicha,
        Some(ficha) if ficha.compilacion() != numero => Contenido::DeOtraCompilacion,
        Some(ficha) if !motor.is_file() => Contenido::SinMotor(ficha),
        Some(ficha) if le_falta_subir(carpeta) => Contenido::Incompleta(ficha),
        Some(ficha) => Contenido::Completa(ficha),
    }
}

/// La ficha del motor de `carpeta` si está con ella: un motor entero, porque la ficha es la última
/// que llega y la primera que se va ([`super::ficheros_del_motor`]).
pub fn motor_entero(carpeta: &Path) -> Option<FichaDelMotor> {
    let motor = carpeta.join(nombre_del_motor_en_este_sistema());
    ficha_junto_a(&motor).filter(|_| motor.is_file())
}

/// Las compilaciones con carpeta propia en la de las herramientas, sin orden, con su carpeta. Un
/// enlace no cuenta: lleva a otra carpeta, que no es de la puesta al día, y adoptarla la vaciaría.
fn carpetas_de_compilaciones(herramientas: &Path) -> Vec<(NumeroDeCompilacion, PathBuf)> {
    ficheros::entradas(herramientas)
        .unwrap_or_default()
        .into_iter()
        .filter(|entrada| es_una_carpeta_de_verdad(entrada))
        .filter_map(|carpeta| Some((compilacion_de_la_carpeta(&carpeta)?, carpeta)))
        .collect()
}

/// La carpeta donde los guiones de preparación desempaquetan el motor antes de ponerlo; la borran al
/// acabar. Si está y no hay motor, se cortaron mientras lo ponían.
pub const CARPETA_DE_LA_PREPARACION: &str = "motor-preparacion";

/// Si hay alguna carpeta de una compilación, completa o no.
pub(super) fn hay_alguna(herramientas: &Path) -> bool {
    !carpetas_de_compilaciones(herramientas).is_empty()
}

/// Las compilaciones descargadas y completas que hay en la carpeta de las herramientas, de la más
/// nueva a la más vieja. Solo cuenta la carpeta `motor-bNNNNN` cuya ficha dice esa misma
/// compilación: con otra (editada a mano o dañada), retirarla o adoptarla tocaría la carpeta de
/// otra compilación.
pub fn descargas_pendientes(herramientas: &Path) -> Vec<FichaDelMotor> {
    fichas_de(herramientas, |contenido| match contenido {
        Contenido::Completa(ficha) => Some(ficha),
        _ => None,
    })
}

/// Las descargadas a las que les falta subir parte del paquete, de la más nueva a la más vieja.
pub(super) fn descargas_incompletas(herramientas: &Path) -> Vec<FichaDelMotor> {
    fichas_de(herramientas, |contenido| match contenido {
        Contenido::Incompleta(ficha) => Some(ficha),
        _ => None,
    })
}

/// Las fichas que `elegir` saca de lo que hay en cada carpeta, de la más nueva a la más vieja.
fn fichas_de(
    herramientas: &Path,
    elegir: fn(Contenido) -> Option<FichaDelMotor>,
) -> Vec<FichaDelMotor> {
    let mut fichas: Vec<FichaDelMotor> = carpetas_de_compilaciones(herramientas)
        .into_iter()
        .filter_map(|(numero, carpeta)| elegir(contenido(&carpeta, numero)))
        .collect();
    fichas.sort_by_key(|ficha| std::cmp::Reverse(ficha.compilacion()));
    fichas
}

/// Cuánto tiene que llevar una carpeta sin cambios para dar por abandonada su descarga.
#[derive(Debug, Clone, Copy)]
pub struct Quietud {
    /// La hora con que se compara.
    pub ahora: SystemTime,
    /// Lo que puede pasar sin cambios una descarga en curso.
    pub margen: Duration,
}

impl Quietud {
    /// Si nada de `carpeta` (ella misma o una de sus entradas) ha cambiado en el margen. Si no se
    /// puede saber, o si una fecha es posterior a la hora, no: ante la duda, no se borra.
    fn la_cumple(&self, carpeta: &Path) -> bool {
        let Ok(entradas) = ficheros::entradas(carpeta) else {
            return false;
        };
        std::iter::once(carpeta.to_path_buf())
            .chain(entradas)
            .all(|ruta| {
                std::fs::symlink_metadata(&ruta)
                    .and_then(|datos| datos.modified())
                    .ok()
                    .and_then(|fecha| self.ahora.duration_since(fecha).ok())
                    .is_some_and(|quieta| quieta > self.margen)
            })
    }
}

/// Las descargas a medias que ya no hacen falta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AMedias {
    /// Las que llevan quietas lo bastante: se pueden borrar.
    pub abandonadas: Vec<NumeroDeCompilacion>,
    /// Las que han cambiado hace poco: otro Programator con la misma carpeta puede estar
    /// bajándolas.
    pub recientes: Vec<NumeroDeCompilacion>,
}

/// Las descargas a medias de `herramientas` que cumplen `sobra`, de la más nueva a la más vieja: las
/// carpetas sin ficha, o con la suya, de `variante`, y sin el motor o sin todo el paquete arriba. No cuentan un enlace, que
/// lleva a otra carpeta, ni la que dice ser de otra variante o de otra compilación.
pub fn a_medias(
    herramientas: &Path,
    sobra: &dyn Fn(NumeroDeCompilacion) -> bool,
    variante: Variante,
    quietud: &Quietud,
) -> AMedias {
    let mut encontradas: Vec<(NumeroDeCompilacion, PathBuf)> =
        carpetas_de_compilaciones(herramientas)
            .into_iter()
            .filter(|(numero, carpeta)| {
                sobra(*numero)
                    && match contenido(carpeta, *numero) {
                        Contenido::SinFicha => true,
                        Contenido::SinMotor(ficha) | Contenido::Incompleta(ficha) => {
                            ficha.variante() == variante
                        }
                        Contenido::Completa(_) | Contenido::DeOtraCompilacion => false,
                    }
            })
            .collect();
    encontradas.sort_by_key(|(numero, _)| std::cmp::Reverse(*numero));
    let mut medias = AMedias::default();
    for (numero, carpeta) in encontradas {
        if quietud.la_cumple(&carpeta) {
            medias.abandonadas.push(numero);
        } else {
            medias.recientes.push(numero);
        }
    }
    medias
}

/// Si `ruta` es una carpeta y no un enlace a otra.
pub(super) fn es_una_carpeta_de_verdad(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok_and(|datos| datos.is_dir())
}

/// Borra la carpeta de una descarga, con la ficha la primera: si el borrado se corta o falla en
/// algún fichero, lo que queda ya no se toma por una descarga completa. De un enlace quita solo el
/// enlace. Si no existe, no hace nada.
///
/// Errores: los de borrar, con la ruta. Si lo que no se puede borrar es la ficha, no se borra nada
/// más y la descarga sigue entera.
pub fn borrar_la_descarga(carpeta: &Path) -> Resultado<()> {
    if es_una_carpeta_de_verdad(carpeta) {
        ficheros::borrar_fichero_si_existe(&ruta_de_la_ficha(carpeta))?;
    }
    ficheros::borrar_si_existe(carpeta)
}

/// Lo que comparten las pruebas de las descargas a medias.
#[cfg(test)]
pub(super) mod pruebas_apoyo {
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    /// Pone a `ruta`, un fichero o una carpeta, la fecha de hace dos días. Las entradas de una
    /// carpeta van antes que ella.
    pub(in crate::motor::puesta_al_dia) fn envejecer(ruta: &Path) {
        let antigua = SystemTime::now() - Duration::from_secs(48 * 60 * 60);
        let mut como = std::fs::OpenOptions::new();
        como.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Lo justo para cambiar la fecha, y lo que hace falta para abrir una carpeta
            // (https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew).
            const FILE_READ_ATTRIBUTES: u32 = 0x0080;
            const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            como.access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        como.open(ruta).unwrap().set_modified(antigua).unwrap();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const VARIANTE: Variante = Variante::LinuxCuda128X64;
    const MARGEN: Duration = Duration::from_secs(600);

    fn b(texto: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(texto).unwrap()
    }

    /// Una quietud que cumple todo lo que ya existe: la hora es la de dentro de un día.
    fn dentro_de_un_dia() -> Quietud {
        Quietud {
            ahora: SystemTime::now() + Duration::from_secs(24 * 60 * 60),
            margen: MARGEN,
        }
    }

    fn poner(carpeta: &Path, motor: bool, ficha: Option<FichaDelMotor>) {
        std::fs::create_dir_all(carpeta).unwrap();
        std::fs::write(carpeta.join("ggml.dll"), "biblioteca").unwrap();
        if motor {
            std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), "motor").unwrap();
        }
        if let Some(ficha) = ficha {
            std::fs::write(ruta_de_la_ficha(carpeta), ficha.componer()).unwrap();
        }
    }

    fn ficha(numero: &str, variante: Variante) -> Option<FichaDelMotor> {
        Some(FichaDelMotor::nueva(b(numero), variante).para_programator("1.6.0"))
    }

    /// Una carpeta con ceros delante del número no es la de esa compilación: ni cuenta como
    /// descarga ni como una a medias, porque su número lleva a otra carpeta.
    #[test]
    fn solo_cuenta_el_nombre_que_pone_programator() {
        let raiz = tempfile::tempdir().unwrap();
        poner(
            &raiz.path().join("motor-b00200"),
            true,
            ficha("b200", VARIANTE),
        );
        poner(&raiz.path().join("motor-b00100"), false, None);
        poner(&raiz.path().join("motor-100"), false, None);
        poner(&raiz.path().join("otra"), false, None);
        assert!(descargas_pendientes(raiz.path()).is_empty());
        assert_eq!(
            a_medias(
                raiz.path(),
                &|numero| numero <= b("b900"),
                VARIANTE,
                &dentro_de_un_dia()
            ),
            AMedias::default()
        );
        poner(
            &raiz.path().join("motor-b200"),
            true,
            ficha("b200", VARIANTE),
        );
        assert_eq!(descargas_pendientes(raiz.path()).len(), 1);
    }

    /// A medias: sin ficha o con una que no se entiende, tengan o no el motor, y con la suya sin
    /// el motor. No lo están una completa, una más nueva, una de otra variante, una cuya ficha dice
    /// otra compilación ni un fichero suelto.
    #[test]
    fn las_a_medias_son_las_que_no_terminaron_de_bajarse() {
        let raiz = tempfile::tempdir().unwrap();
        let en = |nombre: &str| raiz.path().join(nombre);
        poner(&en("motor-b110"), false, None);
        poner(&en("motor-b120"), true, None);
        poner(&en("motor-b130"), false, ficha("b130", VARIANTE));
        poner(&en("motor-b140"), true, None);
        std::fs::write(ruta_de_la_ficha(&en("motor-b140")), "compilacion = \"b1").unwrap();
        poner(&en("motor-b200"), false, None);
        poner(&en("motor-b150"), true, ficha("b150", VARIANTE));
        poner(
            &en("motor-b160"),
            false,
            ficha("b160", Variante::WindowsCuda124X64),
        );
        poner(&en("motor-b170"), false, ficha("b171", VARIANTE));
        poner(&en("motor-b300"), false, None);
        std::fs::write(en("motor-b180"), "un fichero").unwrap();
        assert_eq!(
            a_medias(
                raiz.path(),
                &|numero| numero <= b("b200"),
                VARIANTE,
                &dentro_de_un_dia()
            ),
            AMedias {
                abandonadas: vec![b("b200"), b("b140"), b("b130"), b("b120"), b("b110")],
                recientes: Vec::new(),
            }
        );
    }

    /// La que ha cambiado hace poco no se da por abandonada, aunque lo reciente sea un solo
    /// fichero o la hora del equipo vaya por detrás de su fecha.
    #[test]
    fn la_que_cambio_hace_poco_no_esta_abandonada() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("motor-b150");
        poner(&carpeta, false, None);
        let recientes = |ahora: SystemTime| {
            let quietud = Quietud {
                ahora,
                margen: MARGEN,
            };
            a_medias(
                raiz.path(),
                &|numero| numero <= b("b200"),
                VARIANTE,
                &quietud,
            )
            .recientes
        };
        let ahora = SystemTime::now();
        assert_eq!(recientes(ahora), [b("b150")]);
        assert_eq!(recientes(ahora - Duration::from_secs(3600)), [b("b150")]);
        let luego = ahora + MARGEN + Duration::from_secs(60);
        assert!(recientes(luego).is_empty());
        // Un paquete a medio bajar que sigue creciendo la mantiene en curso.
        let parcial = std::fs::File::create(carpeta.join("motor.zip.parcial")).unwrap();
        parcial.set_modified(luego).unwrap();
        assert_eq!(recientes(luego), [b("b150")]);
    }

    /// La que dejó incompleta la 1.6.0 no es una descarga pendiente: es una a medias de su variante.
    #[test]
    fn una_incompleta_es_una_a_medias() {
        let raiz = tempfile::tempdir().unwrap();
        for (numero, variante) in [
            ("b140", VARIANTE),
            ("b150", VARIANTE),
            ("b160", Variante::WindowsCuda124X64),
        ] {
            let carpeta = raiz.path().join(format!("motor-{numero}"));
            poner(&carpeta, true, ficha(numero, variante));
            poner(&carpeta.join("dentro"), true, None);
        }
        assert!(descargas_pendientes(raiz.path()).is_empty());
        let incompletas: Vec<_> = descargas_incompletas(raiz.path())
            .iter()
            .map(FichaDelMotor::compilacion)
            .collect();
        assert_eq!(incompletas, [b("b160"), b("b150"), b("b140")]);
        let medias = a_medias(raiz.path(), &|_| true, VARIANTE, &dentro_de_un_dia());
        assert_eq!(medias.abandonadas, [b("b150"), b("b140")]);
    }

    /// El umbral es el margen entero, y una carpeta recién creada y vacía también es reciente.
    #[test]
    fn el_umbral_es_el_margen_tambien_en_una_carpeta_vacia() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("motor-b150");
        std::fs::create_dir(&carpeta).unwrap();
        let fecha = std::fs::metadata(&carpeta).unwrap().modified().unwrap();
        let recientes = |pasado: Duration| {
            let quietud = Quietud {
                ahora: fecha + pasado,
                margen: MARGEN,
            };
            a_medias(raiz.path(), &|_| true, VARIANTE, &quietud).recientes
        };
        let un_segundo = Duration::from_secs(1);
        assert_eq!(recientes(MARGEN - un_segundo), [b("b150")]);
        assert_eq!(recientes(MARGEN), [b("b150")]);
        assert!(recientes(MARGEN + un_segundo).is_empty());
    }

    /// La que no se puede mirar no se da por abandonada.
    #[cfg(unix)]
    #[test]
    fn la_que_no_se_puede_mirar_no_esta_abandonada() {
        use std::os::unix::fs::PermissionsExt;
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("motor-b150");
        std::fs::create_dir(&carpeta).unwrap();
        let con_permisos = |modo| {
            std::fs::set_permissions(&carpeta, std::fs::Permissions::from_mode(modo)).unwrap();
        };
        con_permisos(0o000);
        let medias = a_medias(raiz.path(), &|_| true, VARIANTE, &dentro_de_un_dia());
        con_permisos(0o755);
        assert_eq!(medias.recientes, [b("b150")]);
    }

    /// Lo que sostiene la regla de lo reciente: la fecha de un fichero que se está escribiendo
    /// avanza sin cerrarlo, también en Windows, que no la da por definitiva hasta entonces.
    #[test]
    fn la_fecha_de_un_fichero_abierto_avanza_al_escribir() {
        use std::io::Write;
        let raiz = tempfile::tempdir().unwrap();
        let ruta = raiz.path().join("motor.zip.parcial");
        let antigua = SystemTime::now() - Duration::from_secs(24 * 60 * 60);
        std::fs::File::create(&ruta)
            .unwrap()
            .set_modified(antigua)
            .unwrap();
        let mut abierto = std::fs::OpenOptions::new()
            .append(true)
            .open(&ruta)
            .unwrap();
        abierto.write_all(b"mas bytes").unwrap();
        abierto.flush().unwrap();
        let fecha = std::fs::symlink_metadata(&ruta)
            .unwrap()
            .modified()
            .unwrap();
        assert!(fecha > antigua + Duration::from_secs(3600), "{fecha:?}");
        drop(abierto);
    }

    /// Pone en `enlace` un enlace a la carpeta `destino`: simbólico en Unix y, en Windows, una
    /// unión, que no pide privilegios.
    fn enlazar(destino: &Path, enlace: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destino, enlace).unwrap();
        #[cfg(windows)]
        {
            let hecho = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(enlace)
                .arg(destino)
                .output()
                .unwrap();
            assert!(hecho.status.success(), "{hecho:?}");
        }
    }

    /// Un enlace con el nombre de una descarga no se toma por una a medias, y borrar una descarga
    /// que es un enlace quita el enlace y no toca la ficha ni nada de lo que hay al otro lado.
    #[test]
    fn un_enlace_no_se_sigue() {
        let raiz = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        poner(fuera.path(), true, ficha("b150", VARIANTE));
        let enlace = raiz.path().join("motor-b150");
        enlazar(fuera.path(), &enlace);
        borrar_la_descarga(&enlace).unwrap();
        assert!(std::fs::symlink_metadata(&enlace).is_err());
        assert!(ruta_de_la_ficha(fuera.path()).is_file());

        std::fs::remove_file(ruta_de_la_ficha(fuera.path())).unwrap();
        enlazar(fuera.path(), &enlace);
        assert_eq!(
            a_medias(
                raiz.path(),
                &|numero| numero <= b("b200"),
                VARIANTE,
                &dentro_de_un_dia()
            ),
            AMedias::default()
        );
        assert!(fuera.path().join("ggml.dll").is_file());
    }

    /// Un enlace a una descarga completa tampoco es una descarga pendiente: adoptarla vaciaría la
    /// carpeta del otro lado.
    #[test]
    fn un_enlace_a_una_completa_no_se_adopta() {
        let raiz = tempfile::tempdir().unwrap();
        let fuera = tempfile::tempdir().unwrap();
        poner(fuera.path(), true, ficha("b150", VARIANTE));
        enlazar(fuera.path(), &raiz.path().join("motor-b150"));
        assert!(descargas_pendientes(raiz.path()).is_empty());
        assert!(!hay_alguna(raiz.path()));
        poner(&raiz.path().join("motor-b160"), false, None);
        assert!(hay_alguna(raiz.path()));
    }

    /// Una descarga se borra con todo. Si la ficha no se puede borrar (aquí, porque es una
    /// carpeta), no se borra nada más: no queda una descarga que parece completa sin serlo.
    #[test]
    fn se_borra_la_ficha_antes_que_lo_demas() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("motor-b150");
        borrar_la_descarga(&carpeta).unwrap();
        poner(&carpeta, true, ficha("b150", VARIANTE));
        std::fs::create_dir_all(carpeta.join("build/bin")).unwrap();
        borrar_la_descarga(&carpeta).unwrap();
        assert!(!carpeta.exists());

        poner(&carpeta, true, None);
        std::fs::create_dir_all(ruta_de_la_ficha(&carpeta).join("dentro")).unwrap();
        assert!(borrar_la_descarga(&carpeta).is_err());
        assert!(carpeta.join("ggml.dll").is_file());
        assert!(carpeta.join(nombre_del_motor_en_este_sistema()).is_file());
    }
}
