//! Si Linux puede lanzar un fichero, mirando su cabecera antes de intentarlo.
//!
//! **Por qué existe.** Lo que el núcleo no reconoce como ejecutable falla con `ENOEXEC`, pero la
//! biblioteca de C no lo cuenta: «If the header of a file isn't recognized (the attempted execve(2)
//! failed with the error ENOEXEC), these functions will execute the shell (/bin/sh) with the path of
//! the file as its first argument» (<https://man7.org/linux/man-pages/man3/exec.3.html>). Así, un
//! `llama-server` vacío «terminaba bien» y uno de otro procesador parecía rechazar una opción.
//!
//! Vale un guion con su `#!` y un ELF de este procesador al que no le falte su tabla de segmentos.
//! Los demás formatos que se le pueden enseñar a un núcleo (`binfmt_misc`) no cuentan.

use std::path::Path;

/// Con lo que empieza un guion que dice qué intérprete lo ejecuta
/// (<https://man7.org/linux/man-pages/man2/execve.2.html>, «Interpreter scripts»).
const PRINCIPIO_DE_GUION: &[u8] = b"#!";

/// Los campos de la cabecera de un ELF, con su sitio y su valor
/// (<https://man7.org/linux/man-pages/man5/elf.5.html>).
mod elf {
    use std::ops::Range;

    pub const FIRMA: &[u8] = b"\x7fELF";
    /// `e_ident[EI_CLASS]`: si es de 32 o de 64 bits.
    pub const SITIO_DE_LA_CLASE: usize = 4;
    /// `ELFCLASS64`.
    pub const CLASE_DE_64_BITS: u8 = 2;
    /// `e_machine`: el procesador.
    pub const PROCESADOR: Range<usize> = 18..20;
    /// `e_phoff` de un ELF de 64 bits: dónde empieza la tabla de segmentos.
    pub const INICIO_DE_LOS_SEGMENTOS: Range<usize> = 32..40;
    /// `e_phentsize` de un ELF de 64 bits: lo que ocupa cada segmento en la tabla.
    pub const TAMANO_DE_UN_SEGMENTO: Range<usize> = 54..56;
    /// `e_phnum` de un ELF de 64 bits: cuántos segmentos hay.
    pub const NUMERO_DE_SEGMENTOS: Range<usize> = 56..58;
    /// Lo que ocupa la cabecera de un ELF de 64 bits (`Elf64_Ehdr`).
    #[cfg(any(target_os = "linux", test))]
    pub const TAMANO_DE_LA_CABECERA: usize = 64;

    /// `EM_386`, `EM_ARM`, `EM_X86_64` y `EM_AARCH64`, con los números de `linux/elf-em.h`
    /// (<https://github.com/torvalds/linux/blob/master/include/uapi/linux/elf-em.h>).
    pub const I386: u16 = 3;
    pub const ARM: u16 = 40;
    pub const X86_64: u16 = 62;
    pub const AARCH64: u16 = 183;
}

/// Los procesadores cuyos programas lanza un equipo con `arquitectura`, con el nombre de
/// `std::env::consts::ARCH`: el suyo y el de 32 bits de su familia. `None` si no se sabe, y entonces
/// no se descarta ninguno.
fn procesadores_que_lanza(arquitectura: &str) -> Option<[u16; 2]> {
    match arquitectura {
        "x86_64" => Some([elf::X86_64, elf::I386]),
        "aarch64" => Some([elf::AARCH64, elf::ARM]),
        _ => None,
    }
}

/// El número que hay en ese sitio de la cabecera, con el byte menos significativo delante, como en
/// los procesadores que se distinguen aquí. `None` si la cabecera no llega.
fn numero(cabecera: &[u8], sitio: std::ops::Range<usize>) -> Option<u64> {
    let bytes = cabecera.get(sitio)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |suma, byte| (suma << u8::BITS) | u64::from(*byte)),
    )
}

/// Si la tabla de segmentos de un ELF de 64 bits cabe en el fichero. Sin ella el núcleo no lo lanza.
fn tiene_su_tabla_de_segmentos(cabecera: &[u8], tamano: u64) -> bool {
    let fin = || {
        let inicio = numero(cabecera, elf::INICIO_DE_LOS_SEGMENTOS)?;
        let cada_uno = numero(cabecera, elf::TAMANO_DE_UN_SEGMENTO)?;
        let cuantos = numero(cabecera, elf::NUMERO_DE_SEGMENTOS)?;
        inicio.checked_add(cada_uno.checked_mul(cuantos)?)
    };
    fin().is_some_and(|fin| fin <= tamano)
}

/// Si se puede lanzar un fichero de `tamano` bytes que empieza por `cabecera` en un equipo con
/// `arquitectura`. Solo mira lo que se le da: no abre nada.
pub fn se_puede_lanzar(cabecera: &[u8], tamano: u64, arquitectura: &str) -> bool {
    if cabecera.starts_with(PRINCIPIO_DE_GUION) {
        return true;
    }
    if !cabecera.starts_with(elf::FIRMA) {
        return false;
    }
    let Some(procesador) = numero(cabecera, elf::PROCESADOR) else {
        return false;
    };
    let es_de_este_equipo = procesadores_que_lanza(arquitectura)
        .is_none_or(|suyos| suyos.iter().any(|suyo| u64::from(*suyo) == procesador));
    let es_de_64_bits = cabecera.get(elf::SITIO_DE_LA_CLASE) == Some(&elf::CLASE_DE_64_BITS);
    es_de_este_equipo && (!es_de_64_bits || tiene_su_tabla_de_segmentos(cabecera, tamano))
}

