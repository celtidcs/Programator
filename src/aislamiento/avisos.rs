//! El aviso de cada capa del aislamiento que falta, una sola vez por sesión: en la terminal, con su
//! texto entero ([`super::mensajes::aviso_de`]), y en el registro técnico, con su nombre
//! (`EventoTecnico::AislamientoIncompleto`).
//!
//! Lo mismo con cada ruta que no se le pudo dar al código y se saltó ([`super::RutaSaltada`]): una
//! vez por sesión y ruta, en la terminal con la ruta y la causa, y en el registro técnico sin
//! ellas (`EventoTecnico::RutaDelCodigoSaltada`).
//!
//! Una sesión es un proceso de Programator: un banco que pasa varias tandas, o un ciclo que atiende
//! muchos `preparar:`, avisa de cada carencia la primera vez. Lo que se avisó lo guarda
//! [`AvisosDeLaSesion`]; el de la sesión es uno solo para todo el proceso ([`de_la_sesion`]), y las
//! pruebas usan el suyo.

use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

use super::{Carencia, RutaSaltada};
use crate::registro_tecnico::{EventoTecnico, RegistroTecnico};
use crate::terminal::Terminal;

/// Las carencias y las rutas saltadas ya avisadas.
#[derive(Debug, Default)]
pub struct AvisosDeLaSesion {
    avisadas: Mutex<BTreeSet<Carencia>>,
    /// Las rutas saltadas ya avisadas, por su ruta: la misma con otra causa no se repite.
    rutas_avisadas: Mutex<BTreeSet<String>>,
}

/// Lo que guarda `cerrojo`, aunque otro hilo muriera con él cogido: un conjunto de avisados sigue
/// valiendo.
fn cogido<T>(cerrojo: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match cerrojo.lock() {
        Ok(cogido) => cogido,
        Err(envenenado) => envenenado.into_inner(),
    }
}

impl AvisosDeLaSesion {
    /// De `carencias`, las que aún no se habían avisado, en su orden y sin repetir; desde ahora
    /// cuentan como avisadas.
    pub fn nuevas(&self, carencias: &[Carencia]) -> Vec<Carencia> {
        let mut avisadas = cogido(&self.avisadas);
        carencias
            .iter()
            .copied()
            .filter(|carencia| avisadas.insert(*carencia))
            .collect()
    }

    /// Avisa en `terminal` y anota en `registro` cada carencia de `carencias` que aún no se había
    /// avisado en esta sesión.
    pub fn avisar(
        &self,
        carencias: &[Carencia],
        terminal: &dyn Terminal,
        registro: &dyn RegistroTecnico,
    ) {
        self.avisar_con_los_sockets(carencias, &[], terminal, registro);
    }

    /// Lo de [`Self::avisar`], con el aviso de [`Carencia::SocketsSinTapar`] nombrando las
    /// carpetas de `sockets_sin_tapar`; en el registro técnico, solo la carencia.
    pub fn avisar_con_los_sockets(
        &self,
        carencias: &[Carencia],
        sockets_sin_tapar: &[String],
        terminal: &dyn Terminal,
        registro: &dyn RegistroTecnico,
    ) {
        for carencia in self.nuevas(carencias) {
            terminal.avisar(&match carencia {
                Carencia::SocketsSinTapar => {
                    super::mensajes::aviso_de_los_sockets_sin_tapar(sockets_sin_tapar)
                }
                otra => super::mensajes::aviso_de(otra),
            });
            registro.anotar(EventoTecnico::AislamientoIncompleto { carencia });
        }
    }

    /// Avisa en `terminal` y anota en `registro` cada ruta de `saltadas` que aún no se había
    /// avisado en esta sesión.
    pub fn avisar_de_las_rutas(
        &self,
        saltadas: &[RutaSaltada],
        terminal: &dyn Terminal,
        registro: &dyn RegistroTecnico,
    ) {
        let mut avisadas = cogido(&self.rutas_avisadas);
        for saltada in saltadas {
            if avisadas.insert(saltada.ruta().to_string()) {
                terminal.avisar(&super::mensajes::aviso_de_la_ruta_saltada(saltada));
                registro.anotar(EventoTecnico::RutaDelCodigoSaltada);
            }
        }
    }
}

/// A quién se avisa de lo que falta: con qué avisos de la sesión, por qué terminal y en qué
/// registro técnico.
#[derive(Clone, Copy)]
pub struct Avisador<'a> {
    pub avisos: &'a AvisosDeLaSesion,
    pub terminal: &'a dyn Terminal,
    pub registro: &'a dyn RegistroTecnico,
}

