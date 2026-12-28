//! La puesta al día del motor: qué hacer cuando hay una compilación de llama.cpp comprobada con
//! Programator más nueva que la instalada.
//!
//! Este módulo solo decide, con lo que le dan: el modo de `[actualizaciones] motor`, el motor
//! instalado, la lista de compilaciones comprobadas, las compilaciones ya descargadas y las
//! rechazadas. Traer la lista, descargar, adoptar y volver atrás es de sus submódulos.
//!
//! Dos reglas no se negocian: solo cambia un motor que instaló Programator (con su ficha y en la
//! carpeta de las herramientas), y nunca con la sesión en marcha: lo descargado se adopta al
//! arrancar la vez siguiente, antes de lanzar el motor, y solo si pasa la comprobación del motor
//! en este equipo.

pub mod adopcion;
pub mod cambio;
pub mod carpetas;
mod cuenta_en_disco;
pub mod descarga;
mod ficheros_del_motor;
mod incompletas;
pub mod lista_remota;
pub mod mensajes;
pub mod rechazadas;
pub mod segundo_plano;
pub mod sin_arrancar;
pub mod sin_ejecutable;
pub mod turno;

#[cfg(test)]
mod pruebas_de_los_estados;

use super::compilacion::{ListaDeCompatibles, NumeroDeCompilacion, Variante, VersionDeProgramator};
use super::comprobacion::{CausaDelFallo, Comprobacion};
use super::ficha::FichaDelMotor;
use crate::config::ModoDelMotor;

/// El motor que hay instalado, según quién lo puso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotorInstalado {
    /// Lo instaló Programator o sus guiones: está en la carpeta de las herramientas con su ficha.
    DeProgramator(FichaDelMotor),
    /// Lo puso la persona: sin ficha, o `[motor] binario` apunta fuera de la carpeta de las
    /// herramientas. Su compilación, si la dice.
    AMano(Option<NumeroDeCompilacion>),
}

impl MotorInstalado {
    /// La compilación que usa, si se sabe.
    pub fn compilacion(&self) -> Option<NumeroDeCompilacion> {
        match self {
            MotorInstalado::DeProgramator(ficha) => Some(ficha.compilacion()),
            MotorInstalado::AMano(compilacion) => *compilacion,
        }
    }
}

/// Por qué no se hace nada con la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PorQueNada {
    /// `[actualizaciones] motor = "nunca"`.
    Desactivada,
    /// La lista no trae ninguna compilación para esta versión de Programator y esta variante.
    SinCompilacionParaEstaVersion,
    /// La instalada es la más nueva comprobada, o más nueva aún.
    AlDia,
    /// No se sabe qué compilación es el motor puesto a mano.
    CompilacionDesconocida,
    /// La más nueva ya se probó en este equipo y no pasó la comprobación.
    YaRechazada,
}

/// Por qué solo se avisa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PorQueSoloAvisa {
    /// `[actualizaciones] motor = "avisar"`.
    ModoAvisar,
    /// El motor lo puso la persona: Programator no lo cambia.
    MotorAMano,
}

/// Lo que se hace con la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueHacer {
    Nada(PorQueNada),
    /// Decir que hay una compilación comprobada más nueva y cómo ponerla.
    Avisar {
        nueva: NumeroDeCompilacion,
        por: PorQueSoloAvisa,
    },
    /// Descargarla en segundo plano.
    Descargar {
        nueva: NumeroDeCompilacion,
    },
    /// Ya está descargada: se adopta al arrancar la vez siguiente.
    AdoptarAlArrancar {
        nueva: NumeroDeCompilacion,
    },
    /// Ya está descargada, pero se eligió para otra versión MAYOR.MENOR de Programator: se anota
    /// en su ficha que esta también la elige, sin bajarla, y se adopta al arrancar la vez
    /// siguiente.
    ElegirLaDescargada {
        nueva: NumeroDeCompilacion,
    },
}

/// Lo que se sabe del equipo para decidir.
#[derive(Debug, Clone, Copy)]
pub struct Situacion<'a> {
    pub modo: ModoDelMotor,
    /// La versión de Programator que se ejecuta.
    pub programator: VersionDeProgramator,
    pub instalado: &'a MotorInstalado,
    /// La variante de este sistema, para el motor puesto a mano, que no la dice.
    pub variante_del_sistema: Variante,
    /// Las fichas de las compilaciones descargadas y completas que esperan a adoptarse.
    pub descargadas: &'a [FichaDelMotor],
    /// Las que ya no pasaron la comprobación en este equipo.
    pub rechazadas: &'a [NumeroDeCompilacion],
}

/// Qué hacer con `lista`, la de compilaciones comprobadas que publica el repositorio. Lo que dice
/// es lo que hace el arranque siguiente: si ya hay una descarga que adoptará
/// ([`adoptar_al_arrancar`]), se dice esa, salvo que la lista lleve a bajar una más nueva, que
/// es la que adoptará entonces.
pub fn decidir(situacion: &Situacion, lista: &ListaDeCompatibles) -> QueHacer {
    if situacion.modo == ModoDelMotor::Nunca {
        return QueHacer::Nada(PorQueNada::Desactivada);
    }
    match (
        la_que_adoptara(situacion),
        lo_que_dice_la_lista(situacion, lista),
    ) {
        (
            Some(pendiente),
            que @ (QueHacer::Descargar { nueva } | QueHacer::ElegirLaDescargada { nueva }),
        ) if nueva > pendiente => que,
        (Some(pendiente), _) => QueHacer::AdoptarAlArrancar { nueva: pendiente },
        (None, que) => que,
    }
}

/// La descarga que adoptará el arranque siguiente con lo que hay ahora ([`adoptar_al_arrancar`]),
/// si no se baja nada más: la que se dice cuando la de la lista no se puede bajar.
pub fn la_que_adoptara(situacion: &Situacion) -> Option<NumeroDeCompilacion> {
    adoptar_al_arrancar(
        situacion.modo,
        situacion.programator,
        situacion.instalado,
        situacion.descargadas,
        situacion.rechazadas,
    )
}

