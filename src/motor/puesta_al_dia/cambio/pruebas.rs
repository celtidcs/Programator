//! El cambio del motor, cortado y con fallos en cada operación de disco.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use super::*;
use crate::motor::compilacion::Variante;
use crate::motor::ficha::{ruta_de_la_ficha, FichaDelMotor};
use crate::motor::puesta_al_dia::ficheros_del_motor::DiscoDeVerdad;

/// Las bibliotecas de un motor de mentira: por nombre, antes y después de `llama-server` y de su
/// ficha.
const BIBLIOTECAS: [&str; 3] = ["a.dll", "ggml.dll", "zz.dll"];

fn b(texto: &str) -> NumeroDeCompilacion {
    NumeroDeCompilacion::desde_texto(texto).unwrap()
}

fn adoptar_la_b200() -> Cambio {
    Cambio::Adopcion { nueva: b("b200") }
}

fn volver_de_la_b200() -> Cambio {
    Cambio::Vuelta { se_deja: b("b200") }
}

/// Un motor entero de la compilación `numero` en `carpeta`: cada fichero lleva su número.
fn poner(carpeta: &Path, numero: &str) {
    std::fs::create_dir_all(carpeta).unwrap();
    for nombre in BIBLIOTECAS {
        std::fs::write(carpeta.join(nombre), numero).unwrap();
    }
    std::fs::write(carpeta.join(nombre_del_motor_en_este_sistema()), numero).unwrap();
    let ficha = FichaDelMotor::nueva(b(numero), Variante::LinuxCuda128X64);
    std::fs::write(ruta_de_la_ficha(carpeta), ficha.componer()).unwrap();
}

/// La compilación del motor de `carpeta` si parece entero, comprobando que lo está: todos sus
/// ficheros, y de esa misma compilación.
fn entero(carpeta: &Path) -> Option<String> {
    let numero = motor_entero(carpeta)?.compilacion().to_string();
    let motor = nombre_del_motor_en_este_sistema();
    for nombre in BIBLIOTECAS.into_iter().chain([motor.as_str()]) {
        let leido = std::fs::read_to_string(carpeta.join(nombre));
        assert_eq!(
            leido.as_deref().ok(),
            Some(numero.as_str()),
            "{nombre}: el motor de {} parece entero y no lo está",
            carpeta.display()
        );
    }
    Some(numero)
}

/// Una instalación lista para `cambio`: al adoptar, con la b100 en uso, la b200 descargada y otra
/// más vieja en `motor-anterior/`; al volver atrás, con la b200 en uso y la b100 guardada, que
/// además está rechazada por una vuelta de antes.
fn instalacion(cambio: Cambio) -> tempfile::TempDir {
    let raiz = tempfile::tempdir().unwrap();
    let h = raiz.path();
    match cambio {
        Cambio::Adopcion { .. } => {
            poner(h, "b100");
            poner(&h.join("motor-b200"), "b200");
            poner(&h.join(CARPETA_DEL_MOTOR_ANTERIOR), "b50");
        }
        Cambio::Vuelta { .. } => {
            poner(h, "b200");
            poner(&h.join(CARPETA_DEL_MOTOR_ANTERIOR), "b100");
            rechazadas::anotar(h, b("b100")).unwrap();
        }
    }
    raiz
}

/// Lo que le pasa al disco.
#[derive(Debug, Clone, Copy)]
enum Averia {
    /// El programa muere antes de la operación de ese número.
    Corte(usize),
    /// Falla solo esa operación.
    Una(usize),
    /// Fallan esa y todas las siguientes.
    Desde(usize),
    /// Falla la primera y el programa muere antes de la segunda: a medio deshacer.
    UnaYCorte(usize, usize),
    Ninguna,
}

/// Lo que se lanza al cortar.
struct Muere;

/// El disco de verdad, con una avería.
struct DiscoAveriado {
    averia: Averia,
    hechas: Cell<usize>,
}

impl DiscoAveriado {
    fn con(averia: Averia) -> Self {
        Self {
            averia,
            hechas: Cell::new(0),
        }
    }

    fn paso(&self) -> Resultado<()> {
        let esta = self.hechas.replace(self.hechas.get() + 1);
        match self.averia {
            Averia::Corte(cual) | Averia::UnaYCorte(_, cual) if esta == cual => {
                resume_unwind(Box::new(Muere))
            }
            Averia::Una(cual) | Averia::UnaYCorte(cual, _) if esta == cual => {
                Err(Error::PuestaAlDiaDelMotor("averia".into()))
            }
            Averia::Desde(cual) if esta >= cual => Err(Error::PuestaAlDiaDelMotor("averia".into())),
            _ => Ok(()),
        }
    }
}

impl Disco for DiscoAveriado {
    fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
        self.paso()?;
        DiscoDeVerdad.renombrar(de, a)
    }
    fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
        self.paso()?;
        DiscoDeVerdad.escribir(ruta, texto)
    }
    fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
        self.paso()?;
        DiscoDeVerdad.borrar_fichero(ruta)
    }
    fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()> {
        self.paso()?;
        DiscoDeVerdad.borrar_carpeta(carpeta)
    }
    fn anotar_la_vuelta(
        &self,
        herramientas: &Path,
        se_deja: NumeroDeCompilacion,
        en_uso: Option<NumeroDeCompilacion>,
    ) -> Resultado<()> {
        self.paso()?;
        DiscoDeVerdad.anotar_la_vuelta(herramientas, se_deja, en_uso)
    }
}

