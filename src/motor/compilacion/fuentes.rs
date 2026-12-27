//! Las arquitecturas y los pre-tokenizadores que reconoce una compilación de llama.cpp, sacados de
//! sus fuentes: `src/llama-arch.cpp` y `src/llama-vocab.cpp`. Son las listas de cada entrada de
//! `motor/compatibles.toml`.
//!
//! Puro: recibe el texto de cada fichero y no toca disco ni red. La comprobación diaria en GitHub
//! (`herramientas/motor-diario/`) lo usa por la orden oculta `--listas-del-motor`, que escribe las
//! dos listas tal como van en la entrada de la compilación.

/// Dónde está, dentro de la carpeta de las fuentes de llama.cpp, la tabla de arquitecturas.
pub const FUENTE_DE_LAS_ARQUITECTURAS: &str = "src/llama-arch.cpp";

/// Dónde están, dentro de la carpeta de las fuentes de llama.cpp, los pre-tokenizadores.
pub const FUENTE_DE_LOS_PRE_TOKENIZADORES: &str = "src/llama-vocab.cpp";

/// La clave de la lista de arquitecturas en cada `[[compilacion]]` de `motor/compatibles.toml`.
const CLAVE_DE_LAS_ARQUITECTURAS: &str = "arquitecturas";

/// La clave de la lista de pre-tokenizadores en cada `[[compilacion]]` de `motor/compatibles.toml`.
const CLAVE_DE_LOS_PRE_TOKENIZADORES: &str = "pre_tokenizadores";

/// La sangría de cada nombre dentro de una lista, la que ya tiene `motor/compatibles.toml`.
const SANGRIA_DE_LA_LISTA: &str = "    ";

/// Por qué las fuentes no dan las listas. Si pasa con fuentes reales, llama.cpp ha cambiado la
/// forma de esos ficheros y la extracción ya no encuentra lo que busca: hay que mirarla, no dar
/// la compilación por buena con una lista vacía.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FuentesIrreconocibles {
    #[error("no se encuentra ninguna arquitectura en «{FUENTE_DE_LAS_ARQUITECTURAS}»")]
    SinArquitecturas,
    #[error("no se encuentra ningún pre-tokenizador en «{FUENTE_DE_LOS_PRE_TOKENIZADORES}»")]
    SinPreTokenizadores,
}

/// Las dos listas de una compilación, sacadas de sus fuentes y escritas como van en su entrada de
/// `motor/compatibles.toml`: `arquitecturas = [...]` y `pre_tokenizadores = [...]`, un nombre por
/// línea.
///
/// `llama_arch` y `llama_vocab` son el texto de [`FUENTE_DE_LAS_ARQUITECTURAS`] y
/// [`FUENTE_DE_LOS_PRE_TOKENIZADORES`]. Falla si alguna de las dos listas sale vacía.
pub fn listas_en_toml(
    llama_arch: &str,
    llama_vocab: &str,
) -> Result<String, FuentesIrreconocibles> {
    let arquitecturas = arquitecturas_de(llama_arch);
    if arquitecturas.is_empty() {
        return Err(FuentesIrreconocibles::SinArquitecturas);
    }
    let pre_tokenizadores = pre_tokenizadores_de(llama_vocab);
    if pre_tokenizadores.is_empty() {
        return Err(FuentesIrreconocibles::SinPreTokenizadores);
    }
    Ok(format!(
        "{}{}",
        lista_en_toml(CLAVE_DE_LAS_ARQUITECTURAS, &arquitecturas),
        lista_en_toml(CLAVE_DE_LOS_PRE_TOKENIZADORES, &pre_tokenizadores)
    ))
}

