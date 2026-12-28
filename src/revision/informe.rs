//! `candidatos.md`: la lista de una búsqueda para leerla, con los descartados agrupados por motivo
//! y con su tamaño, para que se vea qué se dejó fuera y por qué.

use super::candidatos::{Descartado, MotivoDeDescarte};
use super::config::ConfigRevision;
use super::lista::{enlace_del_repositorio, EntradaDeLaLista, ListaDeCandidatos};
use super::mensajes::{self, de_que_tabla, motivo_de_descarte, motivo_sin_reponer};
use super::reponer::Reposicion;
use super::tabla::filas::en_que_destaca;
use super::tabla::filtros::clase_de_licencia;
use super::tabla::lista::ListaDeModelos;
use super::tabla::redaccion::{destaca_en, licencia, muestreo};
use super::tabla::DeDonde;
use super::{BYTES_POR_MIB, LARGO_DE_LA_FECHA};
use crate::informe::en_gib;

const CABECERA_DE_LA_TABLA: &str = "| Repositorio | Fichero | Cuantización | Tamaño | Licencia | \
                                    Contexto | Destaca en | Muestreo de su autor | Modificado | \
                                    Descargas |\n|---|---|---|---|---|---|---|---|---|---|\n";
/// Lo que sale en una celda de la tabla cuando Hugging Face no dio el dato.
const SIN_DATO: &str = "?";
/// La licencia de un repositorio que no la declara en sus metadatos.
const SIN_LICENCIA: &str = "sin licencia declarada";
/// Lo que dice una sección vacía de los informes de la revisión.
pub(super) const NINGUNO: &str = "Ninguno.\n";

/// La tabla de modelos de la que salen los candidatos, para las columnas que ya conoce.
pub struct DeLaTabla<'a> {
    pub tabla: &'a ListaDeModelos,
    pub de_donde: &'a DeDonde,
    pub config: &'a ConfigRevision,
}

/// El documento entero.
pub fn componer(
    lista: &ListaDeCandidatos,
    descartados: &[Descartado],
    reposicion: &Reposicion,
    de_la_tabla: &DeLaTabla,
) -> String {
    let mut texto = format!(
        "# Candidatos de la revisión del {}\n\n\
         Tarjeta: {}, {}. Cabe un fichero de hasta {}: la VRAM menos el margen de `[motor]` y la \
         reserva de `[revision]`.\n\n{} Todos admiten herramientas: la tabla solo deja entrar a \
         los que las traen en su plantilla.\n\n",
        lista.fecha,
        lista.tarjeta,
        en_gib(lista.vram_mib.saturating_mul(BYTES_POR_MIB)),
        en_gib(lista.cabe_mib.saturating_mul(BYTES_POR_MIB)),
        de_que_tabla(
            de_la_tabla.de_donde,
            &de_la_tabla.tabla.hecha_el,
            &de_la_tabla.tabla.sin_pedir
        ),
    );
    texto += &seccion_de_la_reposicion(reposicion);
    texto += &seccion_de_ficheros("Candidatos", &lista.candidatos, de_la_tabla);
    texto += &seccion_de_ficheros(
        "Ya descargados, sin medir",
        &lista.ya_descargados,
        de_la_tabla,
    );
    texto += &seccion_de_descartados(descartados, &de_la_tabla.config.sitio);
    texto
}