/// Lo que devuelve `que`, o `None` si el programa «murió» a medias.
fn hasta_el_corte<T>(que: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(que)) {
        Ok(devuelto) => Some(devuelto),
        Err(causa) if causa.is::<Muere>() => None,
        Err(causa) => resume_unwind(causa),
    }
}

/// Cuántas operaciones de disco hace `que`.
fn operaciones(que: impl FnOnce(&DiscoAveriado)) -> usize {
    let disco = DiscoAveriado::con(Averia::Ninguna);
    que(&disco);
    disco.hechas.get()
}

fn cambiar_callando(disco: &dyn Disco, h: &Path, cambio: Cambio) -> Resultado<Hecho> {
    cambiar(disco, h, cambio, &mut |_| {})
}

fn recuperar_callando(disco: &dyn Disco, h: &Path) -> Resultado<Option<Recuperado>> {
    recuperar(disco, h, &mut |_| {})
}

/// Tras recuperar: un motor entero, el de antes o el nuevo, sin marca, y el otro entero en la
/// carpeta que le toca. Devuelve si quedó el nuevo.
fn como_queda(h: &Path, cambio: Cambio, caso: &str) -> bool {
    assert!(!hay_marca(h), "{caso}: queda la marca");
    let en_uso = entero(h).unwrap_or_else(|| panic!("{caso}: sin motor"));
    let anterior = entero(&h.join(CARPETA_DEL_MOTOR_ANTERIOR));
    match cambio {
        Cambio::Adopcion { .. } if en_uso == "b200" => {
            assert_eq!(anterior.as_deref(), Some("b100"), "{caso}");
        }
        Cambio::Adopcion { .. } => {
            assert_eq!(en_uso, "b100", "{caso}");
            assert_eq!(
                entero(&h.join("motor-b200")).as_deref(),
                Some("b200"),
                "{caso}"
            );
        }
        Cambio::Vuelta { .. } if en_uso == "b100" => {
            assert_eq!(anterior.as_deref(), Some("b200"), "{caso}");
            assert_eq!(rechazadas::leer(h), [b("b200")], "{caso}");
        }
        Cambio::Vuelta { .. } => {
            assert_eq!(en_uso, "b200", "{caso}");
            assert_eq!(anterior.as_deref(), Some("b100"), "{caso}");
            assert_eq!(rechazadas::leer(h), [b("b100")], "{caso}");
        }
    }
    let queda = std::fs::read_dir(h.join(CARPETA_DEL_INTERCAMBIO)).map_or(0, |hay| hay.count());
    assert_eq!(queda, 0, "{caso}: queda algo en el intercambio");
    en_uso == "b200"
}

/// Cortado antes de cada operación de disco, y cortada también la recuperación antes de cada una
/// de las suyas, el motor queda entero, de una sola compilación y con su ficha. Y en cada corte, si
/// la carpeta tiene el motor con su ficha, está entero: es lo que mira una versión que no conoce la
/// marca.
#[test]
fn se_corte_donde_se_corte_el_motor_queda_entero() {
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        let raiz = instalacion(cambio);
        let del_cambio = operaciones(|disco| {
            cambiar_callando(disco, raiz.path(), cambio).unwrap();
        });
        let mut fases = Vec::new();
        let mut nuevos = 0;
        let mut viejos = 0;
        for corte in 0..=del_cambio {
            // Hasta que la recuperación llegue al final sin cortarse.
            for otro_corte in 0.. {
                let caso = format!("{cambio:?}, corte {corte}, otro {otro_corte}");
                let raiz = instalacion(cambio);
                let h = raiz.path();
                let disco = DiscoAveriado::con(Averia::Corte(corte));
                let entera = hasta_el_corte(|| cambiar_callando(&disco, h, cambio));
                assert_eq!(entera.is_some(), corte == del_cambio, "{caso}");
                entero(h);
                if let LaMarca::Es(marca) = leer_la_marca(h) {
                    fases.push(marca.fase.nombre());
                }
                let disco = DiscoAveriado::con(Averia::Corte(otro_corte));
                let recuperado = hasta_el_corte(|| recuperar_callando(&disco, h));
                entero(h);
                let sin_corte = recuperado.is_some();
                recuperado.unwrap_or(Ok(None)).unwrap();
                recuperar_callando(&DiscoDeVerdad, h).unwrap();
                let quedo_la_b200 = como_queda(h, cambio, &caso);
                if quedo_la_b200 == matches!(cambio, Cambio::Adopcion { .. }) {
                    nuevos += 1;
                } else {
                    viejos += 1;
                }
                if sin_corte {
                    break;
                }
            }
        }
        for fase in [Fase::Apartar, Fase::Subir] {
            assert!(fases.contains(&fase.nombre()), "{cambio:?}: {fase:?}");
        }
        assert_eq!(
            fases.contains(&Fase::Guardar.nombre()),
            matches!(cambio, Cambio::Vuelta { .. })
        );
        assert!(nuevos > 10 && viejos > 10, "{nuevos} {viejos}");
    }
}

