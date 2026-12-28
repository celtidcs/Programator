//! En Windows, lo que hay en la carpeta lo tiene abierto otro programa.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use super::*;

/// Lo lee sin dejar que nadie lo borre ni le cambie el nombre.
fn leyendo(ruta: &Path) -> File {
    File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(ruta)
        .unwrap()
}

/// Lo tiene abierto para escribir en él, y deja a los demás hacer cualquier cosa.
fn escribiendo(ruta: &Path) -> File {
    File::options()
        .write(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(ruta)
        .unwrap()
}

/// El modelo entero en la subcarpeta de las versiones anteriores.
fn mesa_con_la_subcarpeta() -> (Mesa, [PathBuf; 3]) {
    let mesa = Mesa::nueva();
    let antiguos = [0, 1, 2].map(|n| mesa.poner_antiguo(EN_EL_SITIO[n], CONTENIDOS[n]));
    (mesa, antiguos)
}

fn exigir_que_se_queda(mesa: &Mesa, antiguos: &[PathBuf; 3], traido: Resultado<Traido>) {
    assert_eq!(traido.unwrap(), Traido::YaEstaba(antiguos[0].clone()));
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), ["Q4"]);
    assert!(antiguos.iter().all(|ruta| ruta.exists()));
    let avisos = mesa.avisos.borrow();
    let lo_dice = |a: &Aviso| matches!(a, Aviso::NoSeMueve { ruta } if antiguos.contains(ruta));
    assert!(avisos.iter().any(lo_dice), "{avisos:?}");
}

/// Entero y bueno, aunque no se pueda mover: vale donde está, y en la 1.7.1 valía.
#[test]
fn un_modelo_entero_que_otro_esta_leyendo_se_queda_donde_esta() {
    for con_enlaces in [true, false] {
        for cual in 0..3 {
            let (mesa, antiguos) = mesa_con_la_subcarpeta();
            mesa.con_enlaces.set(con_enlaces);
            mesa.libre.set(0);
            let abierto = leyendo(&antiguos[cual]);
            let traido = mesa.traer();
            exigir_que_se_queda(&mesa, &antiguos, traido);
            drop(abierto);
            mesa.traer().unwrap();
            mesa.exigir_completo();
        }
    }
}

/// Leer un modelo tarda minutos: lo pueden abrir después de haberlo mirado.
#[test]
fn uno_que_empiezan_a_leer_mientras_se_comprueba_tambien_se_queda() {
    let (mesa, antiguos) = mesa_con_la_subcarpeta();
    mesa.libre.set(0);
    let abierto = std::rc::Rc::new(RefCell::new(None));
    let (ruta, guardar) = (antiguos[0].clone(), abierto.clone());
    *mesa.en_la_segunda_lectura.borrow_mut() = Some(Box::new(move || {
        *guardar.borrow_mut() = Some(leyendo(&ruta));
    }));
    let traido = mesa.traer();
    assert!(abierto.borrow().is_some());
    exigir_que_se_queda(&mesa, &antiguos, traido);
}

/// Con las demás partes por bajar no puede quedarse: se comparte, lo abran antes o durante la descarga.
#[test]
fn una_parte_que_otro_esta_leyendo_se_comparte() {
    for con_enlaces in [true, false] {
        for antes in [true, false] {
            let (mesa, origen) = mesa_con_la_tercera(Tercera::Movida);
            mesa.con_enlaces.set(con_enlaces);
            let abierto = std::rc::Rc::new(RefCell::new(None));
            if antes {
                *abierto.borrow_mut() = Some(leyendo(&origen));
            } else {
                let (ruta, guardar) = (origen.clone(), abierto.clone());
                *mesa.mientras_baja.borrow_mut() = Some(Box::new(move || {
                    *guardar.borrow_mut() = Some(leyendo(&ruta));
                }));
            }
            mesa.traer().unwrap();
            assert!(abierto.borrow().is_some());
            mesa.exigir_completo();
            assert_eq!(mesa.pedidos().len(), 2);
            assert_eq!(std::fs::read(&origen).unwrap(), CONTENIDOS[2]);
            // Ni la prueba de enlace ni un `.parcial`.
            assert_eq!(mesa.hay(), ["Q4".into(), parte(1), parte(2), parte(3)]);
            // La copia ocupa lo suyo y se dice, ahora y al repetir; el enlace no ocupa.
            let sobran = if con_enlaces { vec![] } else { vec![origen] };
            assert_eq!(mesa.sobrantes(), sobran);
            mesa.traer().unwrap();
            assert_eq!(mesa.sobrantes(), sobran);
        }
    }
}

