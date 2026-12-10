//! La guía para los demás agentes: se compone con lo que el registro de modelos cuenta del modelo
//! configurado, la tabla de modelos por clase y los modelos disponibles, y se publica en el canal
//! en cada arranque y cada vez que cambia el modelo.

use programator::arnes::clase_pedida::ClasePedida;
use programator::arranque::{self, disponibles::Disponibles, publicar_guia, DatosDeLaGuia};
use programator::config::ventana::ventana_por_conversacion;
use programator::config::Config;
use programator::registro::modelo::Registro;
use programator::registro::{mensajes, modelo, redaccion};
use programator::revision::eleccion::{elegir_modelo, es_elegible};
use programator::revision::motor_del_equipo::MotorDelEquipo;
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
    let ruta = config.resolver(&config.agente.registro_de_modelos);
    modelo::leer(&ruta).unwrap_or_else(|fallo| {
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

/// La guía para los demás agentes, al día en cada arranque. Si no se puede escribir se avisa y
/// se sigue: quedarse sin guía es malo, pero no arrancar es peor.
pub(super) fn publicar_la_guia_del_equipo(
    carpeta_del_canal: &Path,
    config: &Config,
    medido: &LoMedido,
) {
    let plantilla_guia = config.resolver(&config.agente.guia);
    let en_modelos = programator::revision::proponer::ficheros_con_tamano(
        &config.resolver(&config.revision.carpeta_de_modelos),
    )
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
/// clase y, si se midió la tarjeta, los modelos disponibles. `en_modelos`: los ficheros de la
/// carpeta de modelos, con su tamaño.
fn desempeno_para_la_guia(
    config: &Config,
    medido: &LoMedido,
    en_modelos: &[(String, u64)],
) -> String {
    let nombre = config.motor.nombre_del_modelo().unwrap_or_default();
    let desempeno = redaccion::componer_desempeno(
        &nombre,
        redaccion::entrada_del_modelo(medido.registro, &nombre),
        &config.motor,
    );
    let modelos = medido
        .disponibles
        .map(|d| format!("\n{}", arranque::disponibles::componer(d)))
        .unwrap_or_default();
    let motor = MotorDelEquipo::de_la_configuracion(config);
    let carpeta = config.resolver(&config.revision.carpeta_de_modelos);
    let lo_carga = |nombre: &str| motor.carga_el_modelo(&carpeta, en_modelos, nombre);
    format!(
        "{desempeno}\n{}{modelos}",
        modelos_por_clase(medido.registro, medido.tarjeta, en_modelos, &lo_carga)
    )
}

/// La tabla de la guía con los modelos aprobados por clase, elegidos igual que en el ciclo.
/// `lo_carga`: si el motor instalado carga cada modelo, por su nombre sin extensión.
fn modelos_por_clase(
    registro: &Registro,
    tarjeta: Option<&str>,
    en_modelos: &[(String, u64)],
    lo_carga: &dyn Fn(&str) -> bool,
) -> String {
    redaccion::componer_modelos_por_clase(
        registro,
        |entrada| tarjeta.is_some_and(|t| es_elegible(entrada, t, en_modelos, lo_carga)),
        |fila| {
            elegir_modelo(
                registro,
                &ClasePedida::Valida(fila),
                tarjeta,
                en_modelos,
                lo_carga,
            )
            .modelo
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
}