/// Si falla una operación, o esa y todas las que siguen: o el motor ya es el nuevo y no hay error,
/// o el error es que sigue el de antes, entero, o que quedó a medias, y entonces la vez siguiente
/// se arregla.
#[test]
fn falle_lo_que_falle_se_dice_como_queda_el_motor() {
    let mut a_medias = 0;
    let mut sin_cambiar = 0;
    let mut con_avisos = 0;
    let mut sin_guardarla = 0;
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        let raiz = instalacion(cambio);
        let del_cambio = operaciones(|disco| {
            cambiar_callando(disco, raiz.path(), cambio).unwrap();
        });
        let (de, a) = match cambio {
            Cambio::Adopcion { .. } => ("b100", "b200"),
            Cambio::Vuelta { .. } => ("b200", "b100"),
        };
        for cual in 0..del_cambio {
            for averia in [Averia::Una(cual), Averia::Desde(cual)] {
                let caso = format!("{cambio:?}, {averia:?}");
                let raiz = instalacion(cambio);
                let h = raiz.path();
                let mut avisos = Vec::new();
                let disco = DiscoAveriado::con(averia);
                let resultado = cambiar(&disco, h, cambio, &mut |aviso| avisos.push(aviso));
                match &resultado {
                    Ok(hecho) => {
                        assert_eq!(entero(h).as_deref(), Some(a), "{caso}");
                        con_avisos += usize::from(!avisos.is_empty());
                        // Lo que se promete de las rechazadas es lo que hay.
                        if matches!(cambio, Cambio::Vuelta { .. }) {
                            assert_eq!(
                                hecho.anotada,
                                rechazadas::leer(h).contains(&b("b200")),
                                "{caso}"
                            );
                        }
                        assert!(!hay_marca(h) || !avisos.is_empty(), "{caso}: sin decirlo");
                        // De la que se dice que no se guardó, sigue algo donde estaba.
                        let averia = Error::PuestaAlDiaDelMotor("averia".into());
                        let sin_guardar = mensajes::sin_guardar_la_que_se_deja(b("b200"), &averia);
                        if avisos.contains(&sin_guardar) {
                            let quedan = en_orden_de_subir(&h.join(CARPETA_DEL_INTERCAMBIO));
                            assert!(!quedan.unwrap().is_empty(), "{caso}");
                            sin_guardarla += 1;
                        }
                    }
                    Err(Error::MotorAMedias(_)) => {
                        assert!(hay_marca(h), "{caso}");
                        a_medias += 1;
                    }
                    Err(_) => {
                        assert_eq!(entero(h).as_deref(), Some(de), "{caso}");
                        assert!(avisos.is_empty(), "{caso}: {avisos:?}");
                        sin_cambiar += 1;
                    }
                }
                recuperar_callando(&DiscoDeVerdad, h).unwrap();
                let quedo_la_b200 = como_queda(h, cambio, &caso);
                if resultado.is_ok() {
                    assert_eq!(quedo_la_b200, a == "b200", "{caso}");
                }
            }
        }
    }
    assert!(a_medias > 5, "{a_medias}");
    assert!(sin_cambiar > 5, "{sin_cambiar}");
    assert!(con_avisos > 2, "{con_avisos}");
    assert!(sin_guardarla > 2, "{sin_guardarla}");
}

/// Si falla una operación y el programa muere mientras lo deshace, en cualquier punto, la carpeta
/// tampoco tiene nunca un motor que parezca entero sin estarlo, y la vez siguiente se arregla.
#[test]
fn se_corte_donde_se_corte_al_deshacer_el_motor_queda_entero() {
    let mut cortados = 0;
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        let raiz = instalacion(cambio);
        let del_cambio = operaciones(|disco| {
            cambiar_callando(disco, raiz.path(), cambio).unwrap();
        });
        for falla in 0..del_cambio {
            for corte in falla + 1.. {
                let caso = format!("{cambio:?}, falla {falla}, corte {corte}");
                let raiz = instalacion(cambio);
                let h = raiz.path();
                let disco = DiscoAveriado::con(Averia::UnaYCorte(falla, corte));
                let entera = hasta_el_corte(|| cambiar_callando(&disco, h, cambio)).is_some();
                entero(h);
                recuperar_callando(&DiscoDeVerdad, h).unwrap();
                como_queda(h, cambio, &caso);
                if entera {
                    break;
                }
                cortados += 1;
            }
        }
    }
    assert!(cortados > 50, "{cortados}");
}

/// Deja `cambio` cortado con la fase `fase` y al menos una biblioteca ya movida en ella.
fn cortado_en(fase: Fase, cambio: Cambio) -> tempfile::TempDir {
    (0..)
        .find_map(|corte| {
            let raiz = instalacion(cambio);
            let h = raiz.path();
            let disco = DiscoAveriado::con(Averia::Corte(corte));
            assert!(
                hasta_el_corte(|| cambiar_callando(&disco, h, cambio)).is_none(),
                "no llegó a {fase:?}"
            );
            let en_la_fase = leer_la_marca(h) == LaMarca::Es(Marca { fase, cambio });
            let (llega, se_va) = match fase {
                Fase::Apartar => (cambio.donde_se_aparta(h), h.to_path_buf()),
                Fase::Subir => (h.to_path_buf(), cambio.de_donde_sube(h)),
                Fase::Guardar => (
                    h.join(CARPETA_DEL_MOTOR_ANTERIOR),
                    h.join(CARPETA_DEL_INTERCAMBIO),
                ),
            };
            let movida =
                |nombre: &&str| llega.join(nombre).exists() && !se_va.join(nombre).exists();
            (en_la_fase && BIBLIOTECAS.iter().any(movida)).then_some(raiz)
        })
        .unwrap()
}

