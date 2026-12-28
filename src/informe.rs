//! El texto que Programator escribe al arrancar.
//!
//! **No mide, no lee ficheros y no calcula nada**: recibe lo que ya se sabe y devuelve texto. Esa
//! pobreza deliberada es lo que permite probar todos los desenlaces —sin GPU, sin motor, sin
//! modelo— con cuatro literales y sin tocar el hardware.

use crate::carpeta::Memoria;
use crate::motor::carpeta_de_modelos::JuegoIncompleto;
use crate::motor::encaje::CapasPedidas;
use crate::motor::hardware::{Gpu, Ram};
use crate::motor::mensajes::el_motor_no_ve_ninguna_tarjeta;
use crate::motor::proceso::MotorInstalado;
use std::path::{Path, PathBuf};

/// Qué se ha podido averiguar del modelo configurado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumenModelo {
    Pesado {
        nombre: String,
        capas: Option<u64>,
        bytes: u64,
    },
    /// La configuración no declara ningún modelo.
    NoDeclarado,
    Falta {
        ruta: PathBuf,
    },
    /// Está partido y le falta o le sobra algún fichero.
    Incompleto(JuegoIncompleto),
    Ilegible {
        nombre: String,
        causa: String,
    },
}

/// Todo lo que el informe necesita saber. Lo reúne `main`, que es quien mide.
pub struct DatosDeArranque<'a> {
    pub version: &'a str,
    /// `None` cuando `[carpeta] ruta` no está fijada en `programator.toml`. Con `--diagnostico`
    /// esto pasa a propósito: el informe se compone antes de abrir ningún diálogo, así que la
    /// carpeta puede no conocerse todavía.
    pub carpeta: Option<&'a Path>,
    pub gpu: Option<&'a Gpu>,
    /// La RAM medida, o `None` si no se pudo medir.
    pub ram: Option<Ram>,
    /// El tope de RAM que vale, en bytes, ya recortado (`motor::topes::tope_de_ram`); `None` sin
    /// tope.
    pub tope_ram: Option<u64>,
    pub motor: &'a MotorInstalado,
    /// La cadena tal cual viene de `config.motor.binario` (relativa, tal como está en el TOML),
    /// para decir junto a qué CUDA se encontró o no se encontró, cuando hay más de un
    /// `llama-server.exe` instalado en la máquina.
    pub ruta_motor: Option<&'a str>,
    pub modelo: ResumenModelo,
    /// El aviso que produce `motor::encaje::resolver`, tal cual.
    pub encaje: &'a str,
    /// `[carpeta] preguntar_siempre` del TOML, tal cual.
    ///
    /// Hace falta aquí porque cambia qué fuentes siguen en juego cuando la carpeta no está fijada:
    /// con la bandera puesta, la última carpeta usada deja de contar, y nombrarla en el informe
    /// sería ofrecer una salida que el arnés ya no va a tomar.
    pub memoria: Memoria,
}

/// Ancho al que se alinean las etiquetas, para que las cifras queden en columna y se puedan
/// comparar de un vistazo.
const ANCHO_ETIQUETA: usize = 20;

/// Compone el informe de arranque o diagnóstico formateado para la terminal.
///
/// Función pura: recibe los datos consolidados del arranque (versión, carpeta, GPU,
/// binario del motor, modelo GGUF y encaje de capas resuelto) y redacta un bloque
/// alineado en columnas, legible de un vistazo para el operador o scripts de diagnóstico.
pub fn componer_informe(datos: &DatosDeArranque) -> String {
    let mut lineas = Vec::new();
    lineas.push(format!(
        "Programator {} — asistente de código local en segundo plano\n",
        datos.version
    ));
    lineas.push(fila("GPU:", &describir_gpu(datos.gpu)));
    lineas.push(fila("RAM:", &describir_ram(datos.ram, datos.tope_ram)));
    lineas.push(fila(
        "Motor:",
        &describir_motor(datos.motor, datos.ruta_motor, datos.gpu),
    ));
    lineas.push(fila("Modelo:", &describir_modelo(&datos.modelo)));
    lineas.push(fila(
        "Encaje:",
        if datos.encaje.is_empty() {
            "no calculado"
        } else {
            datos.encaje
        },
    ));
    // Última a propósito: si no está fijada, `main` imprime justo debajo, sin nada entre medias,
    // la línea que confirma qué carpeta se usó de verdad (recordada o elegida en el diálogo). Antes
    // iba primera y las cuatro filas de hardware se interponían entre las dos líneas de carpeta,
    // lo que resultaba confuso al leerlas separadas.
    lineas.push(fila(
        "Carpeta de trabajo:",
        &describir_carpeta(datos.carpeta, datos.memoria),
    ));
    lineas.join("\n")
}

