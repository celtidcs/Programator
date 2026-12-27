//! El cerrojo de un banco: una sola tanda a la vez sobre la misma carpeta del banco.
//!
//! Antes de comprobar, una tanda borra lo que quedó de la comprobación de las demás
//! ([`crate::banco::tanda::ocultar_lo_que_resuelve`]). Si otra tanda estuviera en marcha sobre el
//! mismo banco, le borraría la comprobación viva. Por eso cada tanda toma, antes de leer o escribir
//! nada, el cerrojo de la carpeta del banco ([`crate::cerrojo`]), y quien no lo consigue no
//! empieza. Lo único que lo salta es borrar o renombrar la carpeta entera del banco con la tanda en
//! marcha, que la guía pide no hacer.

use std::path::{Path, PathBuf};

use super::mensajes;
use crate::cerrojo::{self, CerrojoDeCarpeta, FalloDelCerrojo};
use crate::error::{Error, Resultado};

/// El fichero del banco sobre el que se toma el cerrojo en Windows.
pub const FICHERO_DEL_CERROJO: &str = ".cerrojo-de-tanda";

/// El cerrojo de un banco, tomado. Se suelta al soltar el valor o al morir el proceso.
#[derive(Debug)]
pub struct CerrojoDelBanco {
    banco: PathBuf,
    _cerrojo: CerrojoDeCarpeta,
}

impl CerrojoDelBanco {
    /// Toma el cerrojo de `banco`. Si lo tiene otra tanda, el error lo dice, con la ruta del banco.
    pub fn tomar(banco: &Path) -> Resultado<Self> {
        match CerrojoDeCarpeta::tomar(banco, FICHERO_DEL_CERROJO) {
            Ok(tomado) => Ok(Self {
                banco: banco.to_path_buf(),
                _cerrojo: tomado,
            }),
            Err(FalloDelCerrojo::Ocupado { bloqueado }) => Err(Error::Banco(
                mensajes::mensaje_otra_tanda_en_marcha(banco, &bloqueado),
            )),
            Err(FalloDelCerrojo::NoSePudo(causa)) => Err(causa),
        }
    }

    /// La carpeta del banco cuyo cerrojo se tiene.
    pub fn banco(&self) -> &Path {
        &self.banco
    }
}