/// Cortado subiendo, si de la carpeta del nuevo falta ya el motor, vuelve el de antes; también si
/// la recuperación se corta en cualquier punto.
#[test]
fn si_al_nuevo_le_falta_algo_vuelve_el_de_antes() {
    for (cambio, antes) in [(adoptar_la_b200(), "b100"), (volver_de_la_b200(), "b200")] {
        for corte in 0.. {
            let raiz = cortado_en(Fase::Subir, cambio);
            let h = raiz.path();
            let motor = nombre_del_motor_en_este_sistema();
            std::fs::remove_file(cambio.de_donde_sube(h).join(motor)).unwrap();
            let disco = DiscoAveriado::con(Averia::Corte(corte));
            let recuperado = hasta_el_corte(|| recuperar_callando(&disco, h));
            entero(h);
            if let Some(recuperado) = recuperado {
                assert_eq!(
                    recuperado.unwrap(),
                    Some(Recuperado::Deshecho { sigue: b(antes) })
                );
                assert!(corte > 3, "{corte}");
                assert_eq!(entero(h).as_deref(), Some(antes));
                assert!(!hay_marca(h));
                break;
            }
            recuperar_callando(&DiscoDeVerdad, h).unwrap();
            assert_eq!(entero(h).as_deref(), Some(antes), "corte {corte}");
        }
    }
}

/// Cortado subiendo, si un fichero del nuevo no se puede subir (aquí, porque en su sitio hay una
/// carpeta), vuelve el de antes.
#[test]
fn si_el_nuevo_no_se_puede_subir_vuelve_el_de_antes() {
    let raiz = cortado_en(Fase::Subir, adoptar_la_b200());
    let h = raiz.path();
    std::fs::write(h.join("motor-b200").join("zz-choca"), "b200").unwrap();
    std::fs::create_dir_all(h.join("zz-choca").join("dentro")).unwrap();
    assert_eq!(
        recuperar_callando(&DiscoDeVerdad, h).unwrap(),
        Some(Recuperado::Deshecho { sigue: b("b100") })
    );
    assert_eq!(entero(h).as_deref(), Some("b100"));
    assert_eq!(entero(&h.join("motor-b200")).as_deref(), Some("b200"));
}

/// Lo que cuenta la recuperación en cada fase.
#[test]
fn la_recuperacion_dice_en_que_quedo() {
    let vuelta = Recuperado::Vuelta {
        de: b("b200"),
        a: b("b100"),
        anotada: true,
    };
    for (fase, cambio, esperado) in [
        (
            Fase::Apartar,
            adoptar_la_b200(),
            Recuperado::Deshecho { sigue: b("b100") },
        ),
        (
            Fase::Subir,
            adoptar_la_b200(),
            Recuperado::Adoptada { nueva: b("b200") },
        ),
        (
            Fase::Apartar,
            volver_de_la_b200(),
            Recuperado::Deshecho { sigue: b("b200") },
        ),
        (Fase::Subir, volver_de_la_b200(), vuelta),
        (Fase::Guardar, volver_de_la_b200(), vuelta),
    ] {
        let raiz = cortado_en(fase, cambio);
        assert!(hay_uno_sin_terminar(raiz.path()));
        assert_eq!(
            recuperar_callando(&DiscoDeVerdad, raiz.path()).unwrap(),
            Some(esperado),
            "{fase:?}"
        );
        assert!(!hay_uno_sin_terminar(raiz.path()));
        // La carpeta de la adoptada, ya sin motor, tampoco queda.
        if esperado == (Recuperado::Adoptada { nueva: b("b200") }) {
            assert!(!raiz.path().join("motor-b200").exists());
        }
    }
}

/// Todo lo que hay en `carpeta`, con su contenido.
fn todo(carpeta: &Path) -> BTreeMap<PathBuf, Option<String>> {
    let mut hay = BTreeMap::new();
    for ruta in ficheros::entradas(carpeta).unwrap() {
        if ruta.is_dir() {
            hay.extend(todo(&ruta));
            hay.insert(ruta, None);
        } else {
            let leido = std::fs::read_to_string(&ruta).unwrap();
            hay.insert(ruta, Some(leido));
        }
    }
    hay
}

/// Una marca que no se entiende no mueve ni borra nada, y se dice cuál es: cortada, de una versión
/// posterior, con una carpeta en vez de una compilación o con dos cambios a la vez.
#[test]
fn una_marca_que_no_se_entiende_no_toca_nada() {
    for texto in [
        "",
        "fase = \"sub",
        "fase = \"subir\"\n",
        "adopta = \"b200\"\n",
        "fase = \"copiar\"\nadopta = \"b200\"\n",
        "fase = \"subir\"\nadopta = \"b200\"\nversion = 2\n",
        "fase = \"subir\"\nadopta = \"../otra\"\n",
        "fase = \"subir\"\nvuelve_de = \"C:/otra\"\n",
        "fase = \"subir\"\nadopta = \"b200\"\nvuelve_de = \"b200\"\n",
        "fase = \"guardar\"\nadopta = \"b200\"\n",
    ] {
        let raiz = instalacion(adoptar_la_b200());
        let h = raiz.path();
        std::fs::write(h.join(NOMBRE_DE_LA_MARCA), texto).unwrap();
        let antes = todo(h);
        let fallo = recuperar_callando(&DiscoDeVerdad, h).unwrap_err();
        assert!(matches!(fallo, Error::PuestaAlDiaDelMotor(_)), "{fallo:?}");
        assert!(fallo.to_string().contains(NOMBRE_DE_LA_MARCA), "{fallo}");
        assert_eq!(todo(h), antes, "{texto}");
    }
    // Ni una que no se puede leer.
    let raiz = instalacion(adoptar_la_b200());
    std::fs::create_dir(raiz.path().join(NOMBRE_DE_LA_MARCA)).unwrap();
    assert!(recuperar_callando(&DiscoDeVerdad, raiz.path()).is_err());
}

