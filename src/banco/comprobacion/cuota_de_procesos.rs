//! Cuántas tareas puede tener a la vez el código del modelo en Linux sin dejar a tu usuario sin
//! procesos.
//!
//! El núcleo cuenta las tareas del código aislado también en la cuota de procesos de tu usuario
//! (`RLIMIT_NPROC`): «This is a limit on the number of extant process (or, more precisely on
//! Linux, threads) for the real user ID of the calling process» (getrlimit(2),
//! <https://man7.org/linux/man-pages/man2/getrlimit.2.html>). Medido en la 1.7.0: con
//! `ulimit -u 628` y `hilos_maximos = 300`, el código ocupaba 280 y fuera fallaban 141 de 450
//! procesos. Así que el tope de tareas del código (el `TasksMax` del grupo de control o, sin grupo,
//! el `RLIMIT_NPROC` que se pone el ayudante) no es `hilos_maximos` sin más, sino el menor entre él
//! y una parte de lo que le queda libre a tu usuario. Si eso no llega a un mínimo útil, con
//! `exigir_aislamiento_completo = true` la orden no se lanza; de fábrica, va con lo que quepa
//! ([`tareas_que_caben`]) y se avisa. La parte y el mínimo son de la configuración
//! (`[comprobacion_local] divisor_de_lo_libre` y `tareas_minimas_del_codigo`, [`RepartoDeLaCuota`]).
//!
//! [`tareas_para_el_codigo`] decide, sin tocar nada; [`medir`] lee la cuota y lo que tu usuario ya
//! tiene en marcha.

/// Lo que se sabe de la cuota de procesos de este usuario al empezar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CuotaDeProcesos {
    /// El tope blando de `RLIMIT_NPROC`; `None` si no hay (`RLIM_INFINITY`).
    pub tope: Option<u64>,
    /// Las tareas (hilos) que el usuario ya tiene en marcha.
    pub en_uso: u64,
}

impl CuotaDeProcesos {
    /// Sin tope ni nada en uso: fuera de Linux, donde no hay nada que repartir.
    pub const SIN_TOPE: Self = Self {
        tope: None,
        en_uso: 0,
    };
}

/// Cómo se reparte lo libre de la cuota entre el código y tus programas: de lo libre, el código se
/// queda con `1 / divisor_de_lo_libre`, y si eso no llega a `tareas_minimas` (o a `hilos_maximos`,
/// si es menor), no se lanza.
///
/// Invariante: los dos son mayores que cero (la configuración rechaza un `0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepartoDeLaCuota {
    pub divisor_de_lo_libre: u64,
    pub tareas_minimas: u64,
}

impl RepartoDeLaCuota {
    /// El de la configuración.
    pub fn de(config: &crate::banco::config::ComprobacionLocal) -> Self {
        Self {
            divisor_de_lo_libre: config.divisor_de_lo_libre,
            tareas_minimas: config.tareas_minimas_del_codigo,
        }
    }
}

/// El tope de tareas del código: el menor entre `hilos_maximos` y la parte de lo libre de `cuota`
/// que le deja `reparto`. Si es menor que el mínimo de `reparto` (o que `hilos_maximos`, si es
/// menor), el motivo por el que la orden no se lanza.
pub fn tareas_para_el_codigo(
    hilos_maximos: u64,
    cuota: CuotaDeProcesos,
    reparto: RepartoDeLaCuota,
) -> Result<u64, String> {
    let Some(tope) = cuota.tope else {
        return Ok(hilos_maximos);
    };
    let libre = tope.saturating_sub(cuota.en_uso);
    let para_el_codigo =
        hilos_maximos.min(libre.checked_div(reparto.divisor_de_lo_libre).unwrap_or(0));
    let minimo = reparto.tareas_minimas.min(hilos_maximos);
    if para_el_codigo < minimo {
        let hacen_falta = minimo.saturating_mul(reparto.divisor_de_lo_libre);
        return Err(mensaje_sin_cuota(tope, cuota.en_uso, hacen_falta));
    }
    Ok(para_el_codigo)
}

/// Lo menos que se deja al código cuando no se exige el aislamiento completo y la cuota no da para
/// el mínimo de la configuración: una tarea, para que pueda lanzar al menos un proceso. Con cero no
/// arrancaría ni el intérprete de las fichas; más sería quitárselo a tus programas.
pub const TAREAS_SIN_EXIGIR: u64 = 1;

/// El tope de tareas del código cuando no se exige el aislamiento completo: el de
/// [`tareas_para_el_codigo`] si basta; si no, la parte de lo libre de `cuota` que le deja `reparto`,
/// por poca que sea, y como poco [`TAREAS_SIN_EXIGIR`]. Así tus programas conservan su parte, y el
/// código va con menos de lo que suele necesitar.
pub fn tareas_que_caben(
    hilos_maximos: u64,
    cuota: CuotaDeProcesos,
    reparto: RepartoDeLaCuota,
) -> u64 {
    let Some(tope) = cuota.tope else {
        return hilos_maximos;
    };
    let libre = tope.saturating_sub(cuota.en_uso);
    hilos_maximos
        .min(libre.checked_div(reparto.divisor_de_lo_libre).unwrap_or(0))
        .max(TAREAS_SIN_EXIGIR)
}

