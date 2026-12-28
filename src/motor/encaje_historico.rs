//! El historial acumulativo de cómo se repartió el modelo entre GPU y CPU en cada arranque.
//!
//! **Por qué existe.** Cada arranque calcula el encaje y lo imprime una vez en consola, pero hasta
//! ahora no quedaba registrado en ningún sitio consultable después (visto en uso real). Si un
//! arranque reparte peor que el anterior —menos capas en GPU, por ejemplo—, no había forma de saber
//! si cambió algo real (el contexto configurado, la versión, el margen de seguridad) o si solo
//! había menos VRAM libre en ese instante por otra razón externa. Una línea por arranque convierte
//! esa pregunta en mirar dos líneas del fichero en vez de no poder saberlo.
//!
//! **Separado de `encaje` a propósito.** `encaje/reparto.rs` y `encaje::resolver` son la política,
//! aritmética pura o la orquestación que pesa el modelo; este módulo solo redacta una línea de
//! texto con lo que ya se decidió y la añade a un fichero. Mezclar las dos cosas haría que ninguna
//! se leyera entera.

use super::encaje::{MedidaDelBanco, RepartoMedido};
use super::hardware::Gpu;
use super::mensajes::{en_gib, inciso_del_reparto_sin_barras};
use crate::error::{Error, Resultado};
use std::io::Write;
use std::path::Path;

/// Lo que necesita una línea del historial de encaje, reunido en un sitio.
///
/// Van agrupados y no sueltos porque `linea_historico` ya pedía seis argumentos posicionales, el
/// mismo umbral a partir del cual `sesion::Ajustes` se introdujo para `ejecutar_pasada`: es donde
/// empiezan a confundirse entre sí al llamar.
pub struct DatosDeEncaje<'a> {
    /// Mismo formato que las marcas de tiempo del canal.
    pub marca_tiempo: &'a str,
    pub gpu: Option<&'a Gpu>,
    pub contexto: u32,
    pub capas_en_gpu: u32,
    /// Capas totales del modelo, si se conocen. `None` cuando no se pudo pesar el GGUF.
    pub capas_totales: Option<u32>,
    /// Lo que de esas capas se queda en la RAM.
    pub reparto: &'a RepartoMedido,
    pub version: &'a str,
}

/// Redacta una línea del historial de encaje.
///
/// Función pura: no toca disco, ni reloj, ni GPU. La marca de tiempo entra por parámetro, igual
/// que ya hace `protocolo::latido`, para poder probarla sin esperar ni depender de la hora del
/// sistema.
pub fn linea_historico(datos: &DatosDeEncaje) -> String {
    let vram = match datos.gpu {
        Some(gpu) => format!(
            "{} libres de {}",
            en_gib(gpu.vram_libre),
            en_gib(gpu.vram_total)
        ),
        None => "GPU no detectada".to_string(),
    };
    let capas_en_gpu = datos.capas_en_gpu;
    let capas = match datos.capas_totales {
        Some(total) => format!("{capas_en_gpu} de {total} capas en GPU"),
        None => format!("{capas_en_gpu} capas en GPU"),
    };
    let en_la_ram = inciso_del_reparto_sin_barras(datos.reparto);
    let marca_tiempo = datos.marca_tiempo;
    let version = datos.version;
    let contexto = datos.contexto;
    format!("{marca_tiempo} | v{version} | {vram} | contexto {contexto} | {capas}{en_la_ram}")
}

/// Añade una línea al historial de encaje, creando el fichero y la carpeta del agente si hace
/// falta.
///
/// Un fallo aquí **no puede tumbar el arranque**: es un registro de transparencia, no una garantía
/// funcional. Quien llame decide qué avisar; esta función solo informa del error.
///
/// `ruta` va dentro de la carpeta de trabajo `raiz`, y ningún tramo entre las dos se sigue si es
/// un enlace ([`crate::ficheros::abrir_registro`]).
pub fn registrar(raiz: &Path, ruta: &Path, linea: &str) -> Resultado<()> {
    let mut fichero =
        crate::ficheros::abrir_registro(raiz, ruta, crate::ficheros::ModoDelRegistro::Anadir)
            .map_err(|causa| Error::Escritura {
                ruta: ruta.to_path_buf(),
                causa,
            })?;
    writeln!(fichero, "{linea}").map_err(|causa| Error::Escritura {
        ruta: ruta.to_path_buf(),
        causa,
    })
}