#[test]
fn la_marca_se_lee_como_se_escribe() {
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        for fase in [Fase::Apartar, Fase::Subir, Fase::Guardar] {
            let marca = Marca { fase, cambio };
            let vale = fase != Fase::Guardar || matches!(cambio, Cambio::Vuelta { .. });
            assert_eq!(Marca::leer(&marca.componer()), vale.then_some(marca));
        }
    }
}

/// Si faltan ficheros en todas partes no se mueve nada y se dice que quedó a medias.
#[test]
fn lo_que_no_tiene_arreglo_no_se_toca() {
    let raiz = cortado_en(Fase::Subir, adoptar_la_b200());
    let h = raiz.path();
    let motor = nombre_del_motor_en_este_sistema();
    std::fs::remove_file(h.join("motor-b200").join(&motor)).unwrap();
    std::fs::remove_file(h.join(CARPETA_DEL_MOTOR_ANTERIOR).join(&motor)).unwrap();
    let antes = todo(h);
    let fallo = recuperar_callando(&DiscoDeVerdad, h).unwrap_err();
    assert!(matches!(fallo, Error::MotorAMedias(_)), "{fallo:?}");
    assert_eq!(todo(h), antes);
}

/// Cortes en que se movían ficheros con otra carpeta, con lo que tiene que haber después en
/// `motor-anterior/` y en `motor-b200/` si entre medias se puso otro motor.
type Repuesto = (Fase, Cambio, Option<&'static str>, Option<&'static str>);

fn cortes_con_otro_motor_puesto() -> [Repuesto; 4] {
    [
        // Lo apartado estaba a trozos; la descarga sigue entera.
        (Fase::Apartar, adoptar_la_b200(), None, Some("b200")),
        // La descarga estaba a trozos; lo apartado, entero.
        (Fase::Subir, adoptar_la_b200(), Some("b100"), None),
        (Fase::Apartar, volver_de_la_b200(), Some("b100"), None),
        // El que volvía estaba a trozos; el que se dejaba se guarda.
        (Fase::Subir, volver_de_la_b200(), Some("b200"), None),
    ]
}

/// Lo que hay fuera de la carpeta de las herramientas es lo de `caso`, y nada parece entero sin
/// estarlo.
fn comprobar_las_otras(h: &Path, (fase, cambio, anterior, descarga): Repuesto) {
    let caso = format!("{fase:?}, {cambio:?}");
    assert!(!hay_marca(h), "{caso}");
    let en = |carpeta: &str| entero(&h.join(carpeta));
    assert_eq!(
        en(CARPETA_DEL_MOTOR_ANTERIOR).as_deref(),
        anterior,
        "{caso}"
    );
    assert_eq!(en("motor-b200").as_deref(), descarga, "{caso}");
    assert!(esta_vacia(&h.join(CARPETA_DEL_INTERCAMBIO)), "{caso}");
    assert!(!hay_uno_sin_terminar(h), "{caso}");
}

/// Una marca que se quedó, con un motor entero puesto entre medias por otro (una 1.6.0, el guion de
/// preparación): no se mueve nada encima de él, y lo que el cambio dejó a trozos en las otras
/// carpetas no queda como si estuviera entero. También si la recuperación se corta en cualquier
/// punto.
#[test]
fn con_un_motor_entero_nunca_se_mueve_nada_encima() {
    for repuesto in cortes_con_otro_motor_puesto() {
        let (fase, cambio, ..) = repuesto;
        for corte in 0.. {
            let raiz = cortado_en(fase, cambio);
            let h = raiz.path();
            poner(h, "b300");
            let disco = DiscoAveriado::con(Averia::Corte(corte));
            let recuperado = hasta_el_corte(|| recuperar_callando(&disco, h));
            assert_eq!(entero(h).as_deref(), Some("b300"), "{fase:?}, {corte}");
            let sin_corte = recuperado.is_some();
            if let Some(recuperado) = recuperado {
                let esperado = match (fase, cambio) {
                    (Fase::Subir, Cambio::Vuelta { se_deja }) => Recuperado::Vuelta {
                        de: se_deja,
                        a: b("b300"),
                        anotada: true,
                    },
                    _ => Recuperado::Dejado {
                        sigue: Some(b("b300")),
                    },
                };
                assert_eq!(recuperado.unwrap(), Some(esperado), "{fase:?}, {cambio:?}");
                assert!(corte > 1, "{corte}");
            }
            recuperar_callando(&DiscoDeVerdad, h).unwrap();
            assert_eq!(entero(h).as_deref(), Some("b300"), "{fase:?}, {corte}");
            comprobar_las_otras(h, repuesto);
            if sin_corte {
                break;
            }
        }
    }
}

