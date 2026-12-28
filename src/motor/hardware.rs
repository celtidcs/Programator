//! Lo único de Programator que habla con la tarjeta gráfica. Todo lo que sabe de la GPU sale de
//! aquí, y quien decide qué hacer con esos números vive en `motor::encaje`, que no incluye este
//! módulo: así la política se prueba sin tarjeta y la medición se puede cambiar sin tocarla.
//!
//! **Hay dos formas de medir, y este módulo solo elige.** La buena es `nvidia-smi`, que ve toda la
//! tarjeta, y es la que se usa en Linux y en Windows. En Windows, si no contesta (una tarjeta que
//! no es de NVIDIA), queda DXGI, que solo ve el presupuesto del proceso que pregunta: sirve para
//! decidir capas con la tarjeta vacía, pero no ve lo que ocupan otros programas. Cada medidor vive
//! en su submódulo, porque son dos mecanismos distintos para responder la misma pregunta. Lo común
//! —el tipo `Gpu`, el contrato de abajo y el orden de preferencia— se queda en este fichero.
//!
//! **`None` no es un error, es «no lo sé».** Una máquina sin GPU dedicada, un controlador que no
//! contesta o una plataforma sin forma de medir devuelven `None`, y quien llama tiene que poder
//! distinguir eso de «hay 15 GiB libres». Es el mismo motivo por el que `hay_novedades` devuelve
//! `Sondeo` y no un `bool`: confundir la ignorancia con un dato es justo el error que hace
//! diagnosticar mal.
//!
//! **La cifra de memoria libre es una foto, no una reserva.** Quien va a ocupar la tarjeta es
//! `llama-server`, que es otro proceso y arranca después. Entre la medida y la carga puede cambiar
//! lo que haya abierto en la máquina, y por eso existe el margen de seguridad de `motor::encaje`.

/// Lo que se puede saber de la GPU sin cargar nada en ella.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub nombre: String,
    /// Memoria que tiene la tarjeta, según su descriptor.
    pub vram_total: u64,
    /// Memoria que se puede pedir **ahora mismo**, ya descontada la presión del resto del sistema.
    pub vram_libre: u64,
}

/// Con lo que se reconoce una tarjeta de NVIDIA por el nombre que da el sistema. `nvidia-smi` no siempre
/// escribe la marca delante: las de servidor pueden salir como «Tesla T4».
#[cfg(any(windows, test))]
const NOMBRES_DE_NVIDIA: [&str; 5] = ["nvidia", "geforce", "quadro", "tesla", "titan"];

/// Si la tarjeta medida es de NVIDIA, la única en que funciona CUDA.
#[cfg(any(windows, test))]
pub fn es_de_nvidia(gpu: &Gpu) -> bool {
    let nombre = gpu.nombre.to_lowercase();
    NOMBRES_DE_NVIDIA.iter().any(|suyo| nombre.contains(suyo))
}

/// Si la tarjeta medida es de NVIDIA: aquí solo mide `nvidia-smi`.
#[cfg(not(any(windows, test)))]
pub fn es_de_nvidia(_gpu: &Gpu) -> bool {
    true
}

/// La memoria del sistema (RAM), en bytes. Como con la tarjeta, `None` en quien la pide significa
/// «no lo sé».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ram {
    /// La RAM física que hay.
    pub total: u64,
    /// La que se puede usar ahora sin que el sistema tire del disco.
    pub disponible: u64,
}

/// Las dos memorias que pesan al decidir cómo se carga un modelo, medidas a la vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memorias {
    pub gpu: Option<Gpu>,
    pub ram: Option<Ram>,
}

impl Memorias {
    /// Las de esta máquina, ahora.
    pub fn medir() -> Self {
        Memorias {
            gpu: describir_gpu(),
            ram: describir_ram(),
        }
    }
}

#[cfg(any(target_os = "linux", test))]
mod meminfo;
#[cfg(target_os = "linux")]
pub use meminfo::describir_ram;

#[cfg(windows)]
mod memoria_windows;
#[cfg(windows)]
pub use memoria_windows::describir_ram;

/// En una plataforma sin forma de medir la RAM, «no lo sé».
#[cfg(not(any(windows, target_os = "linux")))]
pub fn describir_ram() -> Option<Ram> {
    None
}

#[cfg(windows)]
mod dxgi;

