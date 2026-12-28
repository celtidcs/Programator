//! El fichero del registro: qué se guarda de cada modelo medido, y cómo se lee y se escribe.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::encargos_evaluados::EncargoEvaluado;
use crate::banco::resultados::FilaDeDesempeno;
use crate::error::{Error, Resultado};
use crate::ficheros;
use crate::motor::encaje::{MedidaDelBanco, RepartoMedido};
use crate::motor::fichero_de_modelo::con_extension;
use crate::motor::partes::{modelo_de_lo_medido, nombre_del_modelo};

/// Las conversaciones en paralelo de una entrada que no las guarda. Las primeras versiones del
/// registro no las guardaban, y el encaje daba por hecho que el banco medía con una; `[motor]
/// paralelo` vale 1 de fábrica.
const PARALELO_SIN_ANOTAR: u32 = 1;

/// Todo el registro: una entrada por modelo y tarjeta.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registro {
    #[serde(default)]
    pub modelo: Vec<EntradaDeModelo>,
}

/// Lo que el banco midió de un modelo en una tarjeta, y la tanda de la que sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntradaDeModelo {
    /// El nombre del modelo, como lo guarda la tanda. Es por lo que la guía busca la entrada. En las
    /// de antes de la 1.8.0 puede ser el de una parte: el que vale lo da
    /// [`EntradaDeModelo::modelo`].
    pub nombre: String,
    pub huella_sha256: String,
    /// Los bytes del modelo que se midió, con todas sus partes. Opcional, para que los registros de antes
    /// de la 1.8.0, que no lo guardan, se lean: lo que pesaba lo da [`EntradaDeModelo::pesaba`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    pub tarjeta: String,
    pub compilacion_motor: String,
    pub version_programator: String,
    /// La fecha y hora de la tanda, tal como la guarda el banco.
    pub medido_el: String,
    /// El nombre de la carpeta de la tanda, dentro de los resultados del banco.
    pub tanda: String,
    pub semillas: Vec<i64>,
    pub capas_en_gpu: Option<u32>,
    /// Lo que se quedó en la CPU al medir. Opcional, para que los registros anteriores a la 1.8.0,
    /// que no lo guardan, se lean: valen como nada en ella.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reparto: Option<RepartoMedido>,
    pub contexto: u32,
    pub cache_kv: String,
    /// Las conversaciones en paralelo de la tanda. Opcional, para que los registros de antes del
    /// 23/11/2026, que no lo guardan, se lean: valen como [`PARALELO_SIN_ANOTAR`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paralelo: Option<u32>,
    pub vram_ocupada_mib: Option<u64>,
    pub generando_tokens_por_segundo: Option<f64>,
    pub leyendo_tokens_por_segundo: Option<f64>,
    pub familias: NotasDeFamilia,
    /// Una por fila de desempeño, en el orden de las filas.
    pub clase: Vec<NotaDeClase>,
    /// El día en que se retiró el modelo («AAAA-MM-DD»), si se retiró. El registro conserva sus
    /// cifras, pero la guía ya no lo ofrece. Opcional, para que los registros de antes se lean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retirado_el: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motivo_de_retirada: Option<String>,
    /// Cómo se puntuaron los encargos de código de la tanda: ejecutando sus pruebas ocultas,
    /// leyéndolos con su rúbrica, o mezclado. Sin él, no se sabe: las entradas de antes del
    /// 13/11/2026 no lo traen, y la revisión no compara sus cifras de código con las de otras.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codigo_puntuado_con: Option<CodigoPuntuadoCon>,
    /// De dónde se descargó el fichero, para poder reponerlo si falta de la carpeta de modelos.
    /// Opcional: los registros de antes del 24/11/2026 no lo guardan, y la revisión lo completa
    /// por la huella cuando la encuentra en una búsqueda o en una lista de candidatos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origen: Option<Origen>,
    /// Los encargos y las semillas de los que salen las notas: solo se comparan con las que salen de
    /// los mismos. Sin él, no se sabe: los registros de antes de la 1.8.0 no lo guardan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encargos_evaluados: Option<Vec<EncargoEvaluado>>,
    /// Se anotó, hasta la 1.7.1, con una tanda cortada. No se guarda: se ve al leer, mirando la tanda
    /// ([`super::con_sus_tandas`]).
    #[serde(skip)]
    pub tanda_cortada: bool,
}

/// De dónde salió el fichero de un modelo: el repositorio de Hugging Face y el nombre del fichero
/// allí, que no tiene por qué ser el de la carpeta de modelos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origen {
    /// El repositorio, como «autor/nombre».
    pub repositorio: String,
    /// El nombre del fichero dentro del repositorio.
    pub fichero: String,
    /// Los bytes del fichero, si se sabían al anotarlo. Sirve para desempatar sin tenerlo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<u64>,
    /// Los ficheros de un modelo partido en varios, por orden; `fichero` es entonces el primero y
    /// `tamano`, la suma. Sin ellos no se podría volver a bajar: la huella del modelo es la del
    /// conjunto. Opcional: ni los modelos de un solo fichero ni los registros de antes de la 1.8.0
    /// los llevan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partes: Option<Vec<ParteDelOrigen>>,
}