/// Un `llama-server` sin ficha puesto a mano tras el corte, como el de otra marca de tarjeta: no se
/// mueve nada encima de él y no se le pone una ficha.
#[test]
fn con_un_motor_puesto_a_mano_no_se_mueve_nada_encima() {
    let motor = nombre_del_motor_en_este_sistema();
    for repuesto in cortes_con_otro_motor_puesto() {
        let (fase, cambio, ..) = repuesto;
        let raiz = cortado_en(fase, cambio);
        let h = raiz.path();
        assert!(!h.join(&motor).exists(), "{fase:?}");
        for nombre in BIBLIOTECAS.into_iter().chain([motor.as_str()]) {
            std::fs::write(h.join(nombre), "de la persona").unwrap();
        }
        assert_eq!(
            recuperar_callando(&DiscoDeVerdad, h).unwrap(),
            Some(Recuperado::Dejado { sigue: None }),
            "{fase:?}"
        );
        for nombre in BIBLIOTECAS.into_iter().chain([motor.as_str()]) {
            let leido = std::fs::read_to_string(h.join(nombre)).unwrap();
            assert_eq!(leido, "de la persona", "{fase:?}: {nombre}");
        }
        assert!(ficha_junto_a(&h.join(&motor)).is_none());
        comprobar_las_otras(h, repuesto);
    }
}

/// Un motor puesto a mano vale también sin nada en las otras carpetas y con la vuelta por guardar; y
/// sin nada apartado, con el motor entero, no llegó a pasar nada.
#[test]
fn el_motor_puesto_se_reconoce_sin_las_otras_carpetas() {
    let motor = nombre_del_motor_en_este_sistema();
    let recuperar_con = |marca: Marca, con_ficha: bool| {
        let raiz = tempfile::tempdir().unwrap();
        let h = raiz.path();
        poner(h, "b300");
        if !con_ficha {
            std::fs::remove_file(ruta_de_la_ficha(h)).unwrap();
        }
        std::fs::write(h.join(NOMBRE_DE_LA_MARCA), marca.componer()).unwrap();
        let recuperado = recuperar_callando(&DiscoDeVerdad, h).unwrap();
        assert!(!hay_marca(h) && h.join(&motor).is_file(), "{marca:?}");
        recuperado
    };
    let a_mano = Some(Recuperado::Dejado { sigue: None });
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        for fase in [Fase::Apartar, Fase::Subir] {
            assert_eq!(recuperar_con(Marca { fase, cambio }, false), a_mano);
        }
        let fase = Fase::Apartar;
        assert_eq!(recuperar_con(Marca { fase, cambio }, true), None);
    }
    let guardar = Marca {
        fase: Fase::Guardar,
        cambio: volver_de_la_b200(),
    };
    assert_eq!(recuperar_con(guardar, false), a_mano);
}

/// Con otro motor puesto y nada apartado, lo último que se hace es quitar la marca. Si no se puede, se
/// dice.
#[test]
fn si_la_marca_no_se_puede_quitar_se_dice() {
    for cambio in [adoptar_la_b200(), volver_de_la_b200()] {
        let con_otro_puesto = || {
            let raiz = tempfile::tempdir().unwrap();
            poner(raiz.path(), "b300");
            let fase = Fase::Apartar;
            let marca = Marca { fase, cambio }.componer();
            std::fs::write(raiz.path().join(NOMBRE_DE_LA_MARCA), marca).unwrap();
            raiz
        };
        let raiz = con_otro_puesto();
        let hechas = operaciones(|disco| {
            recuperar_callando(disco, raiz.path()).unwrap();
        });
        assert!(!hay_marca(raiz.path()), "{cambio:?}");

        let raiz = con_otro_puesto();
        let disco = DiscoAveriado::con(Averia::Una(hechas - 1));
        let fallo = recuperar_callando(&disco, raiz.path()).unwrap_err();
        assert!(matches!(fallo, Error::PuestaAlDiaDelMotor(_)), "{fallo:?}");
        assert!(hay_marca(raiz.path()), "{cambio:?}");
    }
}

/// Si lo que quedó a trozos no se puede borrar, la marca se queda: es lo único que dice que no está
/// entero. La vez siguiente se termina.
#[test]
fn si_lo_que_quedo_a_trozos_no_se_borra_la_marca_se_queda() {
    struct SinBorrarCarpetas;
    impl Disco for SinBorrarCarpetas {
        fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
            DiscoDeVerdad.renombrar(de, a)
        }
        fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
            DiscoDeVerdad.escribir(ruta, texto)
        }
        fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
            DiscoDeVerdad.borrar_fichero(ruta)
        }
        fn borrar_carpeta(&self, _: &Path) -> Resultado<()> {
            Err(Error::PuestaAlDiaDelMotor("en uso".into()))
        }
        fn anotar_la_vuelta(
            &self,
            herramientas: &Path,
            se_deja: NumeroDeCompilacion,
            en_uso: Option<NumeroDeCompilacion>,
        ) -> Resultado<()> {
            DiscoDeVerdad.anotar_la_vuelta(herramientas, se_deja, en_uso)
        }
    }
    for repuesto in cortes_con_otro_motor_puesto() {
        let raiz = cortado_en(repuesto.0, repuesto.1);
        let h = raiz.path();
        poner(h, "b300");
        let fallo = recuperar_callando(&SinBorrarCarpetas, h).unwrap_err();
        assert!(matches!(fallo, Error::PuestaAlDiaDelMotor(_)), "{fallo:?}");
        assert!(hay_marca(h), "{repuesto:?}");
        recuperar_callando(&DiscoDeVerdad, h).unwrap();
        comprobar_las_otras(h, repuesto);
    }
}