/// No se puede comprobar, y bajarlo otra vez dejaría dos copias.
#[test]
fn el_del_modelo_abierto_para_escribir_se_dice_y_no_se_baja() {
    for cual in 0..3 {
        let (mesa, antiguos) = mesa_con_la_subcarpeta();
        let abierto = escribiendo(&antiguos[cual]);
        let fallo = mesa.fallo();
        let el_abierto = Path::new("Q4").join(parte(cual + 1));
        assert!(fallo.contains(&*el_abierto.to_string_lossy()), "{fallo}");
        assert!(fallo.contains("Ciérralo"), "{fallo}");
        assert_eq!(mesa.pedidos(), []);
        assert_eq!(mesa.hay(), ["Q4"]);
        drop(abierto);
        mesa.traer().unwrap();
        mesa.exigir_completo();
    }
}

/// Que alguien lo tenga abierto no lo hace bueno: con otra huella no se queda ni se comparte.
#[test]
fn una_parte_danada_que_otro_esta_leyendo_no_se_da_por_buena() {
    for con_enlaces in [true, false] {
        for danada in 0..3 {
            let (mesa, antiguos) = mesa_con_la_subcarpeta();
            mesa.con_enlaces.set(con_enlaces);
            let mala = vec![b'x'; CONTENIDOS[danada].len()];
            std::fs::write(&antiguos[danada], &mala).unwrap();
            let abierto = leyendo(&antiguos[danada]);
            mesa.traer().unwrap();
            let pedido = EN_EL_SITIO[danada].to_string();
            assert_eq!(mesa.pedidos(), [(pedido, 0)]);
            mesa.exigir_completo();
            assert_eq!(std::fs::read(&antiguos[danada]).unwrap(), mala);
            assert_eq!(mesa.sobrantes(), Vec::<PathBuf>::new());
            drop(abierto);
        }
    }
}

/// Si además no se deja comprobar, ni se da por buena ni se baja.
#[test]
fn una_parte_danada_que_no_se_deja_comprobar_no_se_da_por_buena() {
    let (mesa, antiguos) = mesa_con_la_subcarpeta();
    std::fs::write(&antiguos[1], vec![b'x'; CONTENIDOS[1].len()]).unwrap();
    let abierto = escribiendo(&antiguos[1]);
    assert!(mesa.fallo().contains("Ciérralo"));
    drop(abierto);
    assert_eq!(mesa.pedidos(), []);
    assert_eq!(mesa.hay(), ["Q4"]);
}

/// Otro modelo del mismo tamaño puede no tener nada que ver: no para la descarga, pero se dice.
#[test]
fn otro_modelo_abierto_para_escribir_no_se_aprovecha_y_se_dice() {
    let mesa = Mesa::nueva();
    let otro = mesa.poner_antiguo("otro.gguf", CONTENIDOS[2]);
    let abierto = escribiendo(&otro);
    mesa.traer().unwrap();
    drop(abierto);
    assert_eq!(mesa.pedidos().len(), 3);
    let avisos = mesa.avisos.borrow();
    let lo_dice =
        |a: &&Aviso| matches!(a, Aviso::NoSeAprovecha { fichero, .. } if *fichero == otro);
    assert_eq!(avisos.iter().filter(lo_dice).count(), 1, "{avisos:?}");
}

/// Con el modelo ya en su sitio, un `.parcial` que no se deja borrar no lo estropea.
#[test]
fn un_parcial_que_sobra_y_no_se_deja_borrar_no_es_un_fallo() {
    for cual in [Tercera::Movida, Tercera::Enlazada] {
        let (mesa, _) = mesa_con_la_tercera(cual);
        let parcial = mesa.poner(&format!("{}.parcial", parte(3)), &CONTENIDOS[2][..6]);
        let abierto = leyendo(&parcial);
        mesa.traer().unwrap();
        drop(abierto);
        mesa.exigir_completo();
        let avisos = mesa.avisos.borrow();
        let lo_dice =
            |a: &Aviso| matches!(a, Aviso::ParcialSobrante { parcial: p } if *p == parcial);
        assert!(avisos.iter().any(lo_dice), "{cual:?}: {avisos:?}");
    }
}

/// El destino todavía no existe: el que hay que cerrar es el `.parcial`.
#[test]
fn si_no_se_puede_poner_el_nombre_a_lo_bajado_se_dice_que_fichero_es() {
    for con_enlaces in [true, false] {
        let mesa = Mesa::nueva();
        mesa.con_enlaces.set(con_enlaces);
        let parcial = mesa.poner_antiguo(&format!("{}.parcial", parte(1)), CONTENIDOS[0]);
        let abierto = leyendo(&parcial);
        let fallo = mesa.fallo();
        assert!(fallo.contains(&*parcial.to_string_lossy()), "{fallo}");
        assert!(fallo.contains("ciérralo"), "{fallo}");
        assert_eq!(mesa.hay(), [format!("{}.parcial", parte(1))]);
        drop(abierto);
        mesa.traer().unwrap();
        mesa.exigir_completo();
        assert_eq!(mesa.pedidos().len(), 2);
    }
}
