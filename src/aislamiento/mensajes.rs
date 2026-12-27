//! Los avisos de las capas del aislamiento que faltan, compuestos aquí y en ningún otro sitio:
//! qué falta, qué riesgo supone, cómo reforzarlo y cómo pedir que no se ejecute así.

use super::Carencia;

/// Lo que dice cada aviso al final: que se ejecuta igualmente y cómo pedir lo contrario.
fn como_exigirlo() -> String {
    "Programator ejecuta igualmente el código del modelo. Si prefieres que no lo ejecute así, pon \
     exigir_aislamiento_completo = true en [comprobacion_local] de banco.toml (el banco) o en \
     [preparacion] de programator.toml (preparar:). Cada límite y cómo corregirlo están en \
     DEFECTOS-CONOCIDOS.md, junto al ejecutable (docs/defectos-conocidos.md en el repositorio)."
        .to_string()
}

/// Cómo se refuerzan las capas que da el envoltorio de Linux: espacios de nombres para los
/// usuarios normales, o bwrap con la marca que tapa las carpetas.
fn con_espacios_de_nombres() -> String {
    format!(
        "Para reforzarlo, deja a los usuarios normales crear espacios de nombres (en Ubuntu 24.04 \
         y posteriores, «sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0», y para \
         que dure, en un fichero de /etc/sysctl.d/) o instala bwrap («sudo apt install \
         bubblewrap»): Programator prueba solo el de bwrap con la marca {} \
         (envoltorio_de_respaldo) cuando el envoltorio no funciona.",
        crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP
    )
}