fn fila(etiqueta: &str, valor: &str) -> String {
    format!("{etiqueta:<ANCHO_ETIQUETA$}{valor}")
}

fn describir_carpeta(carpeta: Option<&Path>, memoria: Memoria) -> String {
    match carpeta {
        Some(c) => c.display().to_string(),
        None if memoria == Memoria::SePregunta => SIN_CARPETA_PREGUNTANDO.to_string(),
        None => SIN_CARPETA_CON_MEMORIA.to_string(),
    }
}

/// La línea «Encaje:» cuando falta el fichero del modelo. Sin él no hay nada que repartir, y hablar
/// de capas (las 99 de cuando no se sabe) despista.
pub const ENCAJE_SIN_FICHERO: &str = "no calculado: falta el fichero del modelo";

/// La línea «Encaje:» de un modelo partido al que le falta o le sobra algún fichero.
pub const ENCAJE_DE_UN_INCOMPLETO: &str = "no calculado: el modelo partido no está completo";

/// La línea «Encaje:» cuando la configuración no nombra ningún modelo.
pub const ENCAJE_SIN_MODELO: &str = "no calculado: la configuración no declara ningún modelo";

/// La línea «Encaje:» con las capas que de verdad se le pasan a `llama-server`.
///
/// Con `capas_gpu` fija en el TOML, `capas` puede no coincidir con el número que menciona el
/// aviso (redactado siempre desde el cálculo automático), así que en principio se dice aparte.
/// Pero el aviso ya nombra ese mismo número en sus propias palabras cuando coincide —por ejemplo,
/// «se piden 99 capas como hasta ahora» cuando `capas_gpu = "auto"` no pudo calcular nada—, y
/// repetirlo entonces queda como un eco ridículo. Se comprueba con una búsqueda de texto: basta
/// con que el aviso mencione la cifra en la forma «N capas» para no repetirla. Las capas que
/// ajusta `llama-server` no tienen cifra, y el aviso ya dice que las ajusta él.
pub fn linea_de_encaje(aviso: String, capas: CapasPedidas) -> String {
    let Some(capas) = capas.numero() else {
        return aviso;
    };
    if aviso.contains(&format!("{capas} capas")) {
        aviso
    } else {
        format!("{aviso}; se pedirán {capas} capas")
    }
}

/// Por qué no se pudo pesar un modelo cuya cabecera sí se leyó.
pub fn modelo_sin_pesar(causa: &std::io::Error) -> String {
    format!("no se ha podido pesar el fichero: {causa}")
}

/// La línea del informe cuando no hay carpeta fijada y `preguntar_siempre` está puesto.
///
/// «NO FIJA» y no «no fijada»: «no fijada» se lee como si el arnés hubiera
/// fallado al intentar fijarla, cuando en realidad es que `[carpeta] ruta` no está en el TOML.
const SIN_CARPETA_PREGUNTANDO: &str =
    "NO FIJA (elige la carpeta de trabajo en la ventana emergente)";

/// La línea del informe cuando no hay carpeta fijada y la memoria de la última sigue en juego.
const SIN_CARPETA_CON_MEMORIA: &str =
    "NO FIJA (usará la última carpeta guardada o la que elijas en la ventana emergente)";

fn describir_gpu(gpu: Option<&Gpu>) -> String {
    match gpu {
        Some(g) => format!(
            "{} · {} libres de {}",
            g.nombre,
            en_gib(g.vram_libre),
            en_gib(g.vram_total)
        ),
        None => "no se ha encontrado ninguna GPU dedicada".to_string(),
    }
}

