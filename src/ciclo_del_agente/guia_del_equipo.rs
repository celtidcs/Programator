//! La guía para los demás agentes: se compone con lo que el registro de modelos cuenta del modelo
//! configurado, la tabla de modelos por clase y los modelos disponibles, y se publica en el canal
//! en cada arranque y cada vez que cambia el modelo.

use programator::arnes::clase_pedida::ClasePedida;
use programator::arranque::{self, disponibles::Disponibles, publicar_guia, DatosDeLaGuia};
use programator::config::ventana::ventana_por_conversacion;
use programator::config::Config;
use programator::registro::con_sus_tandas::leer_para_decidir;
use programator::registro::modelo::Registro;
use programator::registro::{mensajes, modelo, redaccion};
use programator::revision::donde_se_cargan::DondeSeCargan;
use programator::revision::eleccion::{elegir_modelo, es_elegible, ModeloEnUso};
use programator::revision::mensajes::mensaje_del_suplente;
use programator::revision::motor_del_equipo::MotorDelEquipo;
use programator::revision::propuesta::{comparar, Categoria, Entrada};
use programator::revision::una_por_modelo::solo_las_que_cuentan;
use std::path::Path;

/// Lo medido que cuenta la guía: el registro de modelos, los modelos disponibles (si se midió la
/// tarjeta) y el nombre de la tarjeta.
pub(super) struct LoMedido<'a> {
    pub(super) registro: &'a Registro,
    pub(super) disponibles: Option<&'a Disponibles>,
    /// El nombre de la tarjeta, de la misma medición que dio `disponibles`; `None` sin tarjeta.
    pub(super) tarjeta: Option<&'a str>,
}

/// El registro de modelos. Un registro que no se puede leer no impide arrancar: se avisa, y la
/// guía dice que el modelo no está medido.
pub(super) fn leer_el_registro_de_modelos(config: &Config) -> Registro {
    leer_para_decidir(config).unwrap_or_else(|fallo| {
        eprintln!("{}", mensajes::mensaje_registro_ilegible(&fallo));
        Registro::default()
    })
}

/// Al arrancar, el aviso de los modelos con notas de un banco anterior a la 1.4.0, si los hay.
pub(super) fn avisar_de_las_notas_de_un_banco_anterior(registro: &Registro) {
    if let Some(aviso) =
        mensajes::mensaje_notas_de_un_banco_anterior(&registro.con_notas_de_un_banco_anterior())
    {
        println!("{}", arranque::bloque(&aviso));
    }
}

/// Al arrancar, los avisos de los modelos cuyas notas no cuentan, por ser de una tanda cortada, o no
/// se comparan, por no saberse de qué encargos salen.
pub(super) fn avisar_de_las_notas_que_no_se_comparan(registro: &Registro) {
    let avisos = [
        mensajes::mensaje_notas_de_tandas_cortadas(&registro.anotados_con_una_tanda_cortada()),
        mensajes::mensaje_sin_saberse_los_encargos(&registro.sin_saberse_sus_encargos()),
    ];
    for aviso in avisos.into_iter().flatten() {
        println!("{}", arranque::bloque(&aviso));
    }
}

/// El registro con una entrada por modelo, la del fichero que hay, y solo las de `tarjeta` si se sabe
/// cuál es: solo de esas se avisa. Las notas de otra tarjeta no deciden en esta.
pub(super) fn las_que_cuentan(
    config: &Config,
    registro: &Registro,
    tarjeta: Option<&str>,
) -> Registro {
    let se_cargan = DondeSeCargan::de(config);
    let en_modelos = se_cargan.y_el_configurado(se_cargan.modelos_con_tamano().unwrap_or_default());
    let mut cuentan = solo_las_que_cuentan(registro, &en_modelos);
    cuentan
        .modelo
        .retain(|entrada| tarjeta.is_none_or(|tarjeta| entrada.tarjeta == tarjeta));
    cuentan
}

/// Al arrancar, quién atiende si falta el fichero del modelo por defecto.
pub(super) fn avisar_del_suplente(config: &Config, registro: &Registro, tarjeta: Option<&str>) {
    let nombre = config.nombre_del_modelo();
    let se_cargan = DondeSeCargan::de(config);
    let en_modelos = se_cargan.modelos_con_tamano().unwrap_or_default();
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let eleccion = elegir_modelo(
        registro,
        &ClasePedida::Ninguna,
        tarjeta,
        &en_modelos,
        nombre.as_deref().map(|nombre| ModeloEnUso {
            nombre,
            falta: config.falta_el_modelo(),
        }),
        &|nombre| se_cargan.lo_carga(&motor, &en_modelos, nombre),
    );
    if let Some(aviso) = mensaje_del_suplente(&eleccion) {
        println!("{}", arranque::bloque(&aviso));
    }
}

