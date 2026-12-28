//! Preparar el motor de inferencia para una pasada del ciclo.
//!
//! **Por qué vive aquí y no en `main`.** Decidir si se reutiliza un `llama-server` ajeno, si se
//! espera a que termine de cargar o si se arranca uno propio es el ciclo de vida del motor, no el
//! arranque del programa. `main` se ocupa de atender la línea de órdenes, montar la carpeta y
//! llevar el bucle; mezclar ahí esta decisión hacía que el módulo tuviera dos asuntos.
//!
//! La frontera con `proceso` es otra: allí se mide —qué responde el puerto, qué ficheros hay— y
//! aquí se decide qué hacer con esa medida.
//!
//! **Por qué cuelga de `motores` y no de `motor`.** Lee el registro de modelos, compone las
//! herramientas desde las fichas del arnés y devuelve el estado del motor tal y como lo ve la
//! sesión. Antes vivía en `motor/` y hacía que la capa de abajo importara las de arriba; `motor/`
//! ya no importa ni `arnes` ni `registro`.

use crate::arnes::sesion::EstadoMotor;
use crate::config::{CapasEnCpu, Config, Muestreo, RepartoDeMemoria};
use crate::error::{Error, Resultado};
use crate::motor::aviso_al_autor::{self, del_equipo};
use crate::motor::carpeta_de_modelos::bytes_del_modelo;
use crate::motor::compatibilidad::instalado;
use crate::motor::fichero_de_modelo::nombre_de_modelo;
use crate::motor::mensajes::{
    mensaje_arranque_motor, mensaje_motor_caido, mensaje_motor_terminado,
    mensaje_puerto_con_otra_clave, mensaje_puerto_de_otro_usuario, mensaje_sin_motor_que_arrancar,
    motor_para_otro_sistema, motor_sin_bibliotecas,
};
use crate::motor::modelo_entero::por_que_no_esta_entero;
use crate::motor::{encaje, hardware, proceso, MotorLlama};
use crate::motores::decision_de_la_carga::{
    anotar_la_carga, decidir_la_carga, CargaDecidida, Cargado,
};
use crate::registro::modelo::Registro;
use crate::reloj::Reloj;
use crate::terminal::Terminal;
use std::path::Path;
use std::time::Duration;

/// Prepara el motor de inferencia para una pasada que ya sabe que tiene al menos un encargo que
/// atender, con el modelo de `[motor] modelo`. Ver [`asegurar_motor_para`].
pub fn asegurar_motor_local(
    config: &Config,
    servidor_local: &mut Option<proceso::ServidorLocal>,
    terminal: &dyn Terminal,
) -> Resultado<EstadoMotor> {
    let modelo = modelo_configurado(config);
    let pedido = PedidoDeMotor {
        modelo: modelo.as_deref(),
        muestreo: &config.muestreo,
        medida: &|ruta, tarjeta| medida_registrada(config, ruta, tarjeta, terminal),
        terminal,
        // `sesion.log` es de la sesión del agente: el banco y la revisión no lo escriben.
        registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
    };
    Ok(asegurar_motor_para(config, &pedido, servidor_local)?.estado)
}

/// El fichero con que se carga `[motor] modelo`, como texto.
fn modelo_configurado(config: &Config) -> Option<String> {
    config
        .ruta_del_modelo()
        .map(|modelo| modelo.ruta.to_string_lossy().into_owned())
}

/// Igual que [`asegurar_motor_local`], pero con un muestreo dado en vez del de la configuración:
/// el banco de modelos fija la semilla y la temperatura de cada tanda sin tocar la `Config`. No
/// usa la medida del registro: el banco está para medir.
pub fn asegurar_motor_con_muestreo(
    config: &Config,
    muestreo: &Muestreo,
    servidor_local: &mut Option<proceso::ServidorLocal>,
    terminal: &dyn Terminal,
) -> Resultado<EstadoMotor> {
    let modelo = modelo_configurado(config);
    let pedido = PedidoDeMotor {
        modelo: modelo.as_deref(),
        muestreo,
        medida: &|_, _| None,
        terminal,
        // `sesion.log` es de la sesión del agente: el banco y la revisión no lo escriben.
        registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
    };
    Ok(asegurar_motor_para(config, &pedido, servidor_local)?.estado)
}

/// Qué motor se pide: el modelo (como lo escribe la configuración, `None` si no hay ninguno), el
/// muestreo y de dónde sale la medida del banco para el modelo que se carga con un fichero y una
/// tarjeta.
pub struct PedidoDeMotor<'a> {
    pub modelo: Option<&'a str>,
    pub muestreo: &'a Muestreo,
    pub medida: &'a dyn Fn(&Path, &str) -> Option<encaje::MedidaDelBanco>,
    /// Por dónde se avisa al arrancar el motor.
    pub terminal: &'a dyn Terminal,
    /// A dónde va lo que deja pasar el filtro de la salida del motor (`registro_tecnico`).
    pub registro: std::sync::Arc<dyn crate::registro_tecnico::RegistroTecnico>,
}

/// Quién arrancó el servidor que responde. Con nombre, y no un `bool` llamado `ajeno`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Procedencia {
    /// Lo arrancó Programator y tiene el modelo que se le pidió.
    #[default]
    Propio,
    /// No lo arrancó Programator: se usa tal cual, aunque tenga cargado otro modelo.
    Ajeno,
}

/// El motor preparado y de dónde viene su servidor.
pub struct MotorPreparado {
    pub estado: EstadoMotor,
    pub procedencia: Procedencia,
}

/// El servidor que Programator tiene lanzado, comparado con el modelo pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServidorPropio {
    Ninguno,
    /// El mismo modelo. `vivo` dice si el proceso sigue en pie.
    Mismo {
        vivo: bool,
    },
    /// Otro modelo.
    Otro,
}

/// Lo que hay que hacer con el motor antes de un encargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccionDelMotor {
    /// El propio, con el modelo pedido, está listo.
    Usar,
    /// Responde uno que no es de Programator: se usa tal cual y no se cambia de modelo.
    UsarAjeno,
    /// Hay uno cargando (propio con el modelo pedido, o ajeno): todavía no.
    Esperar,
    /// No hay ninguno: se arranca el pedido.
    Arrancar,
    /// El propio tiene otro modelo: se suelta y se arranca el pedido.
    Cambiar,
    /// El propio, con el modelo pedido, terminó: es un fallo, no una espera. Se suelta y no se
    /// relanza en esta vuelta; la siguiente lo intentará de nuevo, y el encargo cuenta un intento.
    Terminado,
    /// En el puerto hay un `llama-server` que no acepta la clave de Programator: ni se usa ni se
    /// arranca otro encima, que no podría escuchar en un puerto ocupado. Lo resuelve la persona.
    PuertoConOtraClave,
    /// En el puerto contesta algo que no es de este usuario, o no se sabe de quién es: no se le
    /// manda la clave ni se usa, y no se arranca otro encima. Lo resuelve la persona.
    PuertoDeOtroUsuario,
}

/// Compara el servidor propio con el modelo pedido. Sin modelo pedido, el propio vale.
pub fn servidor_propio(lanzado: Option<(&Path, bool)>, pedido: Option<&Path>) -> ServidorPropio {
    match (lanzado, pedido) {
        (None, _) => ServidorPropio::Ninguno,
        (Some((_, vivo)), None) => ServidorPropio::Mismo { vivo },
        (Some((modelo, vivo)), Some(pedido)) if pedido == modelo => ServidorPropio::Mismo { vivo },
        (Some(_), Some(_)) => ServidorPropio::Otro,
    }
}

/// Cruza el servidor propio con lo que responde el puerto. Un propio con el modelo pedido que
/// aún no escucha pero sigue vivo está arrancando; si se murió, el encargo falla con el motivo
/// (`Terminado`) y pasa por la cola de pendientes.
pub fn decidir_motor(propio: ServidorPropio, puerto: proceso::EstadoServidor) -> AccionDelMotor {
    use proceso::EstadoServidor::{Cargando, DeOtroUsuario, Listo, NoDisponible, RechazaLaClave};
    match (propio, puerto) {
        (_, DeOtroUsuario) => AccionDelMotor::PuertoDeOtroUsuario,
        (ServidorPropio::Otro, _) => AccionDelMotor::Cambiar,
        (ServidorPropio::Mismo { vivo: false }, _) => AccionDelMotor::Terminado,
        (_, RechazaLaClave) => AccionDelMotor::PuertoConOtraClave,
        (ServidorPropio::Ninguno, Listo) => AccionDelMotor::UsarAjeno,
        (ServidorPropio::Ninguno, Cargando) => AccionDelMotor::Esperar,
        (ServidorPropio::Ninguno, NoDisponible) => AccionDelMotor::Arrancar,
        (ServidorPropio::Mismo { vivo: true }, Listo) => AccionDelMotor::Usar,
        (ServidorPropio::Mismo { vivo: true }, Cargando) => AccionDelMotor::Esperar,
        (ServidorPropio::Mismo { vivo: true }, NoDisponible) => AccionDelMotor::Esperar,
    }
}

