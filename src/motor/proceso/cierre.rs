//! Cierre ordenado ante Ctrl+C o una señal de terminar: mata el `llama-server` que arrancó
//! Programator antes de salir y anota en el registro de la sesión qué llegó.
//!
//! Guarda en un registro global el servidor propio vivo y, al llegar la señal, lo mata y espera.

use crate::arbol_de_procesos::Interrupcion;
use crate::error::{Error, Resultado};
use crate::registro_tecnico::eventos::FinDeLaSesion;
use crate::registro_tecnico::{EventoTecnico, RegistroTecnico};
use std::process::Child;
use std::sync::{Arc, Mutex, Weak};

/// Dónde anota el cierre ordenado cómo terminó la sesión. El manejador se instala antes de
/// que exista el registro de la sesión (`sesion.log` necesita la carpeta de trabajo), así que el
/// registro se le entrega después, con [`anotar_el_cierre_en`]. Sin registro entregado, como en el
/// banco, no se anota nada.
type RanuraDelRegistro = Mutex<Option<Arc<dyn RegistroTecnico>>>;

static REGISTRO_DE_LA_SESION: RanuraDelRegistro = Mutex::new(None);

/// Entrega al cierre ordenado el registro de la sesión, para que anote en él cómo terminó.
pub fn anotar_el_cierre_en(registro: Arc<dyn RegistroTecnico>) {
    match REGISTRO_DE_LA_SESION.lock() {
        Ok(mut ranura) => *ranura = Some(registro),
        Err(envenenado) => *envenenado.into_inner() = Some(registro),
    }
}

/// Cómo terminó la sesión, según lo que la interrumpió.
fn fin_por(interrupcion: Interrupcion) -> FinDeLaSesion {
    match interrupcion {
        Interrupcion::CtrlC => FinDeLaSesion::PorCtrlC,
        Interrupcion::SenalDeTerminar => FinDeLaSesion::PorSenalDeTerminar,
        Interrupcion::CierreDeLaTerminal => FinDeLaSesion::PorCierreDeLaTerminal,
        Interrupcion::AvisoDeLaConsola => FinDeLaSesion::PorAvisoDeLaConsola,
    }
}

/// Anota en el registro de `ranura`, si hay uno, que la sesión terminó por `interrupcion`. Recibe
/// la ranura para poder probarla sin tocar la global.
fn anotar_el_fin(ranura: &RanuraDelRegistro, interrupcion: Interrupcion) {
    let registro = match ranura.lock() {
        Ok(guardia) => guardia.clone(),
        Err(envenenado) => envenenado.into_inner().clone(),
    };
    if let Some(registro) = registro {
        registro.anotar(EventoTecnico::SesionTerminada {
            fin: fin_por(interrupcion),
        });
    }
}

/// El hueco donde vive el `Child` mientras dura el servidor: lo comparten `ServidorLocal`, que es
/// su dueño, y el registro global de cierre ordenado, que solo necesita poder alcanzarlo.
pub(super) type Compartido = Arc<Mutex<Option<Child>>>;

/// Qué servidor arrancado por Programator hay que matar si llega un Ctrl+C antes de que
/// `ServidorLocal` se suelte por las buenas.
///
/// Guarda un `Weak`, nunca un `Arc` fuerte, y esa elección es la que hace que la garantía de tipos
/// de este módulo («un servidor que Programator no arrancó, no se toca nunca») siga intacta pase lo
/// que pase con Ctrl+C: un `Arc` fuerte aquí mantendría vivo el `Mutex<Option<Child>>` de un
/// servidor que ya se soltó por las buenas, y si esta ranura conservara una referencia a él después
/// de que `ServidorLocal::drop` ya lo hubiera matado y vaciado, en el mejor de los casos no haría
/// nada (el hueco ya está vacío) pero seguiría habiendo una lectura de estado ajeno a la instancia
/// que lo posee. Con `Weak`, en cuanto el único `Arc` fuerte —el que vive dentro de
/// `ServidorLocal`— se suelta, `upgrade()` empieza a devolver `None` sin que nadie tenga que
/// acordarse de limpiar esta ranura a mano.
///
/// La de Programator es [`REGISTRO_CIERRE`]; las pruebas usan una propia, para que ningún
/// `ServidorLocal::arrancar` de otra prueba en paralelo la pise.
struct RanuraDelCierre(Mutex<Option<Weak<Mutex<Option<Child>>>>>);

impl RanuraDelCierre {
    const fn vacia() -> Self {
        Self(Mutex::new(None))
    }