/// Al arrancar, el aviso de las cifras que se midieron con un trozo de un modelo partido. El registro
/// con que se decide ya no las lleva: se miran en el fichero. Si no se puede leer, ya se ha dicho.
pub(super) fn avisar_de_las_medidas_de_un_trozo(config: &Config) {
    let ruta = config.resolver(&config.agente.registro_de_modelos);
    let registro = modelo::leer_tal_cual(&ruta).unwrap_or_default();
    if let Some(aviso) = mensajes::mensaje_medidas_de_un_trozo(&registro.medidas_de_un_trozo()) {
        println!("{}", arranque::bloque(&aviso));
    }
}

/// La guía para los demás agentes, al día en cada arranque. Si no se puede escribir se avisa y
/// se sigue: quedarse sin guía es malo, pero no arrancar es peor.
pub(super) fn publicar_la_guia_del_equipo(
    carpeta_del_canal: &Path,
    config: &Config,
    medido: &LoMedido,
) {
    let plantilla_guia = config.resolver(&config.agente.guia);
    let en_modelos = DondeSeCargan::de(config)
        .modelos_con_tamano()
        .unwrap_or_default();
    let desempeno = desempeno_para_la_guia(config, medido, &en_modelos);
    let latido = programator::arnes::espacio::ruta_del_latido_en_la_guia(
        &config.agente.nombre,
        &config.ciclo.fichero_latido,
    );
    let preparacion = config
        .preparacion
        .carpeta_de_las_copias(&config.agente.nombre);
    match publicar_guia(
        carpeta_del_canal,
        &plantilla_guia,
        programator::protocolo::carpetas::NOMBRE_DE_LA_GUIA,
        &DatosDeLaGuia {
            // La de una conversación y no el contexto entero: con conversaciones en paralelo,
            // cada encargo tiene solo su parte, y la guía no puede prometer más.
            ventana: ventana_por_conversacion(&config.motor),
            latido: &latido,
            preparacion: &preparacion,
            tope_preparacion_mib: config.preparacion.tope_mib,
            desempeno: &desempeno,
            comprobadores: &config.verificacion.comprobadores,
        },
    ) {
        Ok(()) => {
            println!("{}", arranque::bloque(&arranque::mensaje_guia_publicada()));
            println!(
                "{}",
                arranque::bloque(&arranque::mensaje_orientacion_modelo_pago())
            );
            println!(
                "{}",
                arranque::bloque(&arranque::mensaje_guia_para_personas())
            );
        }
        Err(fallo) => eprintln!("{}", arranque::mensaje_fallo_publicar_guia(&fallo)),
    }
}

/// Vuelve a publicar la guía con el registro, la tarjeta y los modelos disponibles de ahora: la
/// guía cuenta el modelo por defecto y sus cifras, y con otro hay que rehacerla.
pub(super) fn republicar_la_guia_del_equipo(carpeta_del_canal: &Path, config: &Config) {
    let registro = leer_el_registro_de_modelos(config);
    let gpu = programator::motor::hardware::describir_gpu();
    let ram = programator::motor::hardware::describir_ram();
    let disponibles = arranque::disponibles::reunir(config, gpu.as_ref(), ram, &registro);
    publicar_la_guia_del_equipo(
        carpeta_del_canal,
        config,
        &LoMedido {
            registro: &registro,
            disponibles: disponibles.as_ref(),
            tarjeta: gpu.as_ref().map(|gpu| gpu.nombre.as_str()),
        },
    );
}

/// Lo que la guía cuenta del modelo configurado, sacado del registro de modelos, la tabla por
/// clase y, si se midió la tarjeta, los modelos disponibles. `en_modelos`: los modelos de la
/// carpeta, con su tamaño.
fn desempeno_para_la_guia(
    config: &Config,
    medido: &LoMedido,
    en_modelos: &[(String, u64)],
) -> String {
    let registro = &solo_las_que_cuentan(medido.registro, en_modelos);
    let nombre = config.nombre_del_modelo().unwrap_or_default();
    let se_cargan = DondeSeCargan::de(config);
    let pesa = se_cargan.lo_que_pesa(&nombre, en_modelos);
    let desempeno = redaccion::componer_desempeno(
        &nombre,
        redaccion::entrada_del_modelo(medido.registro, &nombre, pesa),
        &config.motor,
    );
    let modelos = medido
        .disponibles
        .map(|d| format!("\n{}", arranque::disponibles::componer(d)))
        .unwrap_or_default();
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let lo_carga = |nombre: &str| se_cargan.lo_carga(&motor, en_modelos, nombre);
    format!(
        "{desempeno}\n{}{modelos}",
        modelos_por_clase(
            registro,
            medido.tarjeta,
            en_modelos,
            config
                .nombre_del_modelo()
                .as_deref()
                .map(|nombre| ModeloEnUso {
                    nombre,
                    falta: config.falta_el_modelo(),
                }),
            &lo_carga
        )
    )
}

