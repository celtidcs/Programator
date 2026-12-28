//! Si los ficheros por cuyas notas se va a cambiar o retirar un modelo siguen siendo los que se
//! midieron. Con otro contenido y el mismo nombre, las notas son de un fichero que ya no está.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::mensajes;
use super::propuesta::{ParaRetirar, Procedencia};
use super::retirada::Avisar;
use crate::error::Resultado;
use crate::ficheros::nombre_de;
use crate::motor::carpeta_de_modelos::{bytes_del_modelo, huella_del_modelo};

/// Lo que hace falta de los ficheros para saber si son los que se midieron.
pub trait FicherosDeLosModelos {
    /// Con qué fichero se carga ahora el modelo que se llama así. El mismo nombre puede llevar a otro
    /// al cambiar el modelo por defecto.
    fn con_que_se_carga(&self, nombre: &str) -> Resultado<PathBuf>;
    /// Si el modelo que se carga con `ruta` es el que se midió. Hay que leerlo entero, salvo que ya no
    /// pese lo mismo.
    fn es_el_medido(&mut self, ruta: &Path, medido: &Procedencia) -> Resultado<bool>;
}

/// Lo que se ha comprobado ya: cada fichero, con la huella que tenía que tener. El nombre no basta,
/// porque puede pasar a ser el de otro fichero. Leer uno grande tarda, así que se lee una sola vez.
#[derive(Default)]
pub(super) struct LoMedido(BTreeMap<(PathBuf, String), Comprobado>);

struct Comprobado {
    nombre: String,
    /// Por qué no valen sus notas, si no valen.
    motivo: Option<String>,
}

impl LoMedido {
    /// Si todos los de `nombres` son los que se midieron. Se miran todos, para nombrar de una vez a
    /// los que no. El que no está en `procedencia`, como el que falta, no se mira.
    pub fn siguen<'a>(
        &mut self,
        nombres: impl IntoIterator<Item = &'a str>,
        procedencia: &[Procedencia],
        ficheros: &mut (impl FicherosDeLosModelos + ?Sized),
    ) -> bool {
        let mut todos = true;
        for nombre in nombres {
            let Some(medido) = procedencia.iter().find(|p| p.nombre == nombre) else {
                continue;
            };
            let ruta = ficheros.con_que_se_carga(nombre);
            let cual = ruta.as_deref().unwrap_or(Path::new(nombre)).to_path_buf();
            let comprobado = self
                .0
                .entry((cual, medido.huella_sha256.clone()))
                .or_insert_with(|| Comprobado {
                    nombre: nombre.to_string(),
                    motivo: por_que_no_vale(
                        ruta.and_then(|ruta| ficheros.es_el_medido(&ruta, medido)),
                    ),
                });
            todos &= comprobado.motivo.is_none();
        }
        todos
    }

    /// Si se puede retirar `retirar`: lo son todos los que le ganan y el que está en uso, que decide con
    /// quién se compara.
    pub fn dejan_retirar(
        &mut self,
        retirar: &ParaRetirar,
        en_uso: Option<&str>,
        procedencia: &[Procedencia],
        ficheros: &mut (impl FicherosDeLosModelos + ?Sized),
    ) -> bool {
        let le_ganan = retirar.le_ganan.iter().map(String::as_str);
        self.siguen(en_uso, procedencia, ficheros) && self.siguen(le_ganan, procedencia, ficheros)
    }

    /// Los modelos cuyas notas no valen, con el motivo. Si con el mismo nombre se han mirado dos ficheros,
    /// el nombre no dice cuál es: se da su ruta.
    pub fn los_que_no(self) -> Vec<(String, String)> {
        let hay_otro_que_se_llama_igual = |ruta: &Path, nombre: &str| {
            let mut mirados = self.0.iter();
            mirados.any(|((otra, _), comprobado)| comprobado.nombre == nombre && otra != ruta)
        };
        let con_motivo = |((ruta, _), comprobado): (&(PathBuf, String), &Comprobado)| {
            let motivo = comprobado.motivo.clone()?;
            let cual = if hay_otro_que_se_llama_igual(ruta, &comprobado.nombre) {
                ruta.display().to_string()
            } else {
                comprobado.nombre.clone()
            };
            Some((cual, motivo))
        };
        let mut los_que_no: Vec<_> = self.0.iter().filter_map(con_motivo).collect();
        los_que_no.sort_unstable();
        los_que_no
    }
}

fn por_que_no_vale(es_el_medido: Resultado<bool>) -> Option<String> {
    match es_el_medido {
        Ok(true) => None,
        Ok(false) => Some(mensajes::fichero_cambiado_desde_que_se_midio()),
        Err(fallo) => Some(mensajes::fichero_sin_comprobar(&fallo)),
    }
}