    /// Apunta la ranura al servidor recién arrancado.
    fn apuntar(&self, compartido: &Compartido) {
        let debil = Arc::downgrade(compartido);
        match self.0.lock() {
            Ok(mut ranura) => *ranura = Some(debil),
            Err(envenenado) => *envenenado.into_inner() = Some(debil),
        }
    }

    /// Lo que ocurre de verdad al recibir Ctrl+C: si la ranura apunta a un servidor que sigue vivo
    /// (no se soltó ya por las buenas), lo mata y espera a que termine.
    fn cerrar(&self) {
        let debil = match self.0.lock() {
            Ok(guardia) => guardia.clone(),
            Err(envenenado) => envenenado.into_inner().clone(),
        };

        let Some(debil) = debil else { return };
        let Some(compartido) = debil.upgrade() else {
            return;
        };

        if let Some(hijo) = tomar_hijo(&compartido) {
            matar_y_esperar(hijo);
        }
    }
}

/// Vive como estático porque el manejador de Ctrl+C (instalado una sola vez, en
/// `registrar_cierre_ordenado`) se registra antes de que exista ningún `ServidorLocal`, y necesita
/// un sitio fijo desde el que alcanzar al que se arranque después, sin que nadie tenga que
/// pasárselo a mano por en medio de código que no tiene por qué saber que existe.
static REGISTRO_CIERRE: RanuraDelCierre = RanuraDelCierre::vacia();

/// Apunta el registro de cierre al servidor recién arrancado. Visible solo dentro de
/// `motor::proceso` a propósito: la única forma de llegar hasta aquí desde fuera es
/// `ServidorLocal::arrancar`, así que un servidor que Programator no arrancó jamás puede acabar en
/// esta ranura.
pub(super) fn registrar_para_cierre_ordenado(compartido: &Compartido) {
    REGISTRO_CIERRE.apuntar(compartido);
}

/// Saca el `Child`, si sigue ahí, del hueco compartido con quien lo posee. Usada tanto por
/// `ServidorLocal::drop` (el camino normal) como por `manejar_cierre_ordenado` (Ctrl+C): sea cual
/// sea el que llegue primero, deja el hueco vacío y el otro no encuentra nada que matar dos veces.
pub(super) fn tomar_hijo(compartido: &Compartido) -> Option<Child> {
    match compartido.lock() {
        Ok(mut guardia) => guardia.take(),
        Err(envenenado) => envenenado.into_inner().take(),
    }
}

/// Mata y espera a `hijo`, con lo que él lanzó (en Windows eso lo hace el Job del servidor). Si ya
/// había muerto por su cuenta, se mata lo que dejó en marcha y se recoge; matarlo a él falla y no
/// importa: el objetivo es no dejarlo huérfano, no que la llamada a `kill` tenga éxito.
pub(super) fn matar_y_esperar(mut hijo: Child) {
    if let Ok(Some(_)) = crate::arbol_de_procesos::recoger_si_termino(&mut hijo) {
        return;
    }
    crate::arbol_de_procesos::matar_con_lo_que_lanzo(&mut hijo);
    let _ = hijo.wait();
}

/// Lo que ocurre de verdad al recibir Ctrl+C: si Programator arrancó un servidor y sigue vivo,
/// lo mata y espera a que termine antes de devolver el control.
///
/// La lógica vive en [`RanuraDelCierre::cerrar`], que se prueba con una ranura propia: así no hace
/// falta disparar una señal real, ni depender de que un proceso solo pueda instalar un manejador
/// de `ctrlc` una vez, ni compartir la ranura global con las demás pruebas.
fn manejar_cierre_ordenado() {
    REGISTRO_CIERRE.cerrar();
}

/// Lo que se hace al recibir Ctrl+C o una señal de terminar, antes de salir: matar el motor propio
/// y anotar qué llegó.
fn cerrar_por(interrupcion: Interrupcion) {
    manejar_cierre_ordenado();
    anotar_el_fin(&REGISTRO_DE_LA_SESION, interrupcion);
}