/// La tabla de la guía con los modelos aprobados por clase, elegidos igual que en el ciclo.
/// `lo_carga`: si el motor instalado carga cada modelo, por su nombre sin extensión.
fn modelos_por_clase(
    registro: &Registro,
    tarjeta: Option<&str>,
    en_modelos: &[(String, u64)],
    en_uso: Option<ModeloEnUso>,
    lo_carga: &dyn Fn(&str) -> bool,
) -> String {
    let comparacion = tarjeta.map(|tarjeta| {
        comparar(&Entrada {
            registro,
            tarjeta,
            en_modelos,
            modelo_en_uso: en_uso.map(|modelo| modelo.nombre),
            lo_carga,
        })
    });
    redaccion::componer_modelos_por_clase(
        registro,
        |entrada| tarjeta.is_some_and(|t| es_elegible(entrada, t, en_modelos, lo_carga)),
        |fila| {
            elegir_modelo(
                registro,
                &ClasePedida::Valida(fila),
                tarjeta,
                en_modelos,
                en_uso,
                lo_carga,
            )
            .modelo
        },
        |fila, nombre| {
            comparacion
                .as_ref()
                .is_none_or(|c| c.se_compara(Categoria::Clase(fila), nombre))
        },
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Con dos conversaciones en paralelo, la guía da la ventana de una, la mitad del contexto, y
    /// no el contexto entero, que ningún encargo tiene para él solo.
    #[test]
    fn con_dos_conversaciones_en_paralelo_la_guia_da_la_mitad_del_contexto() {
        let carpeta = tempfile::tempdir().unwrap();
        let plantilla = carpeta.path().join("guia.md");
        std::fs::write(&plantilla, "ventana de {contexto} tokens").unwrap();
        let canal = carpeta.path().join("canal");
        std::fs::create_dir_all(&canal).unwrap();
        let texto = format!(
            "[agente]\nguia = '{}'\n[motor]\nmodelo = \"m.gguf\"\ncontexto = 32768\nparalelo = 2\n",
            plantilla.display()
        );
        let config: Config = toml::from_str(&texto).unwrap();
        let registro = Registro::default();

        publicar_la_guia_del_equipo(
            &canal,
            &config,
            &LoMedido {
                registro: &registro,
                disponibles: None,
                tarjeta: None,
            },
        );

        let guia = canal.join(programator::protocolo::carpetas::NOMBRE_DE_LA_GUIA);
        let publicada = std::fs::read_to_string(guia).unwrap();
        assert_eq!(publicada, "ventana de 16384 tokens");
    }

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre: de las dos
    /// medidas cuenta la del suyo, aunque la otra sea posterior.
    #[test]
    fn del_configurado_cuenta_la_medida_del_fichero_que_se_carga() {
        for hay_otro in [true, false] {
            comprobar_que_cuenta_la_suya(hay_otro);
        }
    }

    /// `hay_otro`: si en la carpeta de los modelos sigue el que se llama igual.
    fn comprobar_que_cuenta_la_suya(hay_otro: bool) {
        let raiz = tempfile::tempdir().unwrap();
        for (carpeta, contenido) in [("modelos", "uno"), ("otra", "uno más grande")] {
            std::fs::create_dir(raiz.path().join(carpeta)).unwrap();
            if hay_otro || carpeta == "otra" {
                std::fs::write(raiz.path().join(carpeta).join("m.gguf"), contenido).unwrap();
            }
        }
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"otra/m.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let medida = |huella: &str, dia: u8, tamano: u64| {
            format!(
                "[[modelo]]\nnombre = \"m\"\nhuella_sha256 = \"{huella}\"\ntarjeta = \"T\"\n\
                 tanda = \"t\"\nmedido_el = \"2026-12-0{dia} 10:00\"\nsemillas = []\n\
                 compilacion_motor = \"b1\"\nversion_programator = \"1.8.0\"\ncontexto = 1\n\
                 cache_kv = \"f16\"\nclase = []\n[modelo.familias]\n[modelo.origen]\nrepositorio = \"r\"\nfichero = \"m.gguf\"\ntamano = {tamano}\n"
            )
        };
        let texto = medida("la-que-atiende", 1, 15) + &medida("la-otra", 2, 3);
        let registro: Registro = toml::from_str(&texto).unwrap();
        for (tarjeta, suyas) in [
            (None, ["la-que-atiende"].as_slice()),
            (Some("T"), &["la-que-atiende"]),
            (Some("otra tarjeta"), &[]),
        ] {
            let cuentan = las_que_cuentan(&config, &registro, tarjeta).modelo;
            let huellas: Vec<&str> = cuentan.iter().map(|e| e.huella_sha256.as_str()).collect();
            assert_eq!(huellas, suyas, "{tarjeta:?}");
        }
        // Y las cifras de la guía son las suyas, no las de la última medida.
        let la_guia = |registro: &Registro| {
            let medido = LoMedido {
                registro,
                disponibles: None,
                tarjeta: Some("T"),
            };
            let en_modelos = DondeSeCargan::de(&config).modelos_con_tamano().unwrap();
            desempeno_para_la_guia(&config, &medido, &en_modelos)
        };
        let guia = la_guia(&registro);
        assert!(guia.contains("2026-12-01"), "{guia}");
        assert!(!guia.contains("2026-12-02"), "{guia}");
        let solo_la_otra: Registro = toml::from_str(&medida("la-otra", 2, 3)).unwrap();
        let guia = la_guia(&solo_la_otra);
        assert!(guia.contains("no se ha medido"), "{guia}");
    }
}