/// No queda cuota de procesos para el código del modelo: hacían falta `hacen_falta` libres.
fn mensaje_sin_cuota(tope: u64, en_uso: u64, hacen_falta: u64) -> String {
    format!(
        "a tu usuario le quedan muy pocos procesos libres (tiene {en_uso} de {tope}, «ulimit -u»), \
         y el código del modelo no se lanza para no dejar sin procesos a tus programas: hacen \
         falta al menos {hacen_falta} libres; sube el tope o cierra programas"
    )
}

/// La cuota de procesos de este usuario y lo que ya tiene en marcha.
#[cfg(target_os = "linux")]
pub fn medir() -> crate::error::Resultado<CuotaDeProcesos> {
    use nix::sys::resource::{getrlimit, Resource, RLIM_INFINITY};

    let (blando, _duro) = getrlimit(Resource::RLIMIT_NPROC)
        .map_err(|causa| crate::error::Error::Aislamiento(mensaje_sin_medir(&causa)))?;
    let propio = std::fs::read_to_string(ESTADO_PROPIO)
        .ok()
        .and_then(|estado| usuario_real(&estado))
        .ok_or_else(|| crate::error::Error::Aislamiento(mensaje_sin_usuario()))?;
    // Lo que está en uso se mide también sin tope: sin grupo de control, el tope de procesos del
    // ayudante en el espacio de usuarios de Programator lo necesita (`aislamiento_linux::procesos`).
    Ok(CuotaDeProcesos {
        tope: (blando != RLIM_INFINITY).then_some(blando),
        en_uso: tareas_de_mi_usuario(propio),
    })
}

/// Fuera de Linux no hay grupo de control ni cuota que repartir.
#[cfg(not(target_os = "linux"))]
pub fn medir() -> crate::error::Resultado<CuotaDeProcesos> {
    Ok(CuotaDeProcesos::SIN_TOPE)
}

/// El estado de este mismo proceso, de donde sale su usuario real.
#[cfg(target_os = "linux")]
const ESTADO_PROPIO: &str = "/proc/self/status";

/// No se supo el usuario real de este proceso.
#[cfg(target_os = "linux")]
fn mensaje_sin_usuario() -> String {
    format!("no se pudo leer el usuario real de Programator en {ESTADO_PROPIO}")
}

/// No se pudo leer la cuota de procesos.
#[cfg(target_os = "linux")]
fn mensaje_sin_medir(causa: &nix::Error) -> String {
    format!("no se pudo leer la cuota de procesos de tu usuario (getrlimit): {causa}")
}

/// Las tareas de los procesos cuyo usuario real es `usuario`, sumando el `Threads:` de cada
/// `/proc/<pid>/status` (de `Uid`, «Real, effective, saved set, and filesystem UIDs (GIDs)», y de
/// `Threads`, «Number of threads in process containing this thread», proc_pid_status(5),
/// <https://man7.org/linux/man-pages/man5/proc_pid_status.5.html>). Un proceso que termina
/// mientras se lee no cuenta.
#[cfg(target_os = "linux")]
fn tareas_de_mi_usuario(usuario: u32) -> u64 {
    let Ok(entradas) = std::fs::read_dir("/proc") else {
        return 0;
    };
    entradas
        .flatten()
        .filter(|entrada| {
            entrada
                .file_name()
                .to_str()
                .is_some_and(|nombre| nombre.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|entrada| std::fs::read_to_string(entrada.path().join("status")).ok())
        .filter_map(|estado| tareas_si_es_de(&estado, usuario))
        .sum()
}

/// El valor de `nombre` (con sus dos puntos) en el texto de un `/proc/<pid>/status`.
fn campo<'a>(estado: &'a str, nombre: &str) -> Option<&'a str> {
    estado
        .lines()
        .find_map(|linea| linea.strip_prefix(nombre))
        .map(str::trim)
}

