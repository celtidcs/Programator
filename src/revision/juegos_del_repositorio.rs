//! Los modelos partidos de un repositorio de Hugging Face, con lo que el sitio dice de cada parte.

use super::catalogo::FicheroDelRepositorio;
use crate::motor::partes::{agrupar, Juego};

/// Los que están enteros y tienen más de una parte: las partes de cada uno, por orden.
pub(super) fn partidos_completos(
    ficheros: &[FicheroDelRepositorio],
) -> Vec<Vec<&FicheroDelRepositorio>> {
    agrupar(ficheros.iter().map(|f| f.nombre.as_str()))
        .juegos
        .iter()
        .filter(|juego| juego.esta_partido() && juego.esta_completo())
        .map(|juego| partes_de(juego, ficheros))
        .collect()
}

/// Lo que dice el sitio de cada fichero de `juego`, por orden.
pub(super) fn partes_de<'f>(
    juego: &Juego,
    ficheros: impl IntoIterator<Item = &'f FicheroDelRepositorio> + Clone,
) -> Vec<&'f FicheroDelRepositorio> {
    juego
        .ficheros()
        .filter_map(|nombre| ficheros.clone().into_iter().find(|f| f.nombre == nombre))
        .collect()
}
