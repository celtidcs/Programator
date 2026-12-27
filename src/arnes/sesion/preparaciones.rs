//! Los `preparar:` de una pasada y la limpieza de sus copias. Los atiende el arnés, sin el
//! modelo, con el mismo aislamiento que las comprobaciones del banco.

use super::publicacion;
use super::Ajustes;
use crate::arnes::entregas::RegistroDeEntregas;
use crate::arnes::preparacion::atencion::{atender, Entorno};
use crate::arnes::preparacion::caducidad::limpiar;
use crate::arnes::preparacion::pedido::reconocer;
use crate::banco::comprobacion::lanzador::{FormaDeLanzar, LanzadorLocal};
use crate::banco::config::ComprobacionLocal;
use crate::protocolo::Encargo;
use std::path::Path;

/// La respuesta de cada `preparar:`. Si el registro de entregas no se deja leer, todos dicen por
/// qué.
pub(super) fn preparar_las_propuestas(
    encargos: &[Encargo],
    carpeta: &Path,
    agente: &str,
    ajustes: &Ajustes,
) -> Vec<(Encargo, String)> {
    if encargos.is_empty() {
        return Vec::new();
    }
    let entregas = match leer_las_entregas(carpeta, agente, ajustes) {
        Ok(entregas) => entregas,
        Err(texto) => {
            return encargos
                .iter()
                .map(|encargo| (encargo.clone(), texto.clone()))
                .collect()
        }
    };
    // El aislamiento de fábrica de cada plataforma, el de las comprobaciones del banco, con el
    // envoltorio de `[preparacion]` si lo trae.
    let comprobacion = comprobacion_de(ajustes.preparacion);
    let sistema = crate::orden_acotada::variables_del_sistema();
    let candidatos = carpeta.join(crate::arnes::herramientas::carpeta_de_candidatos(agente));
    let copias = carpeta.join(ajustes.preparacion.carpeta_de_las_copias(agente));
    let entorno = Entorno {
        raiz: carpeta,
        candidatos: &candidatos,
        entregas: &entregas,
        preparacion: ajustes.preparacion,
        copias: &copias,
        comprobacion: &comprobacion,
        sistema: &sistema,
        maximo_salida: ajustes.verificacion.maximo_salida_al_modelo,
        ahora: crate::calendario::ahora(),
        avisador: crate::aislamiento::avisos::Avisador {
            avisos: crate::aislamiento::avisos::de_la_sesion(),
            terminal: ajustes.terminal,
            registro: ajustes.registro.as_ref(),
        },
    };
    let mut sin_aislar = LanzadorLocal::nuevo(FormaDeLanzar::Directa);
    let mut aislado = LanzadorLocal::para(&comprobacion);
    encargos
        .iter()
        .filter_map(|encargo| {
            let pedido = reconocer(encargo.cuerpo(agente))?;
            let respuesta = atender(
                &pedido,
                &encargo.id(),
                &entorno,
                &mut sin_aislar,
                &mut aislado,
            );
            Some((encargo.clone(), respuesta))
        })
        .collect()
}

/// Cómo se aíslan las órdenes de preparar.
fn comprobacion_de(preparacion: &crate::config::Preparacion) -> ComprobacionLocal {
    let mut comprobacion = ComprobacionLocal::default();
    if let Some(envoltorio) = &preparacion.envoltorio {
        comprobacion.envoltorio = envoltorio.clone();
    }
    if let Some(respaldo) = &preparacion.envoltorio_de_respaldo {
        comprobacion.envoltorio_de_respaldo = respaldo.clone();
    }
    if let Some(lectura) = &preparacion.lectura_del_codigo {
        comprobacion.lectura_del_codigo = lectura.clone();
    }
    if let Some(ficheros) = &preparacion.ficheros_de_los_antepasados {
        comprobacion.ficheros_de_los_antepasados = ficheros.clone();
    }
    if let Some(escritura) = &preparacion.escritura_del_codigo {
        comprobacion.escritura_del_codigo = escritura.clone();
    }
    if let Some(tapadas) = &preparacion.carpetas_tapadas {
        comprobacion.carpetas_tapadas = tapadas.clone();
    }
    if let Some(variables) = &preparacion.variables_heredadas {
        comprobacion.variables_heredadas = variables.clone();
    }
    if let Some(hilos) = preparacion.hilos_maximos {
        comprobacion.hilos_maximos = hilos.get();
    }
    if let Some(divisor) = preparacion.divisor_de_lo_libre {
        comprobacion.divisor_de_lo_libre = divisor.get();
    }
    if let Some(minimo) = preparacion.tareas_minimas_del_codigo {
        comprobacion.tareas_minimas_del_codigo = minimo.get();
    }
    if let Some(memoria) = preparacion.memoria_maxima_mib {
        comprobacion.memoria_maxima_mib = memoria.get();
    }
    if let Some(grupo) = &preparacion.grupo_de_control {
        comprobacion.grupo_de_control = grupo.clone();
    }
    if let Some(disco) = preparacion.disco_maximo_mib {
        comprobacion.disco_maximo_mib = disco.get();
    }
    if let Some(salida) = preparacion.salida_maxima_mib {
        comprobacion.salida_maxima_mib = salida.get();
    }
    if let Some(tamano) = preparacion.tamano_de_las_tapadas_mib {
        comprobacion.tamano_de_las_tapadas_mib = tamano.get();
    }
    comprobacion.exigir_aislamiento_completo = preparacion.exigir_aislamiento_completo;
    comprobacion.permitir_sockets_unix_con_tapas = preparacion.permitir_sockets_unix_con_tapas;
    comprobacion
}

