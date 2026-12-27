//! Lo esperado de las comprobaciones `con_la_referencia`: lo que observan sus pruebas con la
//! entrega de referencia del encargo y una semilla al azar.
//!
//! Se hace antes de que corra nada de la entrega, en una carpeta del lugar solo para la
//! referencia, que se suelta al acabar: la entrega no coincide nunca con ella, ni en el disco ni
//! en el tiempo, y lo que deja una no cambia lo que observa la otra. La semilla va en la orden en
//! lugar de [`MARCA_DE_LA_SEMILLA`]; la entrega la puede leer, pero sin resolver el encargo no
//! sabe qué darían las entradas que salen de ella.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use super::{lo_observado, Comprobador, LugarDeEjecucion, Salida};
use crate::banco::ficha::{FichaEncargo, MARCA_DE_LA_SEMILLA};
use crate::banco::mensajes;
use crate::orden_acotada::DesenlaceDeOrden;

/// Detrás del nombre de la entrega en el lugar, el de la carpeta de su referencia.
const SUFIJO_DE_LA_REFERENCIA: &str = "referencia";
/// Los bytes al azar de una semilla: 32 bits, que las pruebas de cualquier lenguaje leen como
/// un entero sin signo.
const BYTES_DE_LA_SEMILLA: usize = 4;

/// Lo que se espera de una comprobación `con_la_referencia`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeLaReferencia {
    /// La orden con la semilla puesta, la misma para la referencia y para la entrega.
    pub orden: String,
    /// Las líneas que observaron sus pruebas con la referencia, sin el prefijo.
    pub esperada: String,
}

/// Una semilla nueva, en decimal.
fn semilla_nueva() -> Result<String, String> {
    let mut bytes = [0u8; BYTES_DE_LA_SEMILLA];
    getrandom::getrandom(&mut bytes)
        .map_err(|fallo| mensajes::motivo_sin_azar_para_la_semilla(&fallo))?;
    Ok(u32::from_le_bytes(bytes).to_string())
}

/// La orden de una comprobación con `semilla` en lugar de [`MARCA_DE_LA_SEMILLA`].
pub(super) fn con_la_semilla(orden: &str, semilla: &str) -> String {
    orden.replace(MARCA_DE_LA_SEMILLA, semilla)
}

/// Lo que esperan las pruebas, sacado de lo que observaron con la referencia: sus líneas, una por
/// renglón. Si la orden no terminó bien o no observó nada, el motivo.
pub(super) fn lo_esperado_de(desenlace: DesenlaceDeOrden) -> Result<String, String> {
    match desenlace {
        DesenlaceDeOrden::Terminada {
            exito: true,
            salida,
            ..
        } => {
            let observado = lo_observado(&salida);
            if observado.is_empty() {
                Err(mensajes::detalle_la_referencia_no_observo_nada(&salida))
            } else {
                Ok(observado.join("\n"))
            }
        }
        DesenlaceDeOrden::Terminada {
            salida, errores, ..
        } => Err(format!("{salida}{errores}")),
        DesenlaceDeOrden::Agotada => Err(mensajes::detalle_la_referencia_se_agoto()),
        DesenlaceDeOrden::Cortada(motivo)
        | DesenlaceDeOrden::NoSePudoEsperar(motivo)
        | DesenlaceDeOrden::SalidaIlegible(motivo)
        | DesenlaceDeOrden::NoSeLanzo(motivo) => Err(motivo),
    }
}

impl<G: LugarDeEjecucion> Comprobador<G> {
    /// Lo esperado de cada comprobación `con_la_referencia` de `ficha`, por su nombre. Lleva la
    /// referencia a su carpeta del lugar, la prepara y la compila como diga la ficha, lanza cada
    /// una de esas comprobaciones con una semilla nueva y suelta la carpeta. Sin ninguna, nada.
    /// El error, ya redactado, es por qué la entrega no se puede evaluar: si la referencia no da
    /// lo esperado, o tarda más que los `segundos_maximos` de la comprobación, el fallo es de la
    /// ficha o del equipo, no del modelo.
    pub(super) fn lo_que_da_la_referencia(
        &mut self,
        ficha: &FichaEncargo,
        carpeta_referencia: Option<&Path>,
        nombre: &str,
    ) -> Result<BTreeMap<String, DeLaReferencia>, String> {
        if !ficha.necesita_la_referencia() {
            return Ok(BTreeMap::new());
        }
        let Some(carpeta) = carpeta_referencia else {
            return Err(mensajes::motivo_sin_carpeta_de_la_referencia());
        };
        let del_lugar = format!("{nombre}-{SUFIJO_DE_LA_REFERENCIA}");
        let dado = self.lanzar_la_referencia(ficha, carpeta, &del_lugar);
        let soltada = self.lugar.soltar_del_todo(&del_lugar);
        // Lo que intentara la referencia no es de la entrega.
        let _de_la_referencia = self.lugar.intentos_de_red();
        soltada.map_err(|motivo| mensajes::motivo_la_referencia_sin_borrar(&motivo))?;
        dado
    }