// El submódulo se compila donde se usa —Linux— y además siempre que se compilan las pruebas, en
// cualquier plataforma. Así su análisis de texto, que es la parte que puede equivocarse, se
// verifica en cada tanda aunque la tanda se haga desde Windows, y no queda código muerto en el
// binario de quien no lo necesita.
#[cfg(any(target_os = "linux", windows, test))]
mod nvidia_smi;
#[cfg(target_os = "linux")]
pub use nvidia_smi::describir_gpu;

/// En Windows, primero `nvidia-smi`, que ve toda la tarjeta, y DXGI solo si no contesta.
#[cfg(windows)]
pub fn describir_gpu() -> Option<Gpu> {
    nvidia_smi::describir_gpu().or_else(dxgi::describir_gpu)
}

/// En una plataforma sin forma de medir, la respuesta honesta es «no lo sé».
///
/// No es una carencia disimulada: `None` significa exactamente eso, y quien llama ya sabe
/// distinguirlo de una cifra.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn describir_gpu() -> Option<Gpu> {
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_tarjetas_de_nvidia_se_reconocen_por_su_nombre() {
        let de_nvidia = |nombre: &str| {
            es_de_nvidia(&Gpu {
                nombre: nombre.into(),
                vram_total: 1,
                vram_libre: 1,
            })
        };
        for suya in ["NVIDIA GeForce RTX 3060", "NVIDIA T400", "Tesla T4"] {
            assert!(de_nvidia(suya), "{suya}");
        }
        for ajena in ["AMD Radeon RX 7800 XT", "Intel(R) Arc(TM) A770 Graphics"] {
            assert!(!de_nvidia(ajena), "{ajena}");
        }
    }

    #[test]
    fn describir_la_gpu_no_revienta_y_lo_que_devuelve_es_coherente() {
        // No se puede afirmar qué GPU hay: depende de la máquina, y en una sin GPU dedicada la
        // respuesta correcta es `None`. Lo que sí tiene que cumplirse siempre es que, si contesta,
        // lo que dice sea coherente.
        if let Some(gpu) = describir_gpu() {
            assert!(
                !gpu.nombre.trim().is_empty(),
                "una GPU sin nombre es sospechosa"
            );
            assert!(
                gpu.vram_total > 0,
                "el adaptador software debería estar filtrado"
            );
            assert!(
                gpu.vram_libre <= gpu.vram_total,
                "libre {} no puede superar al total {}",
                gpu.vram_libre,
                gpu.vram_total
            );
        }
    }

    /// La RAM de la máquina llega a quien decide la carga. Sin mirar la tarjeta, que puede no haber.
    #[test]
    fn las_memorias_traen_la_ram_que_se_mide() {
        let total = |ram: Option<Ram>| ram.map(|ram| ram.total);
        assert_eq!(total(Memorias::medir().ram), total(describir_ram()));
    }

    /// Prueba manual, no de humo: imprime lo que ve `describir_gpu()` en esta máquina para
    /// compararlo a mano con la salida de una sonda desechable. No se afirma
    /// nada por assert porque el resultado depende del hardware; el valor de esta prueba es la
    /// inspección visual con `--nocapture`, y se deja puesta para el futuro.
    /// Se lanza a mano en cada sistema (`cargo test --lib motor::hardware -- --ignored
    /// --nocapture`), como la de la GPU. Lo que se mide depende de la máquina; lo que se afirma es
    /// que en Windows y Linux se mide y que es coherente.
    #[test]
    #[ignore]
    fn a2_la_ram_de_esta_maquina_se_mide_y_es_coherente() {
        let ram = describir_ram();
        println!("RAM: {ram:?}");
        if cfg!(any(windows, target_os = "linux")) {
            let ram = ram.expect("en Windows y Linux la RAM se mide");
            assert!(ram.total > ram.disponible && ram.disponible > 0, "{ram:?}");
        }
    }

    #[test]
    #[ignore]
    fn imprime_lo_que_ve_describir_gpu_en_esta_maquina() {
        match describir_gpu() {
            Some(gpu) => println!(
                "GPU: {} | vram_total: {} | vram_libre: {}",
                gpu.nombre, gpu.vram_total, gpu.vram_libre
            ),
            None => println!("describir_gpu() devolvió None"),
        }
    }
}