fn describir_ram(ram: Option<Ram>, tope: Option<u64>) -> String {
    let medida = match ram {
        Some(r) => format!(
            "{} disponibles de {}",
            en_gib(r.disponible),
            en_gib(r.total)
        ),
        None => "no se ha podido medir".to_string(),
    };
    match tope {
        Some(t) => format!("{medida} · tope para el modelo: {}", en_gib(t)),
        None => format!("{medida} · sin tope para el modelo"),
    }
}

fn describir_motor(motor: &MotorInstalado, ruta_motor: Option<&str>, gpu: Option<&Gpu>) -> String {
    match motor {
        // Sin la extension a proposito: el nombre real del fichero ya va detrás, en la ruta que
        // añade «con_ruta», y escribirlo aquí con «.exe» era dar por hecho el sistema.
        MotorInstalado::ListoConCuda => con_ruta("llama-server con CUDA", ruta_motor),
        MotorInstalado::ConCudaSinVerTarjeta => format!(
            "{}, pero {}",
            con_ruta("llama-server con CUDA", ruta_motor),
            el_motor_no_ve_ninguna_tarjeta(gpu)
        ),
        MotorInstalado::SoloCpu => con_ruta(
            "llama-server SIN CUDA (solo CPU) — las capas en GPU no tendrán efecto",
            ruta_motor,
        ),
        MotorInstalado::Falta { ruta } => format!("FALTA «{}»", ruta.display()),
        MotorInstalado::NoSePuedeLanzar { ruta, motivo } => {
            format!("NO SE PUEDE LANZAR «{}»: {motivo}", ruta.display())
        }
        MotorInstalado::NoDeclarado => "la configuración no declara ninguno".to_string(),
    }
}

/// Añade «, en {ruta}» cuando se conoce la ruta configurada del motor. Solo tiene sentido para los
/// dos desenlaces que no nombran ya una ruta por su cuenta (`Falta`, `NoSePuedeLanzar` y
/// `NoDeclarado` la nombran o explican su ausencia a su manera).
fn con_ruta(texto: &str, ruta_motor: Option<&str>) -> String {
    match ruta_motor {
        Some(ruta) => format!("{texto}, en {ruta}"),
        None => texto.to_string(),
    }
}

fn describir_modelo(modelo: &ResumenModelo) -> String {
    match modelo {
        ResumenModelo::Pesado {
            nombre,
            capas,
            bytes,
        } => match capas {
            Some(n) => format!("{nombre} · {n} capas · {}", en_gib(*bytes)),
            None => format!(
                "{nombre} · {} (no declara cuántas capas tiene)",
                en_gib(*bytes)
            ),
        },
        ResumenModelo::NoDeclarado => "la configuración no declara ninguno".to_string(),
        ResumenModelo::Falta { ruta } => format!("FALTA «{}»", ruta.display()),
        ResumenModelo::Incompleto(juego) => {
            format!(
                "{} — partido e incompleto: {}",
                juego.nombre, juego.que_le_pasa
            )
        }
        ResumenModelo::Ilegible { nombre, causa } => {
            format!("{nombre} — no se ha podido pesar: {causa}")
        }
    }
}