/// `mensaje` y, si lo hay, el enlace para avisar al autor debajo.
fn con_el_aviso_al_autor(mensaje: String, enlace: Option<&str>) -> String {
    match enlace {
        Some(enlace) => format!(
            "{mensaje}\n{}",
            crate::motor::mensajes::enlace_del_aviso_al_autor(enlace)
        ),
        None => mensaje,
    }
}

/// Prepara el motor para el modelo pedido. Consulta el puerto y el servidor propio, y hace lo
/// que diga [`decidir_motor`]:
/// - un ajeno listo se reutiliza y no se cierra nunca: puede ser del usuario;
/// - si hay que cambiar, se suelta el propio y, si el puerto queda libre, se arranca el pedido; si
///   sigue respondiendo alguien, es ajeno y se trata como tal;
/// - recién arrancado, se espera al ciclo siguiente;
/// - sin `motor.binario` o sin modelo, no se puede arrancar: es un error entendible, no un pánico.
pub fn asegurar_motor_para(
    config: &Config,
    pedido: &PedidoDeMotor,
    servidor_local: &mut Option<proceso::ServidorLocal>,
) -> Resultado<MotorPreparado> {
    // El motor propio pudo lanzarlo otro con otro registro (la revisión de modelos, con el nulo):
    // desde ahora, lo que se anote de él va al de quien lo pide.
    if let Some(propio) = servidor_local.as_ref() {
        propio.fijar_registro(std::sync::Arc::clone(&pedido.registro));
    }
    let ruta_pedida = pedido.modelo.map(|m| config.resolver(m));
    let lanzado = servidor_local
        .as_ref()
        .map(|s| (s.modelo(), s.sigue_vivo()));
    let propio = servidor_propio(lanzado, ruta_pedida.as_deref());
    let mut accion = decidir_motor(
        propio,
        proceso::hay_servidor(config.motor.puerto, clave_vigente(config).as_ref()),
    );
    if accion == AccionDelMotor::Terminado {
        let muerto = servidor_local.take();
        // Si el motor dijo al cargar que el modelo es más nuevo que él, eso es lo que se cuenta:
        // remitir a su registro escondería la causa.
        if let Some(falta) = muerto
            .as_ref()
            .and_then(proceso::ServidorLocal::modelo_mas_nuevo)
        {
            let binario = config.ruta_del_motor().map(|motor| motor.ruta);
            let aviso = instalado::aviso_tras_lanzar(binario.as_deref(), &falta);
            let enlace = del_equipo::enlace_del_equipo(
                &config.actualizaciones.repositorio,
                binario.as_deref(),
                del_equipo::tarjeta_del_equipo().as_deref(),
                aviso_al_autor::causa_del_modelo_mas_nuevo(&falta),
                None,
            );
            return Err(Error::MotorSinRespuesta(con_el_aviso_al_autor(
                aviso,
                enlace.as_deref(),
            )));
        }
        // Sin sus bibliotecas el motor no escribe nada: remitir a su registro no diría por qué.
        if muerto
            .as_ref()
            .is_some_and(proceso::ServidorLocal::le_faltan_bibliotecas)
        {
            let binario = config.ruta_del_motor().map(|motor| motor.ruta);
            return Err(Error::MotorQueNoEmpieza(motor_sin_bibliotecas(
                &binario.unwrap_or_default(),
            )));
        }
        // Lo dijo el cargador del sistema, no el motor: se da la misma causa que el diagnóstico.
        if let Some(dicho) = muerto
            .as_ref()
            .and_then(proceso::ServidorLocal::pide_un_sistema_mas_nuevo)
        {
            let binario = config.ruta_del_motor().map(|motor| motor.ruta);
            return Err(Error::MotorQueNoEmpieza(motor_para_otro_sistema(
                &binario.unwrap_or_default(),
                &dicho,
            )));
        }
        let causa = muerto
            .as_ref()
            .and_then(proceso::ServidorLocal::causa_de_la_lista);
        let de_golpe = muerto
            .as_ref()
            .is_some_and(proceso::ServidorLocal::murio_de_golpe);
        let modelo = muerto.map(|s| s.modelo().to_path_buf());
        let terminado = if de_golpe {
            mensaje_motor_caido(modelo.as_deref())
        } else {
            mensaje_motor_terminado(modelo.as_deref())
        };
        // Si se cerró por una causa de la lista (una opción que no acepta), se ofrece avisar.
        let enlace = causa.and_then(|causa| {
            let binario = config.ruta_del_motor().map(|motor| motor.ruta);
            del_equipo::enlace_del_equipo(
                &config.actualizaciones.repositorio,
                binario.as_deref(),
                del_equipo::tarjeta_del_equipo().as_deref(),
                causa,
                None,
            )
        });
        return Err(Error::MotorSinRespuesta(con_el_aviso_al_autor(
            terminado,
            enlace.as_deref(),
        )));
    }
    if accion == AccionDelMotor::Cambiar {
        // Al soltarlo se para el proceso y se espera a que salga: así queda libre la tarjeta.
        drop(servidor_local.take());
        accion = decidir_motor(
            ServidorPropio::Ninguno,
            proceso::hay_servidor(config.motor.puerto, clave_vigente(config).as_ref()),
        );
    }
    let nombre = pedido.modelo.unwrap_or("");
    let listo = |procedencia| MotorPreparado {
        estado: EstadoMotor::Disponible(Box::new(construir_motor(config, pedido.muestreo, nombre))),
        procedencia,
    };
    match accion {
        AccionDelMotor::Usar => {
            if let Some(propio) = servidor_local.as_mut() {
                anotar_si_falta_la_vram_ocupada(propio);
                propio.anotar_que_esta_listo();
            }
            Ok(listo(Procedencia::Propio))
        }
        AccionDelMotor::UsarAjeno => Ok(listo(Procedencia::Ajeno)),
        AccionDelMotor::Esperar => Ok(MotorPreparado {
            estado: EstadoMotor::Esperando,
            procedencia: if servidor_local.is_some() {
                Procedencia::Propio
            } else {
                Procedencia::Ajeno
            },
        }),
        // Relanzarlo o volver a pedírselo daría lo mismo: hay que cambiar el puerto o cerrar el otro.
        AccionDelMotor::PuertoConOtraClave => Err(Error::ConfiguracionDelMotor(
            mensaje_puerto_con_otra_clave(config.motor.puerto),
        )),
        AccionDelMotor::PuertoDeOtroUsuario => Err(Error::ConfiguracionDelMotor(
            mensaje_puerto_de_otro_usuario(config.motor.puerto),
        )),
        AccionDelMotor::Arrancar | AccionDelMotor::Cambiar | AccionDelMotor::Terminado => {
            *servidor_local = Some(arrancar(config, ruta_pedida.as_deref(), pedido)?);
            // Recién arrancado, todavía está cargando el modelo: no tiene sentido lanzarle ya la
            // primera petición. Se espera al ciclo siguiente, que lo encontrará `Cargando` o
            // `Listo` según toque.
            Ok(MotorPreparado {
                estado: EstadoMotor::Esperando,
                procedencia: Procedencia::Propio,
            })
        }
    }
}

/// Como [`asegurar_motor_para`], pero si el motor se queda cargando espera en el sitio, mirando
/// cada [`LATIDO_DE_CARGA`] de `reloj`, hasta `tope`. `None`: no terminó de cargar a tiempo.
pub fn esperar_motor_para(
    config: &Config,
    pedido: &PedidoDeMotor,
    servidor_local: &mut Option<proceso::ServidorLocal>,
    tope: Duration,
    reloj: &mut dyn Reloj,
) -> Resultado<Option<MotorPreparado>> {
    esperar_hasta_disponible(tope, LATIDO_DE_CARGA, reloj, || {
        let preparado = asegurar_motor_para(config, pedido, servidor_local)?;
        Ok(matches!(preparado.estado, EstadoMotor::Disponible(_)).then_some(preparado))
    })
}

