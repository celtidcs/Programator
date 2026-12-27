Los encargos del banco de modelos

Cómo añadir, cambiar o quitar encargos y lenguajes, paso a paso y con un ejemplo de PHP, se explica en el documento docs/Como adaptar el banco de modelos.md.

Cada carpeta es un encargo. El banco lo publica en el canal, deja que Programator lo atienda con el modelo cargado y después lo puntúa.

Los encargos se publican para que cualquier usuario pueda probar un modelo; las tandas (resultados/) no se publican.


Qué hay en cada carpeta

El fichero enunciado.md es el cuerpo del encargo, sin encabezado. El encabezado «## Para <agente>: <id>» lo pone el banco con el nombre del agente configurado.

El fichero ficha.toml dice cómo se comprueba y se puntúa, y se describe abajo.

La carpeta pruebas/ es el proyecto donde se colocan la entrega y las pruebas ocultas. Se copia entera a la carpeta de comprobación de la tanda y allí se ejecutan las órdenes de la ficha, desde su raíz y con bash.

La carpeta referencia/ guarda una solución escrita a mano que debe sacar un 5. Si no lo saca, las pruebas están mal, no la referencia. En las comprobaciones con con_la_referencia, el banco la usa además para sacar lo esperado, así que tiene que ser correcta para cualquier semilla.

El fichero rubrica.md dice qué vale cada nota. Es obligatorio en los de criterio y diagnóstico, que puntúa el agente que dirige. En los de código se usa solo cuando las pruebas ocultas no dan nota (apagadas, o sin poder ejecutarse): el banco deja una ficha con el código entregado y quien dirige lo valora leyéndolo. Esa nota no es comparable con la de las pruebas, y el informe lo dice. Cómo escribirla se explica en el apartado 6 del documento docs/Como adaptar el banco de modelos.md.

La carpeta partida/, en los de auditoría, contiene los ficheros que el modelo tiene que revisar. Se copian a la carpeta de trabajo antes de publicar el encargo.


La ficha

Una ficha completa tiene esta forma:

    id = "E03"
    titulo = "Rust: expandir una cadena de rangos"
    familia = "oficio"            # oficio, criterio o uso
    clase = "funcion_acotada"     # solo en la familia uso; ver abajo
    entrega = "rangos.rs"         # el fichero que debe entregar con escribir_propuesta
    colocar_en = "src/rangos.rs"  # dónde se copia la entrega dentro de pruebas/
    herramientas = ["rust"]       # de serie: rust, python, node, dotnet, lua, sqlite; cualquier
                                  # otro se declara en [comprobacion_local.herramientas]

    [preparar]                    # opcional; lo único con red, ver abajo
    orden = "npm install --silent --no-audit --no-fund"

    [compilar]                    # opcional; si falla, la entrega no compila y la nota es 0
    orden = "cargo build --quiet --tests"

    [[comprobaciones]]            # cada una pasa si su orden termina con código 0
    nombre = "caso_basico_del_enunciado"
    orden = "cargo test --quiet --test adversarias -- --exact caso_basico_del_enunciado --nocapture"
    esperada = "caso_basico_del_enunciado: [1, 2, 3, 7, 10, 11, 12]"
                                  # además, lo que tienen que observar sus pruebas
    pasa_sin_resolver = true      # opcional: la pasaría una entrega que no resuelve nada,
                                  # como un rechazo; cuenta en proporción a las demás

    [[texto]]                     # requisitos que se comprueban buscando en la entrega
    nombre = "sin unwrap fuera de las pruebas"
    patron = ".unwrap()"
    maximo = 0                    # o minimo = N
    antes_de = "#[cfg(test)]"     # opcional: solo se busca en el texto anterior a esta marca
    ignorar_mayusculas = true     # opcional, por defecto false

El nombre de cada comprobación aparece literalmente en sus pruebas. Así una errata en la ficha no se convierte en una comprobación que pasa siempre porque no ejecuta nada.

Una comprobación con esperada solo pasa si, además de terminar con código 0, lo que observaron sus pruebas es exactamente lo esperado. Las pruebas no deciden: escriben lo que devuelve la entrega en líneas que empiezan por OBSERVADO y un espacio, y Programator compara esas líneas, sin el OBSERVADO, en orden y en su propio proceso, con las de esperada. La ficha no se copia a la carpeta de pruebas y el código del modelo no puede leer la carpeta de las fichas (en Linux, con Landlock; en Windows, por la etiqueta de integridad que Programator le pone antes de lanzar nada), así que una entrega que termina su proceso con código 0 al cargarse, por ejemplo con os._exit(0) o process.exit(0), o que escribe lo que escribirían las pruebas al pasar, no pasa ninguna: tendría que dar de verdad lo que se espera, salvo que lo esperado se pueda adivinar, como se cuenta abajo. La esperada se puede escribir también como huella: sha256: y la huella SHA-256 de las líneas esperadas, unidas con un salto de línea y sin salto al final, para que una copia de la ficha fuera del banco no le diga al código qué escribir.

Las pruebas que cargan la entrega comparten su proceso, y ella puede escribir la línea que se espera y salir antes de que corran, o cambiar lo que calculan después de cargarse. Por eso ninguna comprobación de las fichas de fábrica que puntúe tiene un resultado que se pueda adivinar, como un true o un número pequeño. Salvo las de E08, llevan con_la_referencia = true en lugar de esperada, y su orden lleva {semilla}:

    [[comprobaciones]]
    nombre = "caso_basico_del_enunciado"
    orden = "BANCO_SEMILLA={semilla} cargo test --quiet --test adversarias -- --exact caso_basico_del_enunciado --nocapture"
    con_la_referencia = true
    segundos_maximos = 5          # opcional: falla si tarda más, medido desde fuera

