//! La comprobación de un `llama-server`: si atiende todo lo que Programator le pide. Aquí está lo
//! que decide —los siete puntos en orden, la lista cerrada de causas de fallo, la ventana que se
//! espera y la tabla del resultado—; arrancar el motor y preguntarle es de [`sondas`].
//!
//! Se detiene en el primer fallo: lo que va detrás depende de lo anterior (sin motor listo no hay
//! nada que tokenizar). El último punto, el de las líneas del registro, no falla: si faltan, el
//! registro técnico quedaría más pobre, pero Programator sigue funcionando, y se anota.

pub mod sondas;

use crate::config::{ModoDeCarga, MotorConfig};
use crate::motor::encaje::{self, CapasPedidas, EnCpu};
use crate::motor::hardware::Gpu;
use crate::motor::mensajes;
use crate::motor::modelo_entero::por_que_no_esta_entero;
use crate::motor::topes::RamParaElModelo;
use crate::motor::ventana::ventana_de_cada_conversacion;
use crate::registro_tecnico::eventos::TipoDeRechazo;

/// Con cuántas conversaciones en paralelo se lanza el motor para comprobarlo: con más de una se ve
/// si reparte la ventana como espera Programator.
pub const CONVERSACIONES_DE_LA_COMPROBACION: u32 = 2;

/// Las líneas de la salida del motor que el registro técnico necesita, por componente y función:
/// la carga del modelo y el principio y el final de cada petición.
pub const LINEAS_NECESARIAS: [(&str, &str); 3] = [
    ("srv", "load_model"),
    ("slot", "launch_slot_"),
    ("slot", "print_timing"),
];

/// Lo que escribe llama-server cuando una opción no existe o su valor no vale
/// (`common/arg.cpp`, https://github.com/ggml-org/llama.cpp/blob/b13368/common/arg.cpp#L851 y
/// #L897).
const SENALES_DE_OPCION_RECHAZADA: [&str; 2] =
    ["error: invalid argument", "error while handling argument"];

/// Lo que escribe llama-server cuando no conoce la arquitectura del modelo
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-model.cpp#L441).
const SENAL_DE_ARQUITECTURA_DESCONOCIDA: &str = "unknown model architecture";

/// Lo que escribe llama-server cuando no conoce el pre-tokenizador del modelo
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-vocab.cpp#L2824).
const SENAL_DE_PRE_TOKENIZADOR_DESCONOCIDO: &str = "unknown pre-tokenizer type";

/// Los puntos de la comprobación, en el orden en que se miran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Punto {
    /// Acepta todas las opciones con que lo lanza Programator.
    Opciones,
    /// Llega a `/health` listo dentro del tiempo de arranque.
    Salud,
    /// `/tokenize` cuenta un texto.
    Tokenizacion,
    /// Reparte la ventana entre las conversaciones como espera Programator.
    Ventana,
    /// Una petición de chat con una herramienta declarada recibe respuesta con la forma esperada.
    Chat,
    /// Una petición que no cabe devuelve el tipo de error que Programator reconoce.
    Desbordamiento,
    /// Siguen saliendo las líneas que necesita el registro técnico.
    Registro,
}

impl Punto {
    /// Los siete, en orden.
    pub const TODOS: [Punto; 7] = [
        Punto::Opciones,
        Punto::Salud,
        Punto::Tokenizacion,
        Punto::Ventana,
        Punto::Chat,
        Punto::Desbordamiento,
        Punto::Registro,
    ];
}

/// Por qué falló un punto, en una lista cerrada: el nombre de cada causa se puede enviar sin texto
/// libre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CausaDelFallo {
    /// El motor no admite una de las opciones con que se lanza.
    OpcionRechazada,
    /// El proceso no se pudo lanzar o terminó sin decir por qué.
    NoArranca,
    /// Ya hay otro servidor en el puerto, que contestaría por el que se comprueba.
    PuertoOcupado,
    /// Trae CUDA y no ve la tarjeta del equipo, que el motor de ahora sí usa.
    NoVeLaTarjeta,
    /// No conoce la arquitectura del modelo.
    ArquitecturaDesconocida,
    /// No conoce el pre-tokenizador del modelo.
    PreTokenizadorDesconocido,
    /// Sigue vivo pero no está listo cuando se acaba el tiempo de arranque.
    NoQuedaListo,
    /// `/tokenize` no contesta o no cuenta.
    TokenizacionFallida,
    /// `/props` no dice la ventana o no es la que se espera.
    VentanaDistinta,
    /// La respuesta de chat no tiene la forma que entiende Programator.
    FormaDeRespuestaDistinta,
    /// La petición que no cabe no vuelve con el tipo de error que Programator reconoce.
    ErrorSinTipoConocido,
    /// No salieron todas las [`LINEAS_NECESARIAS`].
    LineasDelRegistroAusentes,
}