/// Lo que se sabe de la memoria al terminar un encargo. Las cifras que no se pudieron medir (sin
/// tarjeta medible, motor ajeno) van como `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memoria {
    pub modelo: String,
    /// Las capas que se pidieron a la tarjeta, o `None` si las ajustó `llama-server` y no se
    /// saben.
    pub capas: Option<u32>,
    /// Lo que de esas capas se quedó en la RAM: con los expertos en ella, «todas las capas» no es
    /// todo el modelo.
    pub reparto: RepartoMedido,
    /// Lo que midió el banco con este modelo en esta tarjeta.
    pub medida: Option<MedidaDelBanco>,
    /// Las capas del modelo, de su cabecera GGUF.
    pub capas_totales: Option<u32>,
    pub libre_antes_mib: Option<u64>,
    pub motor_mib: Option<u64>,
    pub libre_despues_mib: Option<u64>,
}

use crate::unidades::SIN_MEDIR;

/// Lo que dice la línea de memoria de las capas cuando las ajustó `llama-server`: Programator no
/// sabe cuántas subió.
const CAPAS_QUE_AJUSTO_EL_MOTOR: &str = "las capas que ajustó llama-server en la tarjeta";

/// La línea de memoria de una entrega: modelo, capas en la tarjeta y lo que va a la RAM, VRAM libre
/// antes de cargar, VRAM que ocupa el motor y VRAM libre al terminar. Se separa con `·` y nunca con
/// `|`: el banco cuenta como fila de tabla toda línea con tres barras.
pub fn linea_de_memoria(memoria: &Memoria) -> String {
    let mib = |cifra: Option<u64>| {
        cifra
            .map(|mib| format!("{mib} MiB"))
            .unwrap_or_else(|| SIN_MEDIR.to_string())
    };
    // El motor cuenta la capa de salida como una más: con todo el modelo en la tarjeta pide
    // `total + 1` capas (o 99, por «todas»), y «34 de 33» parecería un error.
    let capas = match (memoria.capas, memoria.capas_totales) {
        (None, _) => CAPAS_QUE_AJUSTO_EL_MOTOR.to_string(),
        (Some(capas), Some(total)) if capas > total => {
            format!("las {total} capas y la de salida en la tarjeta")
        }
        (Some(capas), Some(total)) => format!("{capas} de {total} capas en la tarjeta"),
        (Some(capas), None) => format!("{capas} capas en la tarjeta"),
    };
    let en_la_ram = inciso_del_reparto_sin_barras(&memoria.reparto);
    format!(
        "Memoria: {} · {capas}{en_la_ram} · libre antes de cargar: {} · ocupa el motor: {} · libre al \
         terminar: {}",
        memoria.modelo,
        mib(memoria.libre_antes_mib),
        mib(memoria.motor_mib),
        mib(memoria.libre_despues_mib)
    )
}

/// El aviso de la entrega cuando el encaje dejó menos capas en la tarjeta que las que midió el
/// banco: el encargo se atendió igual, más lento. Las dos cifras se acotan a `total + 1` (las
/// capas más la de salida), porque el banco puede haber guardado 99 por «todas». Solo se comparan
/// con el mismo reparto: con otro, la diferencia es de la configuración y no de la memoria libre.
pub fn aviso_menos_capas(memoria: &Memoria) -> Option<String> {
    let medida = memoria.medida.as_ref();
    let medidas = medida.filter(|m| m.reparto == memoria.reparto)?.capas;
    let usadas = memoria.capas?;
    let acotar = |capas: u32| match memoria.capas_totales {
        Some(total) => capas.min(total.saturating_add(1)),
        None => capas,
    };
    let (usadas, medidas) = (acotar(usadas), acotar(medidas));
    (usadas < medidas).then(|| {
        format!(
            "⚠️ No cabían todas las capas: hay {usadas} en la tarjeta y el banco midió este \
             modelo con {medidas}. El encargo se ha atendido igual, más lento; libera memoria de \
             la tarjeta o baja el contexto para recuperar la velocidad medida."
        )
    })
}