/// Lo que se hizo, antes de buscar, con los modelos del registro cuyo fichero faltaba.
fn seccion_de_la_reposicion(reposicion: &Reposicion) -> String {
    let cuantos = reposicion.repuestos.len()
        + reposicion.sin_reponer.len()
        + reposicion.fuera_del_registro.len()
        + reposicion.sin_decidir.len();
    let mut texto = format!("## Modelos del registro que faltaban ({cuantos})\n\n");
    if !reposicion.hubo_ausentes() {
        texto += NINGUNO;
    }
    for repuesto in &reposicion.repuestos {
        let de_donde = if repuesto.se_bajo {
            format!("desde «{}»", repuesto.repositorio)
        } else {
            "con lo que ya había en el disco, sin bajar nada".to_string()
        };
        texto += &format!(
            "- `{}`: repuesto {de_donde} ({}), con la huella del registro comprobada.\n",
            repuesto.nombre,
            en_gib(repuesto.bytes)
        );
    }
    for sin in &reposicion.sin_reponer {
        texto += &format!(
            "- `{}`: no se ha podido reponer: {}. Se vuelve a intentar en la próxima búsqueda.\n",
            sin.nombre,
            motivo_sin_reponer(&sin.motivo)
        );
    }
    for nombre in &reposicion.fuera_del_registro {
        texto += &format!(
            "- `{nombre}`: faltaba y no gana nada, así que sale del registro: queda retirado en \
             esta tarjeta.\n"
        );
    }
    for nombre in &reposicion.sin_decidir {
        texto += &format!(
            "- `{nombre}`: falta, y no se sabe si sería útil: no se repone ni se retira.\n"
        );
    }
    for (nombre, motivo) in &reposicion.no_son_los_medidos {
        let aviso = mensajes::sin_retirar_por_sus_notas(nombre, motivo);
        texto += &format!("- ⚠️ {aviso}.\n");
    }
    for ilegible in &reposicion.listas_ilegibles {
        texto += &format!(
            "\nNo se ha podido leer «{}», de una búsqueda anterior, y no se ha tenido en cuenta \
             para saber de dónde salió cada modelo: {}.\n",
            ilegible.ruta.display(),
            ilegible.causa
        );
    }
    texto + "\n"
}

fn seccion_de_ficheros(
    titulo: &str,
    entradas: &[EntradaDeLaLista],
    de_la_tabla: &DeLaTabla,
) -> String {
    let mut texto = format!("## {titulo} ({})\n\n", entradas.len());
    if entradas.is_empty() {
        return texto + NINGUNO + "\n";
    }
    texto += CABECERA_DE_LA_TABLA;
    for entrada in entradas {
        let f = &entrada.fichero;
        let columnas = columnas_de_la_tabla(&f.repositorio, f.licencia.as_deref(), de_la_tabla);
        texto += &format!(
            "| [{}]({}) | {} | {} | {} | {columnas} | {} | {} |\n",
            f.repositorio,
            entrada.enlace,
            f.fichero,
            f.cuantizacion,
            tamano(f.tamano),
            dia(f.ultima_modificacion.as_deref()),
            f.descargas.map_or(SIN_DATO.to_string(), |d| d.to_string()),
        );
    }
    texto + "\n"
}

/// Licencia con su aviso, contexto, en qué destaca y muestreo, de la fila de la tabla del
/// repositorio. Uno que no está en la tabla da su licencia y nada más.
fn columnas_de_la_tabla(
    repositorio: &str,
    su_licencia: Option<&str>,
    de_la_tabla: &DeLaTabla,
) -> String {
    let Some(modelo) = de_la_tabla.tabla.modelo(repositorio) else {
        return format!(
            "{} | {SIN_DATO} | {SIN_DATO} | {SIN_DATO}",
            su_licencia.unwrap_or(SIN_LICENCIA)
        );
    };
    let config = de_la_tabla.config;
    format!(
        "{} | {} | {} | {}",
        licencia(
            clase_de_licencia(modelo.licencia.as_deref(), config),
            modelo.licencia.as_deref()
        ),
        modelo
            .contexto
            .map_or(SIN_DATO.to_string(), |c| c.to_string()),
        destaca_en(&en_que_destaca(&modelo.etiquetas, &config.destaca_en)),
        modelo.muestreo.map_or(SIN_DATO.to_string(), muestreo),
    )
}