/// Lo que se bloquea para `banco`: la propia carpeta en Linux y en los demás sistemas que lo
/// permiten, el fichero del cerrojo en Windows.
pub fn lo_que_se_bloquea(banco: &Path) -> PathBuf {
    cerrojo::lo_que_se_bloquea(banco, FICHERO_DEL_CERROJO)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::cerrojo::PAUSA_ENTRE_INTENTOS;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    /// La variable con la que el proceso de pruebas, relanzado como hijo, toma el cerrojo del banco
    /// que dice y se queda esperando a que lo maten.
    const VARIABLE_DEL_HIJO: &str = "PROGRAMATOR_PRUEBA_CERROJO_DEL_HIJO";
    /// Lo que escribe el hijo cuando ya tiene el cerrojo.
    const AVISO_DEL_HIJO: &str = "CERROJO_TOMADO";
    /// Lo que espera el hijo a que lo maten; si nadie lo hace, sale solo.
    const ESPERA_DEL_HIJO: std::time::Duration = std::time::Duration::from_secs(120);

    /// Con el cerrojo tomado, otro no se toma, y el error dice que hay otra tanda en marcha y en
    /// qué banco; al soltarlo, sí.
    #[test]
    fn con_el_cerrojo_tomado_no_se_toma_otro() {
        let banco = tempfile::tempdir().unwrap();
        let primero = CerrojoDelBanco::tomar(banco.path()).unwrap();
        assert_eq!(primero.banco(), banco.path());

        let texto = CerrojoDelBanco::tomar(banco.path())
            .unwrap_err()
            .to_string();
        assert!(texto.contains("otra tanda"), "{texto}");
        assert!(
            texto.contains(&format!("«{}»", banco.path().display())),
            "{texto}"
        );

        drop(primero);
        assert!(CerrojoDelBanco::tomar(banco.path()).is_ok());
    }

    /// Una carpeta del banco que no se puede abrir es un error de lectura de esa carpeta, no de
    /// escritura: en Linux solo se abre para leer.
    #[cfg(not(windows))]
    #[test]
    fn no_poder_abrir_la_carpeta_es_de_lectura() {
        let base = tempfile::tempdir().unwrap();
        let banco = base.path().join("no-esta");
        let fallo = CerrojoDelBanco::tomar(&banco).unwrap_err();
        assert!(
            matches!(&fallo, Error::Lectura { ruta, .. } if ruta == &banco),
            "{fallo:?}"
        );
    }

    /// Un cerrojo que se suelta enseguida, como el que retiene un momento un hijo de otro hilo,
    /// no para la tanda: se reintenta.
    #[test]
    fn un_cerrojo_que_se_suelta_enseguida_se_toma() {
        let banco = tempfile::tempdir().unwrap();
        let retenido = CerrojoDelBanco::tomar(banco.path()).unwrap();
        let soltador = std::thread::spawn(move || {
            std::thread::sleep(PAUSA_ENTRE_INTENTOS * 5);
            drop(retenido);
        });

        let tomado = CerrojoDelBanco::tomar(banco.path());
        soltador.join().unwrap();

        assert!(tomado.is_ok(), "{tomado:?}");
    }

    /// Si el banco no existe, el error nombra lo que se iba a bloquear.
    #[test]
    fn sin_banco_el_error_nombra_el_fichero() {
        let carpeta = tempfile::tempdir().unwrap();
        let banco = carpeta.path().join("no-existe");
        let texto = CerrojoDelBanco::tomar(&banco).unwrap_err().to_string();
        assert!(
            texto.contains(&lo_que_se_bloquea(&banco).display().to_string()),
            "{texto}"
        );
    }

    /// Borrar el fichero del cerrojo con una tanda en marcha, si se puede, no deja empezar otra:
    /// el cerrojo sigue tomado.
    #[test]
    fn borrar_lo_del_cerrojo_no_deja_tomar_otro() {
        let banco = tempfile::tempdir().unwrap();
        std::fs::write(banco.path().join(FICHERO_DEL_CERROJO), "").unwrap();
        let _primero = CerrojoDelBanco::tomar(banco.path()).unwrap();

        let _ = std::fs::remove_file(banco.path().join(FICHERO_DEL_CERROJO));

        let segundo = CerrojoDelBanco::tomar(banco.path());
        assert!(
            matches!(&segundo, Err(fallo) if fallo.to_string().contains("otra tanda")),
            "{segundo:?}"
        );
    }

    /// En Windows, el fichero del cerrojo no se puede borrar mientras está tomado.
    #[cfg(windows)]
    #[test]
    fn el_fichero_del_cerrojo_no_se_borra_mientras_esta_tomado() {
        let banco = tempfile::tempdir().unwrap();
        let primero = CerrojoDelBanco::tomar(banco.path()).unwrap();
        assert!(std::fs::remove_file(banco.path().join(FICHERO_DEL_CERROJO)).is_err());
        drop(primero);
        assert!(std::fs::remove_file(banco.path().join(FICHERO_DEL_CERROJO)).is_ok());
    }

    /// El cuerpo del hijo de [`el_cerrojo_de_un_proceso_muerto_se_suelta`]: sin la variable, no
    /// hace nada.
    #[test]
    fn hijo_que_toma_el_cerrojo() {
        let Ok(banco) = std::env::var(VARIABLE_DEL_HIJO) else {
            return;
        };
        let _cerrojo = CerrojoDelBanco::tomar(Path::new(&banco)).unwrap();
        println!("{AVISO_DEL_HIJO}");
        std::thread::sleep(ESPERA_DEL_HIJO);
    }

    /// Un proceso que tiene el cerrojo y muere sin soltarlo (se le mata: SIGKILL en Linux,
    /// TerminateProcess en Windows, sin `Drop`, como un Ctrl+C en Windows) no lo deja tomado:
    /// mientras vive, la tanda siguiente no empieza; muerto, sí.
    #[test]
    fn el_cerrojo_de_un_proceso_muerto_se_suelta() {
        let banco = tempfile::tempdir().unwrap();
        let mut hijo = Command::new(std::env::current_exe().unwrap())
            .args([
                "banco::cerrojo::pruebas::hijo_que_toma_el_cerrojo",
                "--exact",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env(VARIABLE_DEL_HIJO, banco.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut salida = BufReader::new(hijo.stdout.take().unwrap());
        let mut linea = String::new();
        while !linea.contains(AVISO_DEL_HIJO) {
            linea.clear();
            assert_ne!(
                salida.read_line(&mut linea).unwrap(),
                0,
                "el hijo no tomó el cerrojo"
            );
        }

        let mientras_vive = CerrojoDelBanco::tomar(banco.path());
        hijo.kill().unwrap();
        hijo.wait().unwrap();

        assert!(mientras_vive.is_err(), "{mientras_vive:?}");
        assert!(CerrojoDelBanco::tomar(banco.path()).is_ok());
    }
}