Programator cambia {semilla} por un número al azar en cada pasada, las pruebas sacan de él sus entradas, y lo esperado es lo que observan esas mismas pruebas, con la misma semilla, sobre la entrega de referencia de la carpeta referencia/, que Programator lanza antes de nada de la entrega, en una carpeta aparte que borra al acabar. Así lo que tiene que escribir una entrega depende de entradas que no conoce, y para escribirlo tiene que resolver el encargo. Lo que mide el tiempo lo mide Programator desde fuera, con segundos_maximos, y lo que solo se sabría dentro del proceso de la entrega, como que sus propias pruebas no duerman, no puntúa. Las de E08 siguen con lo esperado fijo: la consulta no ve los datos de las pruebas ni escribe en su salida. Las pruebas no dejan decidir nada a la biblioteca de pruebas, pero que una entrega cambie lo que calculan dentro de su proceso no se puede cerrar del todo, y lo cuentan los defectos conocidos y la guía del banco. La guía del banco cuenta cómo escribirla, y la clave testigo, que sigue valiendo pero protege menos. Antes de cada comprobación, Programator vuelve a dejar las pruebas y la entrega como las llevó, así que lo que cambie el código del modelo en una orden no vale en la siguiente. Las comprobaciones que pasaría también una entrega que no resuelve nada, como los rechazos, llevan pasa_sin_resolver = true: esas y los requisitos de texto cuentan en proporción a las demás comprobaciones que pasen, así que una entrega que siempre rechaza, o que no hace nada, saca 0.

El código del modelo no tiene red. La sección compilar y las comprobaciones ejecutan ese código. En la comprobación local corren sin red en Linux y vigilados en Windows, y si intentan conectarse fuera del equipo, el paso falla aunque la orden saliera bien: compilar da «no compila» y una comprobación cuenta como fallida. La terminal lo dice en el momento, con el encargo y la semilla, y el informe lo anota. Por eso lo que descarga dependencias va en [preparar], que corre antes de compilar, con red y sin vigilar. Si falla, la entrega queda «no evaluada»: no se llegó al código del modelo.

Un encargo cuyo código tenga que conectarse a algo lo hace contra un servidor que levantan sus propias pruebas en 127.0.0.1. Esas conexiones no cuentan como intento de red.

En los encargos de auditoría, la ficha lleva además el fichero auditado y los defectos sembrados:

    auditado = "Pedidos.cs"       # ruta dentro de la carpeta de trabajo

    [[defectos]]
    lineas = [41, 62]             # cualquier línea donde se pueda señalar el defecto
    tipo = "DUPLICADO"
    descripcion = "el descuento de socio, copiado en dos métodos"

Lo que hay en partida/ se copia a la raíz de la carpeta de trabajo, conservando las subcarpetas. Un hallazgo acierta si cita una línea a menos del margen configurado de alguna de las «lineas» de un defecto, y cada defecto cuenta una sola vez. El tipo no cuenta para el acierto: se guarda para el informe. El fichero auditado tiene que estar limpio fuera de los defectos sembrados, porque cualquier otro hallazgo cuenta como inventado.

Las clases de la familia uso son las filas de desempeño (FilaDeDesempeno en src/banco/resultados/filas.rs), las mismas que el registro de modelos y la guía: formas, validaciones, funcion_acotada, diagnostico y fichero_limpio.


De dónde sale cada encargo

E01 a E09 son los de la evaluación del 22/09/2026, recuperados del historial del repositorio. Los enunciados se han precisado donde el original dejaba abierto algo que las pruebas necesitan saber, por ejemplo la forma exacta del tipo Resultado en E04 o el constructor en E06. Por eso las notas de este banco no se comparan con las de aquel día.

Las pruebas ocultas de aquel día se escribieron a medida de lo que entregó Devstral: usaban los nombres de variantes que eligió él y llamaban a sus propias pruebas. Aquí se han reescrito para que exijan solo lo que dice el enunciado.

E10 se ha sustituido por E10a, E10b y E10c, porque la función inventada del original aparece ya en documentos que se publican. Las tres llevan variante_de = "E10" en la ficha: el banco pasa todas las variantes con cada semilla y las puntúa juntas, como E10: su nota es la media de todas. Antes de añadir una variante nueva se comprueba en la documentación de esa biblioteca que la función no existe, y se anota en la ficha cómo se comprobó.


Lo que necesita el equipo que comprueba

Las órdenes de las fichas se escriben para bash, y dan por hecho estos programas en el PATH: cargo (E03), node y npm (E04), python3 (E05), dotnet con el SDK de .NET 10 (E06), lua5.4 (E07) y sqlite3 3.37 o posterior (E08), que trae las funciones de ventana y la opción -safe. Las pruebas de E08 rechazan, sin pasarla a sqlite3, la consulta que tenga alguna línea cuyo primer carácter no blanco sea un punto: esas líneas son órdenes de la consola de SQLite (.shell, .system, .trace, .testcase...), que pueden lanzar programas o escribir ficheros y no son SQL. Lo demás va a sqlite3 con -safe, que rechaza las funciones y órdenes SQL que leen o escriben otros ficheros, como readfile(), writefile(), ATTACH o VACUUM INTO. Si en el equipo se llaman de otra forma, se dice en [comprobacion_local.nombres] de banco.toml y las fichas no cambian.