/// Uno de los ficheros de un modelo partido, tal como está en su repositorio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParteDelOrigen {
    pub nombre: String,
    pub tamano: u64,
    pub huella_sha256: String,
}

/// Cómo se puntuaron los encargos de código de una tanda. Una nota de pruebas y una de rúbrica no
/// son comparables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodigoPuntuadoCon {
    /// Todas sus semillas de código, ejecutando las pruebas ocultas.
    PruebasOcultas,
    /// Todas, leyendo el código con la rúbrica.
    Rubrica,
    /// Unas de una forma y otras de la otra.
    Mixto,
    /// Ninguna semilla de código entregó: todas valen 0, se puntúe como se puntúe, y se comparan
    /// con cualquier forma.
    SinEntregas,
}

/// La nota media de cada familia del banco, sobre 5. Falta si no se pudo evaluar.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotasDeFamilia {
    pub oficio: Option<f64>,
    pub criterio: Option<f64>,
    pub uso: Option<f64>,
}

/// Una fila de desempeño medida. Sin `nota`, la guía la da como «sin medir».
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotaDeClase {
    pub clase: FilaDeDesempeno,
    pub nota: Option<f64>,
    pub inventados: usize,
    pub tokens_por_segundo: Option<f64>,
}

impl Registro {
    /// Lo que midió el banco de un modelo en una tarjeta, para que `capas_gpu = "auto"` lo use.
    /// Se busca por nombre, como la guía y la revisión: la huella exige leer el fichero entero. No vale
    /// la de uno que no pesa `pesa`, los bytes del que se carga. Si hay varias, [`la_que_cuenta`]; si no
    /// guardó capas o VRAM, no hay medida.
    pub fn medida_para(
        &self,
        nombre: &str,
        tarjeta: &str,
        pesa: Option<u64>,
    ) -> Option<MedidaDelBanco> {
        let entrada = self.la_del_fichero(nombre, Some(tarjeta), pesa)?;
        Some(MedidaDelBanco {
            capas: entrada.capas_en_gpu?,
            vram_ocupada_mib: entrada.vram_ocupada_mib?,
            contexto: entrada.contexto,
            cache_kv: entrada.cache_kv.clone(),
            paralelo: entrada.paralelo.unwrap_or(PARALELO_SIN_ANOTAR),
            reparto: entrada.reparto_medido(),
        })
    }
}

impl Registro {
    /// La medida, en `tarjeta` o en cualquiera, del modelo que se llama `nombre` y se carga con un fichero
    /// que pesa `pesa`: [`la_que_cuenta`], si no consta que pesaba otra cosa. Puede estar retirada.
    pub fn la_del_fichero(
        &self,
        nombre: &str,
        tarjeta: Option<&str>,
        pesa: Option<u64>,
    ) -> Option<&EntradaDeModelo> {
        let las_suyas = self.modelo.iter().filter(|entrada| {
            entrada.nombre == nombre && tarjeta.is_none_or(|tarjeta| entrada.tarjeta == tarjeta)
        });
        la_que_cuenta(las_suyas, pesa).filter(|entrada| !entrada.pesa_otra_cosa(pesa))
    }
}

/// De las medidas de los modelos que se llaman igual en una tarjeta, la que cuenta: la última, sin
/// contar las que pesan otra cosa que el fichero, que pesa `pesa`, ni las retiradas, si hay alguna más.
/// Pesar lo mismo no basta para preferir una: dos versiones de un modelo suelen pesar igual, y de la que
/// se puso a mano no se guarda lo que pesa. No se mira la huella: habría que leer el fichero entero.
pub fn la_que_cuenta<'a>(
    medidas: impl Iterator<Item = &'a EntradaDeModelo>,
    pesa: Option<u64>,
) -> Option<&'a EntradaDeModelo> {
    medidas.max_by_key(|e| {
        (
            !e.pesa_otra_cosa(pesa),
            e.retirado_el.is_none(),
            e.medido_el.as_str(),
        )
    })
}

impl EntradaDeModelo {
    /// Los bytes del modelo que se midió, si se saben: los que guardó la tanda o, si no, los de su origen,
    /// que tiene su misma huella.
    pub fn pesaba(&self) -> Option<u64> {
        let del_origen = || self.origen.as_ref().and_then(|origen| origen.tamano);
        self.tamano.or_else(del_origen)
    }

    /// Si se sabe que el modelo que se midió no pesa `pesa`, los bytes del que hay.
    pub fn pesa_otra_cosa(&self, pesa: Option<u64>) -> bool {
        self.pesaba()
            .zip(pesa)
            .is_some_and(|(medido, hay)| medido != hay)
    }

    /// Lo que estaba en la CPU al medir; si no se guardó, nada.
    pub fn reparto_medido(&self) -> RepartoMedido {
        self.reparto.clone().unwrap_or_default()
    }

    /// Lo que identifica una entrada: el mismo modelo en otra tarjeta da otras cifras.
    pub fn misma_clave(&self, otra: &EntradaDeModelo) -> bool {
        self.huella_sha256 == otra.huella_sha256 && self.tarjeta == otra.tarjeta
    }
}

/// La primera versión de Programator cuyo banco solo da la nota máxima en un fichero limpio si la
/// respuesta lo declara con la línea `SIN HALLAZGOS`. Antes, una respuesta sin hallazgos valía un
/// 5 aunque no dijera nada (`src/banco/puntuacion.rs`, `nota_de_fichero_limpio`).
pub const PRIMERA_VERSION_DEL_FICHERO_LIMPIO: [u64; 3] = [1, 4, 0];