/// `clave = [` y un nombre por línea, sangrado y entre comillas, con la barra inversa escapada
/// como pide una cadena básica de TOML (https://toml.io/en/v1.0.0#string).
fn lista_en_toml(clave: &str, nombres: &[String]) -> String {
    let mut texto = format!("{clave} = [\n");
    for nombre in nombres {
        let escapado = nombre.replace('\\', "\\\\");
        texto.push_str(&format!("{SANGRIA_DE_LA_LISTA}\"{escapado}\",\n"));
    }
    texto.push_str("]\n");
    texto
}

/// La tabla de nombres de arquitectura en `src/llama-arch.cpp`
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-arch.cpp#L9): cada línea es
/// `{ LLM_ARCH_X, "nombre" },` y la tabla termina con `};`.
const INICIO_DE_LAS_ARQUITECTURAS: &str = "LLM_ARCH_NAMES = {";

/// El prefijo de cada entrada de esa tabla.
const PREFIJO_DE_ARQUITECTURA: &str = "{ LLM_ARCH_";

/// La arquitectura que llama.cpp pone a lo que no reconoce: no es un nombre que se pueda cargar.
const ARQUITECTURA_DESCONOCIDA: &str = "LLM_ARCH_UNKNOWN";

/// El final de la tabla.
const FIN_DE_LA_TABLA: &str = "};";

/// Cada pre-tokenizador que reconoce `src/llama-vocab.cpp` se compara así
/// (https://github.com/ggml-org/llama.cpp/blob/b13368/src/llama-vocab.cpp#L2503).
const COMPARACION_DEL_PRE_TOKENIZADOR: &str = "tokenizer_pre == \"";

/// Los nombres de arquitectura de `llama-arch.cpp`, en su orden, sin la desconocida.
pub fn arquitecturas_de(llama_arch: &str) -> Vec<String> {
    let Some((_, tabla)) = llama_arch.split_once(INICIO_DE_LAS_ARQUITECTURAS) else {
        return Vec::new();
    };
    tabla
        .lines()
        .map(str::trim)
        .take_while(|linea| !linea.starts_with(FIN_DE_LA_TABLA))
        .filter(|linea| linea.starts_with(PREFIJO_DE_ARQUITECTURA))
        .filter(|linea| !linea.contains(ARQUITECTURA_DESCONOCIDA))
        .filter_map(primera_cadena)
        .collect()
}

/// Los pre-tokenizadores con que compara `llama-vocab.cpp`, en su orden y sin repetir.
pub fn pre_tokenizadores_de(llama_vocab: &str) -> Vec<String> {
    let mut nombres: Vec<String> = Vec::new();
    for (inicio, senal) in llama_vocab.match_indices(COMPARACION_DEL_PRE_TOKENIZADOR) {
        let resto = &llama_vocab[inicio + senal.len()..];
        if let Some((nombre, _)) = resto.split_once('"') {
            if !nombres.iter().any(|ya| ya == nombre) {
                nombres.push(nombre.to_string());
            }
        }
    }
    nombres
}