impl CausaDelFallo {
    /// El nombre fijo de la causa, el mismo en todos los idiomas y versiones.
    pub fn nombre(self) -> &'static str {
        match self {
            CausaDelFallo::OpcionRechazada => "OpcionRechazada",
            CausaDelFallo::NoArranca => "NoArranca",
            CausaDelFallo::PuertoOcupado => "PuertoOcupado",
            CausaDelFallo::NoVeLaTarjeta => "NoVeLaTarjeta",
            CausaDelFallo::ArquitecturaDesconocida => "ArquitecturaDesconocida",
            CausaDelFallo::PreTokenizadorDesconocido => "PreTokenizadorDesconocido",
            CausaDelFallo::NoQuedaListo => "NoQuedaListo",
            CausaDelFallo::TokenizacionFallida => "TokenizacionFallida",
            CausaDelFallo::VentanaDistinta => "VentanaDistinta",
            CausaDelFallo::FormaDeRespuestaDistinta => "FormaDeRespuestaDistinta",
            CausaDelFallo::ErrorSinTipoConocido => "ErrorSinTipoConocido",
            CausaDelFallo::LineasDelRegistroAusentes => "LineasDelRegistroAusentes",
        }
    }
}

/// Por qué no arrancó un motor, según lo último que escribió antes de terminar.
pub fn causa_del_arranque(lineas: &[String]) -> CausaDelFallo {
    let vistas: Vec<CausaDelFallo> = lineas
        .iter()
        .filter_map(|linea| causa_de_la_linea(linea))
        .collect();
    // Una opción rechazada va antes que lo demás: el motor ni llegó a cargar el modelo.
    [
        CausaDelFallo::OpcionRechazada,
        CausaDelFallo::ArquitecturaDesconocida,
        CausaDelFallo::PreTokenizadorDesconocido,
    ]
    .into_iter()
    .find(|causa| vistas.contains(causa))
    .unwrap_or(CausaDelFallo::NoArranca)
}

/// La causa de la lista cerrada que dice una línea del motor, si dice una: una opción que no
/// acepta, una arquitectura o un pre-tokenizador que no conoce.
pub fn causa_de_la_linea(linea: &str) -> Option<CausaDelFallo> {
    if SENALES_DE_OPCION_RECHAZADA
        .iter()
        .any(|senal| linea.contains(senal))
    {
        Some(CausaDelFallo::OpcionRechazada)
    } else if linea.contains(SENAL_DE_ARQUITECTURA_DESCONOCIDA) {
        Some(CausaDelFallo::ArquitecturaDesconocida)
    } else if linea.contains(SENAL_DE_PRE_TOKENIZADOR_DESCONOCIDO) {
        Some(CausaDelFallo::PreTokenizadorDesconocido)
    } else {
        None
    }
}

/// La opción que hace que llama-server lea todas las demás, con sus valores, y termine con 0 sin
/// cargar el modelo; si una no existe o su valor no vale, termina con error antes de llegar ahí
/// (`common_params_parse`,
/// https://github.com/ggml-org/llama.cpp/blob/b13368/common/arg.cpp#L1288-L1294).
pub const OPCION_DE_AYUDA: &str = "--help";

/// El modo de carga con que se prueba `--load-mode` si la configuración no fija ninguno: `mmap` es
/// el que usa el motor sin decirle nada, así que pedirlo no cambia nada.
const MODO_DE_CARGA_DE_PRUEBA: ModoDeCarga = ModoDeCarga::Mmap;

/// El patrón con que se prueba `--override-tensor` si la configuración no trae ninguno. Es un
/// texto que no aparece en el nombre de ningún tensor, y sin caracteres que la línea de órdenes
/// pueda tocar.
const PATRON_DE_PRUEBA: &str = "comprobacion-de-opciones";

/// Las capas con que se prueban `--n-cpu-moe` y `--n-cpu-ffn` si la configuración no fija más.
const CAPAS_EN_CPU_DE_PRUEBA: u32 = 1;

