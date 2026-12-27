//! Los ficheros de un motor: cuáles son en una carpeta y en qué orden se mueven a otra.
//!
//! El motor vive suelto en su carpeta: `llama-server`, sus bibliotecas y su ficha. Al subirlo a una
//! carpeta, lo último es la ficha y, justo antes, `llama-server`; al apartarlo de ella, al revés: la
//! ficha es lo primero que se va. Así, en cualquier momento, si la carpeta de las herramientas tiene
//! `llama-server` tiene sus bibliotecas, y si tiene la ficha tiene el motor entero. Un corte entre
//! dos movimientos no deja nunca en ella un motor a trozos que lo parezca entero, tampoco para una
//! versión de Programator que no sepa nada de esto, como la 1.6.0.
//!
//! De la otra carpeta no se puede decir lo mismo: la que recibe lo apartado tiene la ficha y
//! `llama-server` antes que las bibliotecas, y la carpeta de la que sube uno los conserva cuando las
//! bibliotecas ya se han ido. Mientras hay una marca ([`super::cambio`]), que en ella estén los dos
//! no quiere decir que ese motor esté entero.

use std::path::{Path, PathBuf};

use super::cambio::NOMBRE_DE_LA_MARCA;
use super::carpetas::nombre_del_motor_en_este_sistema;
use super::rechazadas::NOMBRE_DE_LAS_RECHAZADAS;
use super::sin_arrancar::NOMBRE_DE_LA_CUENTA;
use super::sin_ejecutable::NOMBRE_DE_LAS_PERDIDAS;
use super::turno::FICHERO_DEL_CERROJO;
use crate::error::{Error, Resultado};
use crate::ficheros::{self, SUFIJO_DEL_TEMPORAL};
use crate::motor::compilacion::NumeroDeCompilacion;
use crate::motor::ficha::NOMBRE_DE_LA_FICHA;

/// Los ficheros sueltos de la carpeta de las herramientas que son de la instalación y no de un
/// motor: las rechazadas, las dos cuentas, la marca de un cambio a medias y, en Windows, el cerrojo.
/// No se mueven con él.
const FICHEROS_DE_LA_INSTALACION: [&str; 5] = [
    NOMBRE_DE_LAS_RECHAZADAS,
    NOMBRE_DE_LA_CUENTA,
    NOMBRE_DE_LAS_PERDIDAS,
    NOMBRE_DE_LA_MARCA,
    FICHERO_DEL_CERROJO,
];

/// Si `ruta` es un fichero del motor de su carpeta. Lo es un enlace simbólico que no lleve a una
/// carpeta, aunque no lleve a ninguna parte: las bibliotecas de Linux pueden venir con enlaces
/// (`libx.so` → `libx.so.0`), y al mover antes el fichero al que apuntan quedan un momento sin él.
/// No lo son las subcarpetas, lo de la instalación ([`FICHEROS_DE_LA_INSTALACION`]) ni el temporal
/// de una escritura que se cortó.
fn es_del_motor(ruta: &Path) -> bool {
    let Some(nombre) = ruta.file_name() else {
        return false;
    };
    let es_un_fichero = std::fs::symlink_metadata(ruta)
        .is_ok_and(|datos| datos.is_file() || (datos.is_symlink() && !ruta.is_dir()));
    es_un_fichero
        && !nombre.to_string_lossy().ends_with(SUFIJO_DEL_TEMPORAL)
        && FICHEROS_DE_LA_INSTALACION
            .iter()
            .all(|propio| nombre != *propio)
}

/// Los ficheros del motor de `carpeta`, en el orden en que se suben: por nombre, para que no
/// dependa del sistema de ficheros, con `llama-server` el penúltimo y la ficha la última.
///
/// Errores: el de leer la carpeta.
pub(super) fn en_orden_de_subir(carpeta: &Path) -> Resultado<Vec<PathBuf>> {
    let motor = nombre_del_motor_en_este_sistema();
    let mut suyos: Vec<PathBuf> = ficheros::entradas(carpeta)?
        .into_iter()
        .filter(|ruta| es_del_motor(ruta))
        .collect();
    suyos.sort_by_key(|ruta| {
        let nombre = ruta.file_name().unwrap_or_default().to_os_string();
        (nombre == NOMBRE_DE_LA_FICHA, nombre == *motor, nombre)
    });
    Ok(suyos)
}