impl EntradaDeModelo {
    /// El modelo del que son sus cifras; ninguno si se midió un trozo de uno partido
    /// ([`modelo_de_lo_medido`]).
    pub fn modelo(&self) -> Option<String> {
        modelo_de_lo_medido(&self.nombre)
    }

    /// Si sus notas de fichero limpio, y la de la familia uso que las incluye en su media, se
    /// midieron con la regla anterior. Una versión que no se entiende cuenta como anterior: no se
    /// sabe con qué regla se midió.
    pub fn de_un_banco_anterior(&self) -> bool {
        es_anterior(
            &self.version_programator,
            PRIMERA_VERSION_DEL_FICHERO_LIMPIO,
        )
    }

    /// Sin las notas que la regla anterior pudo inflar: la del fichero limpio y la de la familia
    /// uso. Las demás no cambian. No se pueden volver a puntuar, porque el enunciado de entonces no
    /// pedía la línea `SIN HALLAZGOS`: hay que volver a medir el modelo.
    pub(super) fn sin_notas_de_un_banco_anterior(mut self) -> Self {
        if self.de_un_banco_anterior() {
            self.familias.uso = None;
            for nota in &mut self.clase {
                if nota.clase == FilaDeDesempeno::FicheroLimpio {
                    nota.nota = None;
                }
            }
        }
        self
    }

    /// Sin ninguna nota si salieron de una tanda cortada: sus medias son de menos encargos.
    fn sin_notas_de_una_tanda_cortada(mut self) -> Self {
        if self.tanda_cortada {
            self.familias = NotasDeFamilia::default();
            for nota in &mut self.clase {
                nota.nota = None;
            }
        }
        self
    }
}

impl Registro {
    /// Los modelos en uso (no retirados) cuyas notas de fichero limpio y de la familia uso se
    /// midieron con un banco anterior, y por eso faltan. Uno que ya se volvió a medir no sale, salvo que
    /// la medida nueva se haya retirado.
    pub fn con_notas_de_un_banco_anterior(&self) -> Vec<&str> {
        let medido_de_nuevo = |nombre: &str| {
            self.modelo
                .iter()
                .filter(|e| e.retirado_el.is_none())
                .any(|e| e.nombre == nombre && !e.de_un_banco_anterior())
        };
        let mut nombres: Vec<&str> = self
            .modelo
            .iter()
            .filter(|e| e.retirado_el.is_none() && e.de_un_banco_anterior())
            .map(|e| e.nombre.as_str())
            .filter(|nombre| !medido_de_nuevo(nombre))
            .collect();
        nombres.sort_unstable();
        nombres.dedup();
        nombres
    }
}

/// Si `version` («MAYOR.MENOR.PARCHE», con o sin «-algo» detrás) es anterior a `umbral`.
fn es_anterior(version: &str, umbral: [u64; 3]) -> bool {
    let numeros: Option<Vec<u64>> = version
        .split('-')
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|parte| parte.trim().parse().ok())
        .collect();
    match numeros.as_deref() {
        Some([mayor, menor, parche]) => [*mayor, *menor, *parche] < umbral,
        _ => true,
    }
}

impl Registro {
    /// El registro con que se decide: cada entrada con el nombre de su modelo, sin las que midieron
    /// un trozo de uno partido, y sin las notas que el banco de antes de la 1.4.0 pudo inflar ni las
    /// de una tanda cortada, que cuentan como sin medir.
    pub fn para_decidir(self) -> Registro {
        Registro {
            modelo: self
                .modelo
                .into_iter()
                .filter_map(|entrada| {
                    let nombre = entrada.modelo()?;
                    Some(EntradaDeModelo { nombre, ..entrada })
                })
                .map(EntradaDeModelo::sin_notas_de_un_banco_anterior)
                .map(EntradaDeModelo::sin_notas_de_una_tanda_cortada)
                .collect(),
        }
    }

    /// Los modelos en uso (no retirados) anotados con una tanda cortada.
    pub fn anotados_con_una_tanda_cortada(&self) -> Vec<&str> {
        self.modelo
            .iter()
            .filter(|e| e.retirado_el.is_none() && e.tanda_cortada)
            .map(|e| e.nombre.as_str())
            .collect()
    }

    /// Los modelos en uso (no retirados) con notas de las que no se sabe de qué encargos salen. Uno
    /// solo en su tarjeta no sale: no hay con quién compararlo.
    pub fn sin_saberse_sus_encargos(&self) -> Vec<&str> {
        let en_uso = || self.modelo.iter().filter(|e| e.retirado_el.is_none());
        en_uso()
            .filter(|e| e.encargos_evaluados.is_none() && !e.tanda_cortada)
            .filter(|e| en_uso().filter(|otra| otra.tarjeta == e.tarjeta).count() > 1)
            .map(|e| e.nombre.as_str())
            .collect()
    }