/// Qué falta y qué riesgo supone `carencia`, y cómo se refuerza.
fn falta_y_refuerzo(carencia: Carencia) -> String {
    match carencia {
        Carencia::SinRedPropia => format!(
            "El código del modelo va sin espacio de red propio: el envoltorio («unshare» o bwrap) \
             no funciona en este equipo. Puede conectarse a Internet y a los servicios de tu \
             equipo, y Programator solo ve lo que pase por su proxy. {}",
            con_espacios_de_nombres()
        ),
        Carencia::SinTapas => format!(
            "No se pudieron tapar al código del modelo las carpetas de los sockets del equipo \
             ({}). Lo único que le impide conectarse a los servicios \
             que dejan ahí su socket (el bus de tu sesión, por el que podría lanzar programas sin \
             ningún aislamiento que leen y escriben todos tus ficheros, Docker o la pantalla) es \
             entonces el filtro de sockets, que no le deja crear ninguno; sin ese filtro, \
             Programator no ejecuta el código. {}",
            crate::aislamiento_linux::sockets::CARPETAS_DE_LOS_SOCKETS.join(", "),
            con_espacios_de_nombres()
        ),
        Carencia::SinSoloLectura => format!(
            "Tus ficheros no quedaron de solo lectura para el código del modelo: Landlock no le \
             deja leerlos ni escribirlos, pero sí cambiar sus permisos y sus fechas (por ejemplo, \
             dejar legible para todos una clave de ~/.ssh). {}",
            con_espacios_de_nombres()
        ),
        Carencia::SinEspacioDeProcesos => format!(
            "El código del modelo no tiene un espacio de procesos propio: ve en /proc los procesos \
             de tu equipo con su línea de órdenes, con lo que lleven (como un secreto pasado por \
             argumentos), y sin Landlock en su versión 6 (Linux 6.12) les puede mandar señales y \
             cerrar tu sesión. {}",
            con_espacios_de_nombres()
        ),
        Carencia::SinEspacioIpc => format!(
            "El código del modelo no tiene un espacio IPC propio: puede leer y escribir la memoria \
             compartida, las colas y los semáforos de System V de tus programas (como el \
             contenido de las ventanas de X11). {}",
            con_espacios_de_nombres()
        ),
        Carencia::SinGrupoDeControl => "El código del modelo no va en el grupo de control con los \
             topes de todos sus procesos juntos: un programa desbocado puede comerse la memoria del \
             equipo hasta el tiempo máximo de la orden. Para reforzarlo, usa systemd 254 o \
             posterior con el gestor de tu usuario («systemd --user»), que delega los grupos de \
             control a tu sesión."
            .to_string(),
        Carencia::SinTopes => "No se pudieron poner al código del modelo los topes de memoria y de \
             procesos de cada proceso: un programa desbocado puede comerse la memoria del equipo o \
             lanzar procesos sin freno hasta el tiempo máximo de la orden. Para reforzarlo, mira \
             los límites de tu sesión («ulimit -a»): tienen que dejar bajar el de memoria y el de \
             procesos."
            .to_string(),
        Carencia::SinTopeDeTareas => "El código del modelo va sin tope de tareas: no se supo \
             cuántos procesos tiene en marcha tu usuario o qué contaría el tope. Con un tope de \
             procesos bajo («ulimit -u»), el código podría agotarlo y dejar sin procesos a tus \
             programas mientras corre. Para reforzarlo, usa el grupo de control de la clave \
             grupo_de_control, que necesita systemd 254 o posterior con el gestor de tu usuario."
            .to_string(),
        Carencia::CuotaEscasa => "A tu usuario le quedan pocos procesos libres («ulimit -u»): el \
             código del modelo va con un tope de tareas menor del que suele necesitar, así que una \
             compilación con varios trabajos puede fallar. Tus programas conservan su parte. Para \
             reforzarlo, sube el tope de procesos de tu usuario o cierra programas."
            .to_string(),
        Carencia::SinLlavero => "El código del modelo no tiene un llavero de sesión propio: hereda \
             el tuyo y puede leer las claves que guarde («keyctl»). Suele pasar cuando tu usuario \
             tiene llena su cuota de llaveros: mírala en /proc/key-users y súbela con \
             «kernel.keys.maxkeys»."
            .to_string(),
        Carencia::SinLandlock => "El núcleo de Linux no tiene Landlock activo: el código del \
             modelo puede leer y escribir todos tus ficheros con los permisos de tu usuario. Para \
             reforzarlo, usa Linux 6.2 o posterior con Landlock activo («landlock» tiene que \
             aparecer en /sys/kernel/security/lsm; si no, añádelo a «lsm=» en la línea de arranque \
             del núcleo)."
            .to_string(),
        Carencia::LandlockSinAplicar => "El núcleo de Linux tiene Landlock, pero no aplicó las \
             reglas de ficheros del código del modelo: puede leer y escribir todos tus ficheros con \
             los permisos de tu usuario. Puede pasar si Programator corre dentro de otro \
             aislamiento que no deja añadir más reglas, como un contenedor o un programa que ya \
             usa Landlock; para reforzarlo, ejecútalo fuera de él."
            .to_string(),
        Carencia::LandlockAntiguo => format!(
            "El núcleo de Linux tiene Landlock en una versión de su ABI anterior a la {}: el \
             código del modelo no puede leer ni escribir fuera de su sitio, pero sí vaciar \
             cualquier fichero tuyo. Para reforzarlo, usa Linux 6.2 o posterior.",
            crate::aislamiento_linux::ABI_MINIMA
        ),
        Carencia::SinFiltroDeSockets => "No se pudo cargar el filtro de sockets (seccomp) del \
             código del modelo: puede crear sockets UNIX y conectarse a los que vea. Las carpetas \
             de los sockets del equipo sí están tapadas, así que solo ve los de su carpeta de \
             trabajo y los que algún programa deje en tu carpeta personal. Para reforzarlo, usa un \
             núcleo con seccomp (CONFIG_SECCOMP_FILTER, que traen las distribuciones corrientes) \
             en x86_64, aarch64 o riscv64."
            .to_string(),
        Carencia::SocketsSinTapar => sockets_sin_tapar(&[]),
        Carencia::SinAppContainer => "El código del modelo no va en un AppContainer: Windows no lo \
             creó, no dejó prepararle su carpeta o el código no arrancó dentro. Va solo con \
             integridad baja, que le impide escribir en tus ficheros pero no leerlos ni conectarse \
             a la red. Para reforzarlo, ejecuta Programator con una cuenta de Windows aparte, sin \
             tus ficheros ni tus claves."
            .to_string(),
        Carencia::BashSinAppContainer => "Las órdenes que se lanzan con el bash de Git, como todas \
             las del banco, no arrancan dentro de un AppContainer: corren fuera de él, solo con \
             integridad baja y en un Job, que les impiden escribir en tus ficheros pero no leerlos \
             ni conectarse a la red. Las demás órdenes de preparar: sí van en el contenedor. Para \
             reforzarlo, usa Programator con una cuenta de Windows aparte, sin tus ficheros ni tus \
             claves."
            .to_string(),
        Carencia::SinIntegridadBaja => "El código del modelo no va con integridad baja: no se \
             pudo marcar su carpeta de trabajo (pasa en unidades de red y donde tu usuario solo \
             tiene permiso de modificar) o Windows no dejó bajar la integridad de su proceso, así \
             que puede leer y escribir tus ficheros y conectarse \
             a la red con tus permisos. Para reforzarlo, pon la carpeta del banco o la de las \
             copias de preparar en un disco local del que tu usuario sea dueño, o usa una cuenta \
             de Windows aparte."
            .to_string(),
        Carencia::SinTrabajo => "El código del modelo no va en un Job de Windows: no tiene tope de \
             procesos ni de memoria, y al cortar una orden pueden quedar vivos procesos que lanzó. \
             Pasa si Programator corre dentro de otro Job que no deja crear más; para reforzarlo, \
             lánzalo desde una consola normal."
            .to_string(),
    }
}