/// Lo que toca el disco al cambiar el motor, para poder cortarlo o hacerlo fallar en las pruebas en
/// cualquier punto.
pub(super) trait Disco {
    /// Cambia de nombre un fichero.
    fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()>;
    /// Escribe un fichero de una vez y lo asegura en el disco.
    fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()>;
    /// Borra un fichero, si está.
    fn borrar_fichero(&self, ruta: &Path) -> Resultado<()>;
    /// Borra una carpeta con un motor, si está, con la ficha la primera.
    fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()>;
    /// Anota las rechazadas de una vuelta atrás ([`super::cambio::anotar_la_vuelta`]).
    fn anotar_la_vuelta(
        &self,
        herramientas: &Path,
        se_deja: NumeroDeCompilacion,
        en_uso: Option<NumeroDeCompilacion>,
    ) -> Resultado<()>;
}

/// El disco de verdad.
pub(super) struct DiscoDeVerdad;

impl Disco for DiscoDeVerdad {
    fn renombrar(&self, de: &Path, a: &Path) -> Resultado<()> {
        ficheros::renombrar(de, a)
    }
    fn escribir(&self, ruta: &Path, texto: &str) -> Resultado<()> {
        ficheros::escribir_de_una_vez_en_el_disco(ruta, texto)
    }
    fn borrar_fichero(&self, ruta: &Path) -> Resultado<()> {
        ficheros::borrar_fichero_si_existe(ruta)
    }
    fn borrar_carpeta(&self, carpeta: &Path) -> Resultado<()> {
        super::carpetas::borrar_la_descarga(carpeta)
    }
    fn anotar_la_vuelta(
        &self,
        herramientas: &Path,
        se_deja: NumeroDeCompilacion,
        en_uso: Option<NumeroDeCompilacion>,
    ) -> Resultado<()> {
        super::cambio::anotar_la_vuelta(herramientas, se_deja, en_uso)
    }
}

/// Un fichero que no se pudo mover.
#[derive(Debug)]
pub(super) struct FalloAlMover {
    /// Por qué no se pudo.
    pub(super) causa: Error,
    /// Si los que ya se habían movido volvieron a su sitio.
    pub(super) deshecho: bool,
}

/// Sube el motor de `origen` a `destino`: la ficha, la última ([`en_orden_de_subir`]).
///
/// Errores: [`FalloAlMover`]; los ya movidos se devuelven a `origen`.
pub(super) fn subir(disco: &dyn Disco, origen: &Path, destino: &Path) -> Result<(), FalloAlMover> {
    mover(disco, en_orden_de_subir(origen), destino)
}

/// Aparta el motor de `origen` a `destino`: en el orden contrario al de subirlo, con la ficha la
/// primera.
///
/// Errores: los de [`subir`].
pub(super) fn apartar(
    disco: &dyn Disco,
    origen: &Path,
    destino: &Path,
) -> Result<(), FalloAlMover> {
    let al_reves = en_orden_de_subir(origen).map(|ficheros| ficheros.into_iter().rev().collect());
    mover(disco, al_reves, destino)
}

