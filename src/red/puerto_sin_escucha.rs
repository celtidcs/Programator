//! Un puerto de `127.0.0.1` donde no escucha nadie y que el sistema no da a nadie más mientras
//! dure la prueba que lo pide.
//!
//! **Por qué no basta con abrir un `TcpListener` en el puerto 0 y soltarlo.** Al soltarlo, el
//! puerto vuelve al sistema, que puede dárselo enseguida al servidor de mentira de otra prueba que
//! corre a la vez. Entonces la prueba que esperaba un puerto vacío habla con ese servidor (la
//! comprobación de salud le manda un `GET /health` sin cuerpo), y el servidor, que esperaba la
//! petición de su propia prueba, falla: se vio en Linux con
//! `motor::llama::pruebas::tras_un_fallo_del_servidor_la_siguiente_va_en_frio`, que acabó con
//! «Connection refused» después de que su servidor recibiera una petición vacía.
//!
//! **Cómo se retiene sin escuchar.** Con la biblioteca estándar, un `TcpListener` siempre
//! escucha, y una conexión a él no se rechaza. Lo que sí ocupa un puerto sin escuchar en él es el
//! extremo cliente de una conexión: se abre un `TcpListener` de paso, se conecta a él, y el puerto
//! local de ese cliente queda en uso mientras la conexión siga abierta. Una conexión nueva a ese
//! puerto se rechaza, porque no hay nadie escuchando, y el sistema no se lo da a quien pide un
//! puerto cualquiera (`bind` al puerto 0), que es como abren el suyo todos los servidores de
//! mentira.
//!
//! **Lo que cambia en Windows.** En Linux tampoco se puede tomar pidiéndolo por su número, y la
//! prueba `nadie_puede_escuchar_en_el_puerto_reservado` lo comprueba. Windows sí deja
//! escuchar en él si se pide por su número, así que esa prueba solo corre fuera de Windows. Lo que
//! importa aquí, que el puerto 0 no lo devuelva, se midió en Windows 11 abriendo escuchas en el
//! puerto 0 hasta agotar el rango dinámico (16 372 de 16 384): ninguna recibió el reservado.

use std::net::{Ipv4Addr, TcpListener, TcpStream};

/// El puerto reservado. Sigue reservado hasta que se suelta esta estructura.
pub(crate) struct PuertoSinEscucha {
    puerto: u16,
    /// El extremo cliente, cuyo puerto local es el reservado.
    _cliente: TcpStream,
    /// El otro extremo de la conexión, aceptado para que siga establecida.
    _aceptada: TcpStream,
    /// El que escucha de paso, en otro puerto; se guarda para que no cambie nada mientras dura.
    _de_paso: TcpListener,
}

impl PuertoSinEscucha {
    /// Reserva un puerto. Es código de pruebas: si el sistema no deja abrir sockets locales, la
    /// prueba no puede seguir y falla aquí.
    pub(crate) fn reservar() -> Self {
        let de_paso = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let cliente = TcpStream::connect(de_paso.local_addr().unwrap()).unwrap();
        let (aceptada, _) = de_paso.accept().unwrap();
        let puerto = cliente.local_addr().unwrap().port();
        Self {
            puerto,
            _cliente: cliente,
            _aceptada: aceptada,
            _de_paso: de_paso,
        }
    }

    /// El número del puerto reservado.
    pub(crate) fn numero(&self) -> u16 {
        self.puerto
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Mientras está reservado, nadie puede escuchar en él: el sistema no se lo da a otra prueba.
    /// Fuera de Windows, ni pidiéndolo por su número (ver la documentación del módulo).
    #[cfg(not(windows))]
    #[test]
    fn nadie_puede_escuchar_en_el_puerto_reservado() {
        let reservado = PuertoSinEscucha::reservar();

        let intento = TcpListener::bind((Ipv4Addr::LOCALHOST, reservado.numero()));

        assert!(
            intento.is_err(),
            "se pudo escuchar en {}",
            reservado.numero()
        );
    }

    /// Y no hay nadie escuchando: una conexión se rechaza.
    #[test]
    fn una_conexion_al_puerto_reservado_se_rechaza() {
        let reservado = PuertoSinEscucha::reservar();

        let conexion = TcpStream::connect((Ipv4Addr::LOCALHOST, reservado.numero()));

        assert_eq!(
            conexion.map(|_| ()).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::ConnectionRefused)
        );
    }
}