/// Borra las copias que sobran. Un fallo se avisa y se reintenta en la pasada siguiente.
pub(super) fn limpiar_las_copias(carpeta: &Path, agente: &str, ajustes: &Ajustes) {
    let Ok(entregas) = leer_las_entregas(carpeta, agente, ajustes) else {
        return;
    };
    if let Err(fallo) = limpiar(
        &carpeta.join(ajustes.preparacion.carpeta_de_las_copias(agente)),
        &entregas,
        crate::calendario::ahora(),
        ajustes.preparacion.dias_de_vida,
    ) {
        ajustes
            .terminal
            .avisar(&publicacion::mensaje_copias_sin_limpiar(&fallo));
    }
}

/// El registro de entregas, o el texto que dice por qué no se pudo leer (ya avisado).
fn leer_las_entregas(
    carpeta: &Path,
    agente: &str,
    ajustes: &Ajustes,
) -> Result<RegistroDeEntregas, String> {
    let ruta = crate::arnes::espacio::ruta_de_las_entregas(carpeta, agente);
    match crate::arnes::entregas::disco::leer(&ruta) {
        Ok(leido) => {
            if let Some(aviso) = leido.aviso {
                ajustes.terminal.avisar(&aviso);
            }
            Ok(leido.registro)
        }
        Err(fallo) => {
            let texto = publicacion::mensaje_entregas_sin_leer(&fallo);
            ajustes.terminal.avisar(&texto);
            Err(texto)
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// En Ubuntu 24.04 y posteriores, `[preparacion] envoltorio` es lo que hace funcionar
    /// `preparar:`: si se ignorara, las órdenes saldrían con el de fábrica, que allí no aísla.
    #[test]
    fn las_ordenes_de_preparar_se_aislan_con_el_envoltorio_de_la_configuracion() {
        let propio = vec!["bwrap".to_string(), "--unshare-net".to_string()];
        let preparacion = crate::config::Preparacion {
            envoltorio: Some(propio.clone()),
            ..Default::default()
        };
        assert_eq!(comprobacion_de(&preparacion).envoltorio, propio);
    }

    /// Las rutas que leen y escriben las órdenes aisladas en Linux se cambian en `[preparacion]`.
    #[test]
    fn las_rutas_del_codigo_de_la_configuracion_mandan_sobre_las_de_fabrica() {
        let preparacion = crate::config::Preparacion {
            lectura_del_codigo: Some(vec!["/solo".to_string()]),
            ficheros_de_los_antepasados: Some(vec!["pyproject.toml".to_string()]),
            escritura_del_codigo: Some(vec!["/dev/null".to_string()]),
            carpetas_tapadas: Some(vec!["/srv/sockets".to_string()]),
            variables_heredadas: Some(vec!["PATH".to_string()]),
            hilos_maximos: std::num::NonZeroU64::new(64),
            divisor_de_lo_libre: std::num::NonZeroU64::new(3),
            tareas_minimas_del_codigo: std::num::NonZeroU64::new(10),
            memoria_maxima_mib: std::num::NonZeroU64::new(1024),
            grupo_de_control: Some(Vec::new()),
            tamano_de_las_tapadas_mib: std::num::NonZeroU64::new(32),
            disco_maximo_mib: std::num::NonZeroU64::new(100),
            salida_maxima_mib: std::num::NonZeroU64::new(2),
            ..Default::default()
        };
        let comprobacion = comprobacion_de(&preparacion);
        assert_eq!(comprobacion.lectura_del_codigo, ["/solo"]);
        assert_eq!(comprobacion.ficheros_de_los_antepasados, ["pyproject.toml"]);
        assert_eq!(comprobacion.escritura_del_codigo, ["/dev/null"]);
        assert_eq!(comprobacion.carpetas_tapadas, ["/srv/sockets"]);
        assert_eq!(comprobacion.variables_heredadas, ["PATH"]);
        assert_eq!(comprobacion.hilos_maximos, 64);
        assert_eq!(comprobacion.divisor_de_lo_libre, 3);
        assert_eq!(comprobacion.tareas_minimas_del_codigo, 10);
        assert_eq!(comprobacion.memoria_maxima_mib, 1024);
        assert!(comprobacion.grupo_de_control.is_empty());
        assert_eq!(comprobacion.tamano_de_las_tapadas_mib, 32);
        assert_eq!(comprobacion.disco_maximo_mib, 100);
        assert_eq!(comprobacion.salida_maxima_mib, 2);
    }

    /// `exigir_aislamiento_completo` de `[preparacion]` llega a las órdenes de preparar; de fábrica,
    /// no se exige.
    #[test]
    fn la_exigencia_del_aislamiento_de_preparar_sale_de_su_seccion() {
        let exigiendo = crate::config::Preparacion {
            exigir_aislamiento_completo: true,
            ..Default::default()
        };
        assert!(comprobacion_de(&exigiendo).exigir_aislamiento_completo);
        let sin_sockets = crate::config::Preparacion {
            permitir_sockets_unix_con_tapas: false,
            ..crate::config::Preparacion::default()
        };
        assert!(!comprobacion_de(&sin_sockets).permitir_sockets_unix_con_tapas);
        assert!(
            comprobacion_de(&crate::config::Preparacion::default()).permitir_sockets_unix_con_tapas
        );
        assert!(
            !comprobacion_de(&crate::config::Preparacion::default()).exigir_aislamiento_completo
        );
    }

    #[test]
    fn sin_envoltorio_en_la_configuracion_va_el_de_fabrica() {
        assert_eq!(
            comprobacion_de(&crate::config::Preparacion::default()),
            ComprobacionLocal::default()
        );
    }
}
