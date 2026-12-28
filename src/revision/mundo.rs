//! El taller y la mesa de verdad de la revisión autónoma: la descarga de Hugging Face, el motor
//! propio que se suelta, el banco con sus pruebas ocultas, el registro y `programator.toml`.
//!
//! Aquí no se decide nada: el recorrido está en `probar` y en `cerrar`, que se prueban con un
//! taller y una mesa falsos. Lo que sí se decide al montar el mundo (qué rúbricas faltan, cómo se
//! escribe la ruta del sustituto) va en funciones puras con sus pruebas.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::ausentes::{clasificar, Ausentes};
use super::cerrar::Mesa;
use super::donde_se_cargan::DondeSeCargan;
use super::encargo::CandidatoPedido;
use super::lo_medido::{self, FicherosDeLosModelos};
use super::mensajes;
use super::ordenes;
use super::origenes::anotar_con_su_origen;
use super::probados::{self, Probados};
use super::probar::Taller;
use super::propuesta::{ParaRetirar, Procedencia, Propuesta};
use super::reponer;
use super::traer::Traido;
use super::FORMATO_DEL_DIA;
use crate::banco::resultados::{
    leer_con_las_rubricas, rehacer_informe, EstadoDeNota, ResultadosDeTanda, NOMBRE_RESULTADOS,
};
use crate::banco::tanda;
use crate::config::{modelo_por_defecto, Config};
use crate::error::{Error, Resultado};
use crate::motor::carpeta_de_modelos::{bytes_del_modelo, leer};
use crate::motor::hardware::describir_gpu;
use crate::motor::proceso::{self, EstadoServidor, ServidorLocal};
use crate::protocolo::{DetalleEncargo, Latido};
use crate::registro::anotar_tanda::Desenlace;
use crate::registro::con_sus_tandas::leer_para_decidir;
use crate::registro::mensajes::mensaje_no_se_anota;
use crate::registro::modelo::Registro;
use crate::reloj::RelojReal;
use crate::terminal::Terminal;

/// Lo que comparten el taller y la mesa.
pub struct Mundo<'a> {
    /// La configuración de ahora. Si `cerrar` cambia el modelo por defecto, se cambia también aquí.
    pub config: Config,
    pub ruta_de_la_configuracion: PathBuf,
    /// El servidor propio del ciclo, que la revisión suelta antes de pasar el banco.
    pub servidor: &'a RefCell<Option<ServidorLocal>>,
    pub version: &'a str,
    pub carpeta_del_mes: PathBuf,
    /// Si se cambió `[motor] modelo`: quien lleve el ciclo tiene que volver a leer la configuración.
    pub cambio_el_modelo: bool,
    /// Dónde se dice lo que se va haciendo, para que quien mire el canal sepa que no está colgado.
    pub latido: AvisoEnElLatido,
    /// Por dónde se cuenta lo que se va haciendo en la terminal.
    pub terminal: &'a dyn Terminal,
}

/// El latido del ciclo, que la revisión va poniendo al día.
pub struct AvisoEnElLatido {
    pub ruta: PathBuf,
    /// El buzón que pidió la revisión.
    pub buzon: String,
}

impl Mundo<'_> {
    fn comprobar(&self, tanda: &Path) -> Resultado<()> {
        tanda::comprobar(&self.config, tanda, self.terminal)
    }

    fn guardar(&self, probados: &Probados) -> Resultado<()> {
        probados::guardar(&self.carpeta_del_mes, probados)
    }

    fn ruta_del_registro(&self) -> PathBuf {
        self.config
            .resolver(&self.config.agente.registro_de_modelos)
    }
}

impl Taller for Mundo<'_> {
    fn descargar(&mut self, candidato: &CandidatoPedido) -> Resultado<PathBuf> {
        let terminal = self.terminal;
        let traido = ordenes::descargar(
            &self.config,
            &candidato.repositorio,
            &candidato.fichero,
            // La revisión autónoma no baja lo que el motor instalado no carga.
            super::traer::QuienDescarga::LaRevision,
            &mut |aviso| terminal.decir(&mensajes::aviso_de_descarga(&aviso)),
        )?;
        Ok(match traido {
            Traido::Descargado(hecho) => hecho.ruta,
            Traido::YaEstaba(ruta) => ruta,
        })
    }

    fn soltar_motor(&mut self) -> Resultado<()> {
        // Al soltarlo se para el proceso y se espera a que salga: así queda libre la tarjeta.
        drop(self.servidor.borrow_mut().take());
        let puerto = self.config.motor.puerto;
        let clave = crate::motor::clave::vigente(&self.config);
        puerto_tras_soltar(proceso::hay_servidor(puerto, clave.as_ref()), puerto)
    }

    fn pasar_tanda(&mut self, modelo: &Path) -> Resultado<PathBuf> {
        let config = self
            .config
            .clone()
            .con_modelo(Some(&modelo.to_string_lossy()));
        let carpeta_del_banco = self
            .config
            .resolver(&self.config.revision.carpeta_del_banco);
        tanda::pasar(
            &config,
            &carpeta_del_banco,
            self.version,
            &mut RelojReal::desde_ahora(),
            self.terminal,
        )
    }

    fn tanda_ya_anotada(&mut self, modelo: &Path) -> Option<String> {
        let nombre = crate::motor::fichero_de_modelo::nombre_de_modelo(modelo)?;
        let registro = leer_para_decidir(&self.config).ok()?;
        let tarjeta = describir_gpu()?.nombre;
        tanda_que_vale(&registro, &nombre, &tarjeta, bytes_del_modelo(modelo).ok())
    }

    fn comprobar_tanda(&mut self, tanda: &Path) -> Resultado<()> {
        self.comprobar(tanda)
    }

    fn avisar(&mut self, linea: &str) {
        self.terminal.decir(linea);
        Latido::en_atencion(
            crate::calendario::ahora_local(),
            DetalleEncargo::nuevo(&self.latido.buzon, linea),
        )
        .guardar_con_aviso(&self.latido.ruta, self.terminal);
    }

    fn guardar_lo_probado(&mut self, probados: &Probados) -> Resultado<()> {
        self.guardar(probados)
    }
}

impl FicherosDeLosModelos for Mundo<'_> {
    fn con_que_se_carga(&self, nombre: &str) -> Resultado<PathBuf> {
        DondeSeCargan::de(&self.config).el_de(nombre)
    }

    fn es_el_medido(&mut self, ruta: &Path, medido: &Procedencia) -> Resultado<bool> {
        let terminal = self.terminal;
        lo_medido::es_el_medido(ruta, medido, &mut |se_lee, bytes| {
            terminal.decir(&mensajes::va_a_leer_lo_que_se_midio(se_lee, bytes));
        })
    }
}