/// Si el modelo que se carga con `ruta`, entero o con todas sus partes, es el que se midió. Si se
/// guardó lo que pesaba y ya no pesa lo mismo, no hace falta leerlo.
pub(super) fn es_el_medido(ruta: &Path, medido: &Procedencia, avisar: Avisar) -> Resultado<bool> {
    let pesa = bytes_del_modelo(ruta).ok();
    if medido
        .tamano
        .zip(pesa)
        .is_some_and(|(pesaba, pesa)| pesaba != pesa)
    {
        return Ok(false);
    }
    avisar(&nombre_de(ruta), pesa.unwrap_or_default());
    let huella = huella_del_modelo(ruta)?;
    Ok(huella.eq_ignore_ascii_case(&medido.huella_sha256))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::ficheros::huella_sha256_de_bytes;
    use crate::motor::partes::huella_del_conjunto;
    use crate::revision::donde_se_cargan::DondeSeCargan;

    fn medido(huella_sha256: String, tamano: Option<u64>) -> Procedencia {
        Procedencia {
            nombre: "m".into(),
            tanda: "t".into(),
            medido_el: "2026-12-01 10:00".into(),
            huella_sha256,
            tamano,
        }
    }

    /// Si es el medido, y los ficheros que se han leído.
    fn mirar(carpeta: &Path, medido: &Procedencia) -> (Option<bool>, Vec<String>) {
        let mut leidos = Vec::new();
        let se_cargan = DondeSeCargan::de_la_carpeta(carpeta.to_path_buf());
        let ruta = se_cargan.el_de(&medido.nombre).unwrap();
        let es = es_el_medido(&ruta, medido, &mut |fichero, _| {
            leidos.push(fichero.to_string());
        });
        (es.ok(), leidos)
    }

    /// Entero, de una sola parte (como los que midió bien una versión anterior) o de varias.
    #[test]
    fn se_compara_la_huella_de_todas_sus_partes() {
        let de = |bytes: &[u8]| huella_sha256_de_bytes(bytes);
        for (ficheros, huella) in [
            (vec!["m.gguf"], de(b"uno")),
            (vec!["m-00001-of-00001.gguf"], de(b"uno")),
            (
                vec!["m-00001-of-00002.gguf", "m-00002-of-00002.gguf"],
                huella_del_conjunto(&[de(b"uno"), de(b"uno")]),
            ),
        ] {
            let carpeta = tempfile::tempdir().unwrap();
            for fichero in &ficheros {
                std::fs::write(carpeta.path().join(fichero), "uno").unwrap();
            }
            let pesa = 3 * ficheros.len() as u64;
            let leido = vec![ficheros[0].to_string()];
            for tamano in [None, Some(pesa)] {
                let medido = medido(huella.to_uppercase(), tamano);
                assert_eq!(mirar(carpeta.path(), &medido), (Some(true), leido.clone()));
            }
            // Pesa otra cosa: no se lee.
            let otro = medido(huella.clone(), Some(pesa + 1));
            assert_eq!(mirar(carpeta.path(), &otro), (Some(false), Vec::new()));
            // Pesa lo mismo, con otro contenido en la última parte.
            std::fs::write(carpeta.path().join(ficheros.last().unwrap()), "dos").unwrap();
            let el_de_antes = medido(huella, Some(pesa));
            assert_eq!(mirar(carpeta.path(), &el_de_antes), (Some(false), leido));
        }
    }

    /// El mismo nombre se carga con otro fichero, o se espera de él otra huella: se vuelve a mirar.
    /// Con los mismos, no.
    #[test]
    fn lo_comprobado_vale_para_ese_fichero_y_esa_huella_y_no_para_el_nombre() {
        struct UnoCada {
            ruta: &'static str,
            mirados: Vec<(PathBuf, String)>,
        }
        impl FicherosDeLosModelos for UnoCada {
            fn con_que_se_carga(&self, _nombre: &str) -> Resultado<PathBuf> {
                Ok(self.ruta.into())
            }
            fn es_el_medido(&mut self, ruta: &Path, medido: &Procedencia) -> Resultado<bool> {
                let huella = medido.huella_sha256.clone();
                self.mirados.push((ruta.to_path_buf(), huella));
                Ok(ruta == Path::new("otra/m") && medido.huella_sha256 == "a")
            }
        }
        let mut ficheros = UnoCada {
            ruta: "otra/m",
            mirados: Vec::new(),
        };
        let mut lo_medido = LoMedido::default();
        for (ruta, huella, vale, mirados) in [
            ("otra/m", "a", true, 1),
            ("otra/m", "a", true, 1),
            ("modelos/m", "a", false, 2),
            ("otra/m", "b", false, 3),
            ("modelos/m", "a", false, 3),
        ] {
            ficheros.ruta = ruta;
            let procedencia = [medido(huella.into(), None)];
            assert_eq!(lo_medido.siguen(["m"], &procedencia, &mut ficheros), vale);
            assert_eq!(ficheros.mirados.len(), mirados, "{ruta} {huella}");
        }
        // Se llaman igual y son dos ficheros: se dice cuál es cada uno.
        let los_que_no = lo_medido.los_que_no();
        let dichos: Vec<&str> = los_que_no.iter().map(|(cual, _)| cual.as_str()).collect();
        assert_eq!(dichos, ["modelos/m", "otra/m"]);

        let mut de_uno = LoMedido::default();
        assert!(!de_uno.siguen(["m"], &[medido("b".into(), None)], &mut ficheros));
        assert_eq!(de_uno.los_que_no()[0].0, "m");
    }

    #[test]
    fn el_que_no_se_puede_leer_no_se_da_por_bueno_ni_por_cambiado() {
        let carpeta = tempfile::tempdir().unwrap();
        let medido = medido("ab".into(), Some(3));
        assert_eq!(mirar(carpeta.path(), &medido).0, None);
    }
}
