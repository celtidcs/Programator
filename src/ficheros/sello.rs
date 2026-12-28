//! Cómo saber que un fichero no ha cambiado sin volver a leerlo: calcular la huella de un modelo de
//! decenas de GiB tarda minutos.

use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::identidad::{identidad, Identidad};
use super::vigilancia::Vigilancia;

/// La fecha de un fichero no distingue dos cambios más seguidos que esto. Es la precisión de FAT, la
/// menor de los sistemas de ficheros corrientes
/// (https://learn.microsoft.com/windows/win32/sysinfo/file-times).
const PRECISION_DE_LAS_FECHAS: Duration = Duration::from_secs(2);

/// Lo que dice el disco de un fichero en un momento dado. Se toma antes de calcular la huella: si
/// después dice lo mismo, la huella sigue siendo la suya. En Windows, además, nadie puede escribir en
/// el fichero mientras exista el sello, porque allí devolverle la fecha borra el rastro.
#[derive(Debug, Clone)]
pub struct Sello {
    dice: LoQueDice,
    /// Si un cambio posterior a este momento cambiaría la fecha.
    asentado: bool,
    vigilancia: Vigilancia,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LoQueDice {
    /// Si no se sabe o el disco da la misma a todos, no hay: entonces el sello no demuestra nada.
    identidad: Option<Identidad>,
    tamano: u64,
    modificado: SystemTime,
    /// En Unix cambia también al escribir en él y devolverle la fecha.
    cambiado: Option<(i64, i64)>,
}

impl Sello {
    /// El del fichero que se abre con `ruta`. Uno recién modificado no demuestra nada.
    pub fn de(ruta: &Path) -> io::Result<Self> {
        let vigilancia = Vigilancia::empezar(ruta)?;
        let dice = LoQueDice::de(ruta, identidad)?;
        let asentado = SystemTime::now()
            .duration_since(dice.modificado)
            .is_ok_and(|hace| hace > PRECISION_DE_LAS_FECHAS);
        Ok(Self {
            dice,
            asentado,
            vigilancia,
        })
    }

    /// El de un fichero que acaba de escribir este mismo programa, y que nadie más conoce todavía.
    pub fn de_lo_recien_escrito(ruta: &Path) -> io::Result<Self> {
        let vigilancia = Vigilancia::empezar(ruta)?;
        Ok(Self {
            dice: LoQueDice::de(ruta, identidad)?,
            asentado: true,
            vigilancia,
        })
    }

    /// Deja de vigilar el fichero, para poder borrarlo: en Windows hay discos en que no desaparece del
    /// todo mientras alguien lo tiene abierto.
    pub fn soltar(self) {}

    /// Si `ahora`, tomado después, demuestra que es el mismo fichero y que nadie lo ha tocado.
    pub fn sigue_igual_que(&self, ahora: &Self) -> bool {
        self.demuestra_algo() && self.dice == ahora.dice
    }

    /// Si `ahora`, tomado después, dice otra cosa. Que diga lo mismo no demuestra que nadie lo haya
    /// tocado: para eso está [`Sello::sigue_igual_que`].
    pub fn ha_cambiado(&self, ahora: &Self) -> bool {
        self.dice != ahora.dice
    }

    /// Lo mismo que [`Sello::sigue_igual_que`], para el que se acaba de renombrar o enlazar. Eso cambia
    /// en Unix la fecha del cambio, así que aquí no se mira: vale solo para el rato de hacerlo, y antes
    /// hay que haber visto que seguía igual.
    pub fn sigue_igual_tras_moverlo(&self, ahora: &Self) -> bool {
        let es_el_mismo = self.dice.identidad == ahora.dice.identidad
            || self.vigilancia.identidad() == ahora.dice.identidad;
        self.demuestra_algo()
            && es_el_mismo
            && self.dice.tamano == ahora.dice.tamano
            && self.dice.modificado == ahora.dice.modificado
    }

    fn demuestra_algo(&self) -> bool {
        self.asentado && self.dice.identidad.is_some()
    }
}

impl LoQueDice {
    fn de(ruta: &Path, identidad: impl Fn(&Path) -> io::Result<Identidad>) -> io::Result<Self> {
        let datos = std::fs::metadata(ruta)?;
        Ok(Self {
            identidad: identidad(ruta).ok().filter(Identidad::distingue),
            tamano: datos.len(),
            modificado: datos.modified()?,
            cambiado: fecha_del_cambio(&datos),
        })
    }
}

#[cfg(unix)]
fn fecha_del_cambio(datos: &std::fs::Metadata) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    Some((datos.ctime(), datos.ctime_nsec()))
}