    fn lanzar_la_referencia(
        &mut self,
        ficha: &FichaEncargo,
        carpeta: &Path,
        del_lugar: &str,
    ) -> Result<BTreeMap<String, DeLaReferencia>, String> {
        let fallo = |paso: &str, detalle: &str| mensajes::motivo_la_referencia_fallo(paso, detalle);
        self.lugar
            .llevar(carpeta, del_lugar)
            .map_err(|motivo| fallo("llevar", &motivo))?;
        if let Some(preparar) = &ficha.preparar {
            if let Some(detalle) = sin_pasar(self.lugar.preparar(del_lugar, &preparar.orden)) {
                return Err(fallo("preparar", &detalle));
            }
        }
        if let Some(compilar) = &ficha.compilar {
            if let Some(detalle) = sin_pasar(self.lugar.ejecutar(del_lugar, &compilar.orden)) {
                return Err(fallo("compilar", &detalle));
            }
        }
        let mut esperadas = BTreeMap::new();
        for comprobacion in ficha.comprobaciones.iter().filter(|c| c.con_la_referencia) {
            let orden = con_la_semilla(&comprobacion.orden, &semilla_nueva()?);
            let observado = self.lugar.observar(del_lugar, &orden);
            if let Some(maximo) = comprobacion
                .segundos_maximos
                .filter(|maximo| observado.duracion > Duration::from_secs(*maximo))
            {
                return Err(mensajes::motivo_la_referencia_demasiado_lenta(
                    &comprobacion.nombre,
                    observado.duracion,
                    maximo,
                ));
            }
            let esperada = lo_esperado_de(observado.desenlace)
                .map_err(|detalle| fallo(&comprobacion.nombre, &detalle))?;
            esperadas.insert(
                comprobacion.nombre.clone(),
                DeLaReferencia { orden, esperada },
            );
        }
        Ok(esperadas)
    }
}

/// Lo que salió de una orden que no pasó; `None` si pasó.
fn sin_pasar(salida: Salida) -> Option<String> {
    match salida {
        Salida::Pasa => None,
        Salida::Falla(detalle) | Salida::NoSePudoEjecutar(detalle) => Some(detalle),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn termina_con(exito: bool, salida: &str) -> DesenlaceDeOrden {
        DesenlaceDeOrden::Terminada {
            exito,
            codigo: Some(if exito { 0 } else { 1 }),
            estado: String::new(),
            salida: salida.into(),
            errores: "err".into(),
        }
    }

    /// La semilla va donde la marca, todas las veces; sin marca, la orden no cambia.
    #[test]
    fn la_semilla_va_donde_la_marca() {
        assert_eq!(
            con_la_semilla("SEMILLA={semilla} lua p.lua x {semilla}", "42"),
            "SEMILLA=42 lua p.lua x 42"
        );
        assert_eq!(con_la_semilla("lua p.lua x", "42"), "lua p.lua x");
    }

    /// Dos semillas seguidas son números distintos.
    #[test]
    fn las_semillas_son_numeros_al_azar() {
        let (a, b) = (semilla_nueva().unwrap(), semilla_nueva().unwrap());
        assert!(a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
        assert_ne!(a, b);
    }

    /// Lo esperado son las líneas observadas, sin el prefijo y sin lo demás; sin ninguna, o si la
    /// orden no terminó bien, el motivo.
    #[test]
    fn lo_esperado_son_las_lineas_observadas() {
        assert_eq!(
            lo_esperado_de(termina_con(true, "x\nOBSERVADO a: 1\nOBSERVADO b: 2 \n")),
            Ok("a: 1\nb: 2".into())
        );
        assert!(lo_esperado_de(termina_con(true, "nada\n")).is_err());
        assert!(lo_esperado_de(termina_con(false, "OBSERVADO a: 1\n")).is_err());
        assert!(lo_esperado_de(DesenlaceDeOrden::Agotada).is_err());
    }
}
