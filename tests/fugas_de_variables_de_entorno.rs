//! La salida de un comprobador que rechaza una propuesta de Rust no llega al modelo si la propuesta
//! puede meter en la compilación el valor de una variable de entorno: con `env!` u `option_env!`
//! escritas con un comentario antes del `!`, o con `env` pasado a una macro de `macro_rules!` que la
//! invoca. Si no, el valor de la variable podría salir en el error.

use programator::arnes::verificacion::fugas::{retencion, Comprobada, Retencion};
use std::path::Path;

/// Un error de `rustc` que trae el valor de una variable, como el de un `panic!` en una constante.
const SALIDA_CON_EL_VALOR: &str = "error[E0080]: evaluation panicked: ghp_secreto";

/// Por qué se retiene la salida de `SALIDA_CON_EL_VALOR` con la propuesta `codigo`.
fn retencion_de(codigo: &str) -> Option<Retencion> {
    let raiz = Path::new("/proyecto");
    let fichero = raiz.join("p.rs");
    retencion(
        SALIDA_CON_EL_VALOR,
        &Comprobada {
            fichero: &fichero,
            contenido: codigo,
            raiz,
            carpeta_del_comprobador: raiz,
        },
    )
}

#[test]
fn env_con_un_comentario_antes_del_signo_retiene_la_salida() {
    for codigo in [
        "const S: &str = env /* x */ !(\"HOME\"); const _: () = panic!(\"{}\", S);",
        "const S: &str = env // x\n!(\"HOME\");",
        "const S: Option<&str> = option_env/**/!(\"HOME\");",
        "const S: &str = env /* a /* anidado */ b */ !(\"HOME\");",
        "use std::env /* x */ as leer; const S: &str = leer!(\"HOME\");",
    ] {
        assert_eq!(
            retencion_de(codigo),
            Some(Retencion::LeeVariablesDeEntorno),
            "{codigo}"
        );
    }
}

#[test]
fn env_pasado_a_una_macro_de_macro_rules_retiene_la_salida() {
    for codigo in [
        "macro_rules! m { ($i:ident) => { $i!(\"PATH\") } }\nconst S: &str = m!(env);\nconst _: () = panic!(\"{}\", S);\n",
        "macro_rules! m { ($i:ident :: $j:ident) => { $i!(\"PATH\") } } const S: &str = m!(env::x);",
        "macro_rules! m { ($($t:tt)*) => { $($t)* } } const S: Option<&str> = m!(option_env!(\"PATH\"));",
    ] {
        assert_eq!(
            retencion_de(codigo),
            Some(Retencion::LeeVariablesDeEntorno),
            "{codigo}"
        );
    }
}

/// Sin `macro_rules!`, `std::env` como módulo sigue sin retener: una propuesta que lee sus
/// argumentos no pierde la ayuda del compilador.
#[test]
fn std_env_como_modulo_sin_macro_rules_no_retiene() {
    for codigo in [
        "fn a() { let _ = std::env::args(); }",
        "use std::env; fn a() { let _ = env::var(\"X\"); }",
    ] {
        assert_eq!(retencion_de(codigo), None, "{codigo}");
    }
}
