//! La puesta al día del motor: qué hacer cuando hay una compilación de llama.cpp comprobada con
//! Programator más nueva que la instalada.
//!
//! Este módulo solo decide, con lo que le dan: el modo de `[actualizaciones] motor`, el motor
//! instalado, la lista de compilaciones comprobadas, la compilación ya descargada y las
//! rechazadas. Traer la lista, descargar, adoptar y volver atrás es de sus submódulos.
//!
//! Dos reglas no se negocian: solo cambia un motor que instaló Programator (con su ficha y en la
//! carpeta de las herramientas), y nunca con la sesión en marcha: lo descargado se adopta al
//! arrancar la vez siguiente, antes de lanzar el motor, y solo si pasa la comprobación del motor
//! en este equipo.

pub mod adopcion;
pub mod descarga;
pub mod lista_remota;
pub mod mensajes;
pub mod rechazadas;
pub mod segundo_plano;
pub mod sin_arrancar;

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
    /// La compilación descargada y completa que espera a adoptarse, si hay.
    pub descargada: Option<NumeroDeCompilacion>,
    /// Las que ya no pasaron la comprobación en este equipo.
    pub rechazadas: &'a [NumeroDeCompilacion],
}

/// Qué hacer con `lista`, la de compilaciones comprobadas que publica el repositorio.
pub fn decidir(situacion: &Situacion, lista: &ListaDeCompatibles) -> QueHacer {
    if situacion.modo == ModoDelMotor::Nunca {
        return QueHacer::Nada(PorQueNada::Desactivada);
    }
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
    if situacion.descargada == Some(nueva) {
        return QueHacer::AdoptarAlArrancar { nueva };
    }
    QueHacer::Descargar { nueva }
}

/// La compilación descargada que se adopta al arrancar, antes de lanzar el motor; `None` si no
/// toca: modo distinto de automático, motor puesto a mano, nada descargado, una descarga de otra
/// variante o elegida para otra versión MAYOR.MENOR de Programator, no más nueva que la
/// instalada, o ya rechazada en este equipo.
pub fn adoptar_al_arrancar(
    modo: ModoDelMotor,
    programator: VersionDeProgramator,
    instalado: &MotorInstalado,
    descargada: Option<&FichaDelMotor>,
    rechazadas: &[NumeroDeCompilacion],
) -> Option<NumeroDeCompilacion> {
    if modo != ModoDelMotor::Automatico {
        return None;
    }
    let MotorInstalado::DeProgramator(ficha) = instalado else {
        return None;
    };
    let descargada = descargada?;
    let para_esta_version = descargada
        .programator()
        .is_some_and(|serie| serie.misma_serie_que(programator));
    let vale = para_esta_version
        && descargada.variante() == ficha.variante()
        && descargada.compilacion() > ficha.compilacion()
        && !rechazadas.contains(&descargada.compilacion());
    vale.then_some(descargada.compilacion())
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
/// el puerto, un motor que no termina de cargar a tiempo y uno que ni se lanza o se cierra sin
/// decir una causa reconocible, que es como termina con la tarjeta ocupada o sin memoria. Del
/// motor es todo lo que dice o hace distinto de lo que espera Programator.
pub fn es_del_motor(causa: CausaDelFallo) -> bool {
    match causa {
        CausaDelFallo::PuertoOcupado | CausaDelFallo::NoQuedaListo | CausaDelFallo::NoArranca => {
            false
        }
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
                 programator = \"{programator}\"\narquitecturas = [\"llama\"]\n"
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
            descargada: None,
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
                    descargada: Some(b("b200")),
                    ..situacion(Automatico, &de_fabrica, &[])
                },
                QueHacer::AdoptarAlArrancar { nueva: b("b200") },
            ),
            (
                "automático con otra descargada",
                Situacion {
                    descargada: Some(b("b150")),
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
        let bajada = |numero: &str, variante, programator: &str| {
            FichaDelMotor::nueva(b(numero), variante).para_programator(programator)
        };
        let buena = bajada("b200", Variante::WindowsCuda124X64, "1.6.0");
        let otra_variante = bajada("b200", Variante::LinuxCuda128X64, "1.6.0");
        let otra_version = bajada("b200", Variante::WindowsCuda124X64, "1.5.0");
        let sin_version = FichaDelMotor::nueva(b("b200"), Variante::WindowsCuda124X64);
        let mas_vieja = bajada("b100", Variante::WindowsCuda124X64, "1.6.0");
        let v = version("1.6.3");
        let adopta = |modo, instalado, descargada, rechazadas: &[NumeroDeCompilacion]| {
            adoptar_al_arrancar(modo, v, instalado, descargada, rechazadas)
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
    }
}
