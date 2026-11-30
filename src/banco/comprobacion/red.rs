//! Qué conexión de un proceso de la orden cuenta como intento de usar la red.
//!
//! La tabla de conexiones la leen `aislamiento_windows`, en Windows, y el lanzador, de `/proc` en
//! Linux; aquí solo se decide y se interpreta, sin tocar el sistema, para poder probarlo en
//! cualquier plataforma.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Los destinos de `remotas` que salen del equipo, con el programa que abrió cada conexión si se
/// supo, sin repetir y en orden: `"2.20.71.150:443 (rustc.exe)"`. No cuentan los de `127.0.0.1` y
/// `::1`, donde están la trampa y lo que la propia orden levante para sus pruebas, ni los sin
/// destino, que son sockets escuchando.
pub fn intentos_de_red(remotas: &[(SocketAddr, Option<String>)]) -> Vec<String> {
    remotas
        .iter()
        .filter(|(remota, _)| {
            let ip = remota.ip().to_canonical();
            !ip.is_loopback() && !ip.is_unspecified()
        })
        .map(|(remota, programa)| {
            let destino = SocketAddr::new(remota.ip().to_canonical(), remota.port());
            match programa {
                Some(programa) => format!("{destino} ({programa})"),
                None => destino.to_string(),
            }
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Las filas de `tabla` (destino y proceso) cuyo proceso estaba en el Job `antes` de leerla y
/// sigue `despues`.
///
/// Con una sola lista, un proceso de la orden podría morir entre leerla y leer la tabla, y Windows
/// dar su número a otro que se conectara en ese momento. Un número reutilizado ya no está en la
/// segunda lista, salvo que lo haya tomado otro proceso del propio Job, y entonces la conexión sí
/// es suya.
pub fn de_los_procesos(
    tabla: &[(SocketAddr, u32)],
    antes: &[u32],
    despues: &[u32],
) -> Vec<(SocketAddr, u32)> {
    tabla
        .iter()
        .filter(|(_, proceso)| antes.contains(proceso) && despues.contains(proceso))
        .copied()
        .collect()
}

/// Los destinos de una tabla de conexiones de Linux, `/proc/<pid>/net/tcp`, `tcp6`, `udp` o `udp6`,
/// tal como la escribe el núcleo: una cabecera y una fila por socket, cuya tercera columna,
/// `rem_address`, es la dirección remota en hexadecimal y el puerto tras los dos puntos.
///
/// Fuentes: `proc(5)`, apartado `/proc/net/tcp` (https://man7.org/linux/man-pages/man5/proc.5.html),
/// y `proc_net_tcp.txt` del núcleo
/// (https://www.kernel.org/doc/Documentation/networking/proc_net_tcp.txt). La dirección va en
/// palabras de 32 bits en el orden de la máquina; el puerto, en el orden normal. Una fila que no se
/// entiende se salta: la tabla la escribe el núcleo y no hay nada que hacer con ella.
///
/// Los sockets sin destino (escuchando, o UDP sin conectar) dan `0.0.0.0:0` o `[::]:0`, que
/// [`intentos_de_red`] descarta, igual que el bucle local.
pub fn destinos_de_la_tabla_de_linux(texto: &str) -> Vec<SocketAddr> {
    texto
        .lines()
        .skip(LINEAS_DE_CABECERA_DE_LA_TABLA)
        .filter_map(|fila| fila.split_whitespace().nth(COLUMNA_DE_LA_DIRECCION_REMOTA))
        .filter_map(direccion_de_la_tabla)
        .collect()
}

/// La tabla empieza con una línea de títulos (`sl local_address rem_address st ...`).
const LINEAS_DE_CABECERA_DE_LA_TABLA: usize = 1;
/// `rem_address` es la tercera columna: `sl`, `local_address`, `rem_address` (`proc(5)`).
const COLUMNA_DE_LA_DIRECCION_REMOTA: usize = 2;
/// Cifras hexadecimales de una dirección IPv4 (32 bits) y de una IPv6 (128 bits).
const CIFRAS_DE_IPV4: usize = 8;
const CIFRAS_DE_IPV6: usize = 32;
/// Cifras hexadecimales de cada palabra de 32 bits en que el núcleo escribe una IPv6.
const CIFRAS_POR_PALABRA: usize = 8;
const BASE_HEXADECIMAL: u32 = 16;

/// `0100007F:0050` → `127.0.0.1:80` (en una máquina de orden «little endian»).
fn direccion_de_la_tabla(texto: &str) -> Option<SocketAddr> {
    let (ip, puerto) = texto.split_once(':')?;
    let puerto = u16::from_str_radix(puerto, BASE_HEXADECIMAL).ok()?;
    let ip = match ip.len() {
        CIFRAS_DE_IPV4 => IpAddr::V4(Ipv4Addr::from(palabra(ip)?.to_ne_bytes())),
        CIFRAS_DE_IPV6 => {
            let mut octetos = Vec::with_capacity(CIFRAS_DE_IPV6 / 2);
            for inicio in (0..CIFRAS_DE_IPV6).step_by(CIFRAS_POR_PALABRA) {
                let cifras = ip.get(inicio..inicio + CIFRAS_POR_PALABRA)?;
                octetos.extend(palabra(cifras)?.to_ne_bytes());
            }
            let octetos: [u8; 16] = octetos.try_into().ok()?;
            IpAddr::V6(Ipv6Addr::from(octetos))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, puerto))
}

/// Una palabra de 32 bits escrita en hexadecimal.
fn palabra(cifras: &str) -> Option<u32> {
    u32::from_str_radix(cifras, BASE_HEXADECIMAL).ok()
}

/// Los `intentos` sin los que abrió uno de los `programas` del sistema, sin distinguir mayúsculas,
/// como Windows. Los que no dicen programa, como los de la trampa, se quedan.
pub fn sin_los_programas_del_sistema(intentos: Vec<String>, programas: &[String]) -> Vec<String> {
    intentos
        .into_iter()
        .filter(|intento| {
            programa(intento).is_none_or(|programa| {
                !programas
                    .iter()
                    .any(|del_sistema| del_sistema.eq_ignore_ascii_case(programa))
            })
        })
        .collect()
}

/// El programa que abrió un intento, si lo dice: lo que va entre paréntesis tras el destino.
fn programa(intento: &str) -> Option<&str> {
    intento.split_once(" (")?.1.strip_suffix(')')
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn direccion(texto: &str) -> SocketAddr {
        texto.parse().unwrap()
    }

    fn sin_programa(remota: SocketAddr) -> (SocketAddr, Option<String>) {
        (remota, None)
    }

    #[test]
    fn cada_intento_dice_el_programa_que_abrio_la_conexion_si_se_sabe() {
        let remotas = [
            (direccion("2.20.71.150:443"), Some("rustc.exe".to_string())),
            (direccion("2.20.71.150:443"), Some("rustc.exe".to_string())),
            (direccion("104.20.23.154:443"), None),
        ];

        assert_eq!(
            intentos_de_red(&remotas),
            ["104.20.23.154:443", "2.20.71.150:443 (rustc.exe)"]
        );
    }

    #[test]
    fn lo_que_abre_un_programa_del_sistema_no_cuenta() {
        let intentos = vec![
            "2.20.71.150:443 (vctip.exe)".to_string(),
            "2.20.71.146:443 (VCTIP.EXE)".to_string(),
            "172.66.147.243:443 (curl.exe)".to_string(),
            "104.20.23.154:443".to_string(),
            "example.com:443".to_string(),
        ];

        assert_eq!(
            sin_los_programas_del_sistema(intentos, &["vctip.exe".to_string()]),
            [
                "172.66.147.243:443 (curl.exe)",
                "104.20.23.154:443",
                "example.com:443"
            ]
        );
    }

    #[test]
    fn solo_cuenta_la_conexion_de_un_proceso_que_estaba_en_el_job_antes_y_despues() {
        // El 7 murió entre la primera lista y la tabla, y Windows dio su número a un servicio
        // del sistema que se conectó a Akamai: en la segunda lista ya no está. El 9 nació en
        // medio y aún no estaba en la primera; se verá en la siguiente mirada.
        let tabla = [
            (direccion("2.20.71.150:443"), 7),
            (direccion("104.20.23.154:443"), 5),
            (direccion("172.66.147.243:443"), 9),
            (direccion("13.89.179.12:443"), 3),
        ];

        assert_eq!(
            de_los_procesos(&tabla, &[5, 7], &[5, 9]),
            [(direccion("104.20.23.154:443"), 5)]
        );
    }

    #[test]
    fn la_red_local_del_equipo_y_los_sockets_sin_destino_no_cuentan() {
        let remotas = [
            direccion("127.0.0.1:50123"),
            direccion("[::1]:8080"),
            direccion("[::ffff:127.0.0.1]:9000"),
            direccion("0.0.0.0:0"),
            direccion("[::]:0"),
        ]
        .map(sin_programa);

        assert!(intentos_de_red(&remotas).is_empty());
    }

    /// Filas copiadas de `/proc/<pid>/net/` en Ubuntu 26.04 (28/11/2026):
    /// un `connect` TCP a 203.0.113.1:80 en SYN_SENT y un UDP conectado a 198.51.100.7:53.
    const TABLA_TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000:C932 017100CB:0050 02 00000000:00000000 01:00000000 00000000     0        0 1 1 0000000000000000 100 0 0 10 -1\n   1: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 2 1 0000000000000000 100 0 0 10 0\n   2: 0100007F:C000 0100007F:1F90 01 00000000:00000000 00:00000000 00000000     0        0 3 1 0000000000000000 20 4 30 10 -1\n";
    const TABLA_UDP: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n  0: 00000000:CAA1 076433C6:0035 01 00000000:00000000 00:00000000 00000000     0        0 4 2 0000000000000000 0\n  1: 00000000:0044 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 5 2 0000000000000000 0\n";
    /// tcp6: uno hacia 2001:db8::1 (RFC 3849, documentación), puerto 443, y uno al bucle local.
    const TABLA_TCP6: &str = "  sl  local_address                         remote_address                        st\n   0: 00000000000000000000000000000000:C933 B80D0120000000000000000001000000:01BB 02\n   1: 00000000000000000000000001000000:C934 00000000000000000000000001000000:1F90 01\n";

    /// D1: la tabla TCP de Linux da los destinos exactos; la que escucha y el bucle local no
    /// cuentan.
    #[cfg(target_endian = "little")]
    #[test]
    fn la_tabla_tcp_de_linux_da_los_destinos_y_descarta_el_bucle_local() {
        let destinos = destinos_de_la_tabla_de_linux(TABLA_TCP);
        assert_eq!(
            destinos,
            [
                direccion("203.0.113.1:80"),
                direccion("0.0.0.0:0"),
                direccion("127.0.0.1:8080"),
            ]
        );
        let remotas: Vec<_> = destinos.into_iter().map(sin_programa).collect();
        assert_eq!(intentos_de_red(&remotas), ["203.0.113.1:80"]);
    }

    /// D6: de UDP cuenta el conectado hacia fuera, no el que no tiene destino.
    #[cfg(target_endian = "little")]
    #[test]
    fn la_tabla_udp_de_linux_da_los_conectados_hacia_fuera() {
        let remotas: Vec<_> = destinos_de_la_tabla_de_linux(TABLA_UDP)
            .into_iter()
            .map(sin_programa)
            .collect();
        assert_eq!(intentos_de_red(&remotas), ["198.51.100.7:53"]);
    }

    /// IPv6, en palabras de 32 bits en el orden de la máquina.
    #[cfg(target_endian = "little")]
    #[test]
    fn la_tabla_tcp6_de_linux_da_las_direcciones_ipv6() {
        let remotas: Vec<_> = destinos_de_la_tabla_de_linux(TABLA_TCP6)
            .into_iter()
            .map(sin_programa)
            .collect();
        assert_eq!(intentos_de_red(&remotas), ["[2001:db8::1]:443"]);
    }

    /// Una fila que no se entiende se salta, sin estropear las demás.
    #[test]
    fn una_fila_ilegible_de_la_tabla_de_linux_se_salta() {
        let tabla = "cabecera\n 0: 00000000:0001 ZZZZ:0050 02\n 1: corta\n 2: 0:0 123:0050 02\n";
        assert!(destinos_de_la_tabla_de_linux(tabla).is_empty());
        assert!(destinos_de_la_tabla_de_linux("").is_empty());
    }

    #[test]
    fn lo_que_sale_del_equipo_cuenta_una_vez_y_en_orden() {
        let remotas = [
            direccion("151.101.0.223:443"),
            direccion("127.0.0.1:50123"),
            direccion("[2a04:4e42::223]:443"),
            direccion("151.101.0.223:443"),
            direccion("[::ffff:10.0.0.1]:80"),
        ]
        .map(sin_programa);

        assert_eq!(
            intentos_de_red(&remotas),
            ["10.0.0.1:80", "151.101.0.223:443", "[2a04:4e42::223]:443"]
        );
    }
}