/// Qué falta cuando las carpetas tapadas no cubren alguna de las de los sockets del equipo
/// (`carpetas`, las que faltan; vacía si no se saben), qué se hace y cómo se arregla.
fn sockets_sin_tapar(carpetas: &[String]) -> String {
    let cuales = if carpetas.is_empty() {
        String::new()
    } else {
        format!(" ({})", carpetas.join(", "))
    };
    format!(
        "La lista carpetas_tapadas de tu configuración no tapa alguna de las carpetas donde dejan \
         sus sockets los servicios del equipo{cuales}, y por ella el código del modelo llegaría al \
         bus de tu sesión, que lanza programas sin ningún aislamiento. Por eso el filtro de sockets \
         no le deja crear sockets UNIX, y fallan el multiprocessing.Pool, el ProcessPoolExecutor y \
         el Manager de Python. Para reforzarlo, escribe en carpetas_tapadas las de fábrica ({}) y \
         después las tuyas, o quita la clave para volver a las de fábrica.",
        crate::aislamiento_linux::sockets::CARPETAS_DE_LOS_SOCKETS.join(", ")
    )
}

/// El aviso entero de `carencia`, en una línea: qué falta, qué riesgo supone, cómo reforzarlo y
/// cómo pedir que no se ejecute así.
pub fn aviso_de(carencia: Carencia) -> String {
    con_la_cabecera(&falta_y_refuerzo(carencia))
}

/// El aviso de [`Carencia::SocketsSinTapar`] con las carpetas que no quedaron tapadas.
pub fn aviso_de_los_sockets_sin_tapar(carpetas: &[String]) -> String {
    con_la_cabecera(&sockets_sin_tapar(carpetas))
}

/// `falta`, entre la cabecera de los avisos del aislamiento y lo que dice al final cada uno.
fn con_la_cabecera(falta: &str) -> String {
    format!("⚠️ Aislamiento incompleto. {falta} {}", como_exigirlo())
}

/// El aviso de una ruta que no se le pudo dar al código del modelo y se saltó: cuál, por qué, que
/// el resto del aislamiento sigue y qué pasa si la orden la necesitaba.
pub fn aviso_de_la_ruta_saltada(saltada: &super::RutaSaltada) -> String {
    format!(
        "⚠️ Aislamiento: el código del modelo no puede leer «{}», una de las rutas que le da \
         Programator (lectura_del_codigo o la instalación de una herramienta), porque no se le pudo \
         dar: {}. Se salta y el resto del aislamiento sigue igual; si una orden la necesita, \
         fallará al no encontrarla. Cómo dársela está en DEFECTOS-CONOCIDOS.md, junto al \
         ejecutable (docs/defectos-conocidos.md en el repositorio); si no la necesitas, quítala de \
         lectura_del_codigo.",
        saltada.ruta(),
        saltada.causa()
    )
}