/// Entrega el cierre ordenado al manejador de Ctrl+C y de las señales de terminar
/// (`arbol_de_procesos::al_interrumpir`), que es uno solo por proceso y también reenvía la
/// interrupción a las órdenes que van en su propio grupo; tras el cierre, Programator sale con el
/// código de la señal que llegó. Una sola vez por proceso: una segunda llamada falla, y es la señal
/// de que algo en el arranque de Programator lo está llamando dos veces.
///
/// **Qué cubre en cada sistema.** En Linux, Ctrl+C, `SIGTERM` (`kill`) y `SIGHUP` (se cerró la
/// terminal), y el registro dice cuál llegó. Contra `kill -9`, que no se puede atender, el motor
/// muere igual por el lanzador ligado (`arbol_de_procesos::ligado`). En Windows, el manejador de
/// la consola de `ctrlc` atiende el aviso que llegue sin decir cuál es (en ctrlc 3.5.2,
/// `src/platform/windows/mod.rs`, `os_handler` no mira el tipo), y el registro lo anota como un
/// aviso de la consola. Matar el proceso desde el Administrador de tareas no manda ningún aviso:
/// termina el proceso directamente, y el motor muere igual porque su Job se cierra con Programator
/// (`arbol_de_procesos`).
pub fn registrar_cierre_ordenado() -> Resultado<()> {
    crate::arbol_de_procesos::al_interrumpir(cerrar_por).map_err(|causa| {
        Error::Configuracion(crate::motor::mensajes::manejador_de_ctrl_c_sin_instalar(
            &causa,
        ))
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::proceso::pruebas::MataAlSoltar;

    /// Cada interrupción deja en el registro entregado la suya; sin registro, nada.
    #[test]
    fn el_cierre_anota_lo_que_llego() {
        let vacia: RanuraDelRegistro = Mutex::new(None);
        anotar_el_fin(&vacia, Interrupcion::CtrlC);

        let registro = Arc::new(crate::registro_tecnico::RegistroDeMentira::default());
        let entregado: Arc<dyn RegistroTecnico> = registro.clone();
        let ranura: RanuraDelRegistro = Mutex::new(Some(entregado));
        for interrupcion in [
            Interrupcion::CtrlC,
            Interrupcion::SenalDeTerminar,
            Interrupcion::CierreDeLaTerminal,
            Interrupcion::AvisoDeLaConsola,
        ] {
            anotar_el_fin(&ranura, interrupcion);
        }

        assert_eq!(
            registro.lineas(),
            vec![
                "- programator I sesión terminada: por Ctrl+C",
                "- programator I sesión terminada: por una señal de terminar (SIGTERM)",
                "- programator I sesión terminada: por el cierre de la terminal (SIGHUP)",
                "- programator I sesión terminada: por un aviso de la consola (Ctrl+C, \
                 Ctrl+Break o su cierre)",
            ]
        );
    }

    // Los tres casos del cierre usan una ranura propia, no `REGISTRO_CIERRE`: esa la apunta
    // cualquier `ServidorLocal::arrancar`, también el de otra prueba que corra en paralelo, y si
    // lo hiciera entre apuntar y cerrar, el cierre mataría el servidor de la otra prueba y no el
    // de esta.
    #[test]
    fn el_cierre_ordenado_distingue_nada_registrado_servidor_ya_suelto_y_servidor_vivo() {
        let ranura = RanuraDelCierre::vacia();

        // Caso 1: nada registrado todavía. No debe entrar en pánico ni fallar.
        ranura.cerrar();

        // Caso 2: un servidor que ya se soltó por las buenas (su `Drop` ya corrió). El `Weak` no
        // puede subir a `Arc`, así que no hay nada que matar.
        {
            let compartido: Compartido = std::sync::Arc::new(std::sync::Mutex::new(None));
            ranura.apuntar(&compartido);
            drop(compartido);

            ranura.cerrar();
        }

        // Caso 3: un servidor de verdad, todavía vivo. Un proceso que tarda treinta segundos vive
        // de sobra para dar tiempo a que el cierre ordenado actúe antes de que termine solo.
        let orden = crate::plataforma::ordenes_de_prueba::tardar_mucho();
        let hijo = std::process::Command::new(&orden[0])
            .args(&orden[1..])
            .spawn()
            .unwrap();
        let pid = hijo.id();
        let _guardia = MataAlSoltar(pid);

        let compartido: Compartido = std::sync::Arc::new(std::sync::Mutex::new(Some(hijo)));
        ranura.apuntar(&compartido);

        ranura.cerrar();

        assert!(
            compartido.lock().unwrap().is_none(),
            "el hueco compartido debía quedar vacío tras el cierre ordenado"
        );
        assert!(
            !crate::plataforma::ordenes_de_prueba::proceso_vive(pid),
            "el proceso registrado debía estar muerto tras el cierre ordenado"
        );
    }
}