#[cfg(not(unix))]
fn fecha_del_cambio(_datos: &std::fs::Metadata) -> Option<(i64, i64)> {
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const HACE_UNA_HORA: Duration = Duration::from_secs(3600);

    fn poner_fecha(ruta: &Path, fecha: SystemTime) {
        let fichero = std::fs::File::options().write(true).open(ruta).unwrap();
        fichero.set_modified(fecha).unwrap();
    }

    /// Un fichero que nadie toca desde hace una hora.
    fn antiguo(carpeta: &Path) -> std::path::PathBuf {
        let ruta = carpeta.join("m.gguf");
        std::fs::write(&ruta, "abc").unwrap();
        poner_fecha(&ruta, SystemTime::now() - HACE_UNA_HORA);
        ruta
    }

    #[test]
    fn sin_tocarlo_sigue_igual_y_un_cambio_o_un_sustituto_se_notan() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = antiguo(raiz.path());
        let antes = Sello::de(&ruta).unwrap();
        assert!(antes.sigue_igual_que(&Sello::de(&ruta).unwrap()));
        // En Windows no se puede escribir en él con el sello puesto.
        #[cfg(unix)]
        {
            std::fs::write(&ruta, "xyz").unwrap();
            let ahora = Sello::de(&ruta).unwrap();
            assert!(!antes.sigue_igual_que(&ahora) && !antes.sigue_igual_tras_moverlo(&ahora));
            assert!(antes.ha_cambiado(&ahora));
        }
        antes.soltar();

        // Otro fichero con el mismo tamaño y la misma fecha.
        let ruta = antiguo(raiz.path());
        let antes = Sello::de(&ruta).unwrap();
        let fecha = std::fs::metadata(&ruta).unwrap().modified().unwrap();
        let sustituto = raiz.path().join("sustituto");
        std::fs::write(&sustituto, "xyz").unwrap();
        poner_fecha(&sustituto, fecha);
        std::fs::rename(&sustituto, &ruta).unwrap();
        let ahora = Sello::de(&ruta).unwrap();
        assert!(!antes.sigue_igual_que(&ahora) && !antes.sigue_igual_tras_moverlo(&ahora));
    }

    #[cfg(unix)]
    #[test]
    fn escribir_en_el_y_devolverle_la_fecha_se_nota() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = antiguo(raiz.path());
        let antes = Sello::de(&ruta).unwrap();
        let fecha = std::fs::metadata(&ruta).unwrap().modified().unwrap();
        // La fecha del cambio avanza a saltos de unos milisegundos.
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&ruta, "xyz").unwrap();
        poner_fecha(&ruta, fecha);
        assert!(!antes.sigue_igual_que(&Sello::de(&ruta).unwrap()));
    }

    /// Un segundo cambio podría llevar la misma fecha.
    #[test]
    fn uno_recien_modificado_solo_vale_si_lo_ha_escrito_este_programa() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = raiz.path().join("m.gguf");
        std::fs::write(&ruta, "abc").unwrap();
        let ahora = Sello::de(&ruta).unwrap();
        assert!(!ahora.sigue_igual_que(&ahora) && !ahora.sigue_igual_tras_moverlo(&ahora));
        let recien_escrito = Sello::de_lo_recien_escrito(&ruta).unwrap();
        assert!(recien_escrito.sigue_igual_que(&ahora));
        // Donde todos los ficheros tienen el mismo número, tampoco.
        let mut sin_identidad = recien_escrito;
        sin_identidad.dice.identidad = None;
        let otra_vez = sin_identidad.clone();
        assert!(!sin_identidad.sigue_igual_que(&otra_vez));
        assert!(!sin_identidad.sigue_igual_tras_moverlo(&otra_vez));
    }

    /// Una unidad WebDAV da el número 0 a todos: el sello no puede contar con él.
    #[test]
    fn una_identidad_que_no_distingue_no_se_apunta() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = antiguo(raiz.path());
        let con = |numero| {
            let identidad = move |_: &Path| Ok(Identidad { volumen: 1, numero });
            let mut sello = Sello::de(&ruta).unwrap();
            sello.dice = LoQueDice::de(&ruta, identidad).unwrap();
            sello
        };
        assert!(con(7).sigue_igual_que(&con(7)));
        assert!(!con(0).sigue_igual_que(&con(0)));
        assert!(!con(0).sigue_igual_tras_moverlo(&con(0)));
    }

    /// Escribir y devolverle la fecha no deja rastro en Windows, así que no se deja escribir. Moverlo,
    /// enlazarlo y borrarlo sigue siendo posible: lo hace la propia descarga.
    #[cfg(windows)]
    #[test]
    fn con_el_sello_puesto_nadie_escribe_en_el() {
        use crate::ficheros::lo_tiene_ocupado_otro;
        let raiz = tempfile::tempdir().unwrap();
        let ruta = antiguo(raiz.path());
        let sello = Sello::de(&ruta).unwrap();
        assert!(lo_tiene_ocupado_otro(
            &std::fs::write(&ruta, "xyz").unwrap_err()
        ));
        assert_eq!(std::fs::read_to_string(&ruta).unwrap(), "abc");
        let [enlace, movido] = ["enlace.gguf", "movido.gguf"].map(|n| raiz.path().join(n));
        std::fs::hard_link(&ruta, &enlace).unwrap();
        // Por el otro nombre tampoco: es el mismo contenido.
        assert!(lo_tiene_ocupado_otro(
            &std::fs::write(&enlace, "xyz").unwrap_err()
        ));
        std::fs::rename(&ruta, &movido).unwrap();
        std::fs::remove_file(&movido).unwrap();
        assert!(!movido.exists());
        sello.soltar();

        let escribiendo = std::fs::File::options().write(true).open(&enlace).unwrap();
        assert!(lo_tiene_ocupado_otro(&Sello::de(&enlace).unwrap_err()));
        drop(escribiendo);
        Sello::de(&enlace).unwrap();
    }

    #[test]
    fn renombrarlo_no_es_cambiarlo() {
        let raiz = tempfile::tempdir().unwrap();
        let ruta = antiguo(raiz.path());
        let antes = Sello::de(&ruta).unwrap();
        let otra = raiz.path().join("otra.gguf");
        std::fs::rename(&ruta, &otra).unwrap();
        assert!(antes.sigue_igual_tras_moverlo(&Sello::de(&otra).unwrap()));
    }
}