/// La revisión de modelos la toma de aquí para decir el tamaño de cada fichero.
pub(crate) use crate::unidades::en_gib;

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::hardware::{Gpu, Ram};

    #[test]
    fn la_linea_de_encaje_no_repite_las_capas_que_el_aviso_ya_nombra() {
        assert_eq!(
            linea_de_encaje("caben 40 de 41".into(), CapasPedidas::Fijas(40)),
            "caben 40 de 41; se pedirán 40 capas"
        );
        assert_eq!(
            linea_de_encaje(
                "se piden 99 capas como hasta ahora".into(),
                CapasPedidas::Fijas(99)
            ),
            "se piden 99 capas como hasta ahora"
        );
    }

    /// Las capas que ajusta llama-server no tienen cifra que añadir: el aviso ya lo dice.
    #[test]
    fn la_linea_de_encaje_no_inventa_las_capas_que_ajusta_el_motor() {
        assert_eq!(
            linea_de_encaje(
                "las ajusta llama-server".into(),
                CapasPedidas::AjustaElMotor { margen_mib: 512 }
            ),
            "las ajusta llama-server"
        );
    }
    use std::path::Path;

    fn gpu() -> Gpu {
        Gpu {
            nombre: "NVIDIA GeForce RTX 4070 Ti SUPER".to_string(),
            vram_total: 16_841_179_136,
            vram_libre: 16_035_872_768,
        }
    }

    fn datos_completos() -> DatosDeArranque<'static> {
        DatosDeArranque {
            version: "0.5.0",
            carpeta: Some(Path::new("D:/proyecto/prueba1")),
            gpu: None,
            ram: None,
            tope_ram: None,
            motor: &MotorInstalado::ListoConCuda,
            ruta_motor: None,
            modelo: ResumenModelo::NoDeclarado,
            encaje: "",
            memoria: Memoria::SeUsa,
        }
    }

    #[test]
    fn el_informe_presenta_la_aplicacion_y_la_version() {
        let texto = componer_informe(&datos_completos());
        assert!(texto.contains("Programator 0.5.0"), "{texto}");
        assert!(!texto.contains("--ayuda"), "{texto}");
    }

    #[test]
    fn ninguna_linea_falta_aunque_no_se_sepa_el_dato() {
        // Una línea ausente se confunde con un dato que no importa. Las cinco están siempre.
        let texto = componer_informe(&datos_completos());
        for etiqueta in [
            "Carpeta de trabajo:",
            "GPU:",
            "Motor:",
            "Modelo:",
            "Encaje:",
        ] {
            assert!(texto.contains(etiqueta), "falta «{etiqueta}»:\n{texto}");
        }
    }

    #[test]
    fn sin_carpeta_fijada_lo_dice_en_vez_de_dar_una_ruta_vacia() {
        let datos = DatosDeArranque {
            carpeta: None,
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("NO FIJA"), "{texto}");
        assert!(texto.contains("ventana emergente"), "{texto}");
        assert!(
            !texto.contains("se decidirá al arrancar"),
            "el informe no debe incluir jerga interna:\n{texto}"
        );
    }

    #[test]
    fn la_carpeta_va_la_ultima_para_quedar_junto_a_la_confirmacion_que_imprime_main() {
        // `main` imprime justo después de este informe la línea que confirma la carpeta resuelta
        // (recordada o elegida en el diálogo). Si «Carpeta de trabajo» no fuera la última fila de
        // aquí, las de GPU/Motor/Modelo/Encaje quedarían metidas entre las dos líneas de carpeta,
        // que es la confusión que se quiere evitar.
        let texto = componer_informe(&datos_completos());
        let posicion_carpeta = texto.find("Carpeta de trabajo:").expect("falta la fila");
        let posicion_encaje = texto.find("Encaje:").expect("falta la fila");
        assert!(
            posicion_carpeta > posicion_encaje,
            "«Carpeta de trabajo» tiene que ser la última fila:\n{texto}"
        );
    }

    #[test]
    fn con_preguntar_siempre_el_informe_no_ofrece_la_ultima_carpeta_usada() {
        let datos = DatosDeArranque {
            carpeta: None,
            memoria: Memoria::SePregunta,
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("NO FIJA"), "{texto}");
        assert!(texto.contains("ventana emergente"), "{texto}");
        assert!(
            !texto.contains("última carpeta guardada"),
            "el informe no ofrece la carpeta guardada si preguntar_siempre está activo:\n{texto}"
        );
    }

    #[test]
    fn a3_la_fila_de_la_ram_dice_lo_disponible_el_total_y_el_tope() {
        let gib = 1024 * 1024 * 1024;
        let sin_tope = componer_informe(&DatosDeArranque {
            ram: Some(Ram {
                total: 32 * gib,
                disponible: 20 * gib,
            }),
            ..datos_completos()
        });
        assert!(
            sin_tope.contains("RAM:") && sin_tope.contains("20,0 GiB disponibles de 32,0 GiB"),
            "{sin_tope}"
        );
        assert!(sin_tope.contains("sin tope"), "{sin_tope}");
        let con_tope = componer_informe(&DatosDeArranque {
            tope_ram: Some(8 * gib),
            ..datos_completos()
        });
        assert!(
            con_tope.contains("no se ha podido medir")
                && con_tope.contains("tope para el modelo: 8,0 GiB"),
            "{con_tope}"
        );
    }

    #[test]
    fn con_gpu_se_dicen_los_gib_libres_y_los_totales() {
        let g = gpu();
        let datos = DatosDeArranque {
            gpu: Some(&g),
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("RTX 4070 Ti SUPER"), "{texto}");
        assert!(
            texto.contains("14,9 GiB"),
            "los libres, con coma decimal:\n{texto}"
        );
        assert!(texto.contains("15,7 GiB"), "y los totales:\n{texto}");
    }

    #[test]
    fn sin_gpu_lo_dice_en_vez_de_callarse() {
        let texto = componer_informe(&datos_completos());
        assert!(texto.contains("no se ha encontrado"), "{texto}");
    }

    #[test]
    fn un_motor_sin_cuda_se_avisa_con_su_consecuencia() {
        let datos = DatosDeArranque {
            motor: &MotorInstalado::SoloCpu,
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("SIN CUDA"), "{texto}");
        assert!(
            texto.contains("no tendrán efecto"),
            "decir que no hay CUDA sin decir qué implica no sirve de nada:\n{texto}"
        );
    }

    #[test]
    fn con_ruta_de_motor_conocida_se_dice_cual_es() {
        // En una máquina con dos `llama-server.exe`, decir «con CUDA» sin decir cuál deja al
        // usuario sin saber si está mirando el correcto.
        let datos = DatosDeArranque {
            motor: &MotorInstalado::ListoConCuda,
            ruta_motor: Some("herramientas/llama-server.exe"),
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(
            texto.contains("con CUDA, en herramientas/llama-server.exe"),
            "{texto}"
        );
    }

    #[test]
    fn un_motor_que_falta_dice_que_ruta_se_esperaba() {
        let falta = MotorInstalado::Falta {
            ruta: "herramientas/llama-server.exe".into(),
        };
        let datos = DatosDeArranque {
            motor: &falta,
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("FALTA"), "{texto}");
        assert!(texto.contains("llama-server.exe"), "{texto}");
    }

    /// Uno que no se puede lanzar no se cuenta como instalado: con CUDA o sin ella no arranca.
    #[test]
    fn un_motor_que_no_se_puede_lanzar_dice_por_que() {
        let danado = MotorInstalado::NoSePuedeLanzar {
            ruta: "herramientas/llama-server".into(),
            motivo: "el fichero está dañado".into(),
        };
        let texto = componer_informe(&DatosDeArranque {
            motor: &danado,
            ..datos_completos()
        });

        assert!(
            texto
                .contains("NO SE PUEDE LANZAR «herramientas/llama-server»: el fichero está dañado"),
            "{texto}"
        );
        assert!(!texto.contains("CUDA"), "{texto}");
    }

    /// Con tarjeta de NVIDIA se dicen las causas posibles; sin ella, que no la hay, y nada de daños.
    #[test]
    fn un_motor_con_cuda_que_no_ve_tarjeta_dice_por_que_puede_ser() {
        let informe = |gpu: Option<&Gpu>| {
            componer_informe(&DatosDeArranque {
                motor: &MotorInstalado::ConCudaSinVerTarjeta,
                gpu,
                ..datos_completos()
            })
        };
        let tarjeta = |nombre: &str| Gpu {
            nombre: nombre.into(),
            vram_total: 1,
            vram_libre: 1,
        };
        let con_nvidia = informe(Some(&tarjeta("NVIDIA GeForce RTX 3060")));
        assert!(
            con_nvidia.contains("con CUDA") && con_nvidia.contains("no ve ninguna tarjeta"),
            "{con_nvidia}"
        );
        assert!(con_nvidia.contains("Puede que"), "{con_nvidia}");
        assert!(con_nvidia.contains("dañada"), "{con_nvidia}");
        for sin_nvidia in [
            informe(None),
            informe(Some(&tarjeta("AMD Radeon RX 7800 XT"))),
        ] {
            assert!(
                sin_nvidia.contains("no se ha encontrado ninguna de NVIDIA"),
                "{sin_nvidia}"
            );
            assert!(!sin_nvidia.contains("dañad"), "{sin_nvidia}");
        }
    }

    #[test]
    fn un_motor_no_declarado_no_se_confunde_con_uno_que_falta() {
        // Un hueco de configuración («no hay nada que mirar») no es lo mismo que una pieza
        // perdida («debería estar y no está»): confundirlos le haría pensar al usuario que hay
        // algo roto en el disco cuando en realidad es que `motor.binario` no está en el TOML.
        let datos = DatosDeArranque {
            motor: &MotorInstalado::NoDeclarado,
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(
            texto.contains("no declara ninguno"),
            "tiene que decir que no se declaró motor:\n{texto}"
        );
        assert!(
            !texto.contains("FALTA"),
            "no puede sonar a que falta un fichero que sí se esperaba:\n{texto}"
        );
    }

    #[test]
    fn un_modelo_pesado_dice_sus_capas_y_su_tamano() {
        let datos = DatosDeArranque {
            modelo: ResumenModelo::Pesado {
                nombre: "devstral-small-2-24b-Q4_K_M.gguf".to_string(),
                capas: Some(40),
                bytes: 14_334_446_752,
            },
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("devstral"), "{texto}");
        assert!(texto.contains("40 capas"), "{texto}");
        // 14.334.446.752 bytes ÷ 1024³ da 13,349993… GiB, que redondeado a un decimal es 13,3 GiB,
        // no 13,4 GiB. Un «13,4» saldría de redondear dos veces (primero a 13,35 y luego a un
        // decimal); ningún redondeo correcto a un decimal lo da.
        assert!(texto.contains("13,3 GiB"), "{texto}");
    }

    #[test]
    fn un_modelo_pesado_sin_capas_declaradas_lo_dice_en_vez_de_inventar_un_numero() {
        // El único desenlace de `ResumenModelo` que quedaba sin literal propio: la
        // cabecera del GGUF no trae `block_count`, y el informe tiene que decirlo en vez de
        // callarse la cifra o fingir que no hay capas.
        let datos = DatosDeArranque {
            modelo: ResumenModelo::Pesado {
                nombre: "modelo-sin-metadatos.gguf".to_string(),
                capas: None,
                bytes: 1_073_741_824,
            },
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("modelo-sin-metadatos.gguf"), "{texto}");
        assert!(texto.contains("no declara cuántas capas tiene"), "{texto}");
        assert!(texto.contains("1,0 GiB"), "{texto}");
    }

    #[test]
    fn un_modelo_que_falta_dice_que_ruta_se_esperaba() {
        // Uno de los dos desenlaces típicos del informe es «la carpeta a medio montar»: motor y
        // modelo faltando a la vez, cada uno nombrando la ruta que se esperaba. En la línea de
        // `un_motor_que_falta_dice_que_ruta_se_esperaba`.
        let datos = DatosDeArranque {
            modelo: ResumenModelo::Falta {
                ruta: "modelos/devstral-small-2-24b-Q4_K_M.gguf".into(),
            },
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("FALTA"), "{texto}");
        assert!(
            texto.contains("devstral-small-2-24b-Q4_K_M.gguf"),
            "{texto}"
        );
    }

    #[test]
    fn un_modelo_ilegible_dice_la_causa() {
        let datos = DatosDeArranque {
            modelo: ResumenModelo::Ilegible {
                nombre: "roto.gguf".to_string(),
                causa: "número mágico inválido".to_string(),
            },
            ..datos_completos()
        };

        let texto = componer_informe(&datos);

        assert!(texto.contains("número mágico inválido"), "{texto}");
    }
}