/// Las capas con que se prueba la línea: las que ajusta `llama-server`, que es la forma con más
/// opciones (`--n-gpu-layers auto`, `--fit on` y `--fit-target`). La otra, un número con
/// `--fit off`, solo cambia el valor de dos de ellas. El margen da igual: con `--help` no se carga
/// nada.
pub const CAPAS_DE_LA_PRUEBA_DE_OPCIONES: CapasPedidas =
    CapasPedidas::AjustaElMotor { margen_mib: 0 };

/// Por qué no se puede ni empezar a comprobar el motor con `modelo` y la configuración `config`,
/// en el equipo de la tarjeta `gpu`: si con ella no se cargaría el modelo con ninguna cifra de
/// capas ([`encaje::resolver`]), si está partido y le falta alguna parte, o si alguno de sus ficheros
/// está cortado, lo que falla no es el motor. `None` si se puede.
pub fn por_que_no_se_puede_empezar(
    config: &MotorConfig,
    modelo: &std::path::Path,
    gpu: Option<&Gpu>,
) -> Option<String> {
    if let Some(motivo) = por_que_no_esta_entero(modelo) {
        return Some(motivo);
    }
    // La RAM solo decide cuántos expertos se mueven, no si se puede cargar con alguna cifra.
    let ram = RamParaElModelo::nueva(config, None);
    encaje::resolver(config, modelo, gpu, None, ram).err()
}

/// La configuración con que se prueba que el motor acepta las opciones del reparto: la del ciclo,
/// con cada opción del reparto puesta aunque la configuración no la use, para que una compilación
/// que quite o cambie alguna no pase la comprobación solo porque la configuración de fábrica no la
/// pide. Lo que la configuración fija se conserva, para probar sus valores reales.
pub fn con_todo_el_reparto(config: &MotorConfig) -> (MotorConfig, EnCpu) {
    let mut probada = config.clone();
    let reparto = &mut probada.reparto;
    reparto.cache_en_cpu = true;
    if reparto.modo_de_carga == ModoDeCarga::Auto {
        reparto.modo_de_carga = MODO_DE_CARGA_DE_PRUEBA;
    }
    if reparto.tensores_en_cpu.is_empty() {
        reparto.tensores_en_cpu.push(PATRON_DE_PRUEBA.to_string());
    }
    let fijadas = EnCpu::sin_calcular(reparto);
    let en_cpu = EnCpu {
        expertos: fijadas.expertos.max(CAPAS_EN_CPU_DE_PRUEBA),
        ffn: fijadas.ffn.max(CAPAS_EN_CPU_DE_PRUEBA),
    };
    (probada, en_cpu)
}

/// La ventana que dice el motor en `/props`: la de cada conversación y cuántas hay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VentanaDelMotor {
    pub por_conversacion: u64,
    pub conversaciones: u64,
}

/// La ventana de la respuesta de `/props` (`default_generation_settings.n_ctx` y `total_slots`).
/// No lee nada más: la respuesta trae también la ruta del modelo, que no sale de aquí.
pub fn ventana_de_las_propiedades(propiedades: &serde_json::Value) -> Option<VentanaDelMotor> {
    let por_conversacion = propiedades
        .get("default_generation_settings")?
        .get("n_ctx")?
        .as_u64()?;
    let conversaciones = propiedades.get("total_slots")?.as_u64()?;
    Some(VentanaDelMotor {
        por_conversacion,
        conversaciones,
    })
}

/// Lo que hace falta preguntar al motor, una cosa por punto. Separado de la decisión para que
/// cada fallo se pueda probar sin motor.
pub trait Sondas {
    /// Pregunta al motor si acepta todas las opciones con que lo lanza Programator, sin cargar el
    /// modelo.
    fn aceptar_opciones(&mut self) -> Result<(), CausaDelFallo>;
    /// Lanza el motor y espera a que esté listo.
    fn arrancar(&mut self) -> Result<(), CausaDelFallo>;
    /// Cuántos tokens tiene un texto corto.
    fn tokenizar(&mut self) -> Result<u32, CausaDelFallo>;
    /// La ventana que dice el motor.
    fn ventana(&mut self) -> Result<VentanaDelMotor, CausaDelFallo>;
    /// Manda una petición de chat con una herramienta declarada.
    fn conversar(&mut self) -> Result<(), CausaDelFallo>;
    /// Manda una petición que no cabe en la ventana y devuelve el tipo del error, si lo hubo.
    fn desbordar(&mut self) -> Result<Option<TipoDeRechazo>, CausaDelFallo>;
    /// Las líneas, por componente y función, que pasaron al registro técnico.
    fn lineas_vistas(&mut self) -> Vec<(&'static str, &'static str)>;
}