/// Mueve `rutas` a la carpeta `destino`, en su orden. Si una no se puede, devuelve las ya movidas,
/// de la última a la primera, y para en la primera que no vuelve: seguir dejaría la ficha en una
/// carpeta a la que le falta algo.
fn mover(
    disco: &dyn Disco,
    rutas: Resultado<Vec<PathBuf>>,
    destino: &Path,
) -> Result<(), FalloAlMover> {
    let rutas = rutas.map_err(|causa| FalloAlMover {
        causa,
        deshecho: true,
    })?;
    let mut movidos: Vec<(PathBuf, PathBuf)> = Vec::new();
    for ruta in rutas {
        let nueva = destino.join(ruta.file_name().unwrap_or_default());
        if let Err(causa) = disco.renombrar(&ruta, &nueva) {
            let deshecho = movidos
                .iter()
                .rev()
                .all(|(de, a)| disco.renombrar(a, de).is_ok());
            return Err(FalloAlMover { causa, deshecho });
        }
        movidos.push((ruta, nueva));
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nombres(rutas: &[PathBuf]) -> Vec<String> {
        rutas
            .iter()
            .map(|ruta| ruta.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    /// Los ficheros se mueven en el orden de sus nombres, sea cual sea el del sistema de ficheros:
    /// con varios que chocan, el error es siempre el del primero por nombre, y no queda nada a
    /// medias. Los ficheros se crean desordenados para que ni el orden de creación ni su inverso
    /// coincidan con el de los nombres.
    #[test]
    fn los_ficheros_se_mueven_en_el_orden_de_sus_nombres() {
        let carpeta = tempfile::tempdir().unwrap();
        let origen = carpeta.path().join("origen");
        let destino = carpeta.path().join("destino");
        std::fs::create_dir_all(&origen).unwrap();
        std::fs::create_dir_all(&destino).unwrap();
        let nombres = [
            "f-choca", "c-choca", "j-choca", "a-choca", "h-choca", "d-choca", "i-choca", "b-choca",
            "g-choca", "e-choca",
        ];
        for nombre in nombres {
            std::fs::write(origen.join(nombre), nombre).unwrap();
            std::fs::create_dir_all(destino.join(nombre).join("dentro")).unwrap();
        }
        let fallo = subir(&DiscoDeVerdad, &origen, &destino).unwrap_err();
        assert!(fallo.deshecho);
        let fallo = fallo.causa;
        let Error::Escritura { ruta, .. } = &fallo else {
            panic!("{fallo:?}");
        };
        assert_eq!(ruta, &destino.join("a-choca"), "{fallo}");
        for nombre in nombres {
            assert_eq!(
                std::fs::read_to_string(origen.join(nombre)).unwrap(),
                nombre
            );
        }
    }

    /// La ficha es la última y `llama-server`, el penúltimo, aunque por nombre vayan antes que otros;
    /// ni lo de la instalación, ni un temporal, ni una subcarpeta son del motor.
    #[test]
    fn el_motor_y_su_ficha_van_al_final_y_lo_ajeno_no_va() {
        let carpeta = tempfile::tempdir().unwrap();
        let motor = nombre_del_motor_en_este_sistema();
        let de_la_instalacion = FICHEROS_DE_LA_INSTALACION.map(str::to_string);
        let temporal = format!("{NOMBRE_DE_LAS_RECHAZADAS}{SUFIJO_DEL_TEMPORAL}");
        for nombre in ["zz.dll", NOMBRE_DE_LA_FICHA, &motor, "ggml.dll", &temporal]
            .into_iter()
            .chain(de_la_instalacion.iter().map(String::as_str))
        {
            std::fs::write(carpeta.path().join(nombre), nombre).unwrap();
        }
        std::fs::create_dir(carpeta.path().join("motor-b200")).unwrap();
        assert_eq!(
            nombres(&en_orden_de_subir(carpeta.path()).unwrap()),
            ["ggml.dll", "zz.dll", &motor, NOMBRE_DE_LA_FICHA]
        );
    }

    /// Los enlaces de las bibliotecas de Linux van con el motor, también los que se quedan un
    /// momento sin su destino; un enlace a una carpeta, no.
    #[cfg(unix)]
    #[test]
    fn los_enlaces_de_las_bibliotecas_se_mueven() {
        use std::os::unix::fs::symlink;
        let carpeta = tempfile::tempdir().unwrap();
        let origen = carpeta.path().join("origen");
        let destino = carpeta.path().join("destino");
        std::fs::create_dir_all(origen.join("sub")).unwrap();
        std::fs::create_dir_all(&destino).unwrap();
        // El destino del enlace va antes por nombre.
        std::fs::write(origen.join("a.so.0.1"), "biblioteca").unwrap();
        symlink("a.so.0.1", origen.join("b.so")).unwrap();
        symlink("sub", origen.join("c")).unwrap();
        subir(&DiscoDeVerdad, &origen, &destino).unwrap();
        assert_eq!(
            std::fs::read_to_string(destino.join("b.so")).unwrap(),
            "biblioteca"
        );
        assert!(std::fs::symlink_metadata(origen.join("b.so")).is_err());
        assert!(std::fs::symlink_metadata(origen.join("c")).is_ok());

        // Uno que se quedó sin su destino, porque un corte llegó entre los dos.
        symlink("a.so.0.1", origen.join("d.so")).unwrap();
        subir(&DiscoDeVerdad, &origen, &destino).unwrap();
        assert_eq!(
            std::fs::read_to_string(destino.join("d.so")).unwrap(),
            "biblioteca"
        );
    }
}