impl Mesa for Mundo<'_> {
    fn comprobar_tanda(&mut self, tanda: &Path) -> Resultado<()> {
        self.comprobar(tanda)
    }

    fn rubricas_sin_puntuar(&mut self, tanda: &Path) -> Resultado<Vec<PathBuf>> {
        rubricas_sin_puntuar(tanda)
    }

    fn rehacer_informe(&mut self, tanda: &Path) -> Resultado<()> {
        rehacer_informe(&tanda.join(NOMBRE_RESULTADOS)).map(|_| ())
    }

    fn anotar(&mut self, tanda: &Path) -> Resultado<Result<(), String>> {
        let registro = self.ruta_del_registro();
        let revisiones = self.config.resolver(&self.config.revision.carpeta);
        Ok(match anotar_con_su_origen(tanda, &registro, &revisiones)? {
            Desenlace::Anotada(..) => Ok(()),
            Desenlace::NoSeAnota { motivo, conserva } => {
                Err(mensaje_no_se_anota(&motivo, conserva.as_deref(), tanda))
            }
        })
    }

    fn proponer(&mut self, modelo_en_uso: Option<&str>) -> Resultado<Propuesta> {
        ordenes::proponer_con(&self.config, modelo_en_uso.map(str::to_string))
            .map(|hecha| hecha.propuesta)
    }

    fn cambiar_el_modelo_por_defecto(&mut self, nombre: &str) -> Resultado<()> {
        let ruta = como_se_escribe_el_sustituto(&self.config, nombre);
        modelo_por_defecto::cambiar_en(&self.ruta_de_la_configuracion, &ruta)?;
        self.config.motor.modelo = Some(ruta);
        self.cambio_el_modelo = true;
        // El motor propio, si lo hay, tiene cargado el viejo: el siguiente encargo arranca el nuevo.
        drop(self.servidor.borrow_mut().take());
        Ok(())
    }

    fn falta_el_modelo_por_defecto(&self) -> bool {
        self.config.falta_el_modelo()
    }

    fn retirar(&mut self, cual: &ParaRetirar, modelo_en_uso: Option<&str>) -> Resultado<u64> {
        let fichero = crate::motor::fichero_de_modelo::con_extension(&cual.nombre);
        let terminal = self.terminal;
        let mut avisar = |se_lee: &str, bytes| {
            terminal.decir(&mensajes::va_a_leer_lo_que_se_retira(se_lee, bytes));
        };
        let en_uso = modelo_en_uso.map(str::to_string);
        let medida = Some(cual.huella_sha256.clone());
        ordenes::retirar_con(&self.config, &fichero, en_uso, medida, &mut avisar)
            .map(|retirada| retirada.liberados)
    }

    fn guardar_lo_probado(&mut self, probados: &Probados) -> Resultado<()> {
        self.guardar(probados)
    }

    fn ausentes(&mut self, tarjeta: &str, modelo_en_uso: Option<&str>) -> Resultado<Ausentes> {
        let registro = leer_para_decidir(&self.config)?;
        let en_modelos = DondeSeCargan::de(&self.config).modelos_con_tamano()?;
        Ok(clasificar(&registro, tarjeta, &en_modelos, modelo_en_uso))
    }

    fn sacar_del_registro(
        &mut self,
        tarjeta: &str,
        no_utiles: &[ParaRetirar],
    ) -> Resultado<Vec<String>> {
        let dia = crate::calendario::ahora_local()
            .strftime(FORMATO_DEL_DIA)
            .to_string();
        reponer::sacar_del_registro(&self.ruta_del_registro(), no_utiles, tarjeta, &dia)
    }
}

/// La tanda de las notas que cuentan al cerrar la revisión en `tarjeta` del modelo que se llama `nombre`
/// y pesa `pesa`. Las de otro que se llamó igual no son suyas.
fn tanda_que_vale(
    registro: &Registro,
    nombre: &str,
    tarjeta: &str,
    pesa: Option<u64>,
) -> Option<String> {
    registro
        .la_del_fichero(nombre, Some(tarjeta), pesa)
        .filter(|entrada| entrada.retirado_el.is_none() && !entrada.tanda_cortada)
        .map(|entrada| entrada.tanda.clone())
}

/// Las rúbricas de una tanda que siguen sin nota, con su ruta.
pub fn rubricas_sin_puntuar(tanda: &Path) -> Resultado<Vec<PathBuf>> {
    let resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS))?;
    Ok(pendientes(&resultados, tanda))
}

/// Las que faltan por puntuar. De una tanda incompleta, ninguna: no se va a anotar, y pedir que se
/// puntúe pararía el cierre para nada.
fn pendientes(resultados: &ResultadosDeTanda, tanda: &Path) -> Vec<PathBuf> {
    if resultados.incompleta().is_some() {
        return Vec::new();
    }
    resultados
        .encargos
        .iter()
        .flat_map(|e| e.semillas.iter())
        .filter(|s| s.estado == EstadoDeNota::Pendiente)
        .filter_map(|s| s.rubrica.as_deref())
        .map(|rubrica| tanda.join(rubrica))
        .collect()
}

/// El fichero con que se carga el modelo que se llama `nombre` en la carpeta de modelos: de uno
/// partido, la primera parte. Si no se encuentra, el que tendría entero.
fn fichero_del_sustituto(carpeta: &Path, nombre: &str) -> String {
    leer(carpeta)
        .ok()
        .and_then(|modelos| modelos.buscar(nombre).map(str::to_string))
        .unwrap_or_else(|| crate::motor::fichero_de_modelo::con_extension(nombre))
}

/// Lo que se escribe en `programator.toml` para que se cargue el modelo que se llama `nombre` en la
/// carpeta de modelos: con la carpeta que lleva el actual, si con ella se llega al nuevo, o con la de
/// `[revision]`. El actual puede estar en otra, como la subcarpeta de una versión anterior.
fn como_se_escribe_el_sustituto(config: &Config, nombre: &str) -> String {
    let carpeta_de_modelos = &config.revision.carpeta_de_modelos;
    let carpeta = config.resolver(carpeta_de_modelos);
    let fichero = fichero_del_sustituto(&carpeta, nombre);
    let como_el_actual =
        ruta_del_sustituto(config.motor.modelo.as_deref(), carpeta_de_modelos, &fichero);
    let hallado = config
        .localizar_el_modelo(&como_el_actual, &config.resolver(&como_el_actual))
        .ruta;
    let ruta_real = |ruta: &Path| std::fs::canonicalize(ruta).ok();
    let donde_esta = ruta_real(&carpeta.join(&fichero));
    if donde_esta.is_some() && ruta_real(&hallado) == donde_esta {
        como_el_actual
    } else {
        ruta_del_sustituto(None, carpeta_de_modelos, &fichero)
    }
}

/// Cómo se escribe en `programator.toml` el modelo nuevo, que se carga con `fichero`: en la misma
/// carpeta que el actual, tal como esté escrita; sin modelo actual, en la carpeta de modelos de
/// `[revision]`.
fn ruta_del_sustituto(actual: Option<&str>, carpeta_de_modelos: &str, fichero: &str) -> String {
    match actual.and_then(|ruta| ruta.rfind(['/', '\\']).map(|corte| &ruta[..=corte])) {
        Some(carpeta) => format!("{carpeta}{fichero}"),
        None if actual.is_some() => fichero.to_string(),
        None => format!(
            "{}/{fichero}",
            carpeta_de_modelos.trim_end_matches(['/', '\\'])
        ),
    }
}