/// Cómo quedó un punto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    Bien,
    Falla(CausaDelFallo),
    /// No falla, pero se anota.
    Aviso(CausaDelFallo),
    /// No se llegó a mirar porque falló uno anterior.
    SinMirar,
}

/// El resultado de la comprobación: el estado de cada punto, en orden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comprobacion {
    pub puntos: Vec<(Punto, Estado)>,
}

/// Código de salida de una comprobación sin fallos.
pub const CODIGO_SIN_FALLOS: i32 = 0;
/// Código de salida de una comprobación con algún punto fallido.
pub const CODIGO_CON_FALLOS: i32 = 1;

impl Comprobacion {
    /// La de un motor que no se llega a lanzar con el modelo por `causa`.
    pub fn sin_arrancar_por(causa: CausaDelFallo) -> Self {
        let puntos = Punto::TODOS
            .iter()
            .map(|punto| match punto {
                Punto::Salud => (*punto, Estado::Falla(causa)),
                _ => (*punto, Estado::SinMirar),
            })
            .collect();
        Self { puntos }
    }

    /// El primer punto que falló, con su causa.
    pub fn fallo(&self) -> Option<(Punto, CausaDelFallo)> {
        self.puntos.iter().find_map(|(punto, estado)| match estado {
            Estado::Falla(causa) => Some((*punto, *causa)),
            _ => None,
        })
    }

    /// El código de salida del proceso: distinto de cero si algo falló.
    pub fn codigo_de_salida(&self) -> i32 {
        if self.fallo().is_some() {
            CODIGO_CON_FALLOS
        } else {
            CODIGO_SIN_FALLOS
        }
    }

    /// La tabla que se escribe en la terminal.
    pub fn tabla(&self) -> String {
        mensajes::tabla_de_la_comprobacion(&self.puntos)
    }
}

