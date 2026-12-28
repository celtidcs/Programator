//! El aviso del arranque de que faltan en la carpeta de modelos modelos del registro que siguen
//! haciendo falta. Solo en la terminal, sin red, sin leer ningún GGUF y sin calcular huellas: de
//! dónde salió cada uno lo dicen el registro y las listas de búsquedas anteriores, como en la
//! reposición.

use super::guia_del_equipo::LoMedido;
use super::ninguno_cabe::identidades_que_ordenan;
use programator::arranque;
use programator::config::{Config, NOMBRE_DEL_FICHERO_DE_CONFIGURACION};
use programator::revision::ausentes::Ausentes;
use programator::revision::donde_se_cargan::DondeSeCargan;
use programator::revision::{donde, mensajes, origenes};
use std::path::Path;

/// Si faltan modelos útiles, se dice en la terminal. Sin tarjeta medida no se sabe qué cifras
/// valen, y no se dice nada. Si la carpeta de modelos no se deja leer, tampoco: el arranque ya
/// cuenta por su lado qué modelos hay, y este aviso no debe impedir arrancar.
pub(super) fn avisar_de_los_que_faltan(carpeta: &Path, config: &Config, medido: &LoMedido) {
    let Some(faltan) = los_que_faltan(config, medido) else {
        return;
    };
    let carpeta_de_modelos = &config.revision.carpeta_de_modelos;
    let instalacion = config.carpeta_de_instalacion();
    let como_pedir = mensajes::como_pedir_la_revision(
        &donde::donde(carpeta, instalacion),
        &instalacion.join(NOMBRE_DEL_FICHERO_DE_CONFIGURACION),
        mensajes::PermisoDeRevision::de(&identidades_que_ordenan(config)),
    );
    if let Some(aviso) =
        mensajes::aviso_de_los_que_faltan(&faltan.utiles, &como_pedir, carpeta_de_modelos)
    {
        eprintln!("{}", arranque::bloque(&aviso));
    }
}

/// `None` sin tarjeta medida o si la carpeta de modelos no se deja leer.
fn los_que_faltan(config: &Config, medido: &LoMedido) -> Option<Ausentes> {
    let tarjeta = medido.tarjeta?;
    let se_cargan = DondeSeCargan::de(config);
    let en_modelos = se_cargan.y_el_configurado(se_cargan.modelos_con_tamano().ok()?);
    let modelo_en_uso = config.nombre_del_modelo();
    Some(origenes::ausentes_al_arrancar(
        medido.registro,
        &config.resolver(&config.revision.carpeta),
        tarjeta,
        &en_modelos,
        modelo_en_uso.as_deref(),
    ))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use programator::registro::modelo::Registro;

    /// El configurado está en otra carpeta y en la de los modelos hay otro con su nombre, medido después
    /// y peor. «c», que falta, solo gana al de la carpeta: es útil si el del configurado falta.
    #[test]
    fn el_que_falta_se_compara_con_la_medida_del_configurado_que_se_carga() {
        let raiz = tempfile::tempdir().unwrap();
        for (carpeta, contenido) in [("modelos", "uno"), ("otra", "uno más grande")] {
            std::fs::create_dir(raiz.path().join(carpeta)).unwrap();
            std::fs::write(raiz.path().join(carpeta).join("m.gguf"), contenido).unwrap();
        }
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, "[motor]\nmodelo = \"otra/m.gguf\"\n").unwrap();
        let config = Config::cargar(&toml).unwrap();
        let medida = |nombre: &str, dia: u8, nota: f64, tamano: u64| {
            format!(
                "[[modelo]]\nnombre = \"{nombre}\"\nhuella_sha256 = \"h{dia}\"\ntarjeta = \"T\"\n\
                 tanda = \"t\"\nmedido_el = \"2026-12-0{dia} 10:00\"\nsemillas = [1]\n\
                 compilacion_motor = \"b1\"\nversion_programator = \"1.8.0\"\ncontexto = 1\n\
                 cache_kv = \"f16\"\nclase = []\n[modelo.familias]\ncriterio = {nota:.1}\n\
                 [[modelo.encargos_evaluados]]\nid = \"E1\"\nfamilia = \"criterio\"\nsemillas = [1]\n\
                 [modelo.origen]\nrepositorio = \"r\"\nfichero = \"f.gguf\"\ntamano = {tamano}\n"
            )
        };
        let texto = medida("m", 1, 5.0, 15) + &medida("m", 2, 1.0, 3) + &medida("c", 3, 3.0, 9);
        let registro: Registro = toml::from_str(&texto).unwrap();
        for utiles in [0, 1] {
            let medido = LoMedido {
                registro: &registro,
                disponibles: None,
                tarjeta: Some("T"),
            };
            let faltan = los_que_faltan(&config, &medido).unwrap();
            assert_eq!(faltan.utiles.len(), utiles, "{faltan:?}");
            let _ = std::fs::remove_file(raiz.path().join("otra/m.gguf"));
        }
        // Sin otro con su nombre en la carpeta de los modelos, el configurado tampoco falta.
        std::fs::remove_file(raiz.path().join("modelos/m.gguf")).unwrap();
        for (esta, utiles) in [(true, 0), (false, 2)] {
            if esta {
                std::fs::write(raiz.path().join("otra/m.gguf"), "uno más grande").unwrap();
            } else {
                std::fs::remove_file(raiz.path().join("otra/m.gguf")).unwrap();
            }
            let medido = LoMedido {
                registro: &registro,
                disponibles: None,
                tarjeta: Some("T"),
            };
            let faltan = los_que_faltan(&config, &medido).unwrap();
            assert_eq!(faltan.utiles.len(), utiles, "{faltan:?}");
        }
    }
}
