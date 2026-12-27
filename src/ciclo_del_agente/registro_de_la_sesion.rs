//! El registro técnico de la sesión en el arranque del ciclo: se abre en cuanto se conoce la
//! carpeta de trabajo, anota con qué se arrancó, instala el gancho de pánico, se entrega al
//! cierre por Ctrl+C y, al terminar, anota cómo terminó y, si fue por un fallo, su bloque.

use super::informe_de_arranque::EncajeDelArranque;
use programator::config::ventana::ventana_por_conversacion;
use programator::config::Config;
use programator::error::Resultado;
use programator::registro_tecnico::eventos::{FinDeLaSesion, Identificador};
use programator::registro_tecnico::fallo::{
    instalar_gancho_de_panico, BloqueDeFallo, EstadoDelFallo,
};
use programator::registro_tecnico::{
    abrir_o_nulo, ruta_del_registro, EventoTecnico, RegistroTecnico,
};
use programator::terminal::Terminal;
use std::path::Path;
use std::sync::Arc;

/// Cuántos bytes tiene un MiB, para dar la memoria en la unidad en que la lee una persona.
const BYTES_POR_MIB: u64 = programator::unidades::BYTES_POR_MIB;

/// Abre el registro vacío, instala el gancho de pánico y anota el arranque. Si no se puede abrir,
/// lo avisa por `terminal` y la sesión sigue sin registro.
pub(super) fn abrir(
    carpeta: &Path,
    config: &Config,
    encaje: &EncajeDelArranque,
    terminal: &dyn Terminal,
) -> Arc<dyn RegistroTecnico> {
    let registro: Arc<dyn RegistroTecnico> = Arc::from(abrir_o_nulo(
        carpeta,
        &ruta_del_registro(carpeta, &config.agente.nombre),
        terminal,
    ));
    instalar_gancho_de_panico(Arc::clone(&registro));
    programator::motor::proceso::anotar_el_cierre_en(Arc::clone(&registro));
    registro.anotar(EventoTecnico::SesionIniciada {
        version: env!("CARGO_PKG_VERSION"),
        sistema: std::env::consts::OS,
    });
    registro.anotar(EventoTecnico::Ventana {
        contexto: config.motor.contexto,
        paralelo: config.motor.paralelo,
        bytes_por_token: config.motor.bytes_por_token,
        tope_novedades_porcentaje: config.motor.tope_novedades_porcentaje,
        reserva_para_la_respuesta: config.motor.reserva_para_la_respuesta,
        umbral_aviso_contexto: config.motor.umbral_aviso_contexto,
    });
    registro.anotar(EventoTecnico::Equipo {
        gpu: encaje.gpu.as_ref().map(|g| Identificador::de(&g.nombre)),
        vram_mib: encaje.gpu.as_ref().map(|g| g.vram_total / BYTES_POR_MIB),
        ram_mib: programator::motor::hardware::describir_ram().map(|r| r.total / BYTES_POR_MIB),
    });
    registro
}

/// Lo que se sabe del estado de la sesión fuera de un encargo, para el bloque de un fallo: la
/// ventana de una conversación y, si Programator lanzó el motor, si sigue vivo.
pub(super) fn estado_fuera_de_un_encargo(
    config: &Config,
    motor_vivo: Option<bool>,
) -> EstadoDelFallo {
    EstadoDelFallo {
        ventana: Some(ventana_por_conversacion(&config.motor)),
        motor_vivo,
        ..EstadoDelFallo::default()
    }
}

/// Anota cómo terminó la sesión y, si fue por un fallo, su bloque con `estado`.
pub(super) fn cerrar(
    registro: &dyn RegistroTecnico,
    resultado: &Resultado<()>,
    estado: EstadoDelFallo,
) {
    let fin = match resultado {
        Ok(()) => FinDeLaSesion::Normal,
        Err(fallo) => {
            let bloque = BloqueDeFallo::de(fallo, estado);
            registro.anotar(EventoTecnico::Fallo(Box::new(bloque)));
            FinDeLaSesion::PorError
        }
    };
    registro.anotar(EventoTecnico::SesionTerminada { fin });
}