/// Recorre los siete puntos en orden y se detiene en el primer fallo. `contexto` y
/// `conversaciones` son los que se pasaron al motor, para saber qué ventana esperar.
pub fn comprobar(sondas: &mut dyn Sondas, contexto: u32, conversaciones: u32) -> Comprobacion {
    let mut puntos: Vec<(Punto, Estado)> = Vec::with_capacity(Punto::TODOS.len());
    let mut anotar = |punto: Punto, estado: Estado| {
        puntos.push((punto, estado));
        !matches!(estado, Estado::Falla(_))
    };

    // Un motor que ni se lanza no ha aceptado nada: falla aquí, no en el arranque.
    let sigue = anotar(
        Punto::Opciones,
        match sondas.aceptar_opciones() {
            Ok(()) => Estado::Bien,
            Err(causa) => Estado::Falla(causa),
        },
    );
    let sigue = sigue
        && anotar(
            Punto::Salud,
            match sondas.arrancar() {
                Ok(()) => Estado::Bien,
                Err(causa) => Estado::Falla(causa),
            },
        );
    let sigue = sigue
        && anotar(
            Punto::Tokenizacion,
            match sondas.tokenizar() {
                Ok(tokens) if tokens > 0 => Estado::Bien,
                Ok(_) => Estado::Falla(CausaDelFallo::TokenizacionFallida),
                Err(causa) => Estado::Falla(causa),
            },
        );
    let esperada = ventana_de_cada_conversacion(u64::from(contexto), u64::from(conversaciones))
        .map(|ventana| VentanaDelMotor {
            por_conversacion: ventana,
            conversaciones: u64::from(conversaciones.max(1)),
        });
    let sigue = sigue
        && anotar(
            Punto::Ventana,
            match sondas.ventana() {
                Ok(vista) if Some(vista) == esperada => Estado::Bien,
                Ok(_) => Estado::Falla(CausaDelFallo::VentanaDistinta),
                Err(causa) => Estado::Falla(causa),
            },
        );
    let sigue = sigue
        && anotar(
            Punto::Chat,
            match sondas.conversar() {
                Ok(()) => Estado::Bien,
                Err(causa) => Estado::Falla(causa),
            },
        );
    let sigue = sigue
        && anotar(
            Punto::Desbordamiento,
            match sondas.desbordar() {
                Ok(Some(TipoDeRechazo::VentanaDesbordada)) => Estado::Bien,
                Ok(_) => Estado::Falla(CausaDelFallo::ErrorSinTipoConocido),
                Err(causa) => Estado::Falla(causa),
            },
        );
    if sigue {
        let vistas = sondas.lineas_vistas();
        let estan_todas = LINEAS_NECESARIAS
            .iter()
            .all(|necesaria| vistas.contains(necesaria));
        anotar(
            Punto::Registro,
            if estan_todas {
                Estado::Bien
            } else {
                Estado::Aviso(CausaDelFallo::LineasDelRegistroAusentes)
            },
        );
    }

    let mirados = puntos.len();
    puntos.extend(
        Punto::TODOS
            .iter()
            .skip(mirados)
            .map(|punto| (*punto, Estado::SinMirar)),
    );
    Comprobacion { puntos }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Unas sondas que contestan lo que se les diga; por defecto, todo bien con un contexto de
    /// 1 000 en dos conversaciones.
    struct SondasDeMentira {
        opciones: Result<(), CausaDelFallo>,
        arranque: Result<(), CausaDelFallo>,
        tokens: Result<u32, CausaDelFallo>,
        ventana: Result<VentanaDelMotor, CausaDelFallo>,
        chat: Result<(), CausaDelFallo>,
        desborde: Result<Option<TipoDeRechazo>, CausaDelFallo>,
        lineas: Vec<(&'static str, &'static str)>,
        preguntas: u32,
    }

    impl Default for SondasDeMentira {
        fn default() -> Self {
            Self {
                opciones: Ok(()),
                arranque: Ok(()),
                tokens: Ok(3),
                ventana: Ok(VentanaDelMotor {
                    por_conversacion: 512,
                    conversaciones: 2,
                }),
                chat: Ok(()),
                desborde: Ok(Some(TipoDeRechazo::VentanaDesbordada)),
                lineas: LINEAS_NECESARIAS.to_vec(),
                preguntas: 0,
            }
        }
    }

    impl Sondas for SondasDeMentira {
        fn aceptar_opciones(&mut self) -> Result<(), CausaDelFallo> {
            self.preguntas += 1;
            self.opciones
        }
        fn arrancar(&mut self) -> Result<(), CausaDelFallo> {
            self.preguntas += 1;
            self.arranque
        }
        fn tokenizar(&mut self) -> Result<u32, CausaDelFallo> {
            self.preguntas += 1;
            self.tokens
        }
        fn ventana(&mut self) -> Result<VentanaDelMotor, CausaDelFallo> {
            self.preguntas += 1;
            self.ventana
        }
        fn conversar(&mut self) -> Result<(), CausaDelFallo> {
            self.preguntas += 1;
            self.chat
        }
        fn desbordar(&mut self) -> Result<Option<TipoDeRechazo>, CausaDelFallo> {
            self.preguntas += 1;
            self.desborde
        }
        fn lineas_vistas(&mut self) -> Vec<(&'static str, &'static str)> {
            self.preguntas += 1;
            self.lineas.clone()
        }
    }

    fn comprobar_con(sondas: &mut SondasDeMentira) -> Comprobacion {
        comprobar(sondas, 1_000, 2)
    }

    #[test]
    fn todo_bien_da_siete_puntos_bien_y_codigo_cero() {
        let mut sondas = SondasDeMentira::default();
        let comprobacion = comprobar_con(&mut sondas);
        assert_eq!(comprobacion.puntos.len(), 7);
        assert!(comprobacion.puntos.iter().all(|(_, e)| *e == Estado::Bien));
        assert_eq!(comprobacion.codigo_de_salida(), CODIGO_SIN_FALLOS);
        assert_eq!(comprobacion.fallo(), None);
    }

    /// Cada fallo cae en su punto, deja sin mirar los siguientes y da un código distinto de cero.
    #[test]
    fn cada_fallo_cae_en_su_punto_y_detiene_la_comprobacion() {
        let casos: Vec<(SondasDeMentira, Punto, CausaDelFallo, u32)> = vec![
            (
                SondasDeMentira {
                    opciones: Err(CausaDelFallo::OpcionRechazada),
                    ..Default::default()
                },
                Punto::Opciones,
                CausaDelFallo::OpcionRechazada,
                1,
            ),
            (
                SondasDeMentira {
                    arranque: Err(CausaDelFallo::ArquitecturaDesconocida),
                    ..Default::default()
                },
                Punto::Salud,
                CausaDelFallo::ArquitecturaDesconocida,
                2,
            ),
            (
                SondasDeMentira {
                    opciones: Err(CausaDelFallo::NoArranca),
                    ..Default::default()
                },
                Punto::Opciones,
                CausaDelFallo::NoArranca,
                1,
            ),
            (
                SondasDeMentira {
                    tokens: Ok(0),
                    ..Default::default()
                },
                Punto::Tokenizacion,
                CausaDelFallo::TokenizacionFallida,
                3,
            ),
            (
                SondasDeMentira {
                    ventana: Ok(VentanaDelMotor {
                        por_conversacion: 500,
                        conversaciones: 2,
                    }),
                    ..Default::default()
                },
                Punto::Ventana,
                CausaDelFallo::VentanaDistinta,
                4,
            ),
            (
                SondasDeMentira {
                    chat: Err(CausaDelFallo::FormaDeRespuestaDistinta),
                    ..Default::default()
                },
                Punto::Chat,
                CausaDelFallo::FormaDeRespuestaDistinta,
                5,
            ),
            (
                SondasDeMentira {
                    desborde: Ok(Some(TipoDeRechazo::PeticionInvalida)),
                    ..Default::default()
                },
                Punto::Desbordamiento,
                CausaDelFallo::ErrorSinTipoConocido,
                6,
            ),
            (
                SondasDeMentira {
                    desborde: Ok(None),
                    ..Default::default()
                },
                Punto::Desbordamiento,
                CausaDelFallo::ErrorSinTipoConocido,
                6,
            ),
        ];
        for (mut sondas, punto, causa, preguntas) in casos {
            let comprobacion = comprobar_con(&mut sondas);
            assert_eq!(comprobacion.fallo(), Some((punto, causa)));
            assert_eq!(comprobacion.codigo_de_salida(), CODIGO_CON_FALLOS);
            // Quien lanza la orden solo ve el código: con un fallo, nunca puede ser cero.
            assert_ne!(comprobacion.codigo_de_salida(), 0);
            assert_eq!(sondas.preguntas, preguntas, "se detiene en {punto:?}");
            assert_eq!(comprobacion.puntos.len(), 7);
            let fallido = Punto::TODOS.iter().position(|p| *p == punto).unwrap();
            assert!(comprobacion.puntos[fallido + 1..]
                .iter()
                .all(|(_, e)| *e == Estado::SinMirar));
            assert!(comprobacion.puntos[..fallido]
                .iter()
                .all(|(_, e)| *e == Estado::Bien));
        }
    }

    /// Con un contexto que no es múltiplo de 256 y varias conversaciones, la ventana esperada es
    /// la de llama.cpp: 513 se redondea a 768 antes de repartirlo, y cada una de las dos tiene
    /// 512, no 256.
    #[test]
    fn la_ventana_esperada_redondea_el_contexto_antes_de_repartirlo() {
        let con_ventana = |por_conversacion| SondasDeMentira {
            ventana: Ok(VentanaDelMotor {
                por_conversacion,
                conversaciones: 2,
            }),
            ..Default::default()
        };
        assert_eq!(comprobar(&mut con_ventana(512), 513, 2).fallo(), None);
        assert_eq!(
            comprobar(&mut con_ventana(256), 513, 2).fallo(),
            Some((Punto::Ventana, CausaDelFallo::VentanaDistinta))
        );
    }

    fn motor_de(toml: &str) -> MotorConfig {
        let config: crate::config::Config =
            toml::from_str(&format!("[motor]\nmodelo = \"m.gguf\"\n{toml}")).unwrap();
        config.motor
    }

    /// Con la configuración de fábrica, que no pide ninguna, se prueban igualmente todas las
    /// opciones del reparto.
    #[test]
    fn la_prueba_de_opciones_pone_todas_las_del_reparto() {
        let (probada, en_cpu) = con_todo_el_reparto(&motor_de(""));
        assert!(probada.reparto.cache_en_cpu);
        assert_eq!(probada.reparto.modo_de_carga, ModoDeCarga::Mmap);
        assert_eq!(probada.reparto.tensores_en_cpu, [PATRON_DE_PRUEBA]);
        assert_eq!(
            en_cpu,
            EnCpu {
                expertos: 1,
                ffn: 1
            }
        );
    }

    /// La línea de la prueba lleva las opciones del ajuste de llama-server, para que una
    /// compilación que las quite o las cambie no pase la comprobación.
    #[test]
    fn la_prueba_de_opciones_lleva_las_del_ajuste_del_motor() {
        let (probada, en_cpu) = con_todo_el_reparto(&motor_de(""));
        let linea = crate::motor::proceso::linea_de_arranque(
            &probada,
            std::path::Path::new("llama-server"),
            std::path::Path::new("m.gguf"),
            CAPAS_DE_LA_PRUEBA_DE_OPCIONES,
            en_cpu,
        )
        .join(" ");
        assert!(
            linea.contains("--n-gpu-layers auto --fit on --fit-target"),
            "{linea}"
        );
    }

    #[test]
    fn no_se_empieza_con_un_partido_incompleto() {
        let carpeta = tempfile::tempdir().unwrap();
        let primera = carpeta.path().join("p-00001-of-00002.gguf");
        std::fs::write(&primera, "").unwrap();
        let motivo = por_que_no_se_puede_empezar(&motor_de(""), &primera, None).unwrap();
        assert!(motivo.contains("falta la parte 2 de 2"), "{motivo}");
    }

    /// Con el fichero a medias falla el modelo, no el motor. Lo que no se entiende por otra cosa se
    /// intenta: el motor puede saber más que este lector.
    #[test]
    fn no_se_empieza_con_un_modelo_cortado_y_si_con_uno_que_no_se_entiende() {
        let (_dir, modelo) = crate::motor::gguf::tensores::pruebas_apoyo::gguf_de_juguete();
        assert_eq!(
            por_que_no_se_puede_empezar(&motor_de(""), &modelo, None),
            None
        );
        let entero = std::fs::read(&modelo).unwrap();
        // Sin el último byte de los datos y a mitad de la cabecera.
        for bytes in [entero.len() - 1, 20, 0] {
            std::fs::write(&modelo, &entero[..bytes]).unwrap();
            let motivo = por_que_no_se_puede_empezar(&motor_de(""), &modelo, None).unwrap();
            assert!(motivo.contains("no está entero"), "{bytes}: {motivo}");
            assert!(motivo.contains(&modelo.display().to_string()), "{motivo}");
        }
        std::fs::write(&modelo, "esto no es un gguf").unwrap();
        assert_eq!(
            por_que_no_se_puede_empezar(&motor_de(""), &modelo, None),
            None
        );
    }

    /// Con una configuración que no cargaría el modelo con ninguna cifra de capas, la comprobación
    /// no empieza, con el mismo motivo que da la carga; con una que sí, empieza.
    #[test]
    fn no_se_empieza_con_una_configuracion_que_no_carga_el_modelo() {
        let (_dir, kimi) =
            crate::motor::gguf::tensores::pruebas_apoyo::gguf_de_juguete_de("kimi-linear");
        let gpu = Gpu {
            nombre: "inventada".into(),
            vram_total: 1 << 30,
            vram_libre: 1 << 30,
        };
        let con_reparto = motor_de("expertos_en_cpu = 1\n");
        let motivo = por_que_no_se_puede_empezar(&con_reparto, &kimi, Some(&gpu)).unwrap();
        assert_eq!(motivo, mensajes::necesita_capas_fijas("kimi-linear"));
        assert_eq!(
            por_que_no_se_puede_empezar(&motor_de(""), &kimi, Some(&gpu)),
            None
        );
        assert_eq!(por_que_no_se_puede_empezar(&con_reparto, &kimi, None), None);
    }

    /// Lo que fija la configuración se prueba con su valor.
    #[test]
    fn la_prueba_de_opciones_conserva_lo_que_fija_la_configuracion() {
        let config = motor_de(
            "modo_de_carga = \"mlock\"\nexpertos_en_cpu = 7\nffn_en_cpu = 3\n\
             tensores_en_cpu = [\"blk\\\\.1\\\\.ffn\"]\n",
        );
        let (probada, en_cpu) = con_todo_el_reparto(&config);
        assert_eq!(probada.reparto.modo_de_carga, ModoDeCarga::Mlock);
        assert_eq!(probada.reparto.tensores_en_cpu, ["blk\\.1\\.ffn"]);
        assert_eq!(
            en_cpu,
            EnCpu {
                expertos: 7,
                ffn: 3
            }
        );
        assert_eq!(probada.contexto, config.contexto);
    }

    /// Si faltan líneas del registro se anota, pero no falla.
    #[test]
    fn sin_las_lineas_del_registro_se_anota_sin_fallar() {
        let mut sondas = SondasDeMentira {
            lineas: vec![("srv", "load_model")],
            ..Default::default()
        };
        let comprobacion = comprobar_con(&mut sondas);
        assert_eq!(
            comprobacion.puntos[6],
            (
                Punto::Registro,
                Estado::Aviso(CausaDelFallo::LineasDelRegistroAusentes)
            )
        );
        assert_eq!(comprobacion.codigo_de_salida(), CODIGO_SIN_FALLOS);
    }

    #[test]
    fn la_causa_del_arranque_sale_de_lo_que_escribio_el_motor() {
        let lineas = |texto: &str| vec!["build: 10993".to_string(), texto.to_string()];
        assert_eq!(
            causa_del_arranque(&lineas("error: invalid argument: --n-cpu-ffn")),
            CausaDelFallo::OpcionRechazada
        );
        assert_eq!(
            causa_del_arranque(&lineas(
                "error while handling argument \"--flash-attn\": bad value"
            )),
            CausaDelFallo::OpcionRechazada
        );
        assert_eq!(
            causa_del_arranque(&lineas(
                "llama_model_load: error loading model: unknown model architecture: 'qwen9'"
            )),
            CausaDelFallo::ArquitecturaDesconocida
        );
        assert_eq!(
            causa_del_arranque(&lineas("unknown pre-tokenizer type: 'nuevo'")),
            CausaDelFallo::PreTokenizadorDesconocido
        );
        assert_eq!(
            causa_del_arranque(&lineas("Segmentation fault")),
            CausaDelFallo::NoArranca
        );
        assert_eq!(causa_del_arranque(&[]), CausaDelFallo::NoArranca);
        // Con varias, la opción rechazada manda aunque salga después.
        assert_eq!(
            causa_del_arranque(&[
                "unknown pre-tokenizer type: 'nuevo'".to_string(),
                "error: invalid argument: --n-cpu-ffn".to_string(),
            ]),
            CausaDelFallo::OpcionRechazada
        );
        assert_eq!(causa_de_la_linea("Segmentation fault"), None);
        assert_eq!(
            causa_de_la_linea("error: invalid argument: --x"),
            Some(CausaDelFallo::OpcionRechazada)
        );
    }

    /// De `/props` solo se lee la ventana: la ruta del modelo que trae no sale.
    #[test]
    fn de_las_propiedades_solo_se_lee_la_ventana() {
        let propiedades = serde_json::json!({
            "default_generation_settings": { "n_ctx": 16384 },
            "total_slots": 2,
            "model_path": "/home/alguien/modelos/secreto.gguf",
        });
        let ventana = ventana_de_las_propiedades(&propiedades).unwrap();
        assert_eq!(
            ventana,
            VentanaDelMotor {
                por_conversacion: 16_384,
                conversaciones: 2
            }
        );
        assert!(!format!("{ventana:?}").contains("secreto"));
        assert_eq!(
            ventana_de_las_propiedades(&serde_json::json!({ "total_slots": 2 })),
            None
        );
        assert_eq!(
            ventana_de_las_propiedades(&serde_json::json!({
                "default_generation_settings": { "n_ctx": 16384 }
            })),
            None,
            "sin total_slots no se sabe cuántas conversaciones hay"
        );
    }

    #[test]
    fn la_tabla_nombra_cada_punto_y_su_estado_sin_texto_del_motor() {
        let mut sondas = SondasDeMentira {
            chat: Err(CausaDelFallo::FormaDeRespuestaDistinta),
            ..Default::default()
        };
        let tabla = comprobar_con(&mut sondas).tabla();
        assert_eq!(tabla.lines().count(), 7, "{tabla}");
        assert!(tabla.contains("FormaDeRespuestaDistinta"), "{tabla}");
        assert!(tabla.contains(mensajes::ESTADO_BIEN), "{tabla}");
        assert!(tabla.contains(mensajes::ESTADO_SIN_MIRAR), "{tabla}");
    }
}