fn seccion_de_descartados(descartados: &[Descartado], sitio: &str) -> String {
    let mut texto = format!("## Descartados ({})\n\n", descartados.len());
    if descartados.is_empty() {
        return texto + NINGUNO;
    }
    for grupo in GRUPOS {
        let del_grupo: Vec<&Descartado> = descartados
            .iter()
            .filter(|d| grupo_de(&d.motivo) == grupo)
            .collect();
        if del_grupo.is_empty() {
            continue;
        }
        texto += &format!("### {} ({})\n\n", titulo_del_grupo(grupo), del_grupo.len());
        for descartado in del_grupo {
            texto += &format!(
                "- [{}]({}){} · {}: {}\n",
                descartado.repositorio,
                enlace_del_repositorio(sitio, &descartado.repositorio),
                descartado
                    .fichero
                    .as_deref()
                    .map_or(String::new(), |f| format!(" · {f}")),
                tamano(descartado.tamano),
                motivo_de_descarte(&descartado.motivo),
            );
        }
        texto += "\n";
    }
    texto
}

/// Los grupos, en el orden en que salen: primero lo que más interesa saber que se dejó fuera.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grupo {
    NoCabe,
    SinTamano,
    FueraDePlazo,
    YaRegistrado,
    RegistradoSinFichero,
    PartidoSinDetalle,
    PartidoIncompleto,
    SinCuantizacion,
    ElMotorNoLoCarga,
}

const GRUPOS: [Grupo; 9] = [
    Grupo::ElMotorNoLoCarga,
    Grupo::NoCabe,
    Grupo::SinTamano,
    Grupo::FueraDePlazo,
    Grupo::YaRegistrado,
    Grupo::RegistradoSinFichero,
    Grupo::PartidoSinDetalle,
    Grupo::PartidoIncompleto,
    Grupo::SinCuantizacion,
];

fn grupo_de(motivo: &MotivoDeDescarte) -> Grupo {
    match motivo {
        MotivoDeDescarte::NoCabe { .. } => Grupo::NoCabe,
        MotivoDeDescarte::SinTamano => Grupo::SinTamano,
        MotivoDeDescarte::FueraDePlazo { .. } => Grupo::FueraDePlazo,
        MotivoDeDescarte::YaRegistrado => Grupo::YaRegistrado,
        MotivoDeDescarte::RegistradoSinFichero => Grupo::RegistradoSinFichero,
        MotivoDeDescarte::PartidoSinDetalle { .. } => Grupo::PartidoSinDetalle,
        MotivoDeDescarte::PartidoIncompleto { .. } => Grupo::PartidoIncompleto,
        MotivoDeDescarte::SinCuantizacion => Grupo::SinCuantizacion,
        MotivoDeDescarte::ElMotorNoLoCarga { .. } => Grupo::ElMotorNoLoCarga,
    }
}

fn titulo_del_grupo(grupo: Grupo) -> &'static str {
    match grupo {
        Grupo::NoCabe => "No caben en la tarjeta",
        Grupo::SinTamano => "Sin tamaño",
        Grupo::FueraDePlazo => "Fuera de plazo",
        Grupo::YaRegistrado => "Ya en el registro",
        Grupo::RegistradoSinFichero => "En el registro, sin fichero",
        Grupo::PartidoSinDetalle => "Partidos en varios ficheros que no se saben",
        Grupo::PartidoIncompleto => "Partidos y sin todas sus partes",
        Grupo::SinCuantizacion => "Sin ninguna de las cuantizaciones",
        Grupo::ElMotorNoLoCarga => "No evaluados: el motor instalado no los carga",
    }
}

fn tamano(bytes: Option<u64>) -> String {
    bytes.map_or(SIN_DATO.to_string(), en_gib)
}