/// Tras soltar el motor propio, si el puerto quedó libre para el banco. Cualquiera que siga
/// contestando es ajeno, también uno que rechace la clave: el banco no puede arrancar encima.
fn puerto_tras_soltar(estado: EstadoServidor, puerto: u16) -> Resultado<()> {
    match estado {
        EstadoServidor::NoDisponible => Ok(()),
        EstadoServidor::Listo
        | EstadoServidor::Cargando
        | EstadoServidor::RechazaLaClave
        | EstadoServidor::DeOtroUsuario => Err(Error::Revision(mensajes::motor_ajeno(puerto))),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::arnes::clase_pedida::ClasePedida;
    use crate::banco::ficha::{ClaseDeUso, Familia};
    use crate::banco::resultados::guardar;
    use crate::banco::resultados::pruebas::tanda_de_ejemplo;
    use crate::banco::resultados::{FilaDeDesempeno, PuntuadaCon, ResultadoDeEncargo};
    use crate::banco::tanda::CARPETA_DE_RESULTADOS;
    use crate::ficheros::huella_sha256_de_bytes;
    use crate::motor::carpeta_de_modelos::{huella_del_modelo, modelos_con_tamano};
    use crate::registro::anotar_tanda::pruebas::{
        escribir_encargos, guardar_tanda, PASADAS_DE_LA_TANDA_GUARDADA,
    };
    use crate::registro::modelo::{self, Origen};
    use crate::revision::cerrar::{cerrar, Cerrado, Regla};
    use crate::revision::eleccion::{elegir_modelo, ModeloEnUso};
    use crate::revision::probados::{Estado, Probado};
    use crate::revision::propuesta::lo_carga_todo;
    use crate::revision::que_medir::ComoSeMide;

    /// Las notas de otra tarjeta, o las de un modelo retirado, no cuentan en la revisión, así que no
    /// se dice que el modelo las conserva.
    #[test]
    fn solo_se_conserva_lo_que_la_revision_cuenta_en_esta_tarjeta() {
        let entrada = crate::registro::modelo::pruebas::entrada_de_ejemplo();
        let (nombre, tarjeta) = (entrada.nombre.clone(), entrada.tarjeta.clone());
        let tanda = entrada.tanda.clone();
        let mut registro = Registro {
            modelo: vec![entrada],
        };

        let vale = |registro: &Registro, nombre: &str, tarjeta: &str| {
            tanda_que_vale(registro, nombre, tarjeta, Some(9))
        };
        assert_eq!(vale(&registro, &nombre, &tarjeta), Some(tanda));
        assert_eq!(vale(&registro, "otro", &tarjeta), None);
        assert_eq!(vale(&registro, &nombre, "otra tarjeta"), None);
        registro.modelo[0].tanda_cortada = true;
        assert_eq!(vale(&registro, &nombre, &tarjeta), None);
        registro.modelo[0].tanda_cortada = false;
        registro.modelo[0].retirado_el = Some("2026-12-01".into());
        assert_eq!(vale(&registro, &nombre, &tarjeta), None);
    }

    /// De dos medidas con el mismo nombre se conserva la del que pesa lo mismo, aunque no sea la primera
    /// ni la última; si ninguna es suya, no se dice que conserva nada.
    #[test]
    fn no_se_dice_que_se_conservan_las_notas_de_otro_que_se_llamo_igual() {
        let medida = |tanda: &str, dia: u8, pesaba: u64| {
            let mut e = crate::registro::modelo::pruebas::entrada_de_ejemplo();
            e.tanda = tanda.into();
            e.medido_el = format!("2026-12-0{dia} 10:00");
            e.origen = Some(Origen {
                repositorio: "r".into(),
                fichero: "m.gguf".into(),
                tamano: Some(pesaba),
                partes: None,
            });
            e
        };
        let registro = Registro {
            modelo: vec![medida("a", 1, 3), medida("b", 2, 9), medida("c", 3, 3)],
        };
        let entrada = &registro.modelo[0];
        for (pesa, tanda) in [(9, Some("b")), (3, Some("c")), (5, None)] {
            let vale = tanda_que_vale(&registro, &entrada.nombre, &entrada.tarjeta, Some(pesa));
            assert_eq!(vale.as_deref(), tanda, "{pesa}");
        }
    }

    /// La mesa de verdad, con la tarjeta de las tandas de prueba en vez de la de este equipo.
    struct MesaConTarjeta<'a>(Mundo<'a>);

    impl FicherosDeLosModelos for MesaConTarjeta<'_> {
        fn con_que_se_carga(&self, nombre: &str) -> Resultado<PathBuf> {
            self.0.con_que_se_carga(nombre)
        }
        fn es_el_medido(&mut self, ruta: &Path, medido: &Procedencia) -> Resultado<bool> {
            self.0.es_el_medido(ruta, medido)
        }
    }

    impl Mesa for MesaConTarjeta<'_> {
        fn proponer(&mut self, modelo_en_uso: Option<&str>) -> Resultado<Propuesta> {
            let tarjeta = Some("NVIDIA de prueba".to_string());
            ordenes::proponer_en(&self.0.config, tarjeta, modelo_en_uso.map(str::to_string))
                .map(|hecha| hecha.propuesta)
        }
        fn comprobar_tanda(&mut self, tanda: &Path) -> Resultado<()> {
            Mesa::comprobar_tanda(&mut self.0, tanda)
        }
        fn rubricas_sin_puntuar(&mut self, tanda: &Path) -> Resultado<Vec<PathBuf>> {
            self.0.rubricas_sin_puntuar(tanda)
        }
        fn rehacer_informe(&mut self, tanda: &Path) -> Resultado<()> {
            self.0.rehacer_informe(tanda)
        }
        fn anotar(&mut self, tanda: &Path) -> Resultado<Result<(), String>> {
            self.0.anotar(tanda)
        }
        fn falta_el_modelo_por_defecto(&self) -> bool {
            self.0.falta_el_modelo_por_defecto()
        }
        fn cambiar_el_modelo_por_defecto(&mut self, nombre: &str) -> Resultado<()> {
            self.0.cambiar_el_modelo_por_defecto(nombre)
        }
        fn retirar(&mut self, cual: &ParaRetirar, modelo_en_uso: Option<&str>) -> Resultado<u64> {
            self.0.retirar(cual, modelo_en_uso)
        }
        fn guardar_lo_probado(&mut self, probados: &Probados) -> Resultado<()> {
            Mesa::guardar_lo_probado(&mut self.0, probados)
        }
        fn ausentes(&mut self, tarjeta: &str, modelo_en_uso: Option<&str>) -> Resultado<Ausentes> {
            self.0.ausentes(tarjeta, modelo_en_uso)
        }
        fn sacar_del_registro(
            &mut self,
            tarjeta: &str,
            no_utiles: &[ParaRetirar],
        ) -> Resultado<Vec<String>> {
            self.0.sacar_del_registro(tarjeta, no_utiles)
        }
    }

    /// Guarda la tanda de `modelo`, con la misma nota en todo y las pasadas pedidas que se digan.
    fn tanda_de(carpeta: &Path, modelo: &str, nota: f64, pedidas: Option<usize>) {
        guardar_tanda(carpeta, true);
        let mut resultados = leer_con_las_rubricas(&carpeta.join(NOMBRE_RESULTADOS)).unwrap();
        resultados.tanda.modelo = modelo.into();
        // El fichero de cada modelo de estas pruebas lleva dentro su nombre.
        resultados.tanda.huella_sha256 = huella_sha256_de_bytes(modelo.as_bytes());
        resultados.tanda.pasadas_pedidas = pedidas;
        for encargo in &mut resultados.encargos {
            // Sin decir cómo se puntuó su código, no se compararía con el de nadie.
            let con = (encargo.familia == Familia::Oficio).then_some(PuntuadaCon::PruebasOcultas);
            for semilla in &mut encargo.semillas {
                semilla.estado = EstadoDeNota::Evaluada;
                semilla.nota = Some(nota);
                semilla.puntuada_con = con;
            }
        }
        guardar(&resultados, carpeta).unwrap();
    }

    /// Al cerrar la revisión con ficheros de verdad, un candidato con mejor nota sustituye al modelo
    /// por defecto y lo borra; si su tanda está incompleta, no cambia ni borra nada, aunque lo que
    /// llegó a hacer tenga la nota más alta.
    #[test]
    fn una_tanda_incompleta_no_quita_ni_borra_ningun_modelo() {
        // La tercera es de antes de la 1.8.0, y su banco pide cuatro: dos encargos y dos semillas.
        let entera = Some(PASADAS_DE_LA_TANDA_GUARDADA);
        let cortada = entera.map(|pasadas| pasadas + 1);
        for (pedidas, incompleta) in [(entera, false), (cortada, true), (None, true)] {
            let revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 5.0, pedidas));
            let antes = std::fs::read_to_string(revision.registro()).unwrap();

            let regla = revision.cerrar();

            assert_eq!(revision.sigue_el_bueno(), incompleta, "{regla:?}");
            assert_eq!(regla.retirados.is_empty(), incompleta, "{regla:?}");
            assert_eq!(regla.sin_anotar.len(), usize::from(incompleta), "{regla:?}");
            assert!(revision.modelo("candidato").is_file());
            if incompleta {
                assert!(regla.sin_anotar[0].1.contains("no se anota"), "{regla:?}");
                let ahora = std::fs::read_to_string(revision.registro()).unwrap();
                assert_eq!(ahora, antes);
            }
        }
    }

    /// El encargo que tiene de más el banco con que se midió el modelo por defecto.
    const EL_DE_MAS: &str = "E99";

    /// Añade a la tanda guardada una copia de su encargo de dos semillas, con otro nombre: es de la
    /// misma familia, así que la nota de esa familia sale de un encargo más.
    fn con_un_encargo_mas(carpeta: &Path, estado: EstadoDeNota) {
        let mut resultados = leer_con_las_rubricas(&carpeta.join(NOMBRE_RESULTADOS)).unwrap();
        let mut copia = resultados
            .encargos
            .iter()
            .find(|encargo| encargo.semillas.len() == 2)
            .unwrap()
            .clone();
        copia.id = EL_DE_MAS.into();
        for semilla in &mut copia.semillas {
            semilla.nota = semilla.nota.filter(|_| estado == EstadoDeNota::Evaluada);
            semilla.estado = estado;
        }
        resultados.tanda.pasadas_pedidas = resultados
            .tanda
            .pasadas_pedidas
            .map(|pedidas| pedidas + copia.semillas.len());
        resultados.encargos.push(copia);
        guardar(&resultados, carpeta).unwrap();
    }

    /// Una tanda entera de un banco más corto, o a la que le faltó un lenguaje, se anota, pero no
    /// cambia ni borra ningún modelo, y se dice. Con los mismos encargos, sí.
    #[test]
    fn una_tanda_con_menos_encargos_evaluados_no_quita_ni_borra_ningun_modelo() {
        for (el_de_mas, se_compara) in [
            (Some(EstadoDeNota::Evaluada), true),
            (None, false),
            (Some(EstadoDeNota::NoEvaluado), false),
        ] {
            let entera = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let revision = ConUnCandidato::nuevo(|tanda| {
                tanda_de(tanda, "candidato", 5.0, entera);
                if let Some(estado) = el_de_mas {
                    con_un_encargo_mas(tanda, estado);
                }
            });
            let la_del_bueno = revision.raiz.path().join("tanda-larga");
            tanda_de(&la_del_bueno, "bueno", 3.0, entera);
            con_un_encargo_mas(&la_del_bueno, EstadoDeNota::Evaluada);
            revision.anotar(&la_del_bueno);

            let regla = revision.cerrar();

            assert!(regla.sin_anotar.is_empty(), "{el_de_mas:?} {regla:?}");
            assert!(revision.modelo("candidato").is_file());
            assert_eq!(revision.sigue_el_bueno(), !se_compara, "{regla:?}");
            assert_eq!(regla.retirados.is_empty(), !se_compara, "{regla:?}");
            if !se_compara {
                let propuesta = revision.propuesta();
                let fuera = propuesta.fuera.iter().flat_map(|f| &f.modelos);
                let los_de_fuera: Vec<&str> = fuera.map(|(nombre, _)| nombre.as_str()).collect();
                assert!(los_de_fuera.contains(&"candidato"), "{propuesta:?}");
            }
        }
    }

    /// El modelo por defecto es el mejor en el código, puntuado con la rúbrica; el candidato, en lo
    /// demás, con el código puntuado con las pruebas. No se comparan, y no se cambia ni se borra.
    #[test]
    fn el_mejor_en_un_codigo_puntuado_de_otra_forma_no_se_cambia_ni_se_borra() {
        for (la_del_candidato, se_compara) in [
            (PuntuadaCon::Rubrica, true),
            (PuntuadaCon::PruebasOcultas, false),
        ] {
            let tanda = |carpeta: &Path, modelo, de_codigo, las_demas, forma| {
                tanda_de(
                    carpeta,
                    modelo,
                    las_demas,
                    Some(PASADAS_DE_LA_TANDA_GUARDADA),
                );
                let mut resultados =
                    leer_con_las_rubricas(&carpeta.join(NOMBRE_RESULTADOS)).unwrap();
                let oficio = |e: &&mut ResultadoDeEncargo| e.familia == Familia::Oficio;
                for semilla in resultados
                    .encargos
                    .iter_mut()
                    .filter(oficio)
                    .flat_map(|e| &mut e.semillas)
                {
                    semilla.nota = Some(de_codigo);
                    semilla.puntuada_con = Some(forma);
                }
                guardar(&resultados, carpeta).unwrap();
            };
            // Donde se comparan, el candidato gana también en el código.
            let nota = if se_compara { 5.0 } else { 1.0 };
            let revision = ConUnCandidato::nuevo(|carpeta| {
                tanda(carpeta, "candidato", nota, 4.0, la_del_candidato);
            });
            let anterior = revision.raiz.path().join("tanda-con-codigo");
            tanda(&anterior, "bueno", 4.5, 2.0, PuntuadaCon::Rubrica);
            revision.anotar(&anterior);

            let regla = revision.cerrar();

            assert!(regla.sin_anotar.is_empty(), "{regla:?}");
            assert_eq!(revision.sigue_el_bueno(), !se_compara, "{regla:?}");
            assert_eq!(regla.retirados.is_empty(), !se_compara, "{regla:?}");
            assert_eq!(
                regla.sin_decidir.contains(&"bueno".to_string()),
                !se_compara
            );
        }
    }

    /// En un equipo sin un lenguaje del banco, un encargo de código se puntúa con la rúbrica y los
    /// demás con las pruebas. Si a todos se les puntuó igual, la revisión decide. Si el lenguaje se
    /// instaló después de medir a alguno, el que se aparta se queda fuera hasta que se comprueba su
    /// tanda, y los demás se comparan; si el que se aparta es el que está en uso, no se toca a nadie.
    #[test]
    fn con_un_lenguaje_sin_instalar_se_decide_entre_los_que_se_puntuaron_igual() {
        // Quién se midió con el lenguaje instalado: el que está en uso, el candidato y el otro.
        // Después, si siguen el que está en uso y el otro, y a quién hay que medir.
        for (instalado, siguen, por_medir) in [
            ([false, false, false], [false, false], None),
            ([true, true, true], [false, false], None),
            ([true, true, false], [false, true], Some("otro")),
            ([false, true, false], [true, false], None),
            ([true, false, true], [true, false], None),
            ([false, true, true], [true, true], Some("bueno")),
        ] {
            let revision = ConUnCandidato::nuevo(|carpeta| {
                tanda_de_dos_lenguajes(carpeta, "candidato", 4.0, instalado[1]);
            });
            std::fs::write(revision.modelo("otro"), "otro").unwrap();
            let demas = [("bueno", 2.0, instalado[0]), ("otro", 1.0, instalado[2])];
            for (nombre, nota, instalado) in demas {
                tanda_de_dos_lenguajes(&revision.tanda(nombre), nombre, nota, instalado);
                revision.anotar(&revision.tanda(nombre));
            }

            let regla = revision.cerrar();

            assert!(regla.sin_anotar.is_empty(), "{regla:?}");
            assert_eq!(
                revision.sigue_el_bueno(),
                siguen[0],
                "{instalado:?} {regla:?}"
            );
            assert_eq!(
                revision.modelo("otro").is_file(),
                siguen[1],
                "{instalado:?}"
            );
            let medir: Vec<_> = regla
                .por_medir
                .iter()
                .map(|m| (m.modelo.as_str(), m.como.clone()))
                .collect();
            let esperado = por_medir.map(|nombre| {
                let tanda = revision.tanda(nombre);
                (nombre, ComoSeMide::ComprobandoSuTanda(tanda))
            });
            assert_eq!(medir, Vec::from_iter(esperado), "{instalado:?}");
            if let Some(nombre) = por_medir {
                // Con el lenguaje instalado, basta con comprobar la tanda del que se ha nombrado.
                let nota = if nombre == "bueno" { 2.0 } else { 1.0 };
                tanda_de_dos_lenguajes(&revision.tanda(nombre), nombre, nota, true);
                revision.anotar(&revision.tanda(nombre));
                let en_uso = if siguen[0] { "bueno" } else { "candidato" };
                revision.cerrar_como(en_uso, Vec::new());
                assert!(!revision.sigue_el_bueno(), "{instalado:?}");
                assert!(!revision.modelo("otro").is_file(), "{instalado:?}");
            }
        }
    }

    /// Una tanda con dos encargos de código. Las pruebas de uno se ejecutaron; las del otro, solo si su
    /// lenguaje estaba instalado, y si no se leyó con la rúbrica.
    fn tanda_de_dos_lenguajes(carpeta: &Path, modelo: &str, nota: f64, instalado: bool) {
        tanda_de(carpeta, modelo, nota, Some(PASADAS_DE_LA_TANDA_GUARDADA));
        con_un_encargo_mas(carpeta, EstadoDeNota::Evaluada);
        let mut resultados = leer_con_las_rubricas(&carpeta.join(NOMBRE_RESULTADOS)).unwrap();
        let el_de_mas = resultados.encargos.iter_mut().find(|e| e.id == EL_DE_MAS);
        for semilla in &mut el_de_mas.unwrap().semillas {
            semilla.puntuada_con = Some(if instalado {
                PuntuadaCon::PruebasOcultas
            } else {
                PuntuadaCon::Rubrica
            });
        }
        guardar(&resultados, carpeta).unwrap();
    }

    /// Un modelo medido con una clase que los demás no tienen no los deja sin decidir: ninguno de los
    /// que les ganan la tiene tampoco.
    #[test]
    fn una_clase_que_solo_tiene_otro_modelo_no_impide_decidir() {
        let revision = ConUnCandidato::nuevo(|carpeta| {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            tanda_de(carpeta, "candidato", 5.0, pedidas);
        });
        for (nombre, nota) in [("otro", 1.0), ("con-mas", 2.0)] {
            std::fs::write(revision.modelo(nombre), nombre).unwrap();
            let tanda = revision.tanda(nombre);
            tanda_de(&tanda, nombre, nota, Some(PASADAS_DE_LA_TANDA_GUARDADA));
            if nombre == "con-mas" {
                con_un_encargo_mas(&tanda, EstadoDeNota::Evaluada);
                let mut resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS)).unwrap();
                let el_de_mas = resultados.encargos.iter_mut().find(|e| e.id == EL_DE_MAS);
                let el_de_mas = el_de_mas.unwrap();
                // Con su nombre, para que no se promedie con el encargo del que es copia.
                el_de_mas.cuenta_como = EL_DE_MAS.into();
                el_de_mas.familia = Familia::Uso;
                el_de_mas.clase = Some(ClaseDeUso::Diagnostico);
                for semilla in &mut el_de_mas.semillas {
                    semilla.puntuada_con = None;
                }
                guardar(&resultados, &tanda).unwrap();
            }
            revision.anotar(&tanda);
        }

        let regla = revision.cerrar();

        assert!(!revision.sigue_el_bueno(), "{regla:?}");
        assert!(!revision.modelo("otro").is_file(), "{regla:?}");
        assert!(revision.modelo("con-mas").is_file(), "{regla:?}");
        assert_eq!(regla.sin_decidir, Vec::<String>::new());
    }

    /// El usuario cambia el fichero de un modelo por otro con el mismo nombre, sin medirlo: sus notas
    /// son del que había, así que el cierre no lo borra ni lo anota como retirado, y lo dice.
    #[test]
    fn un_fichero_que_no_se_ha_medido_no_se_borra() {
        let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
        let revision = ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 5.0, pedidas));
        std::fs::write(revision.modelo("otro"), "otro").unwrap();
        tanda_de(&revision.tanda("otro"), "otro", 1.0, pedidas);
        revision.anotar(&revision.tanda("otro"));
        std::fs::write(revision.modelo("otro"), "nuevo").unwrap();

        let regla = revision.cerrar();

        assert_eq!(std::fs::read(revision.modelo("otro")).unwrap(), b"nuevo");
        let [(nombre, motivo)] = &regla.sin_retirar[..] else {
            panic!("{regla:?}");
        };
        assert_eq!(nombre, "otro");
        assert!(
            motivo.contains("ha cambiado desde que se midió"),
            "{motivo}"
        );
        let retirados: Vec<String> = modelo::leer_tal_cual(&revision.registro())
            .unwrap()
            .modelo
            .into_iter()
            .filter(|e| e.retirado_el.is_some())
            .map(|e| e.nombre)
            .collect();
        assert_eq!(retirados, ["bueno"]);
    }

    /// Deja `modelo` en dos partes y con ellas medido: su tanda lleva la huella del conjunto.
    fn partir(revision: &ConUnCandidato, modelo: &str) {
        std::fs::remove_file(revision.modelo(modelo)).unwrap();
        let primera = revision.modelo(&format!("{modelo}-00001-of-00002"));
        for parte in [
            primera.clone(),
            revision.modelo(&format!("{modelo}-00002-of-00002")),
        ] {
            std::fs::write(parte, modelo).unwrap();
        }
        let tanda = revision.tanda(modelo);
        let mut resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS)).unwrap();
        resultados.tanda.huella_sha256 = huella_del_modelo(&primera).unwrap();
        guardar(&resultados, &tanda).unwrap();
    }

    /// El usuario cambia el fichero de un modelo por otro sin medirlo, y sus notas son las que
    /// deciden: las del que gana, las del configurado que pierde y las del configurado que gana. No se
    /// borra ni se cambia nada, y se dice cuál es. Con los ficheros que se midieron, sí.
    #[test]
    fn por_las_notas_de_un_fichero_que_no_se_ha_medido_no_se_borra_ni_se_cambia_nada() {
        for (nota_del_candidato, cambia) in [(5.0, "candidato"), (5.0, "bueno"), (2.0, "bueno")] {
            for (partido, se_cambia) in [(false, false), (false, true), (true, false), (true, true)]
            {
                let caso = format!("{nota_del_candidato} {cambia} {partido} {se_cambia}");
                let revision = ConUnCandidato::nuevo(|_| {});
                std::fs::write(revision.modelo("otro"), "otro").unwrap();
                let notas = [
                    ("candidato", nota_del_candidato),
                    ("bueno", 3.0),
                    ("otro", 1.0),
                ];
                std::fs::remove_file(revision.registro()).unwrap();
                for (nombre, nota) in notas {
                    let tanda = revision.tanda(nombre);
                    tanda_de(&tanda, nombre, nota, Some(PASADAS_DE_LA_TANDA_GUARDADA));
                    if partido && nombre == cambia {
                        partir(&revision, nombre);
                    }
                    revision.anotar(&tanda);
                }
                if se_cambia {
                    let ultima = if partido { "-00002-of-00002" } else { "" };
                    let ruta = revision.modelo(&format!("{cambia}{ultima}"));
                    std::fs::write(ruta, "sin medir").unwrap();
                }
                let foto = || {
                    let modelos =
                        modelos_con_tamano(&revision.raiz.path().join("modelos")).unwrap();
                    let toml =
                        std::fs::read(revision.raiz.path().join("programator.toml")).unwrap();
                    (
                        modelos,
                        toml,
                        modelo::leer_tal_cual(&revision.registro()).unwrap(),
                    )
                };
                let antes = foto();

                let regla = revision.cerrar_con(Vec::new());

                let dichos: Vec<&str> = regla
                    .no_son_los_medidos
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect();
                if se_cambia {
                    assert_eq!(foto(), antes, "{caso} {regla:?}");
                    assert!(regla.retirados.is_empty(), "{caso} {regla:?}");
                    assert_eq!(regla.cambio_de_modelo, None, "{caso}");
                    assert_eq!(dichos, [cambia], "{caso}");
                } else {
                    let gana = if nota_del_candidato > 3.0 {
                        "candidato"
                    } else {
                        "bueno"
                    };
                    let quedan: Vec<String> = foto().0.into_iter().map(|(f, _)| f).collect();
                    assert_eq!(quedan.len(), 1, "{caso} {quedan:?}");
                    assert!(quedan[0].starts_with(gana), "{caso} {quedan:?}");
                    let toml = String::from_utf8(foto().1).unwrap();
                    assert!(toml.contains(&format!("modelos/{gana}")), "{caso} {toml}");
                    assert!(dichos.is_empty(), "{caso} {dichos:?}");
                }
            }
        }
    }

    /// El usuario cambia un modelo descargado por otro que pesa lo mismo. El cierre pide medirlo; se
    /// mide, se anota, y el cierre siguiente decide con las notas nuevas, que son las contrarias.
    #[test]
    fn al_medir_el_que_se_cambio_por_otro_que_pesa_lo_mismo_se_decide() {
        for (cambia, nota, gana) in [("candidato", 1.0, "bueno"), ("bueno", 5.0, "bueno")] {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 4.0, pedidas));
            revision.anotar(&revision.nueva());
            let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
            for entrada in &mut registro.modelo {
                entrada.origen = Some(Origen {
                    repositorio: format!("autor/{}", entrada.nombre),
                    fichero: format!("{}.gguf", entrada.nombre),
                    tamano: Some(entrada.nombre.len() as u64),
                    partes: None,
                });
            }
            modelo::escribir(&revision.registro(), &registro).unwrap();
            let otro = cambia.to_uppercase();
            std::fs::write(revision.modelo(cambia), &otro).unwrap();

            let regla = revision.cerrar_con(Vec::new());

            assert_eq!(regla.no_son_los_medidos[0].0, cambia, "{regla:?}");
            assert!(revision.sigue_el_bueno(), "{regla:?}");
            assert!(revision.modelo("candidato").is_file(), "{regla:?}");

            let tanda = revision.tanda("la-de-ahora");
            tanda_de(&tanda, cambia, nota, pedidas);
            let mut resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS)).unwrap();
            resultados.tanda.huella_sha256 = huella_sha256_de_bytes(otro.as_bytes());
            resultados.tanda.fecha = "2099-01-01 10:00".into();
            guardar(&resultados, &tanda).unwrap();
            revision.anotar(&tanda);

            let regla = revision.cerrar_con(Vec::new());

            assert!(regla.no_son_los_medidos.is_empty(), "{cambia} {regla:?}");
            assert_eq!(regla.retirados.len(), 1, "{cambia} {regla:?}");
            assert_eq!(regla.se_quedan, [gana], "{cambia} {regla:?}");
            assert!(revision.sigue_el_bueno(), "{cambia} {regla:?}");
            assert!(
                !revision.modelo("candidato").is_file(),
                "{cambia} {regla:?}"
            );
        }
    }

    /// El modelo por defecto está en otra carpeta y es el mejor: no se ha comparado, así que no se
    /// cambia por uno peor. Si falta de verdad, sí.
    #[test]
    fn un_modelo_por_defecto_de_otra_carpeta_no_se_cambia_sin_compararlo() {
        for falta in [false, true] {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let mut revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 1.0, pedidas));
            let otra = revision.raiz.path().join("otra");
            std::fs::create_dir(&otra).unwrap();
            std::fs::rename(revision.modelo("bueno"), otra.join("bueno.gguf")).unwrap();
            if falta {
                std::fs::remove_file(otra.join("bueno.gguf")).unwrap();
            }
            let toml = revision.raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"otra/bueno.gguf\"\n").unwrap();
            revision.config = Config::cargar(&toml).unwrap();

            let regla = revision.cerrar();

            let escrito = std::fs::read_to_string(&toml).unwrap();
            assert_eq!(escrito.contains("otra/bueno.gguf"), !falta, "{regla:?}");
            assert_eq!(regla.en_uso_ausente.is_some(), falta, "{regla:?}");
            let en_otra = regla.en_uso_en_otra_carpeta.as_deref();
            assert_eq!(en_otra, (!falta).then_some("bueno"));
        }
    }

    /// El modelo por defecto está en otra carpeta y en la de los modelos hay otro con el mismo nombre,
    /// que es el que se midió: sus notas no dicen nada del que atiende. Si son copias, sí; y si el que
    /// atiende falta, cuenta el de la carpeta de modelos.
    #[test]
    fn el_modelo_por_defecto_no_se_cambia_por_las_notas_de_otro_con_su_nombre() {
        for (el_que_atiende, cambia) in [
            (Some("otro modelo"), false),
            (Some("bueno"), true),
            (None, true),
        ] {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let mut revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 5.0, pedidas));
            let otra = revision.raiz.path().join("otra");
            std::fs::create_dir(&otra).unwrap();
            if let Some(contenido) = el_que_atiende {
                std::fs::write(otra.join("bueno.gguf"), contenido).unwrap();
            }
            let toml = revision.raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"otra/bueno.gguf\"\n").unwrap();
            revision.config = Config::cargar(&toml).unwrap();

            let regla = revision.cerrar();

            let escrito = std::fs::read_to_string(&toml).unwrap();
            assert_eq!(escrito.contains("candidato.gguf"), cambia, "{regla:?}");
            assert_eq!(regla.cambio_de_modelo.is_some(), cambia, "{regla:?}");
            assert_eq!(revision.modelo("bueno").is_file(), !cambia, "{regla:?}");
            let dichos: Vec<&str> = regla
                .no_son_los_medidos
                .iter()
                .map(|(n, _)| n.as_str())
                .collect();
            assert_eq!(dichos.is_empty(), cambia, "{regla:?}");
        }
    }

    /// Como antes, con dos ficheros de distinto peso y el registro sabiendo lo que pesan los dos. El
    /// cierre pide medir el que atiende; se mide, se anota, y el siguiente decide con sus notas.
    #[test]
    fn al_medir_el_configurado_de_otra_carpeta_se_decide_aunque_haya_otro_con_su_nombre() {
        for (nota, cambia) in [(1.0, true), (5.0, false)] {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let mut revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 4.0, pedidas));
            let el_que_atiende = "otro más grande";
            let otra = revision.raiz.path().join("otra");
            std::fs::create_dir(&otra).unwrap();
            std::fs::write(otra.join("bueno.gguf"), el_que_atiende).unwrap();
            let toml = revision.raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"otra/bueno.gguf\"\n").unwrap();
            revision.config = Config::cargar(&toml).unwrap();
            revision.anotar(&revision.nueva());
            let saber_lo_que_pesan = || {
                let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
                for entrada in &mut registro.modelo {
                    let es_el_que_atiende =
                        entrada.huella_sha256 == huella_sha256_de_bytes(el_que_atiende.as_bytes());
                    let contenido = if es_el_que_atiende {
                        el_que_atiende
                    } else {
                        &entrada.nombre
                    };
                    entrada.origen = Some(Origen {
                        repositorio: format!("autor/{}", entrada.nombre),
                        fichero: format!("{}.gguf", entrada.nombre),
                        tamano: Some(contenido.len() as u64),
                        partes: None,
                    });
                }
                modelo::escribir(&revision.registro(), &registro).unwrap();
            };
            saber_lo_que_pesan();

            let regla = revision.cerrar_con(Vec::new());

            assert_eq!(regla.no_son_los_medidos[0].0, "bueno", "{regla:?}");
            assert!(regla.cambio_de_modelo.is_none(), "{regla:?}");
            assert!(regla.retirados.is_empty(), "{regla:?}");

            let tanda = revision.tanda("la-de-ahora");
            tanda_de(&tanda, "bueno", nota, pedidas);
            let mut resultados = leer_con_las_rubricas(&tanda.join(NOMBRE_RESULTADOS)).unwrap();
            resultados.tanda.huella_sha256 = huella_sha256_de_bytes(el_que_atiende.as_bytes());
            resultados.tanda.fecha = "2099-01-01 10:00".into();
            guardar(&resultados, &tanda).unwrap();
            revision.anotar(&tanda);
            // Falta, y solo pierde con el configurado si cuentan las notas del que atiende.
            let de_uno_que_falta = revision.tanda("perdido");
            tanda_de(&de_uno_que_falta, "perdido", 4.5, pedidas);
            revision.anotar(&de_uno_que_falta);
            saber_lo_que_pesan();

            let regla = revision.cerrar_con(Vec::new());

            assert!(regla.no_son_los_medidos.is_empty(), "{nota} {regla:?}");
            let el_que_falta = ["perdido".to_string()];
            let (util, fuera) = (&regla.faltan_utiles, &regla.fuera_del_registro);
            let (esperado, vacio) = if cambia { (util, fuera) } else { (fuera, util) };
            assert_eq!(*esperado, el_que_falta, "{nota} {regla:?}");
            assert!(vacio.is_empty(), "{nota} {regla:?}");
            assert_eq!(regla.cambio_de_modelo.is_some(), cambia, "{regla:?}");
            let gana = if cambia { "candidato" } else { "bueno" };
            assert_eq!(regla.se_quedan, [gana], "{regla:?}");
            assert_eq!(revision.modelo("candidato").is_file(), cambia, "{regla:?}");
            // El que atendía no está en la carpeta de modelos: no se borra.
            assert!(otra.join("bueno.gguf").is_file(), "{regla:?}");
        }
    }

    /// El configurado está en otra carpeta y pierde, así que se cambia. Su nombre pasa a ser el del que
    /// hay en la carpeta de modelos, que gana al «flojo»: si lo han cambiado sin medirlo, no se borra a
    /// nadie por sus notas, aunque las del otro ya se hubieran dado por buenas.
    #[test]
    fn al_cambiar_el_configurado_se_vuelve_a_mirar_el_que_pasa_a_llevar_su_nombre() {
        const EL_CONFIGURADO: &str = "otro más grande";
        for cambiado in [true, false] {
            let pedidas = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let mut revision =
                ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 4.0, pedidas));
            revision.anotar(&revision.nueva());
            std::fs::write(revision.modelo("flojo"), "flojo").unwrap();
            let otra = revision.raiz.path().join("otra");
            std::fs::create_dir(&otra).unwrap();
            std::fs::write(otra.join("bueno.gguf"), EL_CONFIGURADO).unwrap();
            let toml = revision.raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"otra/bueno.gguf\"\n").unwrap();
            revision.config = Config::cargar(&toml).unwrap();
            for (nombre, contenido, nota) in [
                ("flojo", "flojo", 2.0),
                ("bueno", "bueno", 5.0),
                ("bueno", EL_CONFIGURADO, 1.0),
            ] {
                let tanda = revision.tanda(&format!("{nombre}-{nota}"));
                tanda_de(&tanda, nombre, nota, pedidas);
                let ruta = tanda.join(NOMBRE_RESULTADOS);
                let mut resultados = leer_con_las_rubricas(&ruta).unwrap();
                resultados.tanda.huella_sha256 = huella_sha256_de_bytes(contenido.as_bytes());
                guardar(&resultados, &tanda).unwrap();
                revision.anotar(&tanda);
            }
            let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
            for entrada in &mut registro.modelo {
                let es_el_configurado =
                    entrada.huella_sha256 == huella_sha256_de_bytes(EL_CONFIGURADO.as_bytes());
                let pesa = if es_el_configurado {
                    EL_CONFIGURADO.len()
                } else {
                    entrada.nombre.len()
                };
                entrada.origen = Some(Origen {
                    repositorio: format!("autor/{}", entrada.nombre),
                    fichero: format!("{}.gguf", entrada.nombre),
                    tamano: Some(pesa as u64),
                    partes: None,
                });
            }
            modelo::escribir(&revision.registro(), &registro).unwrap();
            if cambiado {
                std::fs::write(revision.modelo("bueno"), "BUENO").unwrap();
            }

            let regla = revision.cerrar_con(Vec::new());

            let cambio = ("bueno".to_string(), "candidato".to_string());
            assert_eq!(regla.cambio_de_modelo, Some(cambio), "{regla:?}");
            assert_eq!(revision.modelo("flojo").is_file(), cambiado, "{regla:?}");
            // El que lo sustituye y el que no se midió se llaman igual: del segundo se dice la ruta.
            let dichos = regla
                .no_son_los_medidos
                .iter()
                .map(|(cual, _)| cual.clone());
            let suya = revision.modelo("bueno").display().to_string();
            let esperados = Vec::from_iter(cambiado.then_some(suya));
            assert_eq!(dichos.collect::<Vec<_>>(), esperados, "{regla:?}");
            assert!(otra.join("bueno.gguf").is_file() && revision.modelo("bueno").is_file());
        }
    }

    /// Con un registro de la 1.7.1 sin las carpetas de sus tandas y sin el fichero del modelo por
    /// defecto, el cierre pone por defecto al mismo que atiende los encargos mientras tanto.
    #[test]
    fn si_falta_el_modelo_por_defecto_y_no_gana_nadie_lo_suple_el_mismo_que_atiende() {
        for (nota_del_otro, esperado) in [(4.0, "candidato"), (5.5, "otro")] {
            let entera = Some(PASADAS_DE_LA_TANDA_GUARDADA);
            let revision = ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 5.0, entera));
            revision.anotar(&revision.nueva());
            let la_del_otro = revision.raiz.path().join("tanda-otro");
            tanda_de(&la_del_otro, "otro", nota_del_otro, entera);
            revision.anotar(&la_del_otro);
            std::fs::write(revision.modelo("otro"), "otro").unwrap();
            std::fs::remove_file(revision.modelo("bueno")).unwrap();
            std::fs::remove_dir_all(revision.nueva()).unwrap();
            let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
            for entrada in &mut registro.modelo {
                entrada.encargos_evaluados = None;
            }
            modelo::escribir(&revision.registro(), &registro).unwrap();
            assert!(revision.config.falta_el_modelo());
            let atiende = elegir_modelo(
                &leer_para_decidir(&revision.config).unwrap(),
                &ClasePedida::Valida(FilaDeDesempeno::Formas),
                Some("NVIDIA de prueba"),
                &modelos_con_tamano(&revision.raiz.path().join("modelos")).unwrap(),
                Some(ModeloEnUso {
                    nombre: "bueno",
                    falta: true,
                }),
                &lo_carga_todo,
            );
            assert_eq!(atiende.modelo.as_deref(), Some(esperado));

            let regla = revision.cerrar_con(Vec::new());

            assert!(regla.sustituto_provisional, "{regla:?}");
            let sustituto = regla.en_uso_ausente.and_then(|ausente| ausente.sustituto);
            assert_eq!(sustituto.as_deref(), Some(esperado));
            let toml = std::fs::read_to_string(revision.raiz.path().join("programator.toml"));
            assert!(toml.unwrap().contains(&format!("{esperado}.gguf")));
            assert!(regla.retirados.is_empty() && regla.fuera_del_registro.is_empty());
            for presente in ["candidato", "otro"] {
                assert!(revision.modelo(presente).is_file(), "{presente}");
            }
            assert_eq!(
                modelo::leer_tal_cual(&revision.registro()).unwrap(),
                registro
            );
        }
    }

    /// Si el único que queda se midió con una tanda cortada, atiende, pero el cierre no lo pone por
    /// defecto: pudo cortarse porque tumba el motor.
    #[test]
    fn el_de_una_tanda_cortada_atiende_si_no_hay_otro_pero_no_se_pone_por_defecto() {
        let entera = Some(PASADAS_DE_LA_TANDA_GUARDADA);
        let revision = ConUnCandidato::nuevo(|tanda| tanda_de(tanda, "candidato", 5.0, entera));
        revision.anotar(&revision.nueva());
        // Como las de la 1.7.1: sin lo pedido, y con menos pasadas que su banco.
        tanda_de(&revision.nueva(), "candidato", 5.0, None);
        std::fs::remove_file(revision.modelo("bueno")).unwrap();
        let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
        for entrada in &mut registro.modelo {
            entrada.encargos_evaluados = None;
        }
        modelo::escribir(&revision.registro(), &registro).unwrap();
        let atiende = elegir_modelo(
            &leer_para_decidir(&revision.config).unwrap(),
            &ClasePedida::Ninguna,
            Some("NVIDIA de prueba"),
            &modelos_con_tamano(&revision.raiz.path().join("modelos")).unwrap(),
            Some(ModeloEnUso {
                nombre: "bueno",
                falta: true,
            }),
            &lo_carga_todo,
        );
        assert_eq!(atiende.modelo.as_deref(), Some("candidato"));

        let regla = revision.cerrar_con(Vec::new());

        assert_eq!(regla.suplente_sin_notas.as_deref(), Some("candidato"));
        assert_eq!(regla.en_uso_ausente.and_then(|a| a.sustituto), None);
        let toml = std::fs::read_to_string(revision.raiz.path().join("programator.toml"));
        assert!(toml.unwrap().contains("bueno.gguf"));
        assert!(revision.modelo("candidato").is_file());
    }

    /// Lo que la 1.7.1 anotó de una tanda cortada no cambia ni borra ningún modelo, y sigue en el
    /// registro.
    #[test]
    fn lo_que_se_anoto_de_una_tanda_cortada_no_quita_ni_borra_ningun_modelo() {
        for (pedidas, cortada) in [(Some(PASADAS_DE_LA_TANDA_GUARDADA), false), (None, true)] {
            let revision = ConUnCandidato::nuevo(|tanda| {
                tanda_de(tanda, "candidato", 5.0, Some(PASADAS_DE_LA_TANDA_GUARDADA));
            });
            revision.anotar(&revision.nueva());
            tanda_de(&revision.nueva(), "candidato", 5.0, pedidas);
            let mut registro = modelo::leer_tal_cual(&revision.registro()).unwrap();
            for entrada in registro
                .modelo
                .iter_mut()
                .filter(|e| e.nombre == "candidato")
            {
                entrada.encargos_evaluados = None;
            }
            modelo::escribir(&revision.registro(), &registro).unwrap();

            // Ya estaba anotada: no se cierra ninguna tanda nueva.
            let regla = revision.cerrar_con(Vec::new());

            assert_eq!(revision.sigue_el_bueno(), cortada, "{regla:?}");
            assert_eq!(regla.retirados.is_empty(), cortada, "{regla:?}");
            assert!(revision.modelo("candidato").is_file());
            if cortada {
                assert_eq!(
                    modelo::leer_tal_cual(&revision.registro()).unwrap(),
                    registro
                );
            }
        }
    }

    /// Una instalación con el modelo por defecto «bueno», ya anotado con un 3, y la tanda de un
    /// candidato, en un banco de dos encargos con dos semillas.
    struct ConUnCandidato {
        raiz: tempfile::TempDir,
        config: Config,
    }

    impl ConUnCandidato {
        fn nuevo(guardar_la_tanda: impl Fn(&Path)) -> Self {
            let raiz = tempfile::tempdir().unwrap();
            std::fs::create_dir(raiz.path().join("modelos")).unwrap();
            let toml = raiz.path().join("programator.toml");
            std::fs::write(&toml, "[motor]\nmodelo = \"modelos/bueno.gguf\"\n").unwrap();
            let config = Config::cargar(&toml).unwrap();
            let revision = Self { raiz, config };
            for nombre in ["bueno", "candidato"] {
                std::fs::write(revision.modelo(nombre), nombre).unwrap();
            }
            let anterior = revision.raiz.path().join("tanda-bueno");
            tanda_de(&anterior, "bueno", 3.0, Some(PASADAS_DE_LA_TANDA_GUARDADA));
            revision.anotar(&anterior);
            escribir_encargos(&revision.raiz.path().join("banco"), 2);
            guardar_la_tanda(&revision.nueva());
            revision
        }

        fn modelo(&self, nombre: &str) -> PathBuf {
            let modelos = self.raiz.path().join("modelos");
            modelos.join(format!("{nombre}.gguf"))
        }

        fn registro(&self) -> PathBuf {
            self.config
                .resolver(&self.config.agente.registro_de_modelos)
        }

        fn nueva(&self) -> PathBuf {
            self.tanda("candidato")
        }

        /// La carpeta de la tanda de ese modelo, en el banco de la revisión.
        fn tanda(&self, modelo: &str) -> PathBuf {
            let tandas = self.raiz.path().join("banco").join(CARPETA_DE_RESULTADOS);
            tandas.join(format!("tanda-{modelo}"))
        }

        fn anotar(&self, tanda: &Path) {
            let revisiones = self.config.resolver(&self.config.revision.carpeta);
            anotar_con_su_origen(tanda, &self.registro(), &revisiones).unwrap();
        }

        /// La propuesta con lo que hay ahora en el registro.
        fn propuesta(&self) -> Propuesta {
            let tarjeta = Some("NVIDIA de prueba".to_string());
            ordenes::proponer_en(&self.config, tarjeta, Some("bueno".into()))
                .unwrap()
                .propuesta
        }

        /// Si el bueno sigue en su carpeta y por defecto. Las dos cosas van siempre juntas.
        fn sigue_el_bueno(&self) -> bool {
            let toml = std::fs::read_to_string(self.raiz.path().join("programator.toml")).unwrap();
            let por_defecto = toml.contains("bueno.gguf");
            assert_eq!(self.modelo("bueno").is_file(), por_defecto, "{toml}");
            por_defecto
        }

        fn cerrar(&self) -> Regla {
            self.cerrar_con(vec![Probado {
                repositorio: "autor/candidato".into(),
                fichero: "candidato.gguf".into(),
                estado: Estado::Comprobada,
                tanda: Some(self.nueva()),
                motivo: None,
            }])
        }

        fn cerrar_con(&self, probados: Vec<Probado>) -> Regla {
            self.cerrar_como("bueno", probados)
        }

        fn cerrar_como(&self, en_uso: &str, probados: Vec<Probado>) -> Regla {
            let servidor = RefCell::new(None);
            let mut mesa = MesaConTarjeta(Mundo {
                carpeta_del_mes: self.raiz.path().join("mes"),
                ruta_de_la_configuracion: self.raiz.path().join("programator.toml"),
                servidor: &servidor,
                version: "1.8.0",
                cambio_el_modelo: false,
                latido: AvisoEnElLatido {
                    ruta: self.raiz.path().join("latido.json"),
                    buzon: "claude.md".into(),
                },
                terminal: &crate::terminal::TerminalReal,
                config: self.config.clone(),
            });
            let mut probados = Probados { probados };
            la_regla(cerrar(&mut probados, Some(en_uso), &mut mesa).unwrap())
        }
    }

    fn la_regla(cerrado: Cerrado) -> Regla {
        match cerrado.desenlace {
            crate::revision::cerrar::Desenlace::Aplicada(regla) => *regla,
            otro => panic!("{otro:?}"),
        }
    }

    /// Tras soltar el motor, el banco solo arranca con el puerto libre: uno que sigue
    /// contestando, aunque rechace la clave, es ajeno.
    #[test]
    fn tras_soltar_solo_vale_el_puerto_libre() {
        assert!(puerto_tras_soltar(EstadoServidor::NoDisponible, 8080).is_ok());
        for ocupado in [
            EstadoServidor::Listo,
            EstadoServidor::Cargando,
            EstadoServidor::RechazaLaClave,
            EstadoServidor::DeOtroUsuario,
        ] {
            assert!(
                matches!(puerto_tras_soltar(ocupado, 8080), Err(Error::Revision(_))),
                "{ocupado:?}"
            );
        }
    }

    #[test]
    fn el_sustituto_va_a_la_carpeta_del_modelo_actual_escrita_igual() {
        assert_eq!(
            ruta_del_sustituto(Some("modelos/devstral.gguf"), "otra", "nuevo.gguf"),
            "modelos/nuevo.gguf"
        );
        assert_eq!(
            ruta_del_sustituto(Some(r"D:\ia\devstral.gguf"), "otra", "nuevo.gguf"),
            r"D:\ia\nuevo.gguf"
        );
        assert_eq!(
            ruta_del_sustituto(Some("devstral.gguf"), "otra", "nuevo.gguf"),
            "nuevo.gguf"
        );
        assert_eq!(
            ruta_del_sustituto(None, "modelos/", "nuevo.gguf"),
            "modelos/nuevo.gguf"
        );
    }

    /// Lo que se escribe en el TOML se vuelve a cargar.
    #[test]
    fn un_sustituto_partido_se_escribe_con_su_primera_parte() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        std::fs::create_dir(&modelos).unwrap();
        for fichero in ["p-00001-of-00002.gguf", "p-00002-of-00002.gguf", "e.gguf"] {
            std::fs::write(modelos.join(fichero), "").unwrap();
        }
        assert_eq!(fichero_del_sustituto(&modelos, "e"), "e.gguf");
        assert_eq!(fichero_del_sustituto(&modelos, "ausente"), "ausente.gguf");
        let escrita = ruta_del_sustituto(
            Some("modelos/e.gguf"),
            "modelos",
            &fichero_del_sustituto(&modelos, "p"),
        );
        assert_eq!(escrita, "modelos/p-00001-of-00002.gguf");
        let toml = raiz.path().join("programator.toml");
        std::fs::write(&toml, format!("[motor]\nmodelo = \"{escrita}\"\n")).unwrap();
        let config = Config::cargar(&toml).unwrap();
        assert!(config.ruta_del_modelo().unwrap().ruta.is_file());
        assert_eq!(config.nombre_del_modelo().as_deref(), Some("p"));
    }

    /// El modelo actual puede estar en la subcarpeta en que lo dejó una versión anterior, o haberse
    /// movido desde allí: el nuevo no está en ella.
    #[test]
    fn el_sustituto_se_escribe_donde_esta_y_no_en_la_subcarpeta_del_actual() {
        let raiz = tempfile::tempdir().unwrap();
        let modelos = raiz.path().join("modelos");
        std::fs::create_dir_all(modelos.join("Q4")).unwrap();
        std::fs::write(modelos.join("nuevo.gguf"), "nuevo").unwrap();
        for (actual, se_escribe) in [
            ("modelos/Q4/viejo.gguf", "modelos/nuevo.gguf"),
            ("modelos/viejo.gguf", "modelos/nuevo.gguf"),
            ("./modelos/viejo.gguf", "./modelos/nuevo.gguf"),
            ("viejo.gguf", "nuevo.gguf"),
        ] {
            let toml = raiz.path().join("programator.toml");
            std::fs::write(&toml, format!("[motor]\nmodelo = \"{actual}\"\n")).unwrap();
            let mut config = Config::cargar(&toml).unwrap();
            let escrito = como_se_escribe_el_sustituto(&config, "nuevo");
            assert_eq!(escrito, se_escribe);
            config.motor.modelo = Some(escrito);
            assert!(config.ruta_del_modelo().unwrap().ruta.is_file());
        }
    }

    #[test]
    fn las_rubricas_pendientes_salen_con_la_ruta_de_su_tanda() {
        let resultados = tanda_de_ejemplo();
        let tanda = Path::new("banco/resultados/t1");

        let faltan = pendientes(&resultados, tanda);

        assert!(!faltan.is_empty(), "la tanda de ejemplo deja una pendiente");
        assert!(faltan.iter().all(|r| r.starts_with(tanda)), "{faltan:?}");

        // Las de una tanda incompleta no se piden: no se va a anotar.
        let mut incompleta = resultados;
        incompleta.tanda.pasadas_pedidas = Some(usize::MAX);
        assert!(pendientes(&incompleta, tanda).is_empty());
    }
}