/// Repite `intentar` cada `latido` de `reloj` hasta que dé algo, o hasta pasar de `tope`:
/// entonces `None`. El único bucle de espera al motor: a que cargue y, en el banco, a que quede
/// libre.
pub(crate) fn esperar_hasta_disponible<T>(
    tope: Duration,
    latido: Duration,
    reloj: &mut dyn Reloj,
    mut intentar: impl FnMut() -> Resultado<Option<T>>,
) -> Resultado<Option<T>> {
    let inicio = reloj.transcurrido();
    loop {
        if let Some(listo) = intentar()? {
            return Ok(Some(listo));
        }
        if reloj.transcurrido().saturating_sub(inicio) > tope {
            return Ok(None);
        }
        reloj.esperar(latido);
    }
}

/// Como [`esperar_hasta_disponible`], y además lo que tardó en `reloj`, desde antes del primer
/// intento hasta el que dio algo.
fn esperar_midiendo<T>(
    tope: Duration,
    latido: Duration,
    reloj: &mut dyn Reloj,
    intentar: impl FnMut() -> Resultado<Option<T>>,
) -> Resultado<Option<(T, Duration)>> {
    let inicio = reloj.transcurrido();
    let listo = esperar_hasta_disponible(tope, latido, reloj, intentar)?;
    Ok(listo.map(|listo| (listo, reloj.transcurrido().saturating_sub(inicio))))
}

/// La primera vez que el propio responde listo se mide lo que ocupa: la VRAM libre de antes de
/// lanzarlo menos la de ahora.
fn anotar_si_falta_la_vram_ocupada(propio: &mut proceso::ServidorLocal) {
    if propio.vram_ocupada_mib().is_some() {
        return;
    }
    let ahora = hardware::describir_gpu().map(|g| g.vram_libre);
    propio.anotar_vram_ocupada(vram_ocupada_mib(propio.vram_libre_antes(), ahora));
}

/// Lo que ocupa el motor, en MiB, a partir de la VRAM libre (en bytes) antes y después de
/// cargarlo.
pub fn vram_ocupada_mib(antes: Option<u64>, despues: Option<u64>) -> Option<u64> {
    antes
        .zip(despues)
        .map(|(antes, despues)| antes.saturating_sub(despues) / crate::unidades::BYTES_POR_MIB)
}

/// Lanza `llama-server` con el modelo pedido y el encaje que toque.
fn arrancar(
    config: &Config,
    modelo: Option<&Path>,
    pedido: &PedidoDeMotor,
) -> Resultado<proceso::ServidorLocal> {
    let (Some(motor), Some(ruta_modelo)) = (config.ruta_del_motor(), modelo) else {
        return Err(Error::ConfiguracionDelMotor(
            mensaje_sin_motor_que_arrancar(),
        ));
    };
    let ruta_binario = motor.ruta;
    // De un modelo incompleto o cortado el motor solo diría que no pudo cargarlo.
    if let Some(motivo) = por_que_no_esta_entero(ruta_modelo) {
        return Err(Error::ConfiguracionDelMotor(motivo));
    }
    // Un modelo más nuevo que el motor no carga: se dice sin lanzarlo, y con lo que falta.
    if let Some(aviso) = instalado::aviso_antes_de_lanzar(&ruta_binario, ruta_modelo) {
        return Err(Error::ConfiguracionDelMotor(aviso));
    }
    // La memoria se mide aquí, y no en `encaje` ni en la decisión, que se prueban con equipos
    // inventados. Aquí también se avisa: los módulos informan, `main` decide qué se cuenta.
    let equipo = hardware::Memorias::medir();
    let medida = equipo
        .gpu
        .as_ref()
        .and_then(|gpu| (pedido.medida)(ruta_modelo, &gpu.nombre));
    let CargaDecidida {
        resolucion,
        aviso,
        aviso_de_la_ram,
    } = decidir_la_carga(&config.motor, ruta_modelo, medida.as_ref(), &equipo)
        .map_err(Error::ConfiguracionDelMotor)?;
    if let Some(aviso) = aviso_de_la_ram {
        pedido.terminal.avisar(&aviso);
    }
    // El informe de arranque ya contó el encaje con el que se pensaba lanzar el motor;
    // este es un segundo aviso, con la situación tal como está justo al arrancarlo, que
    // puede haber cambiado desde entonces.
    pedido.terminal.avisar(&mensaje_arranque_motor(&aviso));
    let clave = crate::motor::clave::para_arrancar(config)?;
    proceso::ServidorLocal::arrancar(
        &config.motor,
        &ruta_binario,
        ruta_modelo,
        reparto_del_arranque(ruta_modelo, resolucion, equipo.gpu.as_ref()),
        &clave,
        std::sync::Arc::clone(&pedido.registro),
    )
}

/// Cómo se reparte entre la tarjeta y la CPU el modelo de `ruta_modelo` al arrancarlo con
/// `resolucion`, con la VRAM libre que tenía `gpu` antes y las capas que dice su cabecera GGUF.
fn reparto_del_arranque(
    ruta_modelo: &Path,
    resolucion: encaje::Resolucion,
    gpu: Option<&hardware::Gpu>,
) -> proceso::Reparto {
    proceso::Reparto {
        capas_gpu: resolucion.capas,
        en_cpu: resolucion.en_cpu,
        vram_libre_antes: gpu.map(|g| g.vram_libre),
        capas_del_modelo: super::capas_del_modelo(ruta_modelo),
    }
}

/// La medida que el banco guardó en el registro para el modelo que se carga con `ruta` y esa tarjeta.
/// Un registro que no se puede leer no impide arrancar: se avisa y se calcula sin medida.
pub fn medida_registrada(
    config: &Config,
    ruta: &Path,
    tarjeta: &str,
    terminal: &dyn Terminal,
) -> Option<encaje::MedidaDelBanco> {
    use crate::registro::{mensajes, modelo};
    let ruta_del_registro = config.resolver(&config.agente.registro_de_modelos);
    match modelo::leer(&ruta_del_registro) {
        Ok(registro) => medida_que_vale(registro, &config.motor.reparto, ruta, tarjeta),
        Err(fallo) => {
            terminal.avisar(&mensajes::mensaje_registro_ilegible(&fallo));
            None
        }
    }
}

/// La medida del banco para el modelo que se carga con `ruta` y esa tarjeta, entre las que valen con
/// ese reparto.
pub(super) fn medida_que_vale(
    registro: Registro,
    reparto: &RepartoDeMemoria,
    ruta: &Path,
    tarjeta: &str,
) -> Option<encaje::MedidaDelBanco> {
    let nombre = nombre_de_modelo(ruta)?;
    let pesa = bytes_del_modelo(ruta).ok();
    las_que_dicen_su_reparto(registro, reparto).medida_para(&nombre, tarjeta, pesa)
}

/// Las entradas del registro que valen con ese reparto. Las de antes de la 1.8.0 no dicen con cuál
/// se midieron; cuentan como hechas sin mandar nada a la CPU, salvo con `expertos_en_cpu = "auto"`
/// escrito: quien ya lo tenía pudo medir con expertos en la RAM, y sus capas no cabrían sin ellos.
fn las_que_dicen_su_reparto(mut registro: Registro, reparto: &RepartoDeMemoria) -> Registro {
    if reparto.expertos_en_cpu == Some(CapasEnCpu::Auto) {
        registro.modelo.retain(|entrada| entrada.reparto.is_some());
    }
    registro
}

/// Cada cuánto se mira si el motor terminó de cargar. Fino, porque el tiempo de carga se guarda
/// como resultado; no es el intervalo del ciclo, que es de minutos.
pub const LATIDO_DE_CARGA: Duration = Duration::from_secs(1);

/// Lo que costó cargar el modelo en un motor propio.
#[derive(Debug, Clone, PartialEq)]
pub struct Carga {
    /// Las capas que se pidieron a la tarjeta, o `None` si las ajustó `llama-server`.
    pub capas: Option<u32>,
    /// Lo que se quedó en la CPU.
    pub reparto: encaje::RepartoMedido,
    pub vram_mib: Option<u64>,
    /// Lo que el encaje calculaba que ocuparía esa misma carga, en MiB. Con `vram_mib`, da el
    /// margen que de verdad hace falta en esta máquina.
    pub vram_calculada_mib: Option<u64>,
    /// La VRAM libre antes de cargar, en MiB: con `vram_mib`, dice si la carga llenó la tarjeta.
    pub vram_libre_antes_mib: Option<u64>,
    pub duracion: Duration,
    pub tarjeta: Option<String>,
}