/// Si el guion de preparación se cortó mientras ponía el motor, las bibliotecas de la carpeta pueden
/// ser ya las suyas: no se mueve nada hasta que se repita. Con el motor entero, su carpeta no
/// estorba.
#[test]
fn con_la_preparacion_a_medias_no_se_mezclan_motores() {
    for (fase, cambio, ..) in cortes_con_otro_motor_puesto() {
        let raiz = cortado_en(fase, cambio);
        let h = raiz.path();
        std::fs::create_dir(h.join(CARPETA_DE_LA_PREPARACION)).unwrap();
        std::fs::write(h.join("ggml.dll"), "del guion").unwrap();
        let antes = todo(h);
        let fallo = recuperar_callando(&DiscoDeVerdad, h).unwrap_err();
        assert!(matches!(fallo, Error::MotorAMedias(_)), "{fallo:?}");
        assert!(
            fallo.to_string().contains(CARPETA_DE_LA_PREPARACION),
            "{fallo}"
        );
        assert_eq!(todo(h), antes, "{fase:?}");
        poner(h, "b300");
        recuperar_callando(&DiscoDeVerdad, h).unwrap();
        assert_eq!(entero(h).as_deref(), Some("b300"), "{fase:?}");
    }
}

/// No se empieza si la carpeta nueva no tiene el motor con su ficha: sigue todo como estaba,
/// también el motor anterior.
#[test]
fn sin_un_motor_entero_que_poner_no_se_empieza() {
    let motor = nombre_del_motor_en_este_sistema();
    for falta in [motor.as_str(), "motor.toml"] {
        let raiz = instalacion(adoptar_la_b200());
        let h = raiz.path();
        std::fs::remove_file(h.join("motor-b200").join(falta)).unwrap();
        let antes = todo(h);
        let fallo = cambiar_callando(&DiscoDeVerdad, h, adoptar_la_b200()).unwrap_err();
        assert!(fallo.to_string().contains("motor-b200"), "{fallo}");
        assert_eq!(todo(h), antes, "{falta}");
    }
}

/// Lo que dejaba una vuelta atrás de la 1.6.0 que fallaba con el motor ya cambiado: la b200 en
/// `motor-intercambio/`, sin marca y sin rechazar. Se termina.
#[test]
fn el_motor_olvidado_en_el_intercambio_se_guarda_y_se_rechaza() {
    let raiz = tempfile::tempdir().unwrap();
    let h = raiz.path();
    poner(h, "b100");
    std::fs::create_dir(h.join(CARPETA_DEL_MOTOR_ANTERIOR)).unwrap();
    poner(&h.join(CARPETA_DEL_INTERCAMBIO), "b200");
    assert!(hay_uno_sin_terminar(h));
    assert_eq!(
        recuperar_callando(&DiscoDeVerdad, h).unwrap(),
        Some(Recuperado::Vuelta {
            de: b("b200"),
            a: b("b100"),
            anotada: true
        })
    );
    assert_eq!(entero(h).as_deref(), Some("b100"));
    assert_eq!(
        entero(&h.join(CARPETA_DEL_MOTOR_ANTERIOR)).as_deref(),
        Some("b200")
    );
    assert_eq!(rechazadas::leer(h), [b("b200")]);
    assert!(!h.join(CARPETA_DEL_INTERCAMBIO).exists());
    assert!(!hay_marca(h));
}

/// Si `motor-anterior/` ya tiene otro, o el olvidado es el que está en uso, sobra: se borra, y no se
/// rechaza nada. Si no se puede borrar, se dice.
#[test]
fn el_motor_olvidado_que_sobra_se_borra() {
    for (en_uso, anterior) in [("b200", None), ("b300", Some("b100"))] {
        let raiz = tempfile::tempdir().unwrap();
        let h = raiz.path();
        poner(h, en_uso);
        if let Some(anterior) = anterior {
            poner(&h.join(CARPETA_DEL_MOTOR_ANTERIOR), anterior);
        }
        poner(&h.join(CARPETA_DEL_INTERCAMBIO), "b200");
        let mut avisos = Vec::new();
        let disco = DiscoAveriado::con(Averia::Desde(0));
        assert_eq!(
            recuperar(&disco, h, &mut |aviso| avisos.push(aviso)).unwrap(),
            None
        );
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        assert!(avisos[0].contains(CARPETA_DEL_INTERCAMBIO), "{avisos:?}");
        assert_eq!(recuperar_callando(&DiscoDeVerdad, h).unwrap(), None);
        assert!(!h.join(CARPETA_DEL_INTERCAMBIO).exists());
        assert!(rechazadas::leer(h).is_empty());
        assert_eq!(entero(h).as_deref(), Some(en_uso));
        assert_eq!(
            entero(&h.join(CARPETA_DEL_MOTOR_ANTERIOR)).as_deref(),
            anterior
        );
    }
}

/// Con el motor en uso a trozos, lo del intercambio puede ser lo único que queda: no se toca.
#[test]
fn con_el_motor_a_trozos_el_intercambio_no_se_toca() {
    let raiz = tempfile::tempdir().unwrap();
    let h = raiz.path();
    poner(h, "b100");
    std::fs::remove_file(h.join(nombre_del_motor_en_este_sistema())).unwrap();
    poner(&h.join(CARPETA_DEL_INTERCAMBIO), "b200");
    poner(&h.join(CARPETA_DEL_MOTOR_ANTERIOR), "b50");
    let antes = todo(h);
    assert_eq!(recuperar_callando(&DiscoDeVerdad, h).unwrap(), None);
    assert_eq!(todo(h), antes);
}