    /// Las entradas en uso (no retiradas) que midieron un trozo de un modelo partido, y por eso no
    /// cuentan. Las de un modelo que ya se midió entero no salen. Solo las tiene el registro leído
    /// con [`leer_tal_cual`].
    pub fn medidas_de_un_trozo(&self) -> Vec<&str> {
        let medidos_enteros: Vec<String> = self
            .modelo
            .iter()
            .filter_map(EntradaDeModelo::modelo)
            .collect();
        let medido_entero = |trozo: &str| {
            nombre_del_modelo(&con_extension(trozo))
                .is_some_and(|modelo| medidos_enteros.iter().any(|entero| entero == modelo))
        };
        let mut nombres: Vec<&str> = self
            .modelo
            .iter()
            .filter(|e| e.retirado_el.is_none() && e.modelo().is_none())
            .map(|e| e.nombre.as_str())
            .filter(|trozo| !medido_entero(trozo))
            .collect();
        nombres.sort_unstable();
        nombres.dedup();
        nombres
    }
}

/// Lee el registro para decidir con él ([`Registro::para_decidir`]). Un fichero que no existe es
/// un registro vacío: todavía no se ha anotado nada. Quien lo vaya a reescribir lee con
/// [`leer_tal_cual`]: con este, [`escribir`] borraría del fichero las notas de un banco anterior.
pub fn leer(ruta: &Path) -> Resultado<Registro> {
    Ok(leer_tal_cual(ruta)?.para_decidir())
}

/// Lee el registro tal como está en el fichero, con las notas de un banco anterior: son medidas
/// del usuario, y reescribir el registro no las quita.
pub fn leer_tal_cual(ruta: &Path) -> Resultado<Registro> {
    let texto = ficheros::leer_si_existe(ruta)?;
    toml::from_str(&texto)
        .map_err(|causa| Error::Registro(super::mensajes::registro_que_no_se_lee(ruta, &causa)))
}

