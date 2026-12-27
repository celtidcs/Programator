//! De quién es el proceso que escucha en el puerto del motor, para no mandar la clave a un servidor
//! de otro usuario.
//!
//! Cualquiera que ocupe antes el puerto en `127.0.0.1` contestaría a `/health` y a `/props` como un
//! `llama-server`, recibiría la clave en la cabecera y después los encargos, con el código de los
//! buzones. Un servidor de este mismo usuario no es un riesgo nuevo: un proceso de este usuario ya
//! puede leer la memoria y los ficheros de Programator. Uno de otro usuario sí lo es, y Programator
//! no lo usa ni le manda la clave. Lo que no se puede saber cuenta como de otro.
//!
//! - Linux: el usuario de cada socket que escucha sale de `/proc/net/tcp` y `/proc/net/tcp6`, las
//!   columnas «uid» y «connection state» de
//!   <https://www.kernel.org/doc/Documentation/networking/proc_net_tcp.txt>; el estado LISTEN es
//!   `TCP_LISTEN`, el 10 (`0A`), en `include/net/tcp_states.h` del núcleo.
//! - Windows: el proceso que escucha sale de `GetExtendedTcpTable`, y su usuario, de su testigo
//!   ([`crate::aislamiento_windows::es_de_este_usuario`]).

/// De quién es lo que escucha en el puerto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuenoDelPuerto {
    /// Todo lo que escucha en el puerto es de este usuario.
    EsteUsuario,
    /// Escucha algo de otro usuario, o no se pudo saber de quién es.
    OtroONoSeSabe,
}

/// De quién es lo que escucha en `puerto`.
pub fn dueno_del_puerto(puerto: u16) -> DuenoDelPuerto {
    decidir(&de_este_usuario(puerto))
}

/// Lo que se concluye de saber, para cada socket que escucha, si es de este usuario: sin ninguno
/// no se sabe de quién es lo que contesta; con uno de otro, no es de este usuario.
fn decidir(de_este_usuario: &[bool]) -> DuenoDelPuerto {
    if !de_este_usuario.is_empty() && de_este_usuario.iter().all(|&mio| mio) {
        DuenoDelPuerto::EsteUsuario
    } else {
        DuenoDelPuerto::OtroONoSeSabe
    }
}

/// Las tablas de sockets TCP del núcleo, de IPv4 y de IPv6.
#[cfg(target_os = "linux")]
const TABLAS_DE_LINUX: [&str; 2] = ["/proc/net/tcp", "/proc/net/tcp6"];

/// El estado LISTEN en esas tablas (`TCP_LISTEN = 10` en `include/net/tcp_states.h`).
#[cfg(any(target_os = "linux", test))]
const ESTADO_ESCUCHANDO: &str = "0A";

#[cfg(target_os = "linux")]
fn de_este_usuario(puerto: u16) -> Vec<bool> {
    let yo = nix::unistd::geteuid().as_raw();
    TABLAS_DE_LINUX
        .iter()
        .filter_map(|tabla| std::fs::read_to_string(tabla).ok())
        .flat_map(|texto| usuarios_que_escuchan(&texto, puerto))
        .map(|usuario| usuario == yo)
        .collect()
}

#[cfg(windows)]
fn de_este_usuario(puerto: u16) -> Vec<bool> {
    crate::aislamiento_windows::procesos_que_escuchan_en(puerto)
        .unwrap_or_default()
        .into_iter()
        .map(|proceso| crate::aislamiento_windows::es_de_este_usuario(proceso) == Some(true))
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn de_este_usuario(_puerto: u16) -> Vec<bool> {
    Vec::new()
}

/// Los usuarios de los sockets de `tabla` (el texto de `/proc/net/tcp` o `tcp6`) que escuchan en
/// `puerto`. Cada fila: número, dirección local `IP:PUERTO` en hexadecimal, dirección remota,
/// estado, colas, temporizador, reintentos y `uid`.
#[cfg(any(target_os = "linux", test))]
fn usuarios_que_escuchan(tabla: &str, puerto: u16) -> Vec<u32> {
    tabla
        .lines()
        .skip(1)
        .filter_map(|fila| {
            let campos: Vec<&str> = fila.split_whitespace().collect();
            let local = campos.get(1)?;
            let estado = campos.get(3)?;
            let usuario = campos.get(7)?;
            let (_, puerto_local) = local.rsplit_once(':')?;
            let es_el_puerto = u16::from_str_radix(puerto_local, 16).ok()? == puerto;
            (es_el_puerto && *estado == ESTADO_ESCUCHANDO)
                .then(|| usuario.parse().ok())
                .flatten()
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Solo es de este usuario si hay algo escuchando y todo es suyo.
    #[test]
    fn solo_es_de_este_usuario_si_todo_lo_que_escucha_es_suyo() {
        assert_eq!(decidir(&[true]), DuenoDelPuerto::EsteUsuario);
        assert_eq!(decidir(&[true, true]), DuenoDelPuerto::EsteUsuario);
        assert_eq!(decidir(&[true, false]), DuenoDelPuerto::OtroONoSeSabe);
        assert_eq!(decidir(&[false]), DuenoDelPuerto::OtroONoSeSabe);
        assert_eq!(decidir(&[]), DuenoDelPuerto::OtroONoSeSabe);
    }

    /// De la tabla del núcleo salen solo los usuarios de lo que escucha en ese puerto: ni las
    /// conexiones establecidas ni otros puertos.
    #[test]
    fn de_la_tabla_salen_los_usuarios_de_lo_que_escucha_en_el_puerto() {
        // 8080 = 0x1F90, 22 = 0x0016. Estados: 0A escucha, 01 establecida.
        let tabla = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1 0 100 0 0 10 0\n   1: 0100007F:1F90 0100007F:D431 01 00000000:00000000 00:00000000 00000000  1001        0 2 1 0 20 4 30 10 -1\n   2: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 3 1 0 100 0 0 10 0\n";

        assert_eq!(usuarios_que_escuchan(tabla, 8080), vec![1000]);
        assert_eq!(usuarios_que_escuchan(tabla, 22), vec![0]);
        assert!(usuarios_que_escuchan(tabla, 9999).is_empty());
    }

    /// Lo que escucha en un puerto abierto por esta misma prueba es de este usuario.
    #[test]
    fn un_puerto_abierto_por_este_proceso_es_de_este_usuario() {
        let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let puerto = escucha.local_addr().unwrap().port();

        assert_eq!(dueno_del_puerto(puerto), DuenoDelPuerto::EsteUsuario);
    }
}