fn dia(fecha: Option<&str>) -> &str {
    fecha
        .and_then(|f| f.get(..LARGO_DE_LA_FECHA))
        .unwrap_or(SIN_DATO)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::revision::candidatos::FicheroCandidato;

    use crate::revision::pruebas_comunes::GIB;
    const SITIO: &str = "https://huggingface.co";

    fn entrada(repositorio: &str, licencia: Option<&str>) -> EntradaDeLaLista {
        EntradaDeLaLista::nueva(
            FicheroCandidato {
                repositorio: repositorio.into(),
                fichero: "m-Q4_K_M.gguf".into(),
                cuantizacion: "Q4_K_M".into(),
                tamano: Some(4 * GIB),
                huella_sha256: None,
                licencia: licencia.map(str::to_string),
                ultima_modificacion: Some("2026-11-01T10:00:00.000Z".into()),
                descargas: Some(7),
                partes: None,
            },
            SITIO,
        )
    }

    #[test]
    fn el_repuesto_dice_de_que_repositorio_se_bajo() {
        let reposicion = Reposicion {
            repuestos: vec![super::super::reponer::Repuesto {
                nombre: "Modelo-Q4_K_M".into(),
                repositorio: "autor/Modelo-GGUF".into(),
                bytes: 4 * GIB,
                se_bajo: true,
            }],
            ..Reposicion::default()
        };
        let texto = seccion_de_la_reposicion(&reposicion);
        assert!(
            texto.contains(
                "- `Modelo-Q4_K_M`: repuesto desde «autor/Modelo-GGUF» (4,0 GiB), con la \
                 huella del registro comprobada."
            ),
            "{texto}"
        );
        let mut sin_bajar = reposicion;
        sin_bajar.repuestos[0].se_bajo = false;
        let texto = seccion_de_la_reposicion(&sin_bajar);
        assert!(texto.contains("sin bajar nada (4,0 GiB)"), "{texto}");
    }

    #[test]
    fn la_reposicion_dice_por_las_notas_de_quien_no_se_saca_a_nadie() {
        let texto = seccion_de_la_reposicion(&Reposicion {
            sin_decidir: vec!["b".into()],
            no_son_los_medidos: vec![("a".into(), "ha cambiado".into())],
            ..Reposicion::default()
        });
        assert!(
            texto.contains("ningún modelo por las notas de «a»: ha cambiado.\n"),
            "{texto}"
        );
    }

    /// `componer` con una tabla vacía: las columnas de la tabla salen sin dato.
    fn componer_sin_tabla(
        lista: &ListaDeCandidatos,
        descartados: &[Descartado],
        reposicion: &Reposicion,
    ) -> String {
        let config = ConfigRevision::default();
        let tabla = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            ..ListaDeModelos::default()
        };
        componer(
            lista,
            descartados,
            reposicion,
            &DeLaTabla {
                tabla: &tabla,
                de_donde: &DeDonde::Guardada,
                config: &config,
            },
        )
    }

    #[test]
    fn t11_un_candidato_de_la_tabla_lleva_su_licencia_con_aviso_contexto_destaca_y_muestreo() {
        use crate::revision::tabla::lista::pruebas::{fichero, modelo};
        let config = ConfigRevision::default();
        let mut de_la_tabla = modelo("a/b", vec![fichero("m-Q4_K_M.gguf", Some("ab"), Some(1))]);
        de_la_tabla.licencia = Some("gemma".into());
        de_la_tabla.etiquetas = vec!["code".into()];
        let tabla = ListaDeModelos {
            hecha_el: "2026-11-28T20:00:00".into(),
            sin_pedir: Vec::new(),
            modelos: vec![de_la_tabla],
        };
        let texto = componer(
            &lista(vec![entrada("a/b", Some("gemma"))]),
            &[],
            &Reposicion::default(),
            &DeLaTabla {
                tabla: &tabla,
                de_donde: &DeDonde::Nueva,
                config: &config,
            },
        );
        assert!(
            texto.contains(
                "| gemma: tiene condiciones de uso, léela antes de usarlo | 131072 | \
                 código | temperature 0,15, top_p 0,95 |"
            ),
            "{texto}"
        );
        assert!(texto.contains("pedida ahora (2026-11-28 20:00)"), "{texto}");
        assert!(texto.contains("Todos admiten herramientas"), "{texto}");
    }

    fn lista(candidatos: Vec<EntradaDeLaLista>) -> ListaDeCandidatos {
        ListaDeCandidatos {
            fecha: "2026-11-12".into(),
            tarjeta: "Tarjeta".into(),
            vram_mib: 16 * 1024,
            cabe_mib: 12 * 1024,
            candidatos,
            ya_descargados: vec![],
        }
    }

    #[test]
    fn cada_candidato_sale_con_enlace_tamano_licencia_y_fecha() {
        let texto = componer_sin_tabla(
            &lista(vec![entrada("a/b", Some("mit"))]),
            &[],
            &Reposicion::default(),
        );
        assert!(
            texto.contains("Cabe un fichero de hasta 12,0 GiB"),
            "{texto}"
        );
        assert!(texto.contains("## Candidatos (1)"), "{texto}");
        assert!(
            texto.contains(
                "| [a/b](https://huggingface.co/a/b) | m-Q4_K_M.gguf | Q4_K_M | 4,0 GiB | mit | ? | \
                 ? | ? | 2026-11-01 | 7 |"
            ),
            "{texto}"
        );
        assert!(
            texto.contains("## Ya descargados, sin medir (0)\n\nNinguno."),
            "{texto}"
        );
    }

    #[test]
    fn sin_licencia_se_dice_y_no_se_deja_en_blanco() {
        let texto = componer_sin_tabla(
            &lista(vec![entrada("a/b", None)]),
            &[],
            &Reposicion::default(),
        );
        assert!(texto.contains(SIN_LICENCIA), "{texto}");
    }

    #[test]
    fn los_descartados_salen_agrupados_por_motivo_y_con_su_tamano() {
        let descartados = [
            Descartado {
                repositorio: "a/viejo".into(),
                fichero: Some("v-Q4_K_M.gguf".into()),
                tamano: Some(GIB),
                motivo: MotivoDeDescarte::FueraDePlazo {
                    ultima_modificacion: Some("2026-01-01T00:00:00.000Z".into()),
                },
            },
            Descartado {
                repositorio: "a/grande".into(),
                fichero: Some("g-Q8_0.gguf".into()),
                tamano: Some(20 * GIB),
                motivo: MotivoDeDescarte::NoCabe {
                    tamano: 20 * GIB,
                    cabe: 12 * GIB,
                },
            },
            Descartado {
                repositorio: "a/vacio".into(),
                fichero: None,
                tamano: None,
                motivo: MotivoDeDescarte::SinCuantizacion,
            },
        ];
        let texto = componer_sin_tabla(&lista(vec![]), &descartados, &Reposicion::default());
        let no_caben = texto.find("### No caben en la tarjeta (1)").unwrap();
        let plazo = texto.find("### Fuera de plazo (1)").unwrap();
        assert!(no_caben < plazo, "{texto}");
        assert!(
            texto.contains("· g-Q8_0.gguf · 20,0 GiB: no cabe"),
            "{texto}"
        );
        assert!(
            texto.contains("[a/vacio](https://huggingface.co/a/vacio) · ?: no tiene"),
            "{texto}"
        );
        assert!(!texto.contains("### Partidos"), "{texto}");
    }

    #[test]
    fn los_del_registro_sin_fichero_van_en_su_grupo_detras_de_los_registrados() {
        let descartado = |repositorio: &str, motivo| Descartado {
            repositorio: repositorio.into(),
            fichero: Some("m-Q4_K_M.gguf".into()),
            tamano: Some(GIB),
            motivo,
        };
        let descartados = [
            descartado("a/falta", MotivoDeDescarte::RegistradoSinFichero),
            descartado("a/esta", MotivoDeDescarte::YaRegistrado),
        ];
        let texto = componer_sin_tabla(&lista(vec![]), &descartados, &Reposicion::default());
        let registrados = texto.find("### Ya en el registro (1)").unwrap();
        let sin_fichero = texto.find("### En el registro, sin fichero (1)").unwrap();
        assert!(registrados < sin_fichero, "{texto}");
        assert!(
            texto[sin_fichero..].contains("a/falta") && !texto[sin_fichero..].contains("a/esta"),
            "{texto}"
        );
    }
}