/// `negativa`, el motivo por el que no se ejecuta el código del modelo, y, si se negó por la
/// `exigencia` completa, que es por ella y qué pasa sin ella.
pub fn con_la_exigencia(negativa: &str, exigencia: super::Exigencia) -> String {
    if !exigencia.es_completa() {
        return negativa.to_string();
    }
    format!(
        "{}. Lo pide exigir_aislamiento_completo = true: con false, que es lo de fábrica, \
         Programator ejecuta el código del modelo con las capas del aislamiento que haya y avisa \
         de las que faltan.",
        negativa.trim_end_matches('.')
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Cada aviso es una línea, dice que se ejecuta igualmente, cómo pedir que no y dónde están
    /// los límites; y cada uno dice algo propio.
    #[test]
    fn cada_aviso_dice_que_falta_como_reforzarlo_y_como_exigirlo() {
        let mut avisos = Vec::new();
        for carencia in Carencia::TODAS {
            let aviso = aviso_de(carencia);
            assert!(!aviso.contains('\n'), "{aviso}");
            for esperado in [
                "Aislamiento incompleto",
                "ejecuta igualmente",
                "exigir_aislamiento_completo = true",
                "[comprobacion_local]",
                "[preparacion]",
                "DEFECTOS-CONOCIDOS.md, junto al ejecutable",
                "docs/defectos-conocidos.md",
            ] {
                assert!(aviso.contains(esperado), "{carencia:?}: {aviso}");
            }
            assert!(
                aviso.contains("reforzarlo") || aviso.contains("Suele pasar"),
                "{carencia:?}: {aviso}"
            );
            avisos.push(aviso);
        }
        avisos.sort();
        avisos.dedup();
        assert_eq!(avisos.len(), Carencia::TODAS.len());
    }

    /// Las de Linux que da el envoltorio dicen cómo dejarlo funcionar: el sysctl y bwrap con su
    /// marca.
    #[test]
    fn las_del_envoltorio_dicen_como_permitirlo() {
        for carencia in [
            Carencia::SinRedPropia,
            Carencia::SinTapas,
            Carencia::SinSoloLectura,
            Carencia::SinEspacioDeProcesos,
            Carencia::SinEspacioIpc,
        ] {
            let aviso = aviso_de(carencia);
            assert!(
                aviso.contains("kernel.apparmor_restrict_unprivileged_userns=0"),
                "{aviso}"
            );
            assert!(
                aviso.contains(crate::aislamiento_linux::tapas::MARCADOR_TAPAS_DE_BWRAP),
                "{aviso}"
            );
        }
        assert!(aviso_de(Carencia::SinLandlock).contains("Linux 6.2"));
        assert!(!aviso_de(Carencia::SinLandlock).contains("no aplicó"));
        assert!(aviso_de(Carencia::LandlockSinAplicar).contains("no aplicó"));
        assert!(aviso_de(Carencia::SinTapas).contains("filtro de sockets"));
        assert!(aviso_de(Carencia::SinTapas).contains("lanzar programas sin"));
        // Todas las carpetas de los sockets, no unas pocas.
        assert!(aviso_de(Carencia::SinTapas).contains("/var/lib/incus"));
        // bwrap basta instalarlo: se prueba solo.
        assert!(aviso_de(Carencia::SinTapas).contains("envoltorio_de_respaldo"));
        assert!(aviso_de(Carencia::BashSinAppContainer).contains("bash de Git"));
        assert!(aviso_de(Carencia::LandlockAntiguo).contains("anterior a la 3"));
    }

    /// El aviso de una ruta saltada dice cuál, por qué, que el resto sigue y dónde está cómo
    /// dársela.
    #[test]
    fn el_aviso_de_una_ruta_saltada_dice_cual_y_por_que() {
        let aviso = aviso_de_la_ruta_saltada(&super::super::RutaSaltada::nueva(
            std::path::Path::new("/root/x"),
            "Permission denied (os error 13)",
        ));
        for esperado in [
            "«/root/x»",
            "Permission denied (os error 13)",
            "el resto del aislamiento sigue",
            "DEFECTOS-CONOCIDOS.md",
        ] {
            assert!(aviso.contains(esperado), "{aviso}");
        }
        assert!(!aviso.contains('\n'), "{aviso}");
    }

    /// El aviso de los sockets sin tapar nombra las carpetas que faltan, las de fábrica que hay
    /// que escribir y que el filtro niega los sockets; sin carpetas, no deja paréntesis vacíos.
    #[test]
    fn el_aviso_de_los_sockets_sin_tapar_nombra_las_carpetas() {
        let aviso = aviso_de_los_sockets_sin_tapar(&["/run".to_string(), "/dev/shm".to_string()]);
        for esperado in [
            "servicios del equipo (/run, /dev/shm)",
            "/run, /var/run, /tmp, /var/tmp, /dev/shm",
            "no le deja crear sockets UNIX",
            "carpetas_tapadas",
            "exigir_aislamiento_completo = true",
        ] {
            assert!(aviso.contains(esperado), "{aviso}");
        }
        assert!(!aviso.contains('\n'), "{aviso}");
        assert!(!aviso_de(Carencia::SocketsSinTapar).contains("()"));
        assert!(aviso_de(Carencia::SocketsSinTapar).contains("servicios del equipo,"));
    }

    /// Solo la negativa por la exigencia dice que es por ella, y una sola vez el punto.
    #[test]
    fn la_negativa_por_la_exigencia_lo_dice() {
        use super::super::Exigencia;
        assert_eq!(
            con_la_exigencia("no va.", Exigencia::LoQueSePueda),
            "no va."
        );
        let exigida = con_la_exigencia("no va.", Exigencia::Completa);
        assert!(exigida.starts_with("no va. Lo pide"), "{exigida}");
        assert!(exigida.contains("con false"), "{exigida}");
    }
}