/// Cómo acabó la espera de [`cargar_midiendo`]. No es un error que el motor tarde: quien llama
/// decide qué hace con un tiempo agotado (el banco lo da por fallo; el ciclo lo deja pendiente).
#[derive(Debug, Clone, PartialEq)]
pub enum DesenlaceDeCarga {
    /// Programator lanzó el motor y quedó listo: se midió lo que costó.
    Listo(Carga),
    /// El motor que responde no es de Programator: se usa, pero no se mide.
    Ajeno,
    /// El motor no terminó de cargar dentro del tope.
    TiempoAgotado,
}

/// Arranca el motor y espera a que esté listo, midiendo con `reloj`. Si ya había uno, no mide
/// nada.
pub fn cargar_midiendo(
    config: &Config,
    muestreo: &Muestreo,
    servidor: &mut Option<proceso::ServidorLocal>,
    tope: Duration,
    reloj: &mut dyn Reloj,
    terminal: &dyn Terminal,
) -> Resultado<DesenlaceDeCarga> {
    if matches!(
        proceso::hay_servidor(config.motor.puerto, clave_vigente(config).as_ref()),
        proceso::EstadoServidor::Listo
    ) {
        return Ok(DesenlaceDeCarga::Ajeno);
    }
    let gpu_antes = hardware::describir_gpu();
    let tarjeta = gpu_antes.as_ref().map(|g| g.nombre.clone());
    let libre_antes = gpu_antes.map(|g| g.vram_libre);
    let listo = esperar_midiendo(tope, LATIDO_DE_CARGA, reloj, || {
        let estado = asegurar_motor_con_muestreo(config, muestreo, servidor, terminal)?;
        Ok(matches!(estado, EstadoMotor::Disponible(_)).then_some(()))
    })?;
    let Some(((), duracion)) = listo else {
        return Ok(DesenlaceDeCarga::TiempoAgotado);
    };
    let libre_despues = hardware::describir_gpu().map(|g| g.vram_libre);
    let vram_mib = vram_ocupada_mib(libre_antes, libre_despues);
    let Some(propio) = servidor.as_mut() else {
        return Ok(DesenlaceDeCarga::Ajeno);
    };
    propio.anotar_vram_ocupada(vram_mib);
    let cargado = Cargado {
        modelo: propio.modelo(),
        capas: propio.capas_gpu().numero(),
        en_cpu: propio.en_cpu(),
        vram_mib,
        vram_libre_antes: libre_antes,
        duracion,
        tarjeta,
    };
    Ok(DesenlaceDeCarga::Listo(anotar_la_carga(
        &config.motor,
        cargado,
    )))
}

fn construir_motor(config: &Config, muestreo: &Muestreo, modelo: &str) -> MotorLlama {
    let url_base = crate::motor::url_local(config.motor.puerto);
    MotorLlama::nuevo(&url_base, modelo)
        .con_tiempos_espera(
            std::time::Duration::from_secs(config.motor.tiempo_lectura_segundos),
            std::time::Duration::from_secs(config.motor.tiempo_escritura_segundos),
        )
        .con_tiempo_total(std::time::Duration::from_secs(
            config.motor.tiempo_total_respuesta_segundos,
        ))
        .con_herramientas(crate::arnes::ficha::declaraciones_concedibles())
        .con_muestreo(muestreo.clone())
        .con_inicio(crate::motor::continuidad::Inicio::segun(
            config.motor.empezar_en_frio,
        ))
        .con_clave(clave_vigente(config))
}