/// Lo que dice la lista, sin contar con la descarga que adoptará el arranque.
fn lo_que_dice_la_lista(situacion: &Situacion, lista: &ListaDeCompatibles) -> QueHacer {
    let variante = match situacion.instalado {
        MotorInstalado::DeProgramator(ficha) => ficha.variante(),
        MotorInstalado::AMano(_) => situacion.variante_del_sistema,
    };
    let Some(nueva) = lista
        .la_mas_nueva_para(situacion.programator, variante)
        .map(|compilacion| compilacion.version())
    else {
        return QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion);
    };
    let Some(usa) = situacion.instalado.compilacion() else {
        return QueHacer::Nada(PorQueNada::CompilacionDesconocida);
    };
    if nueva <= usa {
        return QueHacer::Nada(PorQueNada::AlDia);
    }
    if situacion.rechazadas.contains(&nueva) {
        return QueHacer::Nada(PorQueNada::YaRechazada);
    }
    if matches!(situacion.instalado, MotorInstalado::AMano(_)) {
        return QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::MotorAMano,
        };
    }
    if situacion.modo == ModoDelMotor::Avisar {
        return QueHacer::Avisar {
            nueva,
            por: PorQueSoloAvisa::ModoAvisar,
        };
    }
    // Si `nueva` ya está bajada, la descarga no la vuelve a bajar: solo la elige para esta serie.
    let ya_bajada = situacion
        .descargadas
        .iter()
        .any(|descargada| descargada.compilacion() == nueva && descargada.variante() == variante);
    if ya_bajada {
        return QueHacer::ElegirLaDescargada { nueva };
    }
    QueHacer::Descargar { nueva }
}

/// Si `lista` ofrece a esta versión de Programator la compilación descargada de `ficha`: la trae,
/// comprobada con su serie y con un paquete de su variante. Al leer la lista del repositorio, la
/// que no ofrece a esta versión ni a ninguna serie de su ficha se borra
/// ([`que_hacer_con_la_pendiente`]), para que no se adopte una compilación que se ha quitado de ella.
pub fn la_lista_la_ofrece(
    lista: &ListaDeCompatibles,
    programator: VersionDeProgramator,
    ficha: &FichaDelMotor,
) -> bool {
    lista
        .compilacion(ficha.compilacion())
        .is_some_and(|compilacion| {
            compilacion.comprobada_con_la_serie_de(programator)
                && !compilacion.paquetes_de(ficha.variante()).is_empty()
        })
}

/// Qué se hace con una descarga pendiente al leer la lista del repositorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueHacerConLaPendiente {
    /// La lista la ofrece a esta versión, o a la serie para la que se eligió, que no es esta: se
    /// queda como está.
    Dejarla,
    /// La lista ya no la ofrece a esta versión, pero sí a otra serie de su ficha: se queda para
    /// esa, y se quita de su ficha la serie de esta versión, que ya no la adoptará.
    QuitarleEstaSerie,
    /// La lista no la ofrece ni a esta versión ni a ninguna serie de su ficha: se borra.
    Borrarla,
}

/// Qué hacer con la descarga pendiente de `ficha`, con `lista`, la del repositorio, en la versión
/// `programator`: una compilación que la lista ya no da no se adopta, y una que da a otra serie de
/// su ficha se guarda para ella, para no tener que bajarla otra vez si se vuelve a esa versión.
pub fn que_hacer_con_la_pendiente(
    lista: &ListaDeCompatibles,
    programator: VersionDeProgramator,
    ficha: &FichaDelMotor,
) -> QueHacerConLaPendiente {
    if la_lista_la_ofrece(lista, programator, ficha) {
        return QueHacerConLaPendiente::Dejarla;
    }
    let para_otra_serie = ficha.series().into_iter().any(|serie| {
        !serie.misma_serie_que(programator) && la_lista_la_ofrece(lista, serie, ficha)
    });
    match (para_otra_serie, ficha.elegida_para_la_serie_de(programator)) {
        (false, _) => QueHacerConLaPendiente::Borrarla,
        (true, true) => QueHacerConLaPendiente::QuitarleEstaSerie,
        (true, false) => QueHacerConLaPendiente::Dejarla,
    }
}

/// La compilación descargada que se adopta al arrancar, antes de lanzar el motor: la más nueva de
/// `descargadas` que toca; `None` si no toca ninguna: modo distinto de automático, motor puesto a
/// mano, nada descargado, o descargas de otra variante, no elegidas para esta versión MAYOR.MENOR
/// de Programator, no más nuevas que la instalada o ya rechazadas en este equipo.
pub fn adoptar_al_arrancar(
    modo: ModoDelMotor,
    programator: VersionDeProgramator,
    instalado: &MotorInstalado,
    descargadas: &[FichaDelMotor],
    rechazadas: &[NumeroDeCompilacion],
) -> Option<NumeroDeCompilacion> {
    if modo != ModoDelMotor::Automatico {
        return None;
    }
    let MotorInstalado::DeProgramator(ficha) = instalado else {
        return None;
    };
    descargadas
        .iter()
        .filter(|descargada| {
            descargada.elegida_para_la_serie_de(programator)
                && descargada.variante() == ficha.variante()
                && descargada.compilacion() > ficha.compilacion()
                && !rechazadas.contains(&descargada.compilacion())
        })
        .map(FichaDelMotor::compilacion)
        .max()
}

/// Lo que dice la comprobación de una compilación descargada sobre adoptarla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veredicto {
    /// Pasó: se adopta.
    Adoptar,
    /// Falló por algo del motor: se rechaza para siempre.
    Rechazar(CausaDelFallo),
    /// No se pudo comprobar, o falló por algo del equipo: se vuelve a probar al arrancar otra vez.
    SinComprobar,
}

/// El veredicto de `comprobacion`, `None` si no se pudo ni empezar. Solo rechaza un fallo que es
/// del motor ([`es_del_motor`]); uno del equipo deja la compilación pendiente.
pub fn veredicto(comprobacion: Option<&Comprobacion>) -> Veredicto {
    match comprobacion.map(Comprobacion::fallo) {
        None => Veredicto::SinComprobar,
        Some(None) => Veredicto::Adoptar,
        Some(Some((_, causa))) if es_del_motor(causa) => Veredicto::Rechazar(causa),
        Some(Some(_)) => Veredicto::SinComprobar,
    }
}