/// Redacta el aviso emitido cuando no se pudo escribir el historial de encaje.
pub fn mensaje_fallo_registrar(ruta: &Path, error: &Error) -> String {
    format!(
        "⚠️ No se pudo escribir el historial de encaje en {}: {error}.\n\
         Consecuencia: no queda constancia de este arranque en el log acumulativo; el arranque en \
         sí no se ve afectado.\n\
         Qué hacer: comprueba permisos de escritura en esa carpeta. Si el fallo persiste, no hace \
         falta actuar más allá de eso: el historial se retoma solo en el próximo arranque que sí \
         pueda escribir.",
        ruta.display()
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un enlace en la ruta del historial no se sigue: al fichero del otro lado no se le añade
    /// nada.
    #[test]
    fn el_historial_no_escribe_en_el_fichero_al_que_apunta_un_enlace() {
        let carpeta = tempfile::tempdir().unwrap();
        let victima = carpeta.path().join("victima.txt");
        std::fs::write(&victima, "DEL USUARIO").unwrap();
        let ruta = carpeta.path().join("encaje.log");
        crate::ficheros::para_pruebas::enlazar_fichero(&victima, &ruta);

        registrar(carpeta.path(), &ruta, "linea").unwrap();

        assert_eq!(std::fs::read_to_string(&victima).unwrap(), "DEL USUARIO");
        assert_eq!(std::fs::read_to_string(&ruta).unwrap().trim(), "linea");
    }

    fn gpu_de_prueba() -> Gpu {
        Gpu {
            nombre: "RTX 4070 Ti SUPER".to_string(),
            vram_total: 16_376 * 1024 * 1024,
            vram_libre: 14_482 * 1024 * 1024,
        }
    }

    #[test]
    fn una_linea_con_gpu_y_reparto_parcial_trae_todos_los_datos() {
        let gpu = gpu_de_prueba();
        let linea = linea_historico(&DatosDeEncaje {
            marca_tiempo: "2026-10-01 16:24",
            gpu: Some(&gpu),
            contexto: 16384,
            capas_en_gpu: 39,
            capas_totales: Some(40),
            reparto: &con_expertos(5),
            version: "0.10.4",
        });

        assert!(linea.starts_with("2026-10-01 16:24"));
        assert!(linea.contains("v0.10.4"));
        assert!(linea.contains("GiB"));
        assert!(linea.contains("libres de"));
        assert!(linea.contains("contexto 16384"));
        assert!(
            linea.ends_with(
                "| 39 de 40 capas en GPU, con los expertos de las 5 primeras capas en la RAM"
            ),
            "{linea}"
        );
    }

    #[test]
    fn sin_gpu_detectada_lo_dice_en_vez_de_inventar_una_cifra() {
        let linea = linea_historico(&DatosDeEncaje {
            marca_tiempo: "2026-10-01 16:24",
            gpu: None,
            contexto: 16384,
            capas_en_gpu: 99,
            capas_totales: None,
            reparto: &RepartoMedido::default(),
            version: "0.10.4",
        });

        assert!(linea.contains("GPU no detectada"));
        assert!(linea.contains("99 capas en GPU"));
    }

    #[test]
    fn sin_capas_totales_conocidas_no_las_inventa() {
        let gpu = gpu_de_prueba();
        let linea = linea_historico(&DatosDeEncaje {
            marca_tiempo: "2026-10-01 16:24",
            gpu: Some(&gpu),
            contexto: 16384,
            capas_en_gpu: 99,
            capas_totales: None,
            reparto: &RepartoMedido::default(),
            version: "0.10.4",
        });

        // Sin total conocido, la línea dice «99 capas en GPU» y no «99 de N capas en GPU».
        assert_eq!(linea.matches("99 capas en GPU").count(), 1);
        assert!(!linea.contains("de 99 capas") && !linea.contains("99 de"));
    }

    #[test]
    fn registrar_crea_el_fichero_y_la_carpeta_si_no_existen() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("sub").join("encaje-historico.log");

        registrar(carpeta.path(), &ruta, "primera línea").unwrap();

        let contenido = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(contenido, "primera línea\n");
    }

    #[test]
    fn registrar_dos_veces_acumula_sin_sobrescribir() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("encaje-historico.log");

        registrar(carpeta.path(), &ruta, "primer arranque").unwrap();
        registrar(carpeta.path(), &ruta, "segundo arranque").unwrap();

        let contenido = std::fs::read_to_string(&ruta).unwrap();
        assert_eq!(contenido, "primer arranque\nsegundo arranque\n");
    }

    #[test]
    fn mensaje_fallo_registrar_explica_fallo_consecuencia_y_accion() {
        let ruta = Path::new("/trabajo/.gestor/programator/encaje-historico.log");
        let error = Error::Escritura {
            ruta: ruta.to_path_buf(),
            causa: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "bloqueado"),
        };

        let mensaje = mensaje_fallo_registrar(ruta, &error);

        assert!(mensaje.contains("No se pudo escribir el historial de encaje"));
        assert!(mensaje.contains("Consecuencia:"));
        assert!(mensaje.contains("Qué hacer:"));
    }

    fn con_expertos(expertos_en_cpu: u32) -> RepartoMedido {
        RepartoMedido {
            expertos_en_cpu,
            ..RepartoMedido::default()
        }
    }

    fn medida(capas: u32, reparto: RepartoMedido) -> Option<MedidaDelBanco> {
        Some(MedidaDelBanco {
            capas,
            vram_ocupada_mib: 13_763,
            contexto: 16_384,
            cache_kv: "q8_0".to_string(),
            paralelo: 1,
            reparto,
        })
    }

    fn memoria() -> Memoria {
        Memoria {
            modelo: "devstral".to_string(),
            capas: Some(41),
            reparto: RepartoMedido::default(),
            medida: medida(41, RepartoMedido::default()),
            capas_totales: Some(40),
            libre_antes_mib: Some(15_000),
            motor_mib: Some(13_763),
            libre_despues_mib: Some(1_200),
        }
    }

    #[test]
    fn la_linea_de_memoria_trae_todas_las_cifras_y_ninguna_barra() {
        let linea = linea_de_memoria(&memoria());
        assert_eq!(
            linea,
            "Memoria: devstral · las 40 capas y la de salida en la tarjeta · libre antes de \
             cargar: 15000 MiB · \
             ocupa el motor: 13763 MiB · libre al terminar: 1200 MiB"
        );
        assert!(!linea.contains('|'));
    }

    #[test]
    fn con_parte_del_modelo_en_la_tarjeta_dice_cuantas_de_cuantas() {
        let linea = linea_de_memoria(&Memoria {
            capas: Some(32),
            ..memoria()
        });
        assert!(
            linea.contains("· 32 de 40 capas en la tarjeta ·"),
            "{linea}"
        );
    }

    #[test]
    fn con_tantas_capas_como_el_total_dice_cuantas_de_cuantas() {
        // Sin la de salida, el modelo no está entero en la tarjeta: «las 40 capas y la de salida»
        // sería mentira.
        let linea = linea_de_memoria(&Memoria {
            capas: Some(40),
            ..memoria()
        });
        assert!(
            linea.contains("· 40 de 40 capas en la tarjeta ·"),
            "{linea}"
        );
    }

    #[test]
    fn con_todo_el_modelo_en_la_tarjeta_no_dice_mas_capas_que_el_total() {
        for capas in [41, 99] {
            let linea = linea_de_memoria(&Memoria {
                capas: Some(capas),
                ..memoria()
            });
            assert!(
                linea.contains("· las 40 capas y la de salida en la tarjeta ·"),
                "{linea}"
            );
        }
    }

    #[test]
    fn sin_tarjeta_medible_las_cifras_dicen_que_no_se_midieron() {
        let linea = linea_de_memoria(&Memoria {
            capas_totales: None,
            libre_antes_mib: None,
            motor_mib: None,
            libre_despues_mib: None,
            ..memoria()
        });
        assert!(linea.contains("41 capas en la tarjeta"), "{linea}");
        assert_eq!(linea.matches("sin medir").count(), 3, "{linea}");
    }

    #[test]
    fn con_menos_capas_que_las_medidas_se_avisa_y_con_las_mismas_no() {
        assert_eq!(aviso_menos_capas(&memoria()), None);
        let menos = Memoria {
            capas: Some(30),
            ..memoria()
        };
        let aviso = aviso_menos_capas(&menos).unwrap();
        assert!(
            aviso.contains("hay 30") && aviso.contains("con 41"),
            "{aviso}"
        );
        assert_eq!(
            aviso_menos_capas(&Memoria {
                medida: None,
                ..menos
            }),
            None
        );
    }

    /// Con todas las capas en la tarjeta y expertos en la RAM, la línea dice las dos cosas.
    #[test]
    fn la_linea_de_memoria_dice_lo_que_va_a_la_ram() {
        let linea = linea_de_memoria(&Memoria {
            reparto: con_expertos(5),
            ..memoria()
        });
        assert!(
            linea.contains(
                "· las 40 capas y la de salida en la tarjeta, con los expertos de las 5 primeras \
                 capas en la RAM · libre antes"
            ),
            "{linea}"
        );
    }

    /// Los patrones son expresiones regulares: su «|» partiría la línea en columnas.
    #[test]
    fn los_patrones_de_tensores_no_llevan_barras_a_ninguna_de_las_dos_lineas() {
        let reparto = RepartoMedido {
            tensores_en_cpu: vec![r"blk\.(0|1|2|3)\.ffn".to_string()],
            ..RepartoMedido::default()
        };
        let historico = linea_historico(&DatosDeEncaje {
            marca_tiempo: "2026-10-01 16:24",
            gpu: None,
            contexto: 16384,
            capas_en_gpu: 40,
            capas_totales: Some(40),
            reparto: &reparto,
            version: "0.10.4",
        });
        let linea = linea_de_memoria(&Memoria {
            reparto,
            ..memoria()
        });
        for texto in [&historico, &linea] {
            assert!(
                texto.contains("con los tensores de tensores_en_cpu en la RAM"),
                "{texto}"
            );
        }
        assert!(!linea.contains('|'), "{linea}");
        assert_eq!(historico.matches('|').count(), 4, "{historico}");
    }

    /// Medido con expertos en la RAM y cargado sin ellos caben menos capas, pero no por la memoria
    /// libre: el aviso aconsejaría lo que no es.
    #[test]
    fn no_se_compara_con_lo_medido_con_otro_reparto() {
        let menos = Memoria {
            capas: Some(29),
            medida: medida(41, con_expertos(5)),
            ..memoria()
        };
        assert_eq!(aviso_menos_capas(&menos), None);
        let con_el_mismo = Memoria {
            reparto: con_expertos(5),
            ..menos
        };
        assert!(aviso_menos_capas(&con_el_mismo).is_some());
    }

    #[test]
    fn el_99_del_banco_cuenta_como_todas_las_capas() {
        let todas = Memoria {
            medida: medida(99, RepartoMedido::default()),
            ..memoria()
        };
        assert_eq!(aviso_menos_capas(&todas), None);
    }

    /// Cuando las capas las ajustó llama-server, Programator no sabe cuántas subió: la línea lo
    /// dice sin inventar una cifra, y no avisa de menos capas que las medidas.
    #[test]
    fn con_las_capas_que_ajusto_el_motor_no_se_inventa_ninguna_cifra() {
        let ajustadas = Memoria {
            capas: None,
            ..memoria()
        };
        let linea = linea_de_memoria(&ajustadas);
        assert!(
            linea.contains("· las capas que ajustó llama-server en la tarjeta ·"),
            "{linea}"
        );
        assert_eq!(aviso_menos_capas(&ajustadas), None);
    }
}