/// `ENOEXEC`, el error del núcleo, si `programa` no se puede lanzar. Si no se puede leer, no se sabe
/// y se deja que lo diga el lanzamiento.
#[cfg(target_os = "linux")]
pub fn comprobar(programa: &Path) -> std::io::Result<()> {
    use std::io::Read;

    let leer_la_cabecera = || {
        let fichero = std::fs::File::open(programa)?;
        let tamano = fichero.metadata()?.len();
        let mut cabecera = Vec::with_capacity(elf::TAMANO_DE_LA_CABECERA);
        fichero
            .take(elf::TAMANO_DE_LA_CABECERA as u64)
            .read_to_end(&mut cabecera)?;
        std::io::Result::Ok((cabecera, tamano))
    };
    match leer_la_cabecera() {
        Ok((cabecera, tamano)) if !se_puede_lanzar(&cabecera, tamano, std::env::consts::ARCH) => {
            Err(nix::errno::Errno::ENOEXEC.into())
        }
        _ => Ok(()),
    }
}

/// Fuera de Linux no hace falta: el sistema dice él mismo que no lo entiende.
#[cfg(not(target_os = "linux"))]
pub fn comprobar(_programa: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un ELF de 64 bits con esos segmentos, de 56 bytes cada uno, detrás de la cabecera.
    fn elf_de(procesador: u16, segmentos: u16) -> Vec<u8> {
        let mut cabecera = vec![0; elf::TAMANO_DE_LA_CABECERA];
        cabecera[..elf::FIRMA.len()].copy_from_slice(elf::FIRMA);
        cabecera[elf::SITIO_DE_LA_CLASE] = elf::CLASE_DE_64_BITS;
        cabecera[elf::PROCESADOR].copy_from_slice(&procesador.to_le_bytes());
        cabecera[elf::INICIO_DE_LOS_SEGMENTOS]
            .copy_from_slice(&(elf::TAMANO_DE_LA_CABECERA as u64).to_le_bytes());
        cabecera[elf::TAMANO_DE_UN_SEGMENTO].copy_from_slice(&56_u16.to_le_bytes());
        cabecera[elf::NUMERO_DE_SEGMENTOS].copy_from_slice(&segmentos.to_le_bytes());
        cabecera
    }

    /// 64 bytes de cabecera y diez segmentos de 56.
    const TAMANO_JUSTO: u64 = 64 + 10 * 56;

    #[test]
    fn un_elf_de_este_procesador_se_lanza_y_el_de_otro_no() {
        for (procesador, arquitectura, se_lanza) in [
            (elf::X86_64, "x86_64", true),
            (elf::AARCH64, "aarch64", true),
            (elf::AARCH64, "x86_64", false),
            (elf::X86_64, "aarch64", false),
            // De una arquitectura que no se conoce no se descarta nada.
            (elf::AARCH64, "riscv64", true),
        ] {
            assert_eq!(
                se_puede_lanzar(&elf_de(procesador, 10), TAMANO_JUSTO, arquitectura),
                se_lanza,
                "{procesador} en {arquitectura}"
            );
        }
    }

    /// Un programa de 32 bits de la misma familia sí se lanza; su tabla de segmentos no se mira.
    #[test]
    fn un_elf_de_32_bits_de_la_misma_familia_se_lanza() {
        let mut de_32 = elf_de(elf::I386, 10);
        de_32[elf::SITIO_DE_LA_CLASE] = 1;
        assert!(se_puede_lanzar(&de_32, 100, "x86_64"));
        assert!(!se_puede_lanzar(&de_32, 100, "aarch64"));
    }

    #[test]
    fn un_elf_cortado_antes_de_acabar_sus_segmentos_no_se_lanza() {
        let entero = elf_de(elf::X86_64, 10);
        assert!(!se_puede_lanzar(&entero, TAMANO_JUSTO - 1, "x86_64"));
        for bytes in [elf::FIRMA.len(), 19, 40, 57] {
            assert!(
                !se_puede_lanzar(&entero[..bytes], bytes as u64, "x86_64"),
                "{bytes}"
            );
        }
        // Unas cifras imposibles no desbordan la cuenta.
        let mut imposible = entero;
        imposible[elf::INICIO_DE_LOS_SEGMENTOS].fill(0xFF);
        assert!(!se_puede_lanzar(&imposible, u64::MAX, "x86_64"));
    }

    #[test]
    fn un_guion_con_su_interprete_se_lanza_y_lo_que_no_es_nada_no() {
        assert!(se_puede_lanzar(b"#!/bin/sh\n", 10, "x86_64"));
        for nada in [
            b"".as_slice(),
            b"b100",
            b"MZ\x90\x00",
            b"exit 0\n",
            &[0; 64],
        ] {
            assert!(
                !se_puede_lanzar(nada, nada.len() as u64, "x86_64"),
                "{nada:?}"
            );
        }
    }

    /// El propio programa de las pruebas se lanza; uno que no existe lo dirá el lanzamiento.
    #[test]
    fn el_programa_de_las_pruebas_pasa_y_de_uno_que_no_se_lee_no_se_dice_nada() {
        let propio = std::env::current_exe().unwrap();
        assert!(comprobar(&propio).is_ok());
        assert!(comprobar(&propio.join("no-existe")).is_ok());
    }
}