/// Si un fallo de la comprobación es del motor y no del equipo. Del equipo son otro servidor en
/// el puerto, una tarjeta que no se ve, que puede ser del controlador, un motor que no termina de cargar a tiempo y uno que ni se lanza o se cierra sin
/// decir una causa reconocible, que es como termina con la tarjeta ocupada o sin memoria. Del
/// motor es todo lo que dice o hace distinto de lo que espera Programator.
pub fn es_del_motor(causa: CausaDelFallo) -> bool {
    match causa {
        CausaDelFallo::PuertoOcupado
        | CausaDelFallo::NoVeLaTarjeta
        | CausaDelFallo::NoQuedaListo
        | CausaDelFallo::NoArranca => false,
        CausaDelFallo::OpcionRechazada
        | CausaDelFallo::ArquitecturaDesconocida
        | CausaDelFallo::PreTokenizadorDesconocido
        | CausaDelFallo::TokenizacionFallida
        | CausaDelFallo::VentanaDistinta
        | CausaDelFallo::FormaDeRespuestaDistinta
        | CausaDelFallo::ErrorSinTipoConocido
        | CausaDelFallo::LineasDelRegistroAusentes => true,
    }
}

/// Cuántas comprobaciones seguidas puede terminar en [`CausaDelFallo::NoArranca`] una compilación
/// descargada, con el modelo de la persona presente, antes de contarlo como fallo del motor y
/// rechazarla. Una vez suelta puede ser del equipo (la tarjeta ocupada por otro programa o sin
/// memoria en ese arranque) y se deja para el siguiente; pero si la misma compilación no arranca
/// nunca, probarla en cada arranque para siempre es justo lo que la puesta al día no hace con una
/// compilación que no pasa: no la vuelve a intentar. El tres se fijó en la 1.6.0, sin medirlo:
/// pocas para no repetir sin fin, y más de una para no castigar un arranque con la tarjeta ocupada.
pub const VECES_SIN_ARRANCAR_PARA_RECHAZAR: u32 = 3;

/// Las comprobaciones seguidas en que una compilación descargada no arrancó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinArrancar {
    pub compilacion: NumeroDeCompilacion,
    pub veces: u32,
}

/// Lo que se decide al comprobar una compilación descargada, con la cuenta de las veces seguidas
/// que no arrancó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VeredictoDeLaAdopcion {
    pub veredicto: Veredicto,
    /// La cuenta que queda guardada; `None` la borra.
    pub sin_arrancar: Option<SinArrancar>,
}