/// La primera cadena entre comillas de `linea`.
fn primera_cadena(linea: &str) -> Option<String> {
    let (_, resto) = linea.split_once('"')?;
    let (cadena, _) = resto.split_once('"')?;
    Some(cadena.to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Trozo real de `src/llama-arch.cpp` de b10993: el principio y el final de la tabla, y la
    /// tabla siguiente, que no es de arquitecturas.
    const TROZO_DE_LLAMA_ARCH: &str = r#"#include <map>
#include <vector>

static const std::map<llm_arch, const char *> LLM_ARCH_NAMES = {
    { LLM_ARCH_CLIP,             "clip"             }, // dummy, only used by llama-quantize
    { LLM_ARCH_LLAMA,            "llama"            },
    { LLM_ARCH_QWEN4EXP,         "qwen4exp"         },
    { LLM_ARCH_POCKETTTS,        "pockettts"        },
    { LLM_ARCH_UNKNOWN,          "(unknown)"        },
};

static const std::map<llm_kv, const char *> LLM_KV_NAMES = {
    { LLM_KV_GENERAL_TYPE,                    "general.type"                    },
};
"#;

    /// Trozo real de `src/llama-vocab.cpp` de b10993: una comparación suelta, una cadena de
    /// `else if` y varias en una misma condición.
    const TROZO_DE_LLAMA_VOCAB: &str = r#"            const bool is_kimi_k2 = (tokenizer_pre == "kimi-k2");
            } else if (tokenizer_pre == "default") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_DEFAULT;
            } else if (
                    tokenizer_pre == "llama3"   ||
                    tokenizer_pre == "llama-v3" ||
                    tokenizer_pre == "llama-bpe"||
                    tokenizer_pre == "midm-2.0" ||
                    tokenizer_pre == "jina-v5-nano") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_LLAMA3;
            } else if (tokenizer_pre == "kimi-k2") {
"#;

    #[test]
    fn las_arquitecturas_salen_de_su_tabla_sin_la_desconocida() {
        assert_eq!(
            arquitecturas_de(TROZO_DE_LLAMA_ARCH),
            ["clip", "llama", "qwen4exp", "pockettts"]
        );
    }

    /// La tabla termina en su `};`: una línea posterior con la forma de una entrada no es una
    /// arquitectura. En las fuentes de b10993, b12977 y b13368 ninguna línea tras la tabla tiene
    /// esa forma, así que el trozo es de mentira; es el caso que el final de la tabla tiene que
    /// cubrir si llama.cpp añade detrás otra tabla indexada por arquitectura.
    #[test]
    fn lo_que_sigue_al_final_de_la_tabla_no_cuenta() {
        let arch = "LLM_ARCH_NAMES = {\n    { LLM_ARCH_LLAMA, \"llama\" },\n};\n\n\
                    static const std::map<llm_arch, const char *> OTRA_TABLA = {\n    \
                    { LLM_ARCH_LLAMA, \"no-es-una-arquitectura\" },\n};\n";
        assert_eq!(arquitecturas_de(arch), ["llama"]);
    }

    #[test]
    fn sin_la_tabla_no_hay_arquitecturas() {
        assert!(arquitecturas_de("{ LLM_ARCH_LLAMA, \"llama\" },").is_empty());
    }

    #[test]
    fn los_pre_tokenizadores_salen_en_orden_y_sin_repetir() {
        assert_eq!(
            pre_tokenizadores_de(TROZO_DE_LLAMA_VOCAB),
            [
                "kimi-k2",
                "default",
                "llama3",
                "llama-v3",
                "llama-bpe",
                "midm-2.0",
                "jina-v5-nano"
            ]
        );
    }

    /// Trozo real de `src/llama-arch.cpp` de b12977, la compilación de la estable v1.1.1
    /// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-arch.cpp#L1-L14 y #L192-L200):
    /// el principio y el final de la tabla, y la tabla siguiente.
    const TROZO_DE_LLAMA_ARCH_B12977: &str = r#"#include "llama-arch.h"

#include "llama-ext.h"
#include "llama-impl.h"

#include <map>
#include <vector>

static const std::map<llm_arch, const char *> LLM_ARCH_NAMES = {
    { LLM_ARCH_CLIP,             "clip"             }, // dummy, only used by llama-quantize
    { LLM_ARCH_LLAMA,            "llama"            },
    { LLM_ARCH_LLAMA4,           "llama4"           },
    { LLM_ARCH_DECI,             "deci"             },
    { LLM_ARCH_FALCON,           "falcon"           },
    { LLM_ARCH_INKLING2,         "inkling2"         },
    { LLM_ARCH_INKLING2_LOOP,    "inkling2_loop"    },
    { LLM_ARCH_DOMYN_EDGE,       "domynedge"        },
    { LLM_ARCH_UNKNOWN,          "(unknown)"        },
};

static const std::map<llm_kv, const char *> LLM_KV_NAMES = {
    { LLM_KV_GENERAL_TYPE,                           "general.type"                          },
    { LLM_KV_GENERAL_ARCHITECTURE,                   "general.architecture"                  },
"#;

    /// Trozo real de `src/llama-vocab.cpp` de b12977
    /// (https://github.com/ggml-org/llama.cpp/blob/b12977/src/llama-vocab.cpp#L2341,
    /// #L2464-L2482 y #L2580-L2590): la comparación suelta de Kimi, `flint` antes de `default`, y
    /// `qwen35` y `qwen4` en condiciones de una sola línea.
    const TROZO_DE_LLAMA_VOCAB_B12977: &str = r#"            const bool is_kimi_k2 = (tokenizer_pre == "kimi-k2");

                LLAMA_LOG_WARN("%s:                                             \n", __func__);
                pre_type = LLAMA_VOCAB_PRE_TYPE_DEFAULT;
            } else if (tokenizer_pre == "flint") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_FLINT;
                clean_spaces = false;
            } else if (tokenizer_pre == "default") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_DEFAULT;
            } else if (tokenizer_pre == "minicpm5") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_MINICPM5;
                ignore_merges = true;
                clean_spaces = false;
            } else if (
                    tokenizer_pre == "llama3"   ||
                    tokenizer_pre == "llama-v3" ||
                    tokenizer_pre == "llama-bpe"||
                    tokenizer_pre == "falcon3"  ||
                    tokenizer_pre == "falcon-h1" ||
                    tokenizer_pre == "midm-2.0" ||
                    tokenizer_pre == "jina-v5-nano") {
                clean_spaces = false;
            } else if (
                    tokenizer_pre == "qwen35") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_QWEN35;
                clean_spaces = false;
            } else if (
                    tokenizer_pre == "qwen4") {
                pre_type = LLAMA_VOCAB_PRE_TYPE_QWEN35;
                ignore_merges = true;
                clean_spaces = false;
            } else if (
"#;

    #[test]
    fn las_arquitecturas_de_b12977_salen_hasta_el_final_de_su_tabla() {
        assert_eq!(
            arquitecturas_de(TROZO_DE_LLAMA_ARCH_B12977),
            [
                "clip",
                "llama",
                "llama4",
                "deci",
                "falcon",
                "inkling2",
                "inkling2_loop",
                "domynedge"
            ]
        );
    }

    #[test]
    fn los_pre_tokenizadores_de_b12977_traen_flint_y_qwen4() {
        assert_eq!(
            pre_tokenizadores_de(TROZO_DE_LLAMA_VOCAB_B12977),
            [
                "kimi-k2",
                "flint",
                "default",
                "minicpm5",
                "llama3",
                "llama-v3",
                "llama-bpe",
                "falcon3",
                "falcon-h1",
                "midm-2.0",
                "jina-v5-nano",
                "qwen35",
                "qwen4"
            ]
        );
    }

    /// La forma exacta: la que ya tiene `motor/compatibles.toml`, para que la entrada que añade la
    /// comprobación diaria se lea igual que las escritas a mano.
    #[test]
    fn las_listas_se_escriben_como_en_la_lista_de_compatibles() {
        let arch = "LLM_ARCH_NAMES = {\n    { LLM_ARCH_LLAMA, \"llama\" },\n    \
                    { LLM_ARCH_QWEN4EXP, \"qwen4exp\" },\n};\n";
        let vocab = "tokenizer_pre == \"qwen2\" || tokenizer_pre == \"qwen4\"";
        assert_eq!(
            listas_en_toml(arch, vocab).unwrap(),
            "arquitecturas = [\n    \"llama\",\n    \"qwen4exp\",\n]\n\
             pre_tokenizadores = [\n    \"qwen2\",\n    \"qwen4\",\n]\n"
        );
    }

    /// Lo que se escribe, puesto en una entrada, lo lee la lista de compatibles con los mismos
    /// nombres y en el mismo orden.
    #[test]
    fn las_listas_escritas_se_leen_en_una_entrada_de_la_lista() {
        let listas =
            listas_en_toml(TROZO_DE_LLAMA_ARCH_B12977, TROZO_DE_LLAMA_VOCAB_B12977).unwrap();
        let texto = format!(
            "fabrica = \"b12977\"\n\n[[compilacion]]\nversion = \"b12977\"\n\
             fecha = \"2026-12-04\"\nprogramator = \"1.6.0\"\n{listas}\n\
             [[compilacion.paquete]]\nvariante = \"linux-cuda-12.8-x64\"\n\
             nombre = \"llama-b12977-bin-ubuntu-cuda-12.8-x64.tar.gz\"\n\
             sha256 = \"894a5a682bf6dd95782b2f3225da8eb042ec99dc1d934b0d6d8ac1088a2b9ef9\"\n\
             bytes = 229754183\n"
        );
        let lista = super::super::ListaDeCompatibles::leer(&texto).unwrap();
        let entrada = lista.de_fabrica().unwrap();
        assert_eq!(
            entrada.arquitecturas(),
            arquitecturas_de(TROZO_DE_LLAMA_ARCH_B12977)
        );
        assert_eq!(
            entrada.pre_tokenizadores(),
            pre_tokenizadores_de(TROZO_DE_LLAMA_VOCAB_B12977)
        );
    }

    /// Una barra inversa en un nombre se escapa: sin escapar, el TOML no se leería o diría otro
    /// nombre.
    #[test]
    fn una_barra_inversa_en_un_nombre_se_escapa() {
        let arch = "LLM_ARCH_NAMES = {\n    { LLM_ARCH_X, \"a\\b\" },\n};\n";
        let listas = listas_en_toml(arch, "tokenizer_pre == \"qwen2\"").unwrap();
        assert!(listas.contains("    \"a\\\\b\",\n"), "{listas}");
    }

    #[test]
    fn sin_arquitecturas_las_fuentes_no_se_reconocen() {
        assert_eq!(
            listas_en_toml("", TROZO_DE_LLAMA_VOCAB_B12977),
            Err(FuentesIrreconocibles::SinArquitecturas)
        );
    }

    #[test]
    fn sin_pre_tokenizadores_las_fuentes_no_se_reconocen() {
        assert_eq!(
            listas_en_toml(TROZO_DE_LLAMA_ARCH_B12977, "pre_type = DEFAULT;"),
            Err(FuentesIrreconocibles::SinPreTokenizadores)
        );
    }

    /// Las listas de la compilación de fábrica en `motor/compatibles.toml` son las que salen de
    /// sus fuentes. Necesita las fuentes de esa compilación: la carpeta va en
    /// `PROGRAMATOR_FUENTES_DE_LLAMA`, con `src/llama-arch.cpp` y `src/llama-vocab.cpp` dentro.
    #[test]
    #[ignore = "necesita las fuentes de llama.cpp de la compilación de fábrica"]
    fn las_listas_de_la_fabrica_son_las_de_sus_fuentes() {
        let carpeta = std::path::PathBuf::from(
            std::env::var("PROGRAMATOR_FUENTES_DE_LLAMA").expect("falta la carpeta de fuentes"),
        );
        let leer = |fuente: &str| std::fs::read_to_string(carpeta.join(fuente)).unwrap();
        let lista = super::super::lista_incluida().unwrap();
        let fabrica = lista.de_fabrica().unwrap();
        assert_eq!(
            arquitecturas_de(&leer(FUENTE_DE_LAS_ARQUITECTURAS)),
            fabrica.arquitecturas()
        );
        assert_eq!(
            pre_tokenizadores_de(&leer(FUENTE_DE_LOS_PRE_TOKENIZADORES)),
            fabrica.pre_tokenizadores()
        );
    }
}