impl Avisador<'_> {
    /// Avisa de cada carencia de `carencias` que aún no se había avisado
    /// ([`AvisosDeLaSesion::avisar`]).
    pub fn avisar(&self, carencias: &[Carencia]) {
        self.avisos.avisar(carencias, self.terminal, self.registro);
    }

    /// Avisa de cada carencia de `carencias` que aún no se había avisado, con las carpetas de
    /// `sockets_sin_tapar` en la de los sockets ([`AvisosDeLaSesion::avisar_con_los_sockets`]).
    pub fn avisar_con_los_sockets(&self, carencias: &[Carencia], sockets_sin_tapar: &[String]) {
        self.avisos.avisar_con_los_sockets(
            carencias,
            sockets_sin_tapar,
            self.terminal,
            self.registro,
        );
    }

    /// Avisa de cada ruta de `saltadas` que aún no se había avisado
    /// ([`AvisosDeLaSesion::avisar_de_las_rutas`]).
    pub fn avisar_de_las_rutas(&self, saltadas: &[RutaSaltada]) {
        self.avisos
            .avisar_de_las_rutas(saltadas, self.terminal, self.registro);
    }
}

/// Los avisos de esta sesión: uno para todo el proceso.
pub fn de_la_sesion() -> &'static AvisosDeLaSesion {
    static DE_LA_SESION: LazyLock<AvisosDeLaSesion> = LazyLock::new(AvisosDeLaSesion::default);
    &DE_LA_SESION
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::registro_tecnico::RegistroDeMentira;
    use crate::terminal::TerminalDeMentira;

    /// Cada carencia se avisa la primera vez, en la terminal y en el registro, y después no.
    #[test]
    fn cada_carencia_se_avisa_una_vez() {
        let avisos = AvisosDeLaSesion::default();
        let terminal = TerminalDeMentira::default();
        let registro = RegistroDeMentira::default();

        avisos.avisar(
            &[
                Carencia::SinLandlock,
                Carencia::SinTapas,
                Carencia::SinLandlock,
            ],
            &terminal,
            &registro,
        );
        avisos.avisar(&[Carencia::SinTapas], &terminal, &registro);
        avisos.avisar(&[Carencia::SinTrabajo], &terminal, &registro);

        let en_la_terminal = terminal.avisos();
        assert_eq!(en_la_terminal.len(), 3, "{en_la_terminal:?}");
        assert_eq!(
            en_la_terminal[0],
            super::super::mensajes::aviso_de(Carencia::SinLandlock)
        );
        let lineas = registro.lineas();
        assert_eq!(lineas.len(), 3, "{lineas:?}");
        assert!(lineas[1].contains("sin-tapas"), "{lineas:?}");
        assert!(lineas[2].contains("sin-job"), "{lineas:?}");
    }

    /// El aviso de los sockets sin tapar nombra sus carpetas en la terminal, no en el registro, y
    /// los demás avisos no cambian.
    #[test]
    fn el_aviso_de_los_sockets_sin_tapar_nombra_las_carpetas_solo_en_la_terminal() {
        let avisos = AvisosDeLaSesion::default();
        let terminal = TerminalDeMentira::default();
        let registro = RegistroDeMentira::default();

        avisos.avisar_con_los_sockets(
            &[Carencia::SinLandlock, Carencia::SocketsSinTapar],
            &["/run".to_string()],
            &terminal,
            &registro,
        );

        let en_la_terminal = terminal.avisos();
        assert_eq!(
            en_la_terminal,
            [
                super::super::mensajes::aviso_de(Carencia::SinLandlock),
                super::super::mensajes::aviso_de_los_sockets_sin_tapar(&["/run".to_string()]),
            ]
        );
        let lineas = registro.lineas();
        assert!(lineas[1].contains("sockets-sin-tapar"), "{lineas:?}");
        assert!(!lineas[1].contains("/run"), "{lineas:?}");
    }

    /// Cada ruta saltada se avisa la primera vez, con su ruta en la terminal y sin ella en el
    /// registro; la misma ruta con otra causa, no.
    #[test]
    fn cada_ruta_saltada_se_avisa_una_vez() {
        let avisos = AvisosDeLaSesion::default();
        let terminal = TerminalDeMentira::default();
        let registro = RegistroDeMentira::default();
        let saltada =
            |ruta: &str, causa: &str| RutaSaltada::nueva(std::path::Path::new(ruta), causa);

        avisos.avisar_de_las_rutas(
            &[
                saltada("/a", "uno"),
                saltada("/b", "dos"),
                saltada("/a", "otra"),
            ],
            &terminal,
            &registro,
        );
        avisos.avisar_de_las_rutas(&[saltada("/b", "dos")], &terminal, &registro);

        let en_la_terminal = terminal.avisos();
        assert_eq!(en_la_terminal.len(), 2, "{en_la_terminal:?}");
        assert!(en_la_terminal[0].contains("«/a»") && en_la_terminal[0].contains("uno"));
        assert!(en_la_terminal[1].contains("«/b»"));
        let lineas = registro.lineas();
        assert_eq!(lineas.len(), 2, "{lineas:?}");
        assert!(lineas
            .iter()
            .all(|linea| !linea.contains("/a") && !linea.contains("/b")));
    }

    #[test]
    fn la_de_la_sesion_es_siempre_la_misma() {
        assert!(std::ptr::eq(de_la_sesion(), de_la_sesion()));
    }
}
