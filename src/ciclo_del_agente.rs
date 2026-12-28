//! El ciclo del agente, en el orden en que pasa: arranca (configuración, aviso de versión e
//! informe de lo medido), resuelve y prepara la carpeta de trabajo y vigila el canal hasta que lo
//! paren. Aquí solo está ese orden; cada paso vive en su submódulo.

mod carpeta_de_trabajo;
mod configuracion;
mod guia_del_equipo;
mod historial_de_encaje;
mod informe_de_arranque;
mod modelos_que_faltan;
mod motor_al_dia;
mod ninguno_cabe;
mod preparacion;
mod recordatorio_de_la_tabla;
mod registro_de_la_sesion;
mod version_nueva;
mod vigilancia;

use crate::ruta_de_la_configuracion;
use programator::argumentos::Orden;
use programator::arranque;
use programator::diagnostico::preguntar_al_motor;
use programator::error::Resultado;
use programator::motor::proceso;
use programator::motor::version_del_motor::RespuestaDelMotor;

/// El ciclo del agente: arranca, se prepara en la carpeta de trabajo y vigila el canal hasta que
/// lo paren. `--diagnostico` se queda en el informe de arranque.
pub(crate) fn ejecutar(orden: Orden) -> Resultado<()> {
    let ruta_config = ruta_de_la_configuracion();
    let config = configuracion::cargar_la_configuracion(&ruta_config, &orden)?;

    // Una sola vez, al arrancar el programa y antes de entrar en el bucle: si Programator llega a
    // arrancar su propio `llama-server`, esto es lo que lo mata al recibir Ctrl+C en vez de
    // dejarlo huérfano con el modelo cargado en VRAM.
    proceso::registrar_cierre_ordenado()?;

    // La compilación del motor descargada en una sesión anterior se adopta aquí, antes de lanzar
    // el motor y antes de que el hilo del aviso mire la lista con el motor ya cambiado.
    let es_el_ciclo = !matches!(orden, Orden::Diagnostico { .. });
    let adopcion = es_el_ciclo
        .then(|| motor_al_dia::adoptar_la_descargada(&config))
        .flatten();
    // Después de adoptar, que puede cambiarlo, y una sola vez.
    let respuesta = preguntar_al_motor(&config);
    let compilacion = respuesta.as_ref().and_then(RespuestaDelMotor::compilacion);
    let aviso_de_version =
        version_nueva::arrancar_el_aviso_de_version(&config, es_el_ciclo, compilacion);
    let encaje = informe_de_arranque::informar_del_arranque(&config, &orden, respuesta.as_ref());
    let registro = guia_del_equipo::leer_el_registro_de_modelos(&config);
    let tarjeta = encaje.gpu.as_ref().map(|gpu| gpu.nombre.as_str());
    let que_cuentan = guia_del_equipo::las_que_cuentan(&config, &registro, tarjeta);
    guia_del_equipo::avisar_de_las_notas_de_un_banco_anterior(&que_cuentan);
    guia_del_equipo::avisar_de_las_notas_que_no_se_comparan(&que_cuentan);
    guia_del_equipo::avisar_del_suplente(&config, &registro, tarjeta);
    guia_del_equipo::avisar_de_las_medidas_de_un_trozo(&config);
    let disponibles = arranque::disponibles::reunir(
        &config,
        encaje.gpu.as_ref(),
        programator::motor::hardware::describir_ram(),
        &registro,
    );
    if let Some(disponibles) = &disponibles {
        eprintln!(
            "{}",
            arranque::bloque(&arranque::disponibles::componer(disponibles))
        );
    }
    version_nueva::contar_el_aviso_de_version(aviso_de_version);

    // `--diagnostico` llega hasta aquí y no más allá: sin abrir el diálogo de carpeta, sin
    // instalar normas, sin crear el directorio del canal y sin entrar en el bucle.
    if matches!(orden, Orden::Diagnostico { .. }) {
        return Ok(());
    }

    let carpeta = carpeta_de_trabajo::resolver_la_carpeta(&orden, &config)?;
    // Desde aquí hay dónde escribir `sesion.log`: lo que falle antes (la configuración, la
    // carpeta) lo cuenta solo la terminal.
    let registro_tecnico = registro_de_la_sesion::abrir(
        &carpeta,
        &config,
        &encaje,
        &programator::terminal::TerminalReal,
    );
    if let Some(evento) = adopcion.and_then(|adopcion| adopcion.evento()) {
        registro_tecnico.anotar(evento);
    }
    // Fuera del bucle no se sabe de ningún encargo ni del motor: solo la ventana.
    let estado_al_cerrar = registro_de_la_sesion::estado_fuera_de_un_encargo(&config, None);
    historial_de_encaje::registrar_el_encaje(&carpeta, &config, &encaje);
    let resultado = preparacion::preparar_la_carpeta(
        &carpeta,
        &config,
        &guia_del_equipo::LoMedido {
            registro: &registro,
            disponibles: disponibles.as_ref(),
            tarjeta: encaje.nombre_de_la_tarjeta(),
        },
    )
    .and_then(|(carpeta_del_canal, instantanea)| {
        vigilancia::vigilar_el_canal(
            ruta_config,
            config,
            &carpeta,
            &carpeta_del_canal,
            instantanea,
            &registro_tecnico,
        )
    });
    registro_de_la_sesion::cerrar(&*registro_tecnico, &resultado, estado_al_cerrar);
    resultado
}