/// Se volvió a poner la que se dejó antes de poder anotarla: no se rechaza la que está en uso.
#[test]
fn la_que_vuelve_a_estar_en_uso_no_se_rechaza() {
    let raiz = tempfile::tempdir().unwrap();
    poner(raiz.path(), "b200");
    rechazadas::anotar(raiz.path(), b("b200")).unwrap();
    let marca = Marca {
        fase: Fase::Guardar,
        cambio: volver_de_la_b200(),
    };
    std::fs::write(raiz.path().join(NOMBRE_DE_LA_MARCA), marca.componer()).unwrap();
    recuperar_callando(&DiscoDeVerdad, raiz.path()).unwrap();
    assert!(rechazadas::leer(raiz.path()).is_empty());
    assert!(!hay_marca(raiz.path()));
}

/// Lo primero al guardar es anotar el rechazo; si no se puede, lo demás se hace igual y la marca se
/// queda para repetirlo.
#[test]
fn el_rechazo_se_anota_lo_primero_y_si_falla_se_repite() {
    struct ConOrden(RefCell<Vec<&'static str>>);
    impl Disco for ConOrden {
        fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
            self.0.borrow_mut().push("mover");
            DiscoDeVerdad.renombrar(de, a)
        }
        fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
            DiscoDeVerdad.escribir(ruta, texto)
        }
        fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
            DiscoDeVerdad.borrar_fichero(ruta)
        }
        fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()> {
            DiscoDeVerdad.borrar_carpeta(carpeta)
        }
        fn anotar_la_vuelta(
            &self,
            _: &Path,
            _: NumeroDeCompilacion,
            _: Option<NumeroDeCompilacion>,
        ) -> Resultado<()> {
            self.0.borrow_mut().push("anotar");
            Err(Error::PuestaAlDiaDelMotor("sin sitio".into()))
        }
    }
    let raiz = cortado_en(Fase::Subir, volver_de_la_b200());
    let h = raiz.path();
    let disco = ConOrden(RefCell::default());
    let mut avisos = Vec::new();
    let recuperado = recuperar(&disco, h, &mut |aviso| avisos.push(aviso)).unwrap();
    assert_eq!(
        recuperado,
        Some(Recuperado::Vuelta {
            de: b("b200"),
            a: b("b100"),
            anotada: false
        })
    );
    let orden = disco.0.into_inner();
    let anotar = orden.iter().position(|paso| *paso == "anotar").unwrap();
    // Tras anotar se mueven los cinco ficheros de la que se deja.
    assert_eq!(orden.len() - anotar, 1 + BIBLIOTECAS.len() + 2);
    assert_eq!(avisos.len(), 1, "{avisos:?}");
    assert!(
        avisos[0].contains("b200") && avisos[0].contains("sin sitio"),
        "{avisos:?}"
    );
    assert_eq!(
        entero(&h.join(CARPETA_DEL_MOTOR_ANTERIOR)).as_deref(),
        Some("b200")
    );
    assert!(hay_marca(h));
    recuperar_callando(&DiscoDeVerdad, h).unwrap();
    assert!(!como_queda(h, volver_de_la_b200(), "la vez siguiente"));
}

/// Si al guardar la que se deja solo falla mover ficheros, y ni los ya movidos vuelven, queda
/// repartida entre dos carpetas: la marca se queda, y la vez siguiente termina de guardarla.
#[test]
fn la_que_se_deja_repartida_se_termina_de_guardar() {
    /// No mueve nada desde que toca la ficha del intercambio; lo demás del disco va bien.
    struct SinMoverDesdeLaFicha(Cell<bool>);
    impl Disco for SinMoverDesdeLaFicha {
        fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
            if de.ends_with(Path::new(CARPETA_DEL_INTERCAMBIO).join("motor.toml")) {
                self.0.set(true);
            }
            if self.0.get() {
                return Err(Error::PuestaAlDiaDelMotor("en uso".into()));
            }
            DiscoDeVerdad.renombrar(de, a)
        }
        fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
            DiscoDeVerdad.escribir(ruta, texto)
        }
        fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
            DiscoDeVerdad.borrar_fichero(ruta)
        }
        fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()> {
            DiscoDeVerdad.borrar_carpeta(carpeta)
        }
        fn anotar_la_vuelta(
            &self,
            herramientas: &Path,
            se_deja: NumeroDeCompilacion,
            en_uso: Option<NumeroDeCompilacion>,
        ) -> Resultado<()> {
            DiscoDeVerdad.anotar_la_vuelta(herramientas, se_deja, en_uso)
        }
    }
    let raiz = instalacion(volver_de_la_b200());
    let h = raiz.path();
    let disco = SinMoverDesdeLaFicha(Cell::new(false));
    let mut avisos = Vec::new();
    let hecho = cambiar(&disco, h, volver_de_la_b200(), &mut |aviso| {
        avisos.push(aviso)
    })
    .unwrap();
    assert!(hecho.anotada);
    assert_eq!(entero(h).as_deref(), Some("b100"));
    assert_eq!(avisos.len(), 1, "{avisos:?}");
    assert!(entero(&h.join(CARPETA_DEL_MOTOR_ANTERIOR)).is_none());
    assert!(entero(&h.join(CARPETA_DEL_INTERCAMBIO)).is_none());
    assert!(hay_marca(h));
    recuperar_callando(&DiscoDeVerdad, h).unwrap();
    assert!(!como_queda(h, volver_de_la_b200(), "la vez siguiente"));
}
