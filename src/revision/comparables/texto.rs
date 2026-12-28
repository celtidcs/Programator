//! Cómo se dice qué modelos se quedan fuera de la comparación, por qué y qué hacer con ellos.

use super::{Diferencia, Fuera};
use crate::argumentos::{OPCION_BANCO_COMPROBAR, OPCION_REGISTRO_ANOTAR};
use crate::concordancia::juntar_con_y;
use crate::revision::mensajes::nombre_de_categoria;

/// Qué hacer para que se puedan comparar.
const COMO_SE_COMPARAN: &str = "Para compararlos, sus notas tienen que salir de los mismos \
     encargos y semillas, con el código puntuado igual. Si faltan encargos porque no estaba instalado su lenguaje, instálalo";

/// El apartado de la propuesta; nada si se ha comparado todo.
pub fn seccion(fuera: &[Fuera]) -> String {
    if fuera.is_empty() {
        return String::new();
    }
    let mut texto = "## Modelos que se quedan fuera de la comparación\n\n\
                     Una nota solo se compara con las que salen de los mismos encargos, con el \
                     código puntuado igual. Si las hay de varios grupos, cuentan las que se comparan con el modelo en uso y, donde él \
                     no tiene, las que salen de más encargos.\n\n"
        .to_string();
    for (modelo, diferencia, categorias) in por_modelo(fuera) {
        texto += &format!(
            "- `{modelo}`: {}. Se queda fuera en {}.\n",
            motivo(diferencia),
            juntar_con_y(categorias)
        );
    }
    texto
        + &format!(
            "\n{COMO_SE_COMPARAN}, repite `{OPCION_BANCO_COMPROBAR}` con su tanda y vuelve a \
             anotarla con `{OPCION_REGISTRO_ANOTAR}`. Si no, vuelve a pasar el banco a los que no \
             tengan las pasadas del de ahora.\n\n"
        )
}

/// Lo que se dice de un modelo sobre el que no se decide.
pub fn ni_se_retira_ni_se_sustituye() -> &'static str {
    "no se retira ni se cambia por otro, porque no se ha podido comparar en todo"
}

/// Los modelos que se quedan fuera, con las categorías en que les pasa lo mismo.
fn por_modelo(fuera: &[Fuera]) -> Vec<(&str, &Diferencia, Vec<String>)> {
    let mut juntos: Vec<(&str, &Diferencia, Vec<String>)> = Vec::new();
    for categoria in fuera {
        let nombre = format!("«{}»", nombre_de_categoria(categoria.categoria));
        for (modelo, diferencia) in &categoria.modelos {
            match juntos
                .iter_mut()
                .find(|(m, d, _)| m == modelo && *d == diferencia)
            {
                Some((_, _, categorias)) => categorias.push(nombre.clone()),
                None => juntos.push((modelo, diferencia, vec![nombre.clone()])),
            }
        }
    }
    juntos
}

fn motivo(diferencia: &Diferencia) -> String {
    match diferencia {
        Diferencia::NoSeSabe => "se midió con una versión anterior a la 1.8.0, que no guardaba de \
             qué encargos sale cada nota, y la carpeta de su tanda ya no está en el banco o ha \
             cambiado"
            .to_string(),
        Diferencia::CodigoDeOtraForma(encargos) => format!(
            "su código no se puntuó como el de los demás en {}, o no se sabe",
            juntar_con_y(encargos.clone())
        ),
        Diferencia::Encargos { faltan, sobran } => {
            let partes: Vec<String> = [
                ("le faltan pasadas con nota de", faltan),
                ("tiene pasadas que los demás no tienen de", sobran),
            ]
            .into_iter()
            .filter(|(_, encargos)| !encargos.is_empty())
            .map(|(que, encargos)| format!("{que} {}", encargos.join(", ")))
            .collect();
            if partes.is_empty() {
                // No la decide nadie: empata con otro grupo y tiene todo lo que tienen los demás.
                "empata con otros en encargos evaluados".to_string()
            } else {
                partes.join("; ")
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::banco::ficha::Familia;
    use crate::banco::resultados::FilaDeDesempeno;
    use crate::revision::propuesta::Categoria;

    fn fuera(categoria: Categoria, diferencia: Diferencia) -> Fuera {
        Fuera {
            categoria,
            modelos: vec![("corto".into(), diferencia)],
        }
    }

    #[test]
    fn dice_de_cada_modelo_que_le_falta_donde_y_como_arreglarlo() {
        let sin_u01 = Diferencia::Encargos {
            faltan: vec!["U01".into()],
            sobran: vec!["U09".into()],
        };
        let texto = seccion(&[
            fuera(Categoria::Clase(FilaDeDesempeno::Formas), sin_u01.clone()),
            fuera(Categoria::Familia(Familia::Uso), sin_u01),
            fuera(Categoria::Familia(Familia::Oficio), Diferencia::NoSeSabe),
            fuera(
                Categoria::Clase(FilaDeDesempeno::FuncionAcotada),
                Diferencia::CodigoDeOtraForma(vec!["U03".into()]),
            ),
        ]);
        for esperado in [
            "- `corto`: su código no se puntuó como el de los demás en U03, o no se sabe. Se queda \
             fuera en «",
            "- `corto`: le faltan pasadas con nota de U01; tiene pasadas que los demás no tienen \
             de U09. Se queda fuera en «Auditar buscando formas» y «Familia de uso».\n",
            "- `corto`: se midió con una versión anterior a la 1.8.0",
            OPCION_BANCO_COMPROBAR,
            OPCION_REGISTRO_ANOTAR,
        ] {
            assert!(texto.contains(esperado), "{esperado}\n{texto}");
        }
    }

    #[test]
    fn si_se_ha_comparado_todo_no_hay_apartado() {
        assert_eq!(seccion(&[]), "");
    }
}