/// La clave con que se habla ahora con el motor del puerto.
fn clave_vigente(config: &Config) -> Option<crate::motor::clave::ClaveDelMotor> {
    crate::motor::clave::vigente(config)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::red::puerto_sin_escucha::PuertoSinEscucha;
    use crate::reloj::RelojDeMentira;
    use crate::terminal::{Flujo, TerminalDeMentira};

    use proceso::EstadoServidor::{Cargando, Listo, NoDisponible, RechazaLaClave};

    /// Un `llama-server` de mentira en una sola conexión: `/health` siempre contesta, y `/props`
    /// solo con la clave `clave`; sin ella, 401, como b10993.
    fn motor_con_clave(clave: &'static str) -> u16 {
        use std::io::{Read, Write};

        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let Ok((mut conexion, _)) = escucha.accept() else {
                return;
            };
            let mut buffer = [0u8; 4096];
            loop {
                let leidos = conexion.read(&mut buffer).unwrap_or(0);
                if leidos == 0 {
                    return;
                }
                let peticion = String::from_utf8_lossy(&buffer[..leidos]).to_lowercase();
                let con_clave = peticion.contains(&format!("authorization: bearer {clave}"));
                let (codigo, cuerpo) = if peticion.starts_with("get /health") {
                    (200, "{\"status\":\"ok\"}")
                } else if con_clave {
                    (200, "{\"total_slots\":1}")
                } else {
                    (401, "{\"error\":{\"code\":401}}")
                };
                let respuesta = format!(
                    "HTTP/1.1 {codigo} X\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\n\r\n{cuerpo}",
                    cuerpo.len()
                );
                if conexion.write_all(respuesta.as_bytes()).is_err() {
                    return;
                }
            }
        });
        puerto
    }

    /// De punta a punta: con `clave = "auto"` y la clave del arranque anterior
    /// guardada junto a la configuración, el motor que sigue en el puerto se reutiliza.
    #[test]
    fn con_la_clave_guardada_se_reutiliza_el_motor_del_puerto() {
        let carpeta = tempfile::tempdir().unwrap();
        let puerto = motor_con_clave("clave-guardada");
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            format!("[motor]\nmodelo = \"m.gguf\"\nclave = \"auto\"\npuerto = {puerto}\n"),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        std::fs::write(
            config.resolver(crate::motor::clave::FICHERO_DE_LA_CLAVE),
            "clave-guardada\n",
        )
        .unwrap();
        let muestreo = Muestreo::default();
        let terminal = TerminalDeMentira::default();
        let pedido = PedidoDeMotor {
            modelo: None,
            muestreo: &muestreo,
            medida: &|_, _| None,
            terminal: &terminal,
            registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        };

        let preparado = asegurar_motor_para(&config, &pedido, &mut None).unwrap();

        assert!(matches!(preparado.estado, EstadoMotor::Disponible(_)));
        assert_eq!(preparado.procedencia, Procedencia::Ajeno);
    }

    /// Con el puerto libre y el ejecutable en su sitio, lo único que falta es una parte del modelo.
    #[test]
    fn un_partido_incompleto_no_se_lanza_y_se_dice_que_falta() {
        let carpeta = tempfile::tempdir().unwrap();
        let libre = PuertoSinEscucha::reservar();
        std::fs::write(carpeta.path().join("p-00001-of-00002.gguf"), "").unwrap();
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            format!(
                "[motor]\nmodelo = \"p\"\nbinario = \"no-se-lanza\"\npuerto = {}\n",
                libre.numero()
            ),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let terminal = TerminalDeMentira::default();

        let fallo = asegurar_motor_local(&config, &mut None, &terminal)
            .err()
            .map(|fallo| fallo.to_string())
            .unwrap_or_default();

        assert!(fallo.contains("falta la parte 2 de 2"), "{fallo}");
    }

    /// El motor propio que lanzó otro con el registro nulo (la revisión de modelos) pasa a anotar
    /// en el registro de quien lo pide: si se encuentra muerto, su código de salida llega a él.
    #[test]
    fn el_motor_propio_anota_en_el_registro_de_quien_lo_pide() {
        let carpeta = tempfile::tempdir().unwrap();
        let libre = PuertoSinEscucha::reservar();
        let puerto = libre.numero();
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            format!("[motor]\nmodelo = \"m.gguf\"\npuerto = {puerto}\n"),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("caido", 3);
        let mut hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        while hijo.try_wait().unwrap().is_none() && std::time::Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut servidor_local = Some(proceso::ServidorLocal::de_prueba(
            hijo,
            &config.resolver("m.gguf"),
        ));
        let registro = std::sync::Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let muestreo = Muestreo::default();
        let terminal = TerminalDeMentira::default();
        let pedido = PedidoDeMotor {
            modelo: None,
            muestreo: &muestreo,
            medida: &|_, _| None,
            terminal: &terminal,
            registro: registro.clone(),
        };

        let fallo = asegurar_motor_para(&config, &pedido, &mut servidor_local);

        assert!(fallo.is_err());
        assert!(servidor_local.is_none());
        let lineas = registro.lineas();
        assert!(
            lineas
                .iter()
                .any(|l| l.contains("motor terminado: codigo=3")),
            "{lineas:?}"
        );
    }

    /// Si el motor se cerró porque el modelo es más nuevo que él, el fallo lo dice y nombra lo que
    /// no reconoce, en vez de remitir a su registro.
    #[test]
    fn el_motor_que_no_reconoce_el_modelo_lo_dice_al_fallar() {
        let fallo = fallo_con_el_motor_caido(&|servidor| {
            servidor.anotar_modelo_mas_nuevo(crate::motor::compatibilidad::ModeloMasNuevo {
                que: crate::motor::compatibilidad::Desconocido::PreTokenizador,
                nombre: "qwen4".into(),
            });
        });
        assert!(fallo.contains("más nuevo que tu motor"), "{fallo}");
        assert!(fallo.contains("«qwen4»"), "{fallo}");
        // Y ofrece el aviso al autor, con la causa de la lista cerrada.
        assert!(
            fallo.contains("https://github.com/celtidcs/Programator/issues/new?title="),
            "{fallo}"
        );
        assert!(fallo.contains("PreTokenizadorDesconocido"), "{fallo}");
    }

    /// Si el motor del ciclo se cerró por otra causa de la lista, como una opción que no acepta,
    /// el fallo remite a su registro y ofrece el aviso al autor con esa causa; si no dijo ninguna,
    /// no hay aviso que ofrecer.
    #[test]
    fn el_motor_que_se_cierra_por_una_causa_de_la_lista_ofrece_el_aviso() {
        let fallo = fallo_con_el_motor_caido(&|servidor| {
            servidor.anotar_causa(crate::motor::comprobacion::CausaDelFallo::OpcionRechazada);
        });
        assert!(fallo.contains("se cerró solo"), "{fallo}");
        assert!(
            fallo.contains("https://github.com/celtidcs/Programator/issues/new?title="),
            "{fallo}"
        );
        assert!(fallo.contains("OpcionRechazada"), "{fallo}");

        let fallo = fallo_con_el_motor_caido(&|_| {});
        assert!(fallo.contains("se cerró solo"), "{fallo}");
        assert!(!fallo.contains("issues/new"), "{fallo}");
    }

    /// Un motor que termina con el código del cargador no llegó a empezar: se dice qué falta y cómo
    /// reponerlo, en vez de remitir a un registro donde no escribió nada.
    #[test]
    fn el_motor_sin_bibliotecas_dice_que_falta_y_como_reponerlo() {
        #[cfg(windows)]
        let codigo = windows_sys::Win32::Foundation::STATUS_DLL_NOT_FOUND;
        #[cfg(not(windows))]
        let codigo = 127;
        let fallo = fallo_con_el_motor_caido_con(codigo, &|_| {});
        assert!(fallo.contains("falta alguna de las bibliotecas"), "{fallo}");
        assert!(fallo.contains("script de preparación"), "{fallo}");
        assert!(fallo.contains("--motor-anterior"), "{fallo}");
        assert!(!fallo.contains("su registro"), "{fallo}");
        assert!(fallo.starts_with("el motor «"), "{fallo}");
    }

    /// Un motor que muere de golpe puede no haber escrito nada: además de remitir a su registro, se
    /// dice que puede estar dañado y cómo reponerlo.
    #[test]
    fn el_motor_que_muere_de_golpe_dice_que_puede_estar_danado() {
        #[cfg(windows)]
        let codigo = windows_sys::Win32::Foundation::STATUS_ACCESS_VIOLATION;
        // 128 más el número de SIGSEGV, como lo da una shell.
        #[cfg(not(windows))]
        let codigo = 139;
        let fallo = fallo_con_el_motor_caido_con(codigo, &|_| {});
        assert!(fallo.contains("se cayó de golpe"), "{fallo}");
        assert!(fallo.contains("dañado o incompleto"), "{fallo}");
        assert!(fallo.contains("script de preparación"), "{fallo}");
        // Cargando un modelo, también puede ser su fichero.
        assert!(fallo.contains("fichero del modelo"), "{fallo}");
    }

    /// Por dónde escribe la causa el motor de mentira.
    #[derive(Debug, Clone, Copy)]
    enum SalidaDelMotor {
        Normal,
        DeErrores,
    }

    /// Un motor de mentira que escribe `linea` por `salida` y se cierra con 1, sin mirar sus
    /// argumentos, como llama-server con una opción que no tiene.
    fn motor_que_se_cierra_diciendo(
        carpeta: &Path,
        linea: &str,
        salida: SalidaDelMotor,
    ) -> std::path::PathBuf {
        #[cfg(windows)]
        let (ruta, guion) = {
            let redireccion = match salida {
                SalidaDelMotor::Normal => "",
                SalidaDelMotor::DeErrores => " 1>&2",
            };
            (
                carpeta.join("motor.cmd"),
                format!("@echo {linea}{redireccion}\r\n@exit /b 1\r\n"),
            )
        };
        #[cfg(not(windows))]
        let (ruta, guion) = {
            let redireccion = match salida {
                SalidaDelMotor::Normal => "",
                SalidaDelMotor::DeErrores => " >&2",
            };
            (
                carpeta.join("motor.sh"),
                format!("#!/bin/sh\necho '{linea}'{redireccion}\nexit 1\n"),
            )
        };
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(&ruta, &guion);
        ruta
    }

    /// Lo que se espera, como mucho, a que el motor de prueba que se cierra solo termine y sus
    /// hilos lean lo que dijo. Con la máquina cargada, lanzar un `cmd` en Windows puede tardar
    /// segundos; el plazo solo se agota si algo va mal.
    const PLAZO_DEL_MOTOR_QUE_SE_CIERRA: Duration = Duration::from_secs(60);

    /// El fallo de la pasada siguiente con un motor de verdad, `motor`, que ya se cerró y del que los
    /// hilos que leen su salida ya saben lo que mira `ha_dicho`.
    fn fallo_del_motor_que_se_cierra(
        motor: &Path,
        ha_dicho: &dyn Fn(&proceso::ServidorLocal) -> bool,
    ) -> String {
        let libre = PuertoSinEscucha::reservar();
        let puerto = libre.numero();
        let ruta_config = motor.with_file_name("programator.toml");
        std::fs::write(
            &ruta_config,
            format!(
                "[motor]\nmodelo = \"m.gguf\"\nbinario = {:?}\npuerto = {puerto}\n",
                motor.display().to_string()
            ),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let servidor = proceso::ServidorLocal::arrancar(
            &config.motor,
            motor,
            &config.resolver("m.gguf"),
            proceso::Reparto {
                capas_gpu: encaje::CapasPedidas::Fijas(0),
                en_cpu: crate::motor::encaje::EnCpu::default(),
                vram_libre_antes: None,
                capas_del_modelo: None,
            },
            &crate::motor::clave::ClaveDelMotor::de_texto("k"),
            std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        )
        .unwrap();
        // Se espera a que se cierre y a que los hilos que leen su salida terminen de leerla. Si
        // no pasa en el plazo, la prueba lo dice: con el motor aún vivo, `asegurar_motor_para`
        // lo daría por arrancando y no fallaría, y el fallo saldría vacío.
        let inicio = std::time::Instant::now();
        while (servidor.sigue_vivo() || !ha_dicho(&servidor))
            && inicio.elapsed() < PLAZO_DEL_MOTOR_QUE_SE_CIERRA
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        let vivo = servidor.sigue_vivo();
        let dicho = ha_dicho(&servidor);
        assert!(
            !vivo && dicho,
            "el motor de prueba no se cerró diciendo su causa en {:?} \
             (vivo: {vivo}, lo dijo: {dicho})",
            inicio.elapsed()
        );
        let mut servidor_local = Some(servidor);
        let muestreo = Muestreo::default();
        let terminal = TerminalDeMentira::default();
        let pedido = PedidoDeMotor {
            modelo: None,
            muestreo: &muestreo,
            medida: &|_, _| None,
            terminal: &terminal,
            registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        };

        asegurar_motor_para(&config, &pedido, &mut servidor_local)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    }

    /// De punta a punta, con un proceso de verdad: el motor del ciclo escribe una línea con una
    /// causa de la lista cerrada, por su salida normal o por la de errores, y se cierra; los hilos
    /// que leen su salida la reconocen y el fallo de la pasada siguiente ofrece el aviso al autor
    /// con esa causa.
    #[test]
    fn la_causa_que_escribe_el_motor_llega_al_aviso_por_las_dos_salidas() {
        for salida in [SalidaDelMotor::Normal, SalidaDelMotor::DeErrores] {
            let carpeta = tempfile::tempdir().unwrap();
            let motor = motor_que_se_cierra_diciendo(
                carpeta.path(),
                "error: invalid argument: --jinja",
                salida,
            );
            let fallo = fallo_del_motor_que_se_cierra(&motor, &|s| s.causa_de_la_lista().is_some());

            assert!(fallo.contains("se cerró solo"), "{salida:?}: {fallo}");
            assert!(
                fallo.contains("https://github.com/celtidcs/Programator/issues/new?title="),
                "{salida:?}: {fallo}"
            );
            assert!(fallo.contains("OpcionRechazada"), "{salida:?}: {fallo}");
        }
    }

    /// Lo que escribe el cargador de Linux con un motor que pide una biblioteca del sistema más nueva.
    const LO_QUE_DICE_EL_CARGADOR: &str = "llama-server: /lib/x86_64-linux-gnu/libc.so.6: version \
                                           `GLIBC_2.38' not found (required by llama-server)";

    /// Lo que dice el diagnóstico, y no que el motor se cerró solo ni que se avise al autor.
    #[test]
    fn el_motor_que_pide_un_sistema_mas_nuevo_lo_dice() {
        let fallo = fallo_con_el_motor_caido(&|servidor| {
            servidor.oir(LO_QUE_DICE_EL_CARGADOR);
        });
        assert!(
            fallo.contains("Necesita un sistema más nuevo") && fallo.contains("`GLIBC_2.38'"),
            "{fallo}"
        );
        assert!(!fallo.contains("se cerró solo"), "{fallo}");
        assert!(!fallo.contains("https://"), "{fallo}");
    }

    /// De punta a punta, con un proceso de verdad que escribe lo del cargador y sale con su código, 1.
    #[cfg(not(windows))]
    #[test]
    fn lo_que_escribe_el_cargador_llega_al_fallo_del_encargo() {
        let carpeta = tempfile::tempdir().unwrap();
        std::fs::write(carpeta.path().join("dicho.txt"), LO_QUE_DICE_EL_CARGADOR).unwrap();
        let motor = carpeta.path().join("motor.sh");
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(
            &motor,
            "#!/bin/sh\ncat \"${0%/*}/dicho.txt\" >&2\nexit 1\n",
        );
        let fallo =
            fallo_del_motor_que_se_cierra(&motor, &|s| s.pide_un_sistema_mas_nuevo().is_some());
        assert!(fallo.contains(LO_QUE_DICE_EL_CARGADOR), "{fallo}");
        assert!(fallo.contains("Necesita un sistema más nuevo"), "{fallo}");
    }

    /// Lo mismo con «: » en la ruta del motor: se sabe por el programa que se lanzó.
    #[cfg(not(windows))]
    #[test]
    fn lo_que_escribe_el_cargador_llega_con_dos_puntos_en_la_ruta() {
        let raiz = tempfile::tempdir().unwrap();
        let carpeta = raiz.path().join("mi: motor");
        std::fs::create_dir(&carpeta).unwrap();
        let motor = carpeta.join("motor.sh");
        crate::plataforma::ordenes_de_prueba::escribir_guion_ejecutable(
            &motor,
            "#!/bin/sh\necho \"$0: ${0%/*}/libf.so: version \\`V1' not found (required by $0)\" >&2\n\
             exit 1\n",
        );
        let respuesta = crate::motor::version_del_motor::preguntar_la_version(&motor);
        assert!(
            matches!(
                &respuesta,
                crate::motor::version_del_motor::RespuestaDelMotor::NoSeLanza(motivo)
                    if motivo.contains("`V1' not found")
            ),
            "{respuesta:?}"
        );
        let fallo =
            fallo_del_motor_que_se_cierra(&motor, &|s| s.pide_un_sistema_mas_nuevo().is_some());
        assert!(fallo.contains("Necesita un sistema más nuevo"), "{fallo}");
    }

    /// El motor empezó, siguió sin un módulo que no pudo cargar y se cerró por otra cosa.
    #[test]
    fn un_motor_que_empezo_sin_un_modulo_y_fallo_despues_se_cerro_solo() {
        let fallo = fallo_con_el_motor_caido(&|servidor| {
            servidor.oir(
                "0.00.007.988 E load_backend: failed to load /opt/motor/libggml-cuda.so: \
                 /opt/motor/libf.so: version `V1' not found (required by \
                 /opt/motor/libggml-cuda.so)\n\
                 0.00.662.665 E llama_adapter_lora_init: failed to open '/no/existe.gguf': No such \
                 file or directory\n",
            );
        });
        assert!(fallo.contains("se cerró solo"), "{fallo}");
        assert!(!fallo.contains("no llegó a empezar"), "{fallo}");
    }

    /// Un motor que dijo otra causa, o que se cayó de golpe, sí empezó: esa línea no es la suya.
    #[test]
    fn un_motor_que_empezo_no_pide_un_sistema_mas_nuevo() {
        let con_otra_causa = fallo_con_el_motor_caido(&|servidor| {
            servidor.oir(LO_QUE_DICE_EL_CARGADOR);
            servidor.anotar_causa(crate::motor::comprobacion::CausaDelFallo::OpcionRechazada);
        });
        #[cfg(windows)]
        let de_golpe = windows_sys::Win32::Foundation::STATUS_ACCESS_VIOLATION;
        // 128 más el número de SIGSEGV.
        #[cfg(not(windows))]
        let de_golpe = 139;
        let caido = fallo_con_el_motor_caido_con(de_golpe, &|servidor| {
            servidor.oir(LO_QUE_DICE_EL_CARGADOR);
        });
        for fallo in [&con_otra_causa, &caido] {
            assert!(!fallo.contains("un sistema más nuevo"), "{fallo}");
        }
        assert!(
            con_otra_causa.contains("OpcionRechazada"),
            "{con_otra_causa}"
        );
        assert!(caido.contains("se cayó de golpe"), "{caido}");
    }

    /// El fallo de [`asegurar_motor_para`] con un motor propio que ya terminó, tras `anotar` en él
    /// lo que dijo al cerrarse.
    fn fallo_con_el_motor_caido(anotar: &dyn Fn(&proceso::ServidorLocal)) -> String {
        fallo_con_el_motor_caido_con(1, anotar)
    }

    /// Como [`fallo_con_el_motor_caido`], con un motor que termina con `codigo`.
    fn fallo_con_el_motor_caido_con(
        codigo: i32,
        anotar: &dyn Fn(&proceso::ServidorLocal),
    ) -> String {
        let carpeta = tempfile::tempdir().unwrap();
        let libre = PuertoSinEscucha::reservar();
        let puerto = libre.numero();
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            format!("[motor]\nmodelo = \"m.gguf\"\npuerto = {puerto}\n"),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let orden = crate::plataforma::ordenes_de_prueba::eco_y_codigo("caido", codigo);
        let mut hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        while hijo.try_wait().unwrap().is_none() && std::time::Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(20));
        }
        let servidor = proceso::ServidorLocal::de_prueba(hijo, &config.resolver("m.gguf"));
        anotar(&servidor);
        let mut servidor_local = Some(servidor);
        let muestreo = Muestreo::default();
        let terminal = TerminalDeMentira::default();
        let pedido = PedidoDeMotor {
            modelo: None,
            muestreo: &muestreo,
            medida: &|_, _| None,
            terminal: &terminal,
            registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        };

        asegurar_motor_para(&config, &pedido, &mut servidor_local)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    }

    /// Un modelo que el motor instalado no reconoce no se lanza: el arranque falla antes, con lo
    /// que falta.
    #[test]
    fn un_modelo_mas_nuevo_que_el_motor_no_se_lanza() {
        use crate::motor::compatibilidad::instalado::pruebas_apoyo::{
            modelo, motor_anterior_a_qwen4,
        };
        let carpeta = tempfile::tempdir().unwrap();
        let motor = motor_anterior_a_qwen4(carpeta.path());
        let (_d, gguf) = modelo("qwen4exp", "qwen4");
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            format!(
                "[motor]\nbinario = {:?}\nmodelo = {:?}\n",
                motor.display().to_string(),
                gguf.display().to_string()
            ),
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let muestreo = Muestreo::default();
        let terminal = TerminalDeMentira::default();
        let pedido = PedidoDeMotor {
            modelo: None,
            muestreo: &muestreo,
            medida: &|_, _| None,
            terminal: &terminal,
            registro: std::sync::Arc::new(crate::registro_tecnico::RegistroNulo),
        };

        let fallo = arrancar(&config, Some(&gguf), &pedido)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();

        assert!(fallo.contains("«qwen4»"), "{fallo}");
        assert!(fallo.contains("(b10993)"), "{fallo}");
    }

    /// Un motor que no acepta la clave no se usa ni se tapa con otro, sea o no el propio; el propio
    /// con otro modelo se cambia igual, y el propio muerto sigue siendo un fallo.
    #[test]
    fn un_motor_que_rechaza_la_clave_no_se_usa_ni_se_arranca_otro_encima() {
        for propio in [
            ServidorPropio::Ninguno,
            ServidorPropio::Mismo { vivo: true },
        ] {
            assert_eq!(
                decidir_motor(propio, RechazaLaClave),
                AccionDelMotor::PuertoConOtraClave
            );
        }
        assert_eq!(
            decidir_motor(ServidorPropio::Otro, RechazaLaClave),
            AccionDelMotor::Cambiar
        );
        assert_eq!(
            decidir_motor(ServidorPropio::Mismo { vivo: false }, RechazaLaClave),
            AccionDelMotor::Terminado
        );
    }

    /// Lo que contesta en el puerto y no es de este usuario no se usa, haya o no servidor propio, y
    /// no se arranca otro encima.
    #[test]
    fn un_servidor_de_otro_usuario_no_se_usa_nunca() {
        for propio in [
            ServidorPropio::Ninguno,
            ServidorPropio::Mismo { vivo: true },
            ServidorPropio::Mismo { vivo: false },
            ServidorPropio::Otro,
        ] {
            assert_eq!(
                decidir_motor(propio, proceso::EstadoServidor::DeOtroUsuario),
                AccionDelMotor::PuertoDeOtroUsuario,
                "{propio:?}"
            );
        }
    }

    #[test]
    fn sin_servidor_propio_lo_que_responde_es_ajeno_y_si_no_hay_nada_se_arranca() {
        let ninguno = ServidorPropio::Ninguno;
        assert_eq!(decidir_motor(ninguno, Listo), AccionDelMotor::UsarAjeno);
        assert_eq!(decidir_motor(ninguno, Cargando), AccionDelMotor::Esperar);
        assert_eq!(
            decidir_motor(ninguno, NoDisponible),
            AccionDelMotor::Arrancar
        );
    }

    #[test]
    fn con_el_mismo_modelo_no_se_toca_nada_y_si_el_proceso_termino_es_un_fallo() {
        let vivo = ServidorPropio::Mismo { vivo: true };
        let muerto = ServidorPropio::Mismo { vivo: false };
        assert_eq!(decidir_motor(vivo, Listo), AccionDelMotor::Usar);
        assert_eq!(decidir_motor(vivo, Cargando), AccionDelMotor::Esperar);
        assert_eq!(decidir_motor(vivo, NoDisponible), AccionDelMotor::Esperar);
        for puerto in [Listo, Cargando, NoDisponible] {
            // Antes se relanzaba en el acto, y un motor que no puede cargar su modelo se
            // relanzaba sin fin.
            assert_eq!(decidir_motor(muerto, puerto), AccionDelMotor::Terminado);
        }
    }

    #[test]
    fn con_otro_modelo_se_cambia_este_como_este_el_puerto() {
        for puerto in [Listo, Cargando, NoDisponible] {
            assert_eq!(
                decidir_motor(ServidorPropio::Otro, puerto),
                AccionDelMotor::Cambiar
            );
        }
    }

    #[test]
    fn el_servidor_propio_se_compara_con_el_modelo_pedido() {
        let a = Path::new("modelos/a.gguf");
        let b = Path::new("modelos/b.gguf");
        assert_eq!(servidor_propio(None, Some(a)), ServidorPropio::Ninguno);
        assert_eq!(
            servidor_propio(Some((a, true)), Some(a)),
            ServidorPropio::Mismo { vivo: true }
        );
        assert_eq!(
            servidor_propio(Some((a, false)), Some(a)),
            ServidorPropio::Mismo { vivo: false }
        );
        assert_eq!(
            servidor_propio(Some((a, true)), Some(b)),
            ServidorPropio::Otro
        );
        assert_eq!(
            servidor_propio(Some((a, true)), None),
            ServidorPropio::Mismo { vivo: true }
        );
    }

    #[test]
    fn la_vram_ocupada_es_la_libre_de_antes_menos_la_de_despues_en_mib() {
        let mib = crate::unidades::BYTES_POR_MIB;
        assert_eq!(vram_ocupada_mib(Some(10 * mib), Some(4 * mib)), Some(6));
        assert_eq!(vram_ocupada_mib(Some(4 * mib), Some(10 * mib)), Some(0));
        assert_eq!(vram_ocupada_mib(None, Some(mib)), None);
        assert_eq!(vram_ocupada_mib(Some(mib), None), None);
    }

    #[test]
    fn el_nombre_del_modelo_es_el_del_fichero_sin_extension() {
        assert_eq!(
            nombre_de_modelo(Path::new("modelos/Devstral-Q4.gguf")).as_deref(),
            Some("Devstral-Q4")
        );
    }

    #[test]
    fn la_medida_registrada_sale_del_registro_y_sin_registro_legible_no_hay() {
        use crate::registro::modelo::{self, pruebas::entrada_de_ejemplo, Registro};
        let carpeta = tempfile::tempdir().unwrap();
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            "[motor]\nmodelo = \"m.gguf\"\n[agente]\nnombre = \"Programator\"\n\
             buzon = \"b.md\"\nplantilla_normas = \"n.md\"\n\
             registro_de_modelos = \"registro.toml\"\n",
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let entrada = entrada_de_ejemplo();
        let terminal = TerminalDeMentira::default();
        let medida_registrada =
            |config: &Config, nombre: &str, tarjeta: &str| -> Option<encaje::MedidaDelBanco> {
                let ruta = carpeta.path().join(format!("{nombre}.gguf"));
                medida_registrada(config, &ruta, tarjeta, &terminal)
            };

        assert_eq!(
            medida_registrada(&config, &entrada.nombre, &entrada.tarjeta),
            None
        );

        let registro = Registro {
            modelo: vec![entrada.clone()],
        };
        modelo::escribir(&carpeta.path().join("registro.toml"), &registro).unwrap();
        let medida = medida_registrada(&config, &entrada.nombre, &entrada.tarjeta).unwrap();
        assert_eq!(medida.capas, 34);
        assert_eq!(medida.vram_ocupada_mib, 13763);

        // El fichero que se carga pesa otra cosa que el que se midió: su medida no vale.
        std::fs::write(
            carpeta.path().join(format!("{}.gguf", entrada.nombre)),
            "uno",
        )
        .unwrap();
        for (pesaba, vale) in [(3, true), (4, false)] {
            let mut con_peso = entrada.clone();
            con_peso.origen = Some(modelo::Origen {
                repositorio: "r".into(),
                fichero: "f.gguf".into(),
                tamano: Some(pesaba),
                partes: None,
            });
            let registro = Registro {
                modelo: vec![con_peso],
            };
            modelo::escribir(&carpeta.path().join("registro.toml"), &registro).unwrap();
            let medida = medida_registrada(&config, &entrada.nombre, &entrada.tarjeta);
            assert_eq!(medida.is_some(), vale, "{pesaba}");
        }

        std::fs::write(carpeta.path().join("registro.toml"), "esto no es toml [").unwrap();
        assert_eq!(
            medida_registrada(&config, &entrada.nombre, &entrada.tarjeta),
            None
        );
    }

    /// Un modelo partido se carga con su primera parte, pero pesa la suma de todas, que es lo que guarda
    /// el registro. Una medida que solo pesara la primera parte no es la suya.
    #[test]
    fn la_medida_de_un_partido_se_compara_con_lo_que_pesan_todas_sus_partes() {
        use crate::registro::modelo::{pruebas::entrada_de_ejemplo, Origen, Registro};
        let carpeta = tempfile::tempdir().unwrap();
        let parte = |numero: u8| carpeta.path().join(format!("m-0000{numero}-of-00003.gguf"));
        for (numero, contenido) in [(1, "uno"), (2, "segunda"), (3, "tercera parte")] {
            std::fs::write(parte(numero), contenido).unwrap();
        }
        let (la_primera, todas) = (3, 3 + 7 + 13);
        for (pesaba, vale) in [(Some(todas), true), (Some(la_primera), false), (None, true)] {
            let mut entrada = entrada_de_ejemplo();
            entrada.nombre = "m".into();
            entrada.origen = Some(Origen {
                repositorio: "r".into(),
                fichero: "m-00001-of-00003.gguf".into(),
                tamano: pesaba,
                partes: None,
            });
            let tarjeta = entrada.tarjeta.clone();
            let registro = Registro {
                modelo: vec![entrada],
            };
            let reparto = RepartoDeMemoria::default();
            let medida = medida_que_vale(registro, &reparto, &parte(1), &tarjeta);
            assert_eq!(medida.is_some(), vale, "{pesaba:?}");
        }
    }

    /// Hasta la 1.7.1 el banco no anotaba el reparto. Quien ya había escrito `"auto"` pudo medir con
    /// expertos en la RAM, así que esa medida no se usa: diría unas capas que sin ellos no caben.
    /// Con el valor de fábrica, que entonces era 0, o con un número, sí.
    #[test]
    fn con_auto_escrito_no_vale_una_medida_que_no_dice_su_reparto() {
        use crate::registro::modelo::{self, pruebas::entrada_de_ejemplo, Registro};
        let carpeta = tempfile::tempdir().unwrap();
        let ruta_registro = carpeta.path().join("registro.toml");
        let mut anotada = entrada_de_ejemplo();
        anotada.reparto = Some(encaje::RepartoMedido::default());
        let mut sin_anotar = entrada_de_ejemplo();
        sin_anotar.reparto = None;
        let hay_medida = |entrada: &modelo::EntradaDeModelo, escrito: &str| {
            let ruta_config = carpeta.path().join("programator.toml");
            let texto = format!(
                "[motor]\nmodelo = \"m.gguf\"\n{escrito}\n[agente]\nnombre = \"Programator\"\n\
                 buzon = \"b.md\"\nplantilla_normas = \"n.md\"\n\
                 registro_de_modelos = \"registro.toml\"\n"
            );
            std::fs::write(&ruta_config, texto).unwrap();
            let config = Config::cargar(&ruta_config).unwrap();
            let registro = Registro {
                modelo: vec![entrada.clone()],
            };
            modelo::escribir(&ruta_registro, &registro).unwrap();
            let terminal = TerminalDeMentira::default();
            {
                let ruta = carpeta.path().join(format!("{}.gguf", entrada.nombre));
                medida_registrada(&config, &ruta, &entrada.tarjeta, &terminal).is_some()
            }
        };
        const AUTO: &str = "expertos_en_cpu = \"auto\"";
        assert!(!hay_medida(&sin_anotar, AUTO));
        assert!(hay_medida(&anotada, AUTO));
        for escrito in ["", "expertos_en_cpu = 0", "expertos_en_cpu = 4"] {
            assert!(hay_medida(&sin_anotar, escrito), "«{escrito}»");
            assert!(hay_medida(&anotada, escrito), "«{escrito}»");
        }
    }

    #[test]
    fn un_registro_ilegible_se_avisa_por_la_salida_de_errores_de_la_terminal_inyectada() {
        use crate::registro::{mensajes, modelo};
        let carpeta = tempfile::tempdir().unwrap();
        let ruta_config = carpeta.path().join("programator.toml");
        std::fs::write(
            &ruta_config,
            "[motor]\nmodelo = \"m.gguf\"\n[agente]\nnombre = \"Programator\"\n\
             buzon = \"b.md\"\nplantilla_normas = \"n.md\"\nregistro_de_modelos = \"registro.toml\"\n",
        )
        .unwrap();
        let config = Config::cargar(&ruta_config).unwrap();
        let ruta_registro = carpeta.path().join("registro.toml");
        std::fs::write(&ruta_registro, "esto no es toml [").unwrap();
        let terminal = TerminalDeMentira::default();

        let medida = medida_registrada(&config, Path::new("Devstral.gguf"), "RTX", &terminal);

        assert_eq!(medida, None);
        let fallo = modelo::leer(&ruta_registro).unwrap_err();
        assert_eq!(
            terminal.capturado(),
            vec![(Flujo::Errores, mensajes::mensaje_registro_ilegible(&fallo))]
        );
    }

    #[test]
    fn la_espera_repite_hasta_que_esta_disponible() {
        let mut intentos = 0;
        let mut reloj = RelojDeMentira::default();
        let listo =
            esperar_hasta_disponible(Duration::from_secs(5), Duration::ZERO, &mut reloj, || {
                intentos += 1;
                Ok((intentos == 3).then_some("listo"))
            })
            .unwrap();

        assert_eq!(listo, Some("listo"));
        assert_eq!(intentos, 3);
    }

    #[test]
    fn la_espera_se_rinde_pasado_el_tope_y_un_fallo_corta_en_el_acto() {
        let mut intentos = 0;
        let mut reloj = RelojDeMentira::default();
        let nunca =
            esperar_hasta_disponible(Duration::ZERO, Duration::from_millis(1), &mut reloj, || {
                intentos += 1;
                Ok(None::<()>)
            })
            .unwrap();
        assert_eq!(nunca, None);
        assert!(intentos >= 1);

        let mut tras_el_fallo = 0;
        let fallo = esperar_hasta_disponible(
            Duration::from_secs(5),
            Duration::ZERO,
            &mut RelojDeMentira::default(),
            || {
                tras_el_fallo += 1;
                Err::<Option<()>, _>(crate::error::Error::Configuracion("caído".into()))
            },
        );
        assert!(fallo.is_err());
        assert_eq!(tras_el_fallo, 1);
    }

    /// El tope se mide con el reloj inyectado y vale hasta el instante en que
    /// se cumple, incluido; pasado, se deja de intentar. Sin dormir de verdad.
    #[test]
    fn la_espera_se_mide_con_el_reloj_inyectado_y_se_rinde_al_pasar_del_tope() {
        let mut intentos = 0;
        let mut reloj = RelojDeMentira::en(Duration::from_secs(100));

        let nunca = esperar_hasta_disponible(
            Duration::from_secs(3),
            Duration::from_secs(1),
            &mut reloj,
            || {
                intentos += 1;
                Ok(None::<()>)
            },
        )
        .unwrap();

        assert_eq!(nunca, None);
        // Intentos en los segundos 0, 1, 2, 3 y 4 de la espera: en el 3 aún no se ha pasado.
        assert_eq!(intentos, 5);
        assert_eq!(reloj.esperas(), 4);
        assert_eq!(reloj.transcurrido(), Duration::from_secs(104));
    }

    /// Lo que tarda en cargar se mide con el reloj inyectado, desde antes del
    /// primer intento, y no con la hora real.
    #[test]
    fn lo_que_tarda_la_carga_se_mide_con_el_reloj_inyectado() {
        let mut intentos = 0;
        let mut reloj = RelojDeMentira::en(Duration::from_secs(100));

        let listo = esperar_midiendo(
            Duration::from_secs(60),
            Duration::from_secs(2),
            &mut reloj,
            || {
                intentos += 1;
                Ok((intentos == 4).then_some("listo"))
            },
        )
        .unwrap();

        assert_eq!(listo, Some(("listo", Duration::from_secs(6))));

        let mut reloj = RelojDeMentira::default();
        let agotado = esperar_midiendo(Duration::ZERO, Duration::from_secs(1), &mut reloj, || {
            Ok(None::<()>)
        })
        .unwrap();
        assert_eq!(agotado, None);
    }

    /// El reparto con que se arranca el motor lleva las
    /// capas que dice la cabecera GGUF del modelo (cuatro en el de juguete), junto a las que van
    /// a la tarjeta y la VRAM libre de antes; de un fichero que no es GGUF, no se saben.
    #[test]
    fn el_reparto_del_arranque_lleva_las_capas_de_la_cabecera_del_modelo() {
        let (_dir, ruta) = crate::motor::gguf::pruebas_apoyo::gguf_de_juguete();
        let resolucion = encaje::Resolucion {
            capas: encaje::CapasPedidas::Fijas(3),
            aviso: String::new(),
            en_cpu: encaje::EnCpu::default(),
        };
        let gpu = hardware::Gpu {
            nombre: "tarjeta de prueba".into(),
            vram_total: 8,
            vram_libre: 5,
        };

        let reparto = reparto_del_arranque(&ruta, resolucion.clone(), Some(&gpu));

        assert_eq!(
            (
                reparto.capas_gpu,
                reparto.vram_libre_antes,
                reparto.capas_del_modelo
            ),
            (encaje::CapasPedidas::Fijas(3), Some(5), Some(4))
        );
        let otro = ruta.with_extension("txt");
        std::fs::write(&otro, b"no es un gguf").unwrap();
        assert_eq!(
            reparto_del_arranque(&otro, resolucion, None).capas_del_modelo,
            None
        );
    }

    #[test]
    fn mensaje_arranque_motor_incluye_el_aviso_de_encaje() {
        let mensaje = mensaje_arranque_motor("40 de 40 capas en GPU");
        assert_eq!(
            mensaje,
            "Arrancando el motor — encaje: 40 de 40 capas en GPU"
        );
    }
}