/// El veredicto de la comprobación de `nueva` en la adopción, con `cuenta`, la de las veces
/// seguidas que no arrancó hasta ahora.
///
/// Es [`veredicto`], salvo que la comprobación termine en [`CausaDelFallo::NoArranca`]: esa suma
/// una vez y, a las [`VECES_SIN_ARRANCAR_PARA_RECHAZAR`], rechaza la compilación como un fallo
/// del motor. Las demás causas del equipo, y no poder ni empezar, ni suman ni borran la cuenta. La
/// cuenta de otra compilación no vale para `nueva`: empieza de cero. Adoptar o rechazar la borra.
pub fn veredicto_de_la_adopcion(
    nueva: NumeroDeCompilacion,
    comprobacion: Option<&Comprobacion>,
    cuenta: Option<SinArrancar>,
) -> VeredictoDeLaAdopcion {
    let previa = cuenta.filter(|cuenta| cuenta.compilacion == nueva);
    let comun = veredicto(comprobacion);
    if comun != Veredicto::SinComprobar {
        return VeredictoDeLaAdopcion {
            veredicto: comun,
            sin_arrancar: None,
        };
    }
    let no_arranco = comprobacion
        .and_then(Comprobacion::fallo)
        .is_some_and(|(_, causa)| causa == CausaDelFallo::NoArranca);
    if !no_arranco {
        return VeredictoDeLaAdopcion {
            veredicto: comun,
            sin_arrancar: previa,
        };
    }
    let veces = previa.map_or(0, |cuenta| cuenta.veces).saturating_add(1);
    if veces >= VECES_SIN_ARRANCAR_PARA_RECHAZAR {
        return VeredictoDeLaAdopcion {
            veredicto: Veredicto::Rechazar(CausaDelFallo::NoArranca),
            sin_arrancar: None,
        };
    }
    VeredictoDeLaAdopcion {
        veredicto: comun,
        sin_arrancar: Some(SinArrancar {
            compilacion: nueva,
            veces,
        }),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::motor::comprobacion::{Estado, Punto};

    /// Una comprobación que falla en el punto de salud con `causa`.
    fn fallida(causa: CausaDelFallo) -> Comprobacion {
        Comprobacion {
            puntos: vec![
                (Punto::Opciones, Estado::Bien),
                (Punto::Salud, Estado::Falla(causa)),
            ],
        }
    }

    #[test]
    fn solo_un_fallo_del_motor_rechaza_la_compilacion() {
        let bien = Comprobacion {
            puntos: Punto::TODOS.iter().map(|p| (*p, Estado::Bien)).collect(),
        };
        assert_eq!(veredicto(Some(&bien)), Veredicto::Adoptar);
        assert_eq!(veredicto(None), Veredicto::SinComprobar);
        for causa in [
            CausaDelFallo::PuertoOcupado,
            CausaDelFallo::NoVeLaTarjeta,
            CausaDelFallo::NoQuedaListo,
            CausaDelFallo::NoArranca,
        ] {
            assert_eq!(
                veredicto(Some(&fallida(causa))),
                Veredicto::SinComprobar,
                "{causa:?} es del equipo"
            );
        }
        for causa in [
            CausaDelFallo::OpcionRechazada,
            CausaDelFallo::ArquitecturaDesconocida,
            CausaDelFallo::PreTokenizadorDesconocido,
            CausaDelFallo::TokenizacionFallida,
            CausaDelFallo::VentanaDistinta,
            CausaDelFallo::FormaDeRespuestaDistinta,
            CausaDelFallo::ErrorSinTipoConocido,
            CausaDelFallo::LineasDelRegistroAusentes,
        ] {
            assert_eq!(
                veredicto(Some(&fallida(causa))),
                Veredicto::Rechazar(causa),
                "{causa:?} es del motor"
            );
        }
    }

    /// La cuenta de las comprobaciones seguidas en que la compilación descargada no arranca: suma
    /// con cada `NoArranca`, rechaza a la tercera y vuelve a cero con otra compilación.
    #[test]
    fn tres_no_arranca_seguidos_rechazan_la_compilacion() {
        let no_arranca = fallida(CausaDelFallo::NoArranca);
        let cuenta = |compilacion: &str, veces| {
            Some(SinArrancar {
                compilacion: b(compilacion),
                veces,
            })
        };
        let primera = veredicto_de_la_adopcion(b("b200"), Some(&no_arranca), None);
        assert_eq!(
            primera,
            VeredictoDeLaAdopcion {
                veredicto: Veredicto::SinComprobar,
                sin_arrancar: cuenta("b200", 1),
            }
        );
        let segunda = veredicto_de_la_adopcion(b("b200"), Some(&no_arranca), primera.sin_arrancar);
        assert_eq!(segunda.veredicto, Veredicto::SinComprobar);
        assert_eq!(segunda.sin_arrancar, cuenta("b200", 2));
        let tercera = veredicto_de_la_adopcion(b("b200"), Some(&no_arranca), segunda.sin_arrancar);
        assert_eq!(
            tercera,
            VeredictoDeLaAdopcion {
                veredicto: Veredicto::Rechazar(CausaDelFallo::NoArranca),
                sin_arrancar: None,
            }
        );
        assert_eq!(VECES_SIN_ARRANCAR_PARA_RECHAZAR, 3);

        // La cuenta de otra compilación no vale: la b300 empieza de cero.
        assert_eq!(
            veredicto_de_la_adopcion(b("b300"), Some(&no_arranca), cuenta("b200", 2)),
            VeredictoDeLaAdopcion {
                veredicto: Veredicto::SinComprobar,
                sin_arrancar: cuenta("b300", 1),
            }
        );
    }

    /// Las demás causas del equipo, y no poder ni empezar, ni suman ni borran la cuenta (salvo la
    /// de otra compilación, que no vale); adoptar o rechazar por otra causa la borran.
    #[test]
    fn las_causas_del_equipo_no_suman_y_adoptar_o_rechazar_borran_la_cuenta() {
        let dos = Some(SinArrancar {
            compilacion: b("b200"),
            veces: 2,
        });
        for comprobacion in [
            None,
            Some(fallida(CausaDelFallo::PuertoOcupado)),
            Some(fallida(CausaDelFallo::NoQuedaListo)),
        ] {
            assert_eq!(
                veredicto_de_la_adopcion(b("b200"), comprobacion.as_ref(), dos),
                VeredictoDeLaAdopcion {
                    veredicto: Veredicto::SinComprobar,
                    sin_arrancar: dos,
                },
                "{comprobacion:?}"
            );
            assert_eq!(
                veredicto_de_la_adopcion(b("b300"), comprobacion.as_ref(), dos).sin_arrancar,
                None,
                "{comprobacion:?}"
            );
        }
        let bien = Comprobacion {
            puntos: Punto::TODOS.iter().map(|p| (*p, Estado::Bien)).collect(),
        };
        assert_eq!(
            veredicto_de_la_adopcion(b("b200"), Some(&bien), dos),
            VeredictoDeLaAdopcion {
                veredicto: Veredicto::Adoptar,
                sin_arrancar: None,
            }
        );
        let del_motor = fallida(CausaDelFallo::OpcionRechazada);
        assert_eq!(
            veredicto_de_la_adopcion(b("b200"), Some(&del_motor), dos),
            VeredictoDeLaAdopcion {
                veredicto: Veredicto::Rechazar(CausaDelFallo::OpcionRechazada),
                sin_arrancar: None,
            }
        );
    }

    const HUELLA: &str = "525111b022813aca68e8a16dfdb95b26f113dc232348bcab621211dff73efaf3";

    fn b(numero: &str) -> NumeroDeCompilacion {
        NumeroDeCompilacion::desde_texto(numero).unwrap()
    }

    fn version(texto: &str) -> VersionDeProgramator {
        VersionDeProgramator::desde_texto(texto).unwrap()
    }

    /// Una lista con la de fábrica b100 (1.5.0) y la b200, comprobada con la 1.6.0, de las dos
    /// variantes; y la b300, de la 1.6.0, solo para Linux.
    fn lista() -> ListaDeCompatibles {
        let entrada = |version: &str, programator: &str, variantes: &[&str]| {
            let mut texto = format!(
                "[[compilacion]]\nversion = \"{version}\"\nfecha = \"2026-12-01\"\n\
                 programator = \"{programator}\"\narquitecturas = [\"llama\"]\n\
                 pre_tokenizadores = [\"qwen2\"]\n"
            );
            for variante in variantes {
                texto.push_str(&format!(
                    "[[compilacion.paquete]]\nvariante = \"{variante}\"\nnombre = \"p.zip\"\n\
                     sha256 = \"{HUELLA}\"\nbytes = 1\n"
                ));
            }
            texto
        };
        let las_dos = ["windows-cuda-12.4-x64", "linux-cuda-12.8-x64"];
        ListaDeCompatibles::leer(&format!(
            "fabrica = \"b100\"\n{}\n{}\n{}",
            entrada("b100", "1.5.0", &las_dos),
            entrada("b200", "1.6.0", &las_dos),
            entrada("b300", "1.6.0", &["linux-cuda-12.8-x64"]),
        ))
        .unwrap()
    }

    fn de_programator(compilacion: &str) -> MotorInstalado {
        MotorInstalado::DeProgramator(FichaDelMotor::nueva(
            b(compilacion),
            Variante::WindowsCuda124X64,
        ))
    }

    /// La ficha de la compilación `numero` bajada por la puesta al día para `programator`.
    fn bajada(numero: &str, variante: Variante, programator: &str) -> FichaDelMotor {
        FichaDelMotor::nueva(b(numero), variante).para_programator(programator)
    }

    fn situacion<'a>(
        modo: ModoDelMotor,
        instalado: &'a MotorInstalado,
        rechazadas: &'a [NumeroDeCompilacion],
    ) -> Situacion<'a> {
        Situacion {
            modo,
            programator: version("1.6.1"),
            instalado,
            variante_del_sistema: Variante::WindowsCuda124X64,
            descargadas: &[],
            rechazadas,
        }
    }

    /// La tabla entera: cada fila es un caso y lo que se decide.
    #[test]
    fn la_tabla_de_decisiones_con_la_lista() {
        use ModoDelMotor::{Automatico, Avisar, Nunca};
        let de_fabrica = de_programator("b100");
        let al_dia = de_programator("b200");
        let mas_nuevo = de_programator("b250");
        let a_mano = MotorInstalado::AMano(Some(b("b100")));
        let a_mano_sin_saber = MotorInstalado::AMano(None);
        let rechazada = [b("b200")];
        let lista = lista();
        let b200_bajada = bajada("b200", Variante::WindowsCuda124X64, "1.6.0");
        let b150_bajada = bajada("b150", Variante::WindowsCuda124X64, "1.6.0");
        let casos: [(&str, Situacion, QueHacer); 10] = [
            (
                "nunca",
                situacion(Nunca, &de_fabrica, &[]),
                QueHacer::Nada(PorQueNada::Desactivada),
            ),
            (
                "automático con una más nueva",
                situacion(Automatico, &de_fabrica, &[]),
                QueHacer::Descargar { nueva: b("b200") },
            ),
            (
                "automático ya descargada",
                Situacion {
                    descargadas: std::slice::from_ref(&b200_bajada),
                    ..situacion(Automatico, &de_fabrica, &[])
                },
                QueHacer::AdoptarAlArrancar { nueva: b("b200") },
            ),
            (
                "automático con otra descargada",
                Situacion {
                    descargadas: std::slice::from_ref(&b150_bajada),
                    ..situacion(Automatico, &de_fabrica, &[])
                },
                QueHacer::Descargar { nueva: b("b200") },
            ),
            (
                "avisar",
                situacion(Avisar, &de_fabrica, &[]),
                QueHacer::Avisar {
                    nueva: b("b200"),
                    por: PorQueSoloAvisa::ModoAvisar,
                },
            ),
            (
                "a mano",
                situacion(Automatico, &a_mano, &[]),
                QueHacer::Avisar {
                    nueva: b("b200"),
                    por: PorQueSoloAvisa::MotorAMano,
                },
            ),
            (
                "a mano sin saber cuál",
                situacion(Automatico, &a_mano_sin_saber, &[]),
                QueHacer::Nada(PorQueNada::CompilacionDesconocida),
            ),
            (
                "al día",
                situacion(Automatico, &al_dia, &[]),
                QueHacer::Nada(PorQueNada::AlDia),
            ),
            (
                "más nuevo que la lista",
                situacion(Automatico, &mas_nuevo, &[]),
                QueHacer::Nada(PorQueNada::AlDia),
            ),
            (
                "ya rechazada",
                situacion(Automatico, &de_fabrica, &rechazada),
                QueHacer::Nada(PorQueNada::YaRechazada),
            ),
        ];
        for (nombre, caso, esperado) in casos {
            assert_eq!(decidir(&caso, &lista), esperado, "{nombre}");
        }
    }

    /// La variante y la versión deciden qué compilación de la lista vale.
    #[test]
    fn la_compilacion_sale_de_la_variante_y_la_version() {
        let lista = lista();
        let linux = MotorInstalado::DeProgramator(FichaDelMotor::nueva(
            b("b100"),
            Variante::LinuxCuda128X64,
        ));
        assert_eq!(
            decidir(&situacion(ModoDelMotor::Automatico, &linux, &[]), &lista),
            QueHacer::Descargar { nueva: b("b300") },
            "la variante es la de la ficha"
        );
        let a_mano = MotorInstalado::AMano(Some(b("b100")));
        let en_linux = Situacion {
            variante_del_sistema: Variante::LinuxCuda128X64,
            ..situacion(ModoDelMotor::Automatico, &a_mano, &[])
        };
        assert_eq!(
            decidir(&en_linux, &lista),
            QueHacer::Avisar {
                nueva: b("b300"),
                por: PorQueSoloAvisa::MotorAMano
            },
            "a mano, la del sistema"
        );
        let otra_version = Situacion {
            programator: version("1.7.0"),
            ..situacion(ModoDelMotor::Automatico, &linux, &[])
        };
        assert_eq!(
            decidir(&otra_version, &lista),
            QueHacer::Nada(PorQueNada::SinCompilacionParaEstaVersion)
        );
    }

    #[test]
    fn la_tabla_de_la_adopcion_al_arrancar() {
        use ModoDelMotor::{Automatico, Avisar, Nunca};
        let instalado = de_programator("b100");
        let a_mano = MotorInstalado::AMano(Some(b("b100")));
        let buena = bajada("b200", Variante::WindowsCuda124X64, "1.6.0");
        let otra_variante = bajada("b200", Variante::LinuxCuda128X64, "1.6.0");
        let otra_version = bajada("b200", Variante::WindowsCuda124X64, "1.5.0");
        let sin_version = FichaDelMotor::nueva(b("b200"), Variante::WindowsCuda124X64);
        let mas_vieja = bajada("b100", Variante::WindowsCuda124X64, "1.6.0");
        let v = version("1.6.3");
        let adopta = |modo,
                      instalado,
                      descargada: Option<&FichaDelMotor>,
                      rechazadas: &[NumeroDeCompilacion]| {
            let descargadas = descargada.map(std::slice::from_ref).unwrap_or_default();
            adoptar_al_arrancar(modo, v, instalado, descargadas, rechazadas)
        };
        assert_eq!(
            adopta(Automatico, &instalado, Some(&buena), &[]),
            Some(b("b200"))
        );
        assert_eq!(adopta(Avisar, &instalado, Some(&buena), &[]), None);
        assert_eq!(adopta(Nunca, &instalado, Some(&buena), &[]), None);
        assert_eq!(adopta(Automatico, &a_mano, Some(&buena), &[]), None);
        assert_eq!(adopta(Automatico, &instalado, None, &[]), None);
        assert_eq!(
            adopta(Automatico, &instalado, Some(&otra_variante), &[]),
            None
        );
        assert_eq!(
            adopta(Automatico, &instalado, Some(&otra_version), &[]),
            None
        );
        assert_eq!(
            adopta(Automatico, &instalado, Some(&sin_version), &[]),
            None
        );
        assert_eq!(adopta(Automatico, &instalado, Some(&mas_vieja), &[]), None);
        assert_eq!(
            adopta(Automatico, &instalado, Some(&buena), &[b("b200")]),
            None,
            "una rechazada no se reintenta"
        );
        // Con varias, la más nueva que toca: una más nueva de otra serie no la tapa.
        let de_otra_serie = bajada("b300", Variante::WindowsCuda124X64, "1.5.0");
        let otra_buena = bajada("b250", Variante::WindowsCuda124X64, "1.6.0");
        assert_eq!(
            adoptar_al_arrancar(
                Automatico,
                v,
                &instalado,
                &[de_otra_serie, otra_buena, buena.clone()],
                &[]
            ),
            Some(b("b250"))
        );
    }

    /// Una lista con la b12977 de fábrica, de la 1.6.0 y de las dos variantes, y `otras`: cada una
    /// con su número, las versiones con que se comprobó además de la 1.6.0 y sus variantes.
    fn lista_con(otras: &[(&str, &[&str], &[Variante])]) -> ListaDeCompatibles {
        let entrada = |numero: &str, tambien: &[&str], variantes: &[Variante]| {
            let tambien = if tambien.is_empty() {
                String::new()
            } else {
                let versiones: Vec<String> = tambien.iter().map(|v| format!("\"{v}\"")).collect();
                format!("tambien_comprobada_con = [{}]\n", versiones.join(", "))
            };
            let mut texto = format!(
                "[[compilacion]]\nversion = \"{numero}\"\nfecha = \"2026-12-01\"\n\
                 programator = \"1.6.0\"\n{tambien}arquitecturas = [\"llama\"]\n\
                 pre_tokenizadores = [\"qwen2\"]\n"
            );
            for variante in variantes {
                texto.push_str(&format!(
                    "[[compilacion.paquete]]\nvariante = \"{}\"\nnombre = \"p.zip\"\n\
                     sha256 = \"{HUELLA}\"\nbytes = 1\n",
                    variante.nombre()
                ));
            }
            texto
        };
        let mut texto = String::from("fabrica = \"b12977\"\n");
        texto.push_str(&entrada("b12977", &[], &LAS_DOS));
        for (numero, tambien, variantes) in otras {
            texto.push_str(&entrada(numero, tambien, variantes));
        }
        ListaDeCompatibles::leer(&texto).unwrap()
    }

    const LAS_DOS: [Variante; 2] = [Variante::WindowsCuda124X64, Variante::LinuxCuda128X64];

    /// Lo que deja en la carpeta de las herramientas lo que hace la puesta al día con `que`, como
    /// `segundo_plano::atender` con `descargar_compilacion`: bajar `nueva` de `lista` (sustituyendo
    /// la de otra variante), con la ficha de [`descarga::ficha_de_la_bajada`], o, si ya está
    /// bajada, la de [`descarga::ficha_de_la_elegida`]. Si `falla`, la bajada no deja nada de
    /// `nueva` (la de otra variante ya se borró, y una a medias no tiene ficha), y una elección que
    /// falla deja la ficha como estaba.
    fn tras_la_puesta_al_dia(
        que: QueHacer,
        descargadas: &[FichaDelMotor],
        variante: Variante,
        programator: &str,
        lista: &ListaDeCompatibles,
        falla: bool,
    ) -> Vec<FichaDelMotor> {
        let (QueHacer::Descargar { nueva } | QueHacer::ElegirLaDescargada { nueva }) = que else {
            return descargadas.to_vec();
        };
        let ya = descargadas
            .iter()
            .find(|ficha| ficha.compilacion() == nueva && ficha.variante() == variante);
        if falla && ya.is_some() {
            return descargadas.to_vec();
        }
        let mut quedan: Vec<FichaDelMotor> = descargadas
            .iter()
            .filter(|ficha| ficha.compilacion() != nueva)
            .cloned()
            .collect();
        if falla {
            return quedan;
        }
        quedan.push(match ya {
            Some(ficha) => descarga::ficha_de_la_elegida(
                ficha.clone(),
                lista.compilacion(nueva).unwrap(),
                programator,
            ),
            None => descarga::ficha_de_la_bajada(
                lista.compilacion(nueva).unwrap(),
                variante,
                programator,
            ),
        });
        quedan
    }

    /// Lo que deja la retirada de `segundo_plano::atender` en `descargadas` con `lista`
    /// ([`que_hacer_con_la_pendiente`]).
    fn tras_la_retirada(
        descargadas: &[FichaDelMotor],
        lista: &ListaDeCompatibles,
        programator: VersionDeProgramator,
    ) -> Vec<FichaDelMotor> {
        descargadas
            .iter()
            .filter_map(
                |ficha| match que_hacer_con_la_pendiente(lista, programator, ficha) {
                    QueHacerConLaPendiente::Dejarla => Some(ficha.clone()),
                    QueHacerConLaPendiente::QuitarleEstaSerie => {
                        Some(ficha.clone().sin_la_serie_de(programator))
                    }
                    QueHacerConLaPendiente::Borrarla => None,
                },
            )
            .collect()
    }

    /// La lista ofrece una descarga si trae su compilación, comprobada con la serie de esta versión
    /// y con un paquete de la variante de la ficha.
    #[test]
    fn la_lista_ofrece_la_de_su_serie_y_su_variante() {
        let solo_linux = [Variante::LinuxCuda128X64];
        let lista = lista_con(&[("b13368", &["1.7.0"], &solo_linux)]);
        let linux = bajada("b13368", Variante::LinuxCuda128X64, "1.6.0");
        let windows = bajada("b13368", Variante::WindowsCuda124X64, "1.6.0");
        assert!(la_lista_la_ofrece(&lista, version("1.6.4"), &linux));
        assert!(la_lista_la_ofrece(&lista, version("1.7.0"), &linux));
        assert!(!la_lista_la_ofrece(&lista, version("1.8.0"), &linux));
        assert!(!la_lista_la_ofrece(&lista, version("1.6.4"), &windows));
        let otra = bajada("b13400", Variante::LinuxCuda128X64, "1.6.0");
        assert!(!la_lista_la_ofrece(&lista, version("1.6.4"), &otra));
    }

    /// La retirada deja la que la lista ofrece a esta versión, o la que no es de esta serie y la
    /// lista ofrece a la suya; le quita esta serie a la que la lista solo ofrece a otra serie de su
    /// ficha, y borra la que no ofrece a ninguna, sea o no de esta serie.
    #[test]
    fn la_retirada_guarda_la_pendiente_para_otra_serie_de_su_ficha() {
        use QueHacerConLaPendiente::{Borrarla, Dejarla, QuitarleEstaSerie};
        let solo_la_1_6 = lista_con(&[("b13368", &[], &LAS_DOS)]);
        let con_la_1_7 = lista_con(&[("b13368", &["1.7.0"], &LAS_DOS)]);
        let variante = Variante::WindowsCuda124X64;
        let de_la_1_6 = bajada("b13368", variante, "1.6.0");
        let de_las_dos = de_la_1_6.clone().elegida_tambien_para("1.7.0");
        let de_la_1_7 = bajada("b13368", variante, "1.7.0");
        let de_la_1_7_y_la_1_6 = de_la_1_7.clone().elegida_tambien_para("1.6.0");
        let v17 = version("1.7.0");
        let casos = [
            (&con_la_1_7, &de_las_dos, Dejarla),
            (&con_la_1_7, &de_la_1_6, Dejarla),
            (&solo_la_1_6, &de_las_dos, QuitarleEstaSerie),
            (&solo_la_1_6, &de_la_1_7_y_la_1_6, QuitarleEstaSerie),
            (&solo_la_1_6, &de_la_1_6, Dejarla),
            (&solo_la_1_6, &de_la_1_7, Borrarla),
            (&lista_con(&[]), &de_las_dos, Borrarla),
            // No es de esta serie, y la lista no la da a ninguna de su ficha: también se borra.
            (&lista_con(&[]), &de_la_1_6, Borrarla),
        ];
        for (indice, (lista, ficha, esperado)) in casos.into_iter().enumerate() {
            assert_eq!(
                que_hacer_con_la_pendiente(lista, v17, ficha),
                esperado,
                "caso {indice}: {ficha:?}"
            );
        }
        // Lo que queda de su ficha ya no lo adopta la 1.7, y sí la 1.6.
        let instalado = de_programator("b12977");
        let queda = de_la_1_7_y_la_1_6.sin_la_serie_de(v17);
        let adopta = |programator| {
            adoptar_al_arrancar(
                ModoDelMotor::Automatico,
                version(programator),
                &instalado,
                std::slice::from_ref(&queda),
                &[],
            )
        };
        assert_eq!(adopta("1.7.0"), None);
        assert_eq!(adopta("1.6.4"), Some(b("b13368")));
    }

    /// Lo que dice la puesta al día con la lista es lo que hace el arranque siguiente, sin la
    /// lista: si dice que adoptará, que bajará o que elige la ya descargada `n`, el arranque adopta
    /// `n`, y si no, no adopta nada; «elegir la descargada» solo si no se baja nada. Se recorren
    /// versiones, modos, rechazadas, listas (con la pendiente o sin ella, con otra más nueva o más
    /// vieja, de otras variantes o comprobada con otras series) y una o dos descargas pendientes
    /// de varias compilaciones, variantes y series, por encima y por debajo de la que da la lista.
    /// Dos caminos: retirando antes lo que la lista no ofrece, con [`que_hacer_con_la_pendiente`],
    /// como hace la puesta al día con la lista del repositorio, y sin retirar, como queda si un
    /// borrado falla; con retirada, nunca se adopta una compilación que la lista no ofrece a esta
    /// versión. Y con cada bajada o elección que falla: lo que dice el aviso del fallo
    /// ([`la_que_adoptara`]) es también lo que adopta el arranque. Las carpetas que no están
    /// completas y los borrados que fallan los recorre, en disco, `pruebas_de_los_estados`.
    #[test]
    fn lo_que_dice_decidir_es_lo_que_hace_la_adopcion() {
        use ModoDelMotor::{Automatico, Avisar};
        let instalado = de_programator("b12977");
        let variante = Variante::WindowsCuda124X64;
        let rechazadas_b13368 = [b("b13368")];
        let solo_linux = [Variante::LinuxCuda128X64];
        let listas = [
            lista_con(&[("b13368", &[], &LAS_DOS)]),
            lista_con(&[("b13368", &["1.7.0"], &LAS_DOS)]),
            lista_con(&[("b13368", &["1.7.0", "1.8.0"], &LAS_DOS)]),
            lista_con(&[]),
            lista_con(&[
                ("b13368", &["1.7.0"], &LAS_DOS),
                ("b13500", &["1.7.0"], &LAS_DOS),
            ]),
            lista_con(&[("b13368", &["1.7.0"], &solo_linux)]),
        ];
        let mut sueltas: Vec<FichaDelMotor> = vec![
            FichaDelMotor::nueva(b("b13368"), variante),
            bajada("b12977", variante, "1.6.0"),
            bajada("b13000", variante, "1.6.0"),
            bajada("b13000", variante, "1.7.0"),
            bajada("b13368", variante, "1.6.0").elegida_tambien_para("1.7.0"),
            bajada("b13368", variante, "1.7.0").elegida_tambien_para("1.6.0"),
            bajada("b13500", variante, "1.8.0").elegida_tambien_para("1.7.0"),
        ];
        for numero in ["b13368", "b13500"] {
            for serie in ["1.6.0", "1.6.2", "1.7.0", "1.8.0"] {
                for otra in LAS_DOS {
                    sueltas.push(bajada(numero, otra, serie));
                }
            }
        }
        let mut pendientes: Vec<Vec<FichaDelMotor>> = vec![Vec::new()];
        pendientes.extend(sueltas.iter().map(|ficha| vec![ficha.clone()]));
        for mas_nueva in &sueltas {
            for mas_vieja in &sueltas {
                if mas_nueva.compilacion() > mas_vieja.compilacion() {
                    pendientes.push(vec![mas_nueva.clone(), mas_vieja.clone()]);
                }
            }
        }
        let mut casos = 0;
        let mut con_fallo = 0;
        let mut por_decision = std::collections::BTreeMap::<String, usize>::new();
        let mut por_retirada = std::collections::BTreeMap::<String, usize>::new();
        for (indice, lista) in listas.iter().enumerate() {
            for programator in ["1.6.1", "1.7.0", "1.8.0"] {
                let v = version(programator);
                for descargadas in &pendientes {
                    for retirar in [false, true] {
                        if retirar {
                            for ficha in descargadas {
                                let que = que_hacer_con_la_pendiente(lista, v, ficha);
                                *por_retirada.entry(format!("{que:?}")).or_default() += 1;
                            }
                        }
                        let descargadas: Vec<FichaDelMotor> = if retirar {
                            tras_la_retirada(descargadas, lista, v)
                        } else {
                            descargadas.clone()
                        };
                        for modo in [Automatico, Avisar] {
                            for rechazadas in [&[][..], &rechazadas_b13368[..]] {
                                for falla in [false, true] {
                                    let situacion = Situacion {
                                        programator: v,
                                        descargadas: &descargadas,
                                        ..situacion(modo, &instalado, rechazadas)
                                    };
                                    let que = decidir(&situacion, lista);
                                    let baja = matches!(
                                        que,
                                        QueHacer::Descargar { .. }
                                            | QueHacer::ElegirLaDescargada { .. }
                                    );
                                    // Solo falla lo que se baja o se elige.
                                    if falla && !baja {
                                        continue;
                                    }
                                    let tras = tras_la_puesta_al_dia(
                                        que,
                                        &descargadas,
                                        variante,
                                        programator,
                                        lista,
                                        falla,
                                    );
                                    let hace =
                                        adoptar_al_arrancar(modo, v, &instalado, &tras, rechazadas);
                                    // Con fallo, lo que dice el aviso de la descarga fallida.
                                    let dice = match que {
                                        _ if falla => la_que_adoptara(&situacion),
                                        QueHacer::AdoptarAlArrancar { nueva }
                                        | QueHacer::Descargar { nueva }
                                        | QueHacer::ElegirLaDescargada { nueva } => Some(nueva),
                                        _ => None,
                                    };
                                    let caso = || {
                                        format!(
                                            "versión {programator}, lista {indice}, descargadas \
                                             {descargadas:?}, retirar {retirar}, {modo:?}, \
                                             rechazadas {rechazadas:?}, falla {falla}: dice \
                                             {que:?}, hace {hace:?}"
                                        )
                                    };
                                    assert_eq!(dice, hace, "{}", caso());
                                    let ya_bajada = |nueva| {
                                        descargadas.iter().any(|ficha| {
                                            ficha.compilacion() == nueva
                                                && ficha.variante() == variante
                                        })
                                    };
                                    match que {
                                        QueHacer::ElegirLaDescargada { nueva } => {
                                            assert!(
                                                ya_bajada(nueva),
                                                "elige sin tenerla: {}",
                                                caso()
                                            );
                                        }
                                        QueHacer::Descargar { nueva } => {
                                            assert!(
                                                !ya_bajada(nueva),
                                                "la baja otra vez: {}",
                                                caso()
                                            );
                                        }
                                        _ => {}
                                    }
                                    if retirar {
                                        if let Some(adoptada) = hace {
                                            // Sin `la_lista_la_ofrece`, que es lo que se prueba.
                                            let ofrece =
                                                lista.compilacion(adoptada).is_some_and(|c| {
                                                    c.comprobada_con_la_serie_de(v)
                                                        && !c.paquetes_de(variante).is_empty()
                                                });
                                            assert!(
                                                ofrece,
                                                "adopta una que la lista no da: {}",
                                                caso()
                                            );
                                        }
                                    }
                                    if falla {
                                        con_fallo += 1;
                                        continue;
                                    }
                                    casos += 1;
                                    let nombre = format!("{que:?}");
                                    let clase = nombre.split([' ', '(']).next().unwrap_or_default();
                                    *por_decision.entry(clase.to_string()).or_default() += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(casos, 6 * 3 * pendientes.len() * 2 * 2 * 2);
        assert!(con_fallo > 0);
        for clase in ["Dejarla", "QuitarleEstaSerie", "Borrarla"] {
            assert!(
                por_retirada.get(clase).is_some_and(|n| *n > 0),
                "{clase}: {por_retirada:?}"
            );
        }
        for clase in [
            "AdoptarAlArrancar",
            "Descargar",
            "ElegirLaDescargada",
            "Nada",
            "Avisar",
        ] {
            assert!(
                por_decision.get(clase).is_some_and(|n| *n > 0),
                "{clase}: {por_decision:?}"
            );
        }

        // El caso que se encontró: la ficha de la 1.6.0, la 1.7.0 y la lista que la admite.
        let lista = lista_con(&[("b13368", &["1.7.0"], &LAS_DOS)]);
        let de_la_1_6 = [bajada("b13368", variante, "1.6.0")];
        let situacion = Situacion {
            programator: version("1.7.0"),
            descargadas: &de_la_1_6,
            ..situacion(Automatico, &instalado, &[])
        };
        assert_eq!(
            decidir(&situacion, &lista),
            QueHacer::ElegirLaDescargada { nueva: b("b13368") }
        );
        // Una pendiente más nueva que la que da la lista, de esta serie, es la que se adopta y la
        // que se dice; sin la lista, otra que la lista ya no da también.
        let mas_nueva = [bajada("b13500", variante, "1.7.0")];
        let situacion = Situacion {
            descargadas: &mas_nueva,
            ..situacion
        };
        assert_eq!(
            decidir(&situacion, &lista),
            QueHacer::AdoptarAlArrancar { nueva: b("b13500") }
        );
        assert!(!la_lista_la_ofrece(&lista, version("1.7.0"), &mas_nueva[0]));
    }
}