/// Escribe el registro entero. Si se leyó para reescribirlo, con [`leer_tal_cual`].
pub fn escribir(ruta: &Path, registro: &Registro) -> Resultado<()> {
    let texto = toml::to_string(registro)
        .map_err(|causa| Error::Registro(super::mensajes::registro_sin_componer(&causa)))?;
    ficheros::escribir(ruta, &texto)
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::registro::encargos_evaluados::pruebas::de_todas_las_categorias;

    /// Una entrada completa, con las cifras de la tanda del 12/11/2026.
    pub(crate) fn entrada_de_ejemplo() -> EntradaDeModelo {
        EntradaDeModelo {
            nombre: "devstral-small-2-24b-Q4_K_M".into(),
            huella_sha256: "abc123".into(),
            tamano: None,
            tarjeta: "NVIDIA GeForce RTX 4070 Ti SUPER".into(),
            compilacion_motor: "b10993".into(),
            version_programator: "1.4.0".into(),
            medido_el: "2026-11-12 12:19".into(),
            tanda: "2026-11-12-1219-devstral-small-2-24b-Q4_K_M".into(),
            semillas: vec![42, 43, 44],
            capas_en_gpu: Some(34),
            reparto: None,
            contexto: 32768,
            cache_kv: "q8_0".into(),
            paralelo: None,
            vram_ocupada_mib: Some(13763),
            generando_tokens_por_segundo: Some(10.5),
            leyendo_tokens_por_segundo: Some(1013.9),
            familias: NotasDeFamilia {
                oficio: Some(1.8),
                criterio: Some(2.1),
                uso: Some(2.8),
            },
            clase: vec![
                NotaDeClase {
                    clase: FilaDeDesempeno::FuncionAcotada,
                    nota: Some(5.0),
                    inventados: 0,
                    tokens_por_segundo: Some(10.6),
                },
                NotaDeClase {
                    clase: FilaDeDesempeno::Diagnostico,
                    nota: None,
                    inventados: 0,
                    tokens_por_segundo: None,
                },
            ],
            retirado_el: None,
            motivo_de_retirada: None,
            codigo_puntuado_con: None,
            origen: None,
            encargos_evaluados: Some(de_todas_las_categorias(&[42, 43, 44])),
            tanda_cortada: false,
        }
    }

    #[test]
    fn la_medida_se_busca_por_nombre_y_tarjeta_y_vale_la_tanda_mas_reciente() {
        let vieja = entrada_de_ejemplo();
        let mut nueva = entrada_de_ejemplo();
        nueva.medido_el = "2026-11-20 10:00".into();
        nueva.capas_en_gpu = Some(36);
        let mut otra_tarjeta = entrada_de_ejemplo();
        otra_tarjeta.tarjeta = "otra".into();
        otra_tarjeta.capas_en_gpu = Some(1);
        let registro = Registro {
            modelo: vec![vieja.clone(), nueva, otra_tarjeta],
        };

        let medida = registro
            .medida_para(&vieja.nombre, &vieja.tarjeta, None)
            .unwrap();

        assert_eq!(medida.capas, 36);
        assert_eq!(medida.vram_ocupada_mib, 13763);
        assert_eq!(medida.contexto, 32768);
        assert_eq!(medida.cache_kv, "q8_0");
        assert_eq!(
            registro.medida_para("otro-modelo", &vieja.tarjeta, None),
            None
        );
    }

    /// No vale la medida de un fichero que pesa otra cosa que el que se carga. La que no guardó lo que
    /// pesaba, como las de la 1.7.1 puestas a mano, vale; y si no se sabe lo que pesa el de ahora, todas.
    /// Entre las que valen, la última, y una retirada solo si no hay otra.
    #[test]
    fn la_medida_de_un_fichero_que_pesa_otra_cosa_no_vale() {
        let medida = |dia: u8, capas: u32, pesaba: Option<u64>, retirada: bool| {
            let mut e = entrada_de_ejemplo();
            e.medido_el = format!("2026-12-0{dia} 10:00");
            e.capas_en_gpu = Some(capas);
            e.retirado_el = retirada.then(|| "2026-12-09".into());
            e.origen = pesaba.map(|bytes| Origen {
                repositorio: "r".into(),
                fichero: "f.gguf".into(),
                tamano: Some(bytes),
                partes: None,
            });
            e
        };
        let grande = medida(1, 20, Some(9), false);
        let pequeno = medida(2, 41, Some(3), false);
        let sin_peso = medida(1, 30, None, false);
        let retirada = medida(3, 35, Some(9), true);
        for (medidas, pesa, capas) in [
            (vec![&grande, &pequeno], Some(9), Some(20)),
            (vec![&grande, &pequeno], Some(3), Some(41)),
            (vec![&grande, &pequeno], None, Some(41)),
            (vec![&pequeno], Some(9), None),
            (vec![&sin_peso, &pequeno], Some(9), Some(30)),
            (vec![&sin_peso, &pequeno], Some(3), Some(41)),
            (vec![&grande, &retirada], Some(9), Some(20)),
            (vec![&pequeno, &retirada], Some(9), Some(35)),
        ] {
            let registro = Registro {
                modelo: medidas.into_iter().cloned().collect(),
            };
            let medida = registro.medida_para(&grande.nombre, &grande.tarjeta, pesa);
            assert_eq!(medida.map(|m| m.capas), capas, "{pesa:?} {registro:?}");
        }
        // El peso que guardó la tanda vale igual que el del origen.
        let mut de_la_tanda = sin_peso.clone();
        de_la_tanda.tamano = Some(3);
        for (pesa, vale) in [(Some(3), true), (Some(9), false), (None, true)] {
            let registro = Registro {
                modelo: vec![de_la_tanda.clone()],
            };
            let medida = registro.medida_para(&grande.nombre, &grande.tarjeta, pesa);
            assert_eq!(medida.is_some(), vale, "{pesa:?}");
        }
    }

    /// La medida lleva el reparto con que se tomó; las entradas de antes, que no lo guardan, se leen
    /// y cuentan como nada en la RAM.
    #[test]
    fn la_medida_lleva_el_reparto_y_sin_anotar_es_nada_en_la_ram() {
        let antigua = entrada_de_ejemplo();
        let mut con_reparto = entrada_de_ejemplo();
        con_reparto.tarjeta = "otra".into();
        let en_la_ram = RepartoMedido {
            expertos_en_cpu: 12,
            ffn_en_cpu: 3,
            cache_en_cpu: true,
            tensores_en_cpu: vec!["output".into()],
            cache_k: Some("q4_0".into()),
            cache_v: None,
        };
        con_reparto.reparto = Some(en_la_ram.clone());
        let texto = toml::to_string(&Registro {
            modelo: vec![antigua.clone(), con_reparto.clone()],
        })
        .unwrap();
        assert_eq!(texto.matches("[modelo.reparto]").count(), 1, "{texto}");
        let registro: Registro = toml::from_str(&texto).unwrap();
        let reparto = |tarjeta: &str| {
            registro
                .medida_para(&antigua.nombre, tarjeta, None)
                .unwrap()
                .reparto
        };
        assert_eq!(reparto(&antigua.tarjeta), RepartoMedido::default());
        assert_eq!(reparto(&con_reparto.tarjeta), en_la_ram);
    }

    /// La medida lleva las conversaciones en paralelo con que se tomó; las
    /// entradas de antes, que no las guardan, cuentan como una.
    #[test]
    fn la_medida_lleva_las_conversaciones_en_paralelo_y_sin_anotar_son_una() {
        let antigua = entrada_de_ejemplo();
        let mut con_dos = entrada_de_ejemplo();
        con_dos.tarjeta = "otra".into();
        con_dos.paralelo = Some(2);
        let registro = Registro {
            modelo: vec![antigua.clone(), con_dos.clone()],
        };

        let de_la_antigua = registro.medida_para(&antigua.nombre, &antigua.tarjeta, None);
        let de_la_nueva = registro.medida_para(&con_dos.nombre, &con_dos.tarjeta, None);

        assert_eq!(de_la_antigua.map(|m| m.paralelo), Some(1));
        assert_eq!(de_la_nueva.map(|m| m.paralelo), Some(2));
    }

    #[test]
    fn una_entrada_sin_paralelo_se_escribe_sin_la_clave_y_se_lee_igual() {
        let antigua = Registro {
            modelo: vec![entrada_de_ejemplo()],
        };

        let texto = toml::to_string(&antigua).unwrap();
        let leida: Registro = toml::from_str(&texto).unwrap();

        assert!(!texto.contains("paralelo"), "{texto}");
        assert_eq!(leida, antigua);
    }

    #[test]
    fn sin_capas_o_sin_vram_no_hay_medida() {
        let mut sin_capas = entrada_de_ejemplo();
        sin_capas.capas_en_gpu = None;
        let mut sin_vram = entrada_de_ejemplo();
        sin_vram.vram_ocupada_mib = None;
        for entrada in [sin_capas, sin_vram] {
            let registro = Registro {
                modelo: vec![entrada.clone()],
            };
            assert_eq!(
                registro.medida_para(&entrada.nombre, &entrada.tarjeta, None),
                None
            );
        }
    }

    #[test]
    fn un_registro_sin_las_claves_de_la_retirada_se_lee_y_se_escribe_igual() {
        let registro = Registro {
            modelo: vec![entrada_de_ejemplo()],
        };
        let de_antes = toml::to_string(&registro).unwrap();
        assert!(!de_antes.contains("retirad"), "{de_antes}");

        let leido: Registro = toml::from_str(&de_antes).unwrap();
        assert_eq!(leido, registro);
        assert_eq!(toml::to_string(&leido).unwrap(), de_antes);
    }

    #[test]
    fn como_se_puntuo_el_codigo_se_guarda_y_una_entrada_antigua_sin_el_dato_se_lee() {
        let mut entrada = entrada_de_ejemplo();
        let antigua = toml::to_string(&Registro {
            modelo: vec![entrada.clone()],
        })
        .unwrap();
        assert!(!antigua.contains("codigo_puntuado_con"), "{antigua}");
        assert_eq!(
            toml::from_str::<Registro>(&antigua).unwrap().modelo[0].codigo_puntuado_con,
            None
        );

        entrada.codigo_puntuado_con = Some(CodigoPuntuadoCon::Rubrica);
        let registro = Registro {
            modelo: vec![entrada],
        };
        let texto = toml::to_string(&registro).unwrap();
        assert!(
            texto.contains("codigo_puntuado_con = \"rubrica\""),
            "{texto}"
        );
        assert_eq!(toml::from_str::<Registro>(&texto).unwrap(), registro);
    }

    /// Un registro de antes del 24/11/2026 no guarda de dónde salió cada modelo: se lee, y al
    /// escribirlo no gana ninguna clave.
    #[test]
    fn un_registro_sin_origen_se_lee_y_se_escribe_igual() {
        let registro = Registro {
            modelo: vec![entrada_de_ejemplo()],
        };
        let de_antes = toml::to_string(&registro).unwrap();
        assert!(!de_antes.contains("origen"), "{de_antes}");

        let leido: Registro = toml::from_str(&de_antes).unwrap();

        assert_eq!(leido.modelo[0].origen, None);
        assert_eq!(toml::to_string(&leido).unwrap(), de_antes);
    }

    #[test]
    fn el_origen_hace_ida_y_vuelta() {
        let mut entrada = entrada_de_ejemplo();
        entrada.origen = Some(Origen {
            repositorio: "unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF".into(),
            fichero: "Devstral-Small-2-24B-Instruct-2512-Q4_K_M.gguf".into(),
            tamano: Some(14_334_000_000),
            partes: None,
        });
        let registro = Registro {
            modelo: vec![entrada],
        };

        let texto = toml::to_string(&registro).unwrap();

        assert!(texto.contains("[modelo.origen]"), "{texto}");
        assert!(!texto.contains("partes"), "{texto}");
        assert_eq!(toml::from_str::<Registro>(&texto).unwrap(), registro);
    }

    /// Junto al reparto, que también es una tabla dentro de la entrada.
    #[test]
    fn el_origen_de_un_partido_guarda_sus_partes_y_hace_ida_y_vuelta() {
        let parte = |numero: u64| ParteDelOrigen {
            nombre: format!("Q4/m-0000{numero}-of-00002.gguf"),
            tamano: numero,
            huella_sha256: "ab".repeat(32),
        };
        let mut entrada = entrada_de_ejemplo();
        entrada.reparto = Some(RepartoMedido::default());
        entrada.origen = Some(Origen {
            repositorio: "alguien/M-GGUF".into(),
            fichero: parte(1).nombre,
            tamano: Some(3),
            partes: Some(vec![parte(1), parte(2)]),
        });
        let registro = Registro {
            modelo: vec![entrada, entrada_de_ejemplo()],
        };
        let texto = toml::to_string(&registro).unwrap();
        assert_eq!(toml::from_str::<Registro>(&texto).unwrap(), registro);
    }

    /// Un registro tal como lo escribió la 1.7.1, con la medida de un trozo y con una entrada sin
    /// origen: leerlo y reescribirlo no cambia ni un carácter.
    #[test]
    fn un_registro_de_la_1_7_1_se_reescribe_igual() {
        const DE_LA_1_7_1: &str = r#"[[modelo]]
nombre = "m-00001-of-00002"
huella_sha256 = "abc123"
tarjeta = "NVIDIA GeForce RTX 4070 Ti SUPER"
compilacion_motor = "b10993"
version_programator = "1.7.1"
medido_el = "2026-11-12 12:19"
tanda = "2026-11-12-1219-m"
semillas = [42, 43, 44]
capas_en_gpu = 34
contexto = 32768
cache_kv = "q8_0"
paralelo = 1
vram_ocupada_mib = 13763
generando_tokens_por_segundo = 10.5
leyendo_tokens_por_segundo = 1013.9

[modelo.familias]
oficio = 1.8
criterio = 2.1
uso = 2.8

[[modelo.clase]]
clase = "funcion_acotada"
nota = 5.0
inventados = 0
tokens_por_segundo = 10.6

[modelo.origen]
repositorio = "alguien/M-GGUF"
fichero = "m-00001-of-00002.gguf"
tamano = 5

[[modelo]]
nombre = "entero"
huella_sha256 = "def456"
tarjeta = "NVIDIA GeForce RTX 4070 Ti SUPER"
compilacion_motor = "b10993"
version_programator = "1.4.0"
medido_el = "2026-11-12 12:19"
tanda = "2026-11-12-1219-entero"
semillas = [42]
contexto = 32768
cache_kv = "q8_0"

[modelo.familias]
oficio = 1.8

[[modelo.clase]]
clase = "diagnostico"
inventados = 0
"#;
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        ficheros::escribir(&ruta, DE_LA_1_7_1).unwrap();
        escribir(&ruta, &leer_tal_cual(&ruta).unwrap()).unwrap();
        assert_eq!(ficheros::leer(&ruta).unwrap(), DE_LA_1_7_1);
    }

    fn con_nombre(nombre: &str) -> EntradaDeModelo {
        EntradaDeModelo {
            nombre: nombre.into(),
            ..entrada_de_ejemplo()
        }
    }

    /// El aviso pide medir el modelo entero: hecho eso, no vuelve a salir. Otro que solo se parece en
    /// el nombre no lo apaga.
    #[test]
    fn el_trozo_de_un_modelo_ya_medido_entero_no_se_avisa() {
        let registro = Registro {
            modelo: vec![
                con_nombre("medido-00001-of-00002"),
                con_nombre("medido"),
                con_nombre("sin-medir-00001-of-00002"),
                con_nombre("sin-medir-Q4"),
            ],
        };
        assert_eq!(registro.medidas_de_un_trozo(), ["sin-medir-00001-of-00002"]);
    }

    /// Lo medido con la 1.7.1 tomando por un modelo una parte: si era la única, vale con el nombre del
    /// modelo; si había más, sus cifras son las de un trozo. En el fichero no cambia nada.
    #[test]
    fn de_lo_medido_con_una_parte_solo_cuenta_el_modelo_de_una_sola() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        let mut retirada = con_nombre("r-00001-of-00003");
        retirada.retirado_el = Some("2026-12-01".into());
        let registro = Registro {
            modelo: vec![
                con_nombre("de-una-00001-of-00001"),
                con_nombre("de-dos-00001-of-00002"),
                con_nombre("entero"),
                retirada,
            ],
        };
        escribir(&ruta, &registro).unwrap();
        let antes = ficheros::leer(&ruta).unwrap();

        let leido = leer(&ruta).unwrap();
        let nombres: Vec<&str> = leido.modelo.iter().map(|e| e.nombre.as_str()).collect();
        assert_eq!(nombres, ["de-una", "entero"]);
        let medida =
            |nombre: &str| leido.medida_para(nombre, &entrada_de_ejemplo().tarjeta, Some(7));
        assert!(medida("de-una").is_some());
        assert_eq!(medida("de-dos"), None);

        let tal_cual = leer_tal_cual(&ruta).unwrap();
        assert_eq!(tal_cual.medidas_de_un_trozo(), ["de-dos-00001-of-00002"]);
        escribir(&ruta, &tal_cual).unwrap();
        assert_eq!(ficheros::leer(&ruta).unwrap(), antes);
    }

    #[test]
    fn la_retirada_se_guarda_y_se_vuelve_a_leer() {
        let mut entrada = entrada_de_ejemplo();
        entrada.retirado_el = Some("2026-12-01".into());
        entrada.motivo_de_retirada = Some("superado en funcion_acotada".into());
        let registro = Registro {
            modelo: vec![entrada],
        };

        let texto = toml::to_string(&registro).unwrap();
        assert_eq!(toml::from_str::<Registro>(&texto).unwrap(), registro);
    }

    #[test]
    fn el_registro_escrito_se_vuelve_a_leer_igual() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        let registro = Registro {
            modelo: vec![entrada_de_ejemplo()],
        };

        escribir(&ruta, &registro).unwrap();

        assert_eq!(leer(&ruta).unwrap(), registro);
    }

    /// Añade al registro de `ruta` (o a uno vacío) una entrada medida con el banco de la 1.2.0, con
    /// la nota de la familia uso y la del fichero limpio, para ver que quien reescribe el registro
    /// las conserva.
    pub(crate) fn anadir_una_entrada_de_un_banco_anterior(ruta: &Path) -> EntradaDeModelo {
        let mut antigua = con_fichero_limpio("1.2.0");
        antigua.nombre = "medido-con-un-banco-anterior".into();
        antigua.huella_sha256 = "huella-de-un-banco-anterior".into();
        let mut registro = leer_tal_cual(ruta).unwrap();
        registro.modelo.push(antigua.clone());
        escribir(ruta, &registro).unwrap();
        antigua
    }

    /// Si el fichero de `ruta` conserva tal cual la entrada `antigua`, con sus notas.
    pub(crate) fn conserva(ruta: &Path, antigua: &EntradaDeModelo) -> bool {
        leer_tal_cual(ruta).unwrap().modelo.iter().any(|e| {
            e.huella_sha256 == antigua.huella_sha256
                && e.familias == antigua.familias
                && e.clase == antigua.clase
        })
    }

    /// Leer y escribir el registro tal cual no quita nada; `leer` sigue dando sin medir lo de un
    /// banco anterior.
    #[test]
    fn reescribir_el_registro_conserva_las_notas_de_un_banco_anterior() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        let antigua = anadir_una_entrada_de_un_banco_anterior(&ruta);

        escribir(&ruta, &leer_tal_cual(&ruta).unwrap()).unwrap();

        assert!(conserva(&ruta, &antigua));
        assert_eq!(leer(&ruta).unwrap().modelo[0].familias.uso, None);
    }

    fn con_fichero_limpio(version: &str) -> EntradaDeModelo {
        let mut entrada = entrada_de_ejemplo();
        entrada.version_programator = version.into();
        entrada.clase.push(NotaDeClase {
            clase: FilaDeDesempeno::FicheroLimpio,
            nota: Some(5.0),
            inventados: 0,
            tokens_por_segundo: Some(30.0),
        });
        entrada
    }

    /// El banco anterior a la 1.4.0 daba un 5 en el fichero limpio a una respuesta
    /// sin hallazgos que no decía nada. Esa nota y la de la familia uso, que la promedia, se leen
    /// como sin medir; las demás, igual. Desde la 1.4.0, tal cual.
    #[test]
    fn las_notas_del_fichero_limpio_de_un_banco_anterior_se_leen_sin_medir() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        let antigua = con_fichero_limpio("1.2.0");
        let nueva = con_fichero_limpio("1.4.0");
        escribir(
            &ruta,
            &Registro {
                modelo: vec![antigua.clone(), nueva.clone()],
            },
        )
        .unwrap();

        let leido = leer(&ruta).unwrap();

        let limpio = |e: &EntradaDeModelo| {
            e.clase
                .iter()
                .find(|c| c.clase == FilaDeDesempeno::FicheroLimpio)
                .and_then(|c| c.nota)
        };
        assert_eq!(limpio(&leido.modelo[0]), None);
        assert_eq!(leido.modelo[0].familias.uso, None);
        assert_eq!(leido.modelo[0].familias.oficio, antigua.familias.oficio);
        assert_eq!(leido.modelo[0].clase[0], antigua.clase[0]);
        assert_eq!(leido.modelo[1], nueva);
    }

    #[test]
    fn la_version_se_compara_por_sus_numeros() {
        let umbral = PRIMERA_VERSION_DEL_FICHERO_LIMPIO;
        assert!(es_anterior("1.3.9", umbral));
        assert!(es_anterior("0.12.0", umbral));
        assert!(!es_anterior("1.4.0", umbral));
        assert!(!es_anterior("1.10.0", umbral));
        assert!(!es_anterior("2.0.0", umbral));
        assert!(!es_anterior("1.4.1-rc.1", umbral));
        assert!(es_anterior("no es una versión", umbral));
    }

    #[test]
    fn se_dice_que_modelos_en_uso_tienen_notas_de_un_banco_anterior() {
        let con_nombre = |nombre: &str, version: &str| {
            let mut entrada = con_fichero_limpio(version);
            entrada.nombre = nombre.into();
            entrada
        };
        let mut retirado = con_nombre("retirado", "1.2.0");
        retirado.retirado_el = Some("2026-11-20".into());
        let mut nuevo_retirado = con_nombre("con-la-nueva-retirada", "1.4.0");
        nuevo_retirado.retirado_el = Some("2026-11-20".into());
        let registro = Registro {
            modelo: vec![
                con_nombre("con-la-nueva-retirada", "1.2.0"),
                nuevo_retirado,
                con_nombre("antiguo", "1.2.0"),
                con_nombre("nuevo", "1.4.0"),
                con_nombre("medido-otra-vez", "1.2.0"),
                con_nombre("medido-otra-vez", "1.4.0"),
                retirado,
            ],
        };
        assert_eq!(
            registro.con_notas_de_un_banco_anterior(),
            ["antiguo", "con-la-nueva-retirada"]
        );
    }

    #[test]
    fn un_registro_que_no_existe_esta_vacio() {
        let carpeta = tempfile::tempdir().unwrap();

        let registro = leer(&carpeta.path().join("no-existe.toml")).unwrap();

        assert!(registro.modelo.is_empty());
    }

    #[test]
    fn un_registro_roto_da_un_error_que_dice_la_ruta() {
        let carpeta = tempfile::tempdir().unwrap();
        let ruta = carpeta.path().join("registro-de-modelos.toml");
        std::fs::write(&ruta, "[[modelo]]\nnombre = 3\n").unwrap();

        let error = leer(&ruta).unwrap_err().to_string();

        assert!(error.contains("registro-de-modelos.toml"), "{error}");
    }

    #[test]
    fn la_clave_es_el_modelo_y_la_tarjeta() {
        let a = entrada_de_ejemplo();
        let mut otra_tanda = a.clone();
        otra_tanda.tanda = "otra".into();
        let mut otra_tarjeta = a.clone();
        otra_tarjeta.tarjeta = "otra tarjeta".into();

        assert!(a.misma_clave(&otra_tanda));
        assert!(!a.misma_clave(&otra_tarjeta));
    }
}