/// El usuario real de un `/proc/<pid>/status`: el primero de `Uid:`.
pub fn usuario_real(estado: &str) -> Option<u32> {
    campo(estado, "Uid:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Del texto de un `/proc/<pid>/status`, sus tareas si su usuario real es `usuario`.
pub fn tareas_si_es_de(estado: &str, usuario: u32) -> Option<u64> {
    if usuario_real(estado)? != usuario {
        return None;
    }
    campo(estado, "Threads:")?.parse().ok()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn con_tope(tope: u64, en_uso: u64) -> CuotaDeProcesos {
        CuotaDeProcesos {
            tope: Some(tope),
            en_uso,
        }
    }

    /// El de fábrica: la mitad de lo libre y 64 como mínimo.
    const DE_FABRICA: RepartoDeLaCuota = RepartoDeLaCuota {
        divisor_de_lo_libre: 2,
        tareas_minimas: 64,
    };

    fn tareas(hilos_maximos: u64, cuota: CuotaDeProcesos) -> Result<u64, String> {
        tareas_para_el_codigo(hilos_maximos, cuota, DE_FABRICA)
    }

    #[test]
    fn sin_tope_vale_hilos_maximos() {
        assert_eq!(tareas(4096, CuotaDeProcesos::SIN_TOPE), Ok(4096));
    }

    /// El caso medido: 628 de cuota y unos 10 en uso; con 300 de `hilos_maximos`, el código se
    /// queda con la mitad de lo libre, 309, y fuera quedan otros 309.
    #[test]
    fn con_tope_se_queda_con_la_mitad_de_lo_libre_si_es_menos() {
        assert_eq!(tareas(600, con_tope(628, 10)), Ok(309));
        assert_eq!(tareas(300, con_tope(628, 10)), Ok(300));
    }

    #[test]
    fn con_poco_libre_no_se_lanza_y_dice_por_que() {
        let motivo = tareas(4096, con_tope(200, 80)).unwrap_err();
        assert!(motivo.contains("80 de 200"), "{motivo}");
        assert!(motivo.contains("128"), "{motivo}");
        // Justo en el mínimo, sí.
        assert_eq!(tareas(4096, con_tope(208, 80)), Ok(64));
        // Más en uso que el tope (otro usuario lo subió y bajó): nada libre.
        assert!(tareas(4096, con_tope(100, 300)).is_err());
    }

    /// Sin exigir, con poco libre, el código se queda con su parte de lo libre, por poca que sea,
    /// y al menos una tarea; con bastante, lo mismo que exigiendo.
    #[test]
    fn sin_exigir_el_codigo_va_con_lo_que_quepa() {
        let caben = |hilos, cuota| tareas_que_caben(hilos, cuota, DE_FABRICA);
        assert_eq!(caben(4096, con_tope(200, 80)), 60);
        assert_eq!(caben(4096, con_tope(100, 300)), TAREAS_SIN_EXIGIR);
        assert_eq!(caben(4096, con_tope(81, 80)), TAREAS_SIN_EXIGIR);
        assert_eq!(caben(600, con_tope(628, 10)), 309);
        assert_eq!(caben(300, con_tope(628, 10)), 300);
        assert_eq!(caben(4096, CuotaDeProcesos::SIN_TOPE), 4096);
    }

    /// Un `hilos_maximos` por debajo del mínimo es una decisión de quien configura: vale si cabe.
    #[test]
    fn un_hilos_maximos_pequeno_vale_si_cabe() {
        assert_eq!(tareas(7, con_tope(628, 10)), Ok(7));
        assert!(tareas(7, con_tope(20, 10)).is_err());
    }

    /// Con `hilos_maximos` por debajo del mínimo, el mensaje pide lo que de verdad hace falta: el
    /// caso medido en la verificación (hilos 10, tope 30, 15 en uso) pedía 128 y hacían falta 20.
    #[test]
    fn el_mensaje_pide_lo_que_de_verdad_hace_falta() {
        let motivo = tareas(10, con_tope(30, 15)).unwrap_err();
        assert!(motivo.contains("al menos 20 libres"), "{motivo}");
        assert!(motivo.contains("15 de 30"), "{motivo}");
        assert_eq!(tareas(10, con_tope(35, 15)), Ok(10));
    }

    /// El reparto es de la configuración: con un tercio de lo libre y 10 como mínimo.
    #[test]
    fn el_reparto_sale_de_la_configuracion() {
        let tercio = RepartoDeLaCuota {
            divisor_de_lo_libre: 3,
            tareas_minimas: 10,
        };
        assert_eq!(
            tareas_para_el_codigo(600, con_tope(310, 10), tercio),
            Ok(100)
        );
        let motivo = tareas_para_el_codigo(600, con_tope(30, 10), tercio).unwrap_err();
        assert!(motivo.contains("al menos 30 libres"), "{motivo}");
        let config = crate::banco::config::ComprobacionLocal {
            divisor_de_lo_libre: 3,
            tareas_minimas_del_codigo: 10,
            ..Default::default()
        };
        assert_eq!(RepartoDeLaCuota::de(&config), tercio);
        assert_eq!(
            RepartoDeLaCuota::de(&crate::banco::config::ComprobacionLocal::default()),
            DE_FABRICA
        );
    }

    #[test]
    fn el_status_de_otro_usuario_o_roto_no_cuenta() {
        let mio = "Name:\tsleep\nUid:\t1000\t1000\t1000\t1000\nThreads:\t3\n";
        let ajeno = "Name:\tsshd\nUid:\t0\t1000\t0\t0\nThreads:\t1\n";
        assert_eq!(tareas_si_es_de(mio, 1000), Some(3));
        assert_eq!(tareas_si_es_de(ajeno, 1000), None);
        assert_eq!(tareas_si_es_de("Name:\tx\n", 1000), None);
    }

    /// Con tope o sin él, lo que está en uso cuenta al menos este mismo proceso de pruebas. No se
    /// compara con sus hilos exactos: otras pruebas a la vez los cambian entre las dos lecturas.
    #[cfg(target_os = "linux")]
    #[test]
    fn lo_medido_en_uso_cuenta_este_proceso() {
        let cuota = medir().unwrap();
        assert!(cuota.en_uso >= 1, "{cuota:?}");
    }
}
