Cómo adaptar el banco de modelos

Esta guía es para cualquiera que use Programator y quiera medir un modelo local en los lenguajes y las tareas que le interesan, por ejemplo PHP. Todo se hace editando ficheros de texto. No hace falta tocar el código de Programator ni recompilar nada.


Apartado 1. Qué es el banco y para qué sirve

El banco de modelos es una colección de encargos con la solución conocida. Programator se los pasa a un modelo local, uno detrás de otro, por el mismo ciclo con que atiende los encargos de verdad, y al final deja una nota por cada clase de trabajo, la velocidad y la memoria que necesitó. Con esas cifras se decide si el modelo sirve para lo que se le va a pedir.

El banco que trae Programator está en la carpeta evaluacion/banco/. Dentro hay cuatro cosas. El fichero banco.toml es la configuración del banco. En el repositorio lo creas tú, y para ello te sirve de guía banco.ejemplo.toml, que está al lado y trae todas las claves, comentadas, con su valor por defecto; el paquete portable ya trae su banco/banco.toml, hecho a partir de ese ejemplo. La carpeta encargos/ tiene una carpeta por encargo, como E01/, E03/ y las demás. La carpeta resultados/ tiene una carpeta por tanda, y la crea el banco.

Puedes usar ese banco, cambiarlo o hacer uno tuyo en otra carpeta con la misma forma.


Apartado 2. Escribir no es comprobar

Esto es lo más importante de la guía.

Para que el modelo escriba código en un lenguaje no hace falta nada instalado. El modelo escribe texto, y Programator lo guarda. Puedes medir cómo escribe PHP en un equipo sin PHP.

Para que el banco compruebe si ese código funciona sí hace falta. El banco ejecuta unas pruebas que el modelo no ve, las pruebas ocultas, y para ejecutar código PHP hace falta el intérprete de PHP en el equipo.

Programator no sabe nada de ningún lenguaje. Ni de Rust, ni de PHP, ni de C#. Lo único que hace es lanzar con bash las órdenes que dice la ficha de cada encargo, y una orden que termina con código 0 pasa; cualquier otro código, falla. Por eso un lenguaje nuevo se añade sin tocar Programator: basta con escribir sus órdenes.

Cuando una entrega no se puede comprobar, su nota sale «no evaluado», nunca un cero, y el informe dice por qué. Esto vale mientras no se haya ejecutado nada suyo: si la compilación no se puede lanzar después de la preparación, o una comprobación después de la compilación o de otra comprobación, cuenta como fallo, porque pudo impedirla el propio código de la entrega; y una orden que llegó a lanzarse siempre cuenta, porque ya ejecutó lo que fuera. Que una orden no se lanzó solo lo dice Programator, por un canal que el código del modelo no puede escribir: ni el código de salida ni lo que escriba la orden pueden hacerse pasar por eso. Siempre empieza por lo que sí está. Por ejemplo, dice: «el código está escrito y guardado, pero no se ha ejecutado para comprobar si funciona: php no está instalado en este equipo. Para comprobarlo, instálalo; si no quieres comprobar ejecutando, apaga las pruebas ocultas con «activa = false» en la sección [comprobacion_local] de banco.toml».


Apartado 3. Apagar las pruebas ocultas

Las pruebas ocultas van encendidas por defecto, también si banco.toml no dice nada. Mientras estén encendidas pasan tres cosas.

La primera es que hace falta tener instalados los lenguajes de los encargos que pases, los de la lista del apartado 4.

La segunda es que el código que ha escrito el modelo, que nadie ha revisado, se ejecuta en este equipo, dentro de la carpeta de la tanda y aislado: en Windows, con integridad baja, que le impide escribir fuera de su carpeta, y dentro de un Job, pero fuera de un AppContainer, porque el bash de Git con el que se ejecutan las fichas no arranca dentro de uno: puede leer lo que tú puedes leer, menos la carpeta de las fichas, y su red solo se vigila, como cuentan el Manual y los defectos conocidos (pasa por ese bash todo lo que lanzan las fichas, también su [preparar]); en Linux, sin red, apartado de tus ficheros con Landlock y con /run, /var/run, /tmp, /var/tmp y /dev/shm, y si existen las de LXD (/var/snap/lxd/common/lxd y /var/lib/lxd) y la de Incus (/var/lib/incus), tapadas por carpetas vacías, para que no llegue a los sockets de los servicios del equipo: solo lee lo que necesita para ejecutarse y solo escribe en su carpeta, en su carpeta de cachés y en las carpetas tapadas, que son vacías y solo suyas. Cada entrega empieza con su carpeta y sus cachés nuevas, así que lo que deja el código de una no lo ve la siguiente, y [preparar] tiene sus propias cachés y su propia carpeta personal, que el código no puede escribir: lo que se ejecuta sin aislar no lee nada que haya podido dejar el código. Lo demás lo ve de solo lectura, corre en un espacio de procesos propio y con topes de memoria y de hilos. En los dos sistemas recibe solo las variables de entorno de la clave variables_heredadas y las de la tanda. El banco lo recuerda al arrancar. Si tu lenguaje está instalado fuera de las carpetas habituales, por ejemplo en /srv/php, hay que añadir su carpeta a lectura_del_codigo, en la sección [comprobacion_local] de banco.toml, como explica el ejemplo; si no, sus pruebas fallan porque el código no llega a leer el intérprete. En Windows hace falta menos: lo que está en Program Files ya lo leen todas las aplicaciones, y la carpeta del programa que lanza cada orden se concede sola; lectura_del_codigo sirve para lo que ese programa use de otra carpeta de tu perfil, como hace rustc con .rustup.

La tercera es que, en Windows, la primera vez Programator copia el bash de Git (unos 200 MB, las carpetas bin, etc y usr, y crea vacía en la copia la carpeta bin de su entorno, como ucrt64\bin, que el lanzador de Git necesita ver) a interprete-aislado/, dentro de la carpeta del banco, y comprueba con esa copia. El bash de Git no arranca aislado si hay otro bash de la misma instalación abierto, cosa normal si trabajas con agentes en el mismo equipo; la copia no comparte nada con ellos. Se hace sola, antes de cargar el modelo, y se repite solo si cambia el Git de origen, por ejemplo al actualizarlo, o si una versión nueva de Programator cambia lo que se copia. No hay que hacer nada; la carpeta se cambia con la clave copia_del_interprete en la sección [comprobacion_local].

Si no quieres eso, apágalas. Son dos líneas en banco.toml:

    [comprobacion_local]
    activa = false

Con las pruebas apagadas, el modelo escribe el código igual, y queda guardado en la carpeta de la tanda, en trabajo/<encargo>-semilla-<n>/.gestor/candidatos/programator/. No hace falta ningún lenguaje instalado. Los encargos de criterio y de diagnóstico se puntúan igual, con su rúbrica.

Los encargos de código se valoran leyéndolos, con su rubrica.md: el banco deja en rubricas/ una ficha con el código entregado y la rúbrica, y quien dirige (el agente de pago, o tú) le pone la nota sin ejecutarlo. Los siete encargos de código del banco traen la suya. Un encargo de código sin rubrica.md sale «no evaluado», diciendo que las pruebas están apagadas y que falta la rúbrica para valorarlo leyendo.

Lo mismo pasa, con las pruebas encendidas, cuando no pueden dar nota a una entrega: falta su lenguaje en el equipo, falla su [preparar] o una orden no se puede lanzar. Si las pruebas sí dan nota (también un 0 porque no compila), manda esa y no se deja ficha.

Las dos notas no son comparables. La de las pruebas es objetiva: cuántas pasan. La de la rúbrica es el juicio de quien lee el código, que puede no ver un fallo que las pruebas habrían cazado. Por eso resultados.toml guarda con qué se puntuó cada semilla, con «puntuada_con = "pruebas_ocultas"» o «puntuada_con = "rubrica"» (y «puntuada_con = "sin_entrega"» si el modelo no entregó a tiempo, un 0 que se compara con cualquiera de las dos), y el informe lo dice en el detalle del encargo. Para comparar modelos entre sí, que sus tandas se hayan puntuado igual.

Para volver a encenderlas, borra esa línea o pon «activa = true».


Apartado 4. Los lenguajes que vienen de serie

El banco ya sabe comprobar estos seis sin que configures nada. Para cada uno se indica el nombre que se pone en la ficha, en la clave herramientas, la orden que mira si está instalado y los encargos del banco que lo usan.

El primero es rust. La orden que mira si está instalado es «cargo --version» y lo usa el encargo E03.

El segundo es node. La orden es «node --version && npm --version» y lo usa el encargo E04.

El tercero es python. La orden es «python3 --version» y lo usan los encargos E05 y U03.

El cuarto es dotnet. La orden es «dotnet --list-sdks» y lo usa el encargo E06, que es de C#.

El quinto es lua. La orden es «lua5.4 -v» y lo usa el encargo E07.

El sexto es sqlite. La orden es «sqlite3 -safe -version» y lo usa el encargo E08. Pide la opción -safe, que tiene SQLite desde la versión 3.37.0, porque las pruebas de E08 lanzan sqlite3 con ella. Lo que se le pasa a sqlite3 es un guion de su consola, no solo SQL, y las líneas que empiezan por un punto son órdenes de la consola, como «.shell orden», que lanza un programa, o «.trace fichero», que escribe un fichero aun con -safe en algunas versiones. Por eso las pruebas de E08 rechazan antes de lanzar sqlite3 cualquier consulta con una línea cuyo primer carácter no blanco sea un punto que no vaya seguido de una cifra (un número como .5 sí se acepta), y -safe queda para lo que se puede pedir en SQL, como readfile(), writefile() o ATTACH. Un sqlite3 más antiguo no responde a esa orden, cuenta como ausente y E08 sale «no evaluado».

Una orden «mira si está instalado» cuando termina con 0 si lo está. El banco las lanza todas al empezar la comprobación y dice en la terminal cuáles no responden. Los encargos de criterio (E01, E02, E09, E10a/b/c) y los de auditoría y diagnóstico (U01, U02, U04, U05) no ejecutan código y no necesitan ninguno.

Cualquier otro lenguaje se añade como se explica en el apartado 7.


Apartado 5. La carpeta de un encargo

Cada encargo es una carpeta dentro de encargos/. El nombre de la carpeta no importa; lo que cuenta es el id de su ficha.

Una carpeta de encargo, por ejemplo encargos/P01/, puede tener estos elementos. El fichero ficha.toml es obligatorio y dice qué es el encargo y cómo se puntúa. El fichero enunciado.md es obligatorio y es lo que lee el modelo. El fichero rubrica.md es obligatorio en los encargos de criterio y diagnóstico, y en los de código sirve para valorarlos sin ejecutar. La carpeta pruebas/ va en los de código y es el proyecto donde se coloca la entrega. La carpeta referencia/ es recomendable en los de código y guarda una solución tuya. La carpeta partida/ va en los de auditoría y tiene los ficheros que el modelo revisa. Cada uno se explica a continuación.

El fichero enunciado.md es el cuerpo del encargo, tal cual lo recibe el modelo. No lleva encabezado: el banco pone delante la línea del canal con el nombre del agente. Conviene decir el nombre exacto del fichero que hay que entregar y que se entrega con escribir_propuesta, como hacen los del banco.

La carpeta pruebas/ se copia entera a una carpeta de comprobación, la entrega del modelo se coloca dentro (donde diga colocar_en) y allí se lanzan las órdenes de la ficha, desde la raíz de esa copia y con bash. El modelo no la ve nunca.

La carpeta referencia/ es una solución escrita a mano que debe pasar todas las pruebas. Sirve para comprobar tus pruebas antes de fiarte de ellas (apartado 9), y en las comprobaciones con con_la_referencia (apartado 6) el banco la usa para sacar lo esperado, así que en esas tiene que estar y ser correcta. Si la referencia no pasa, lo que está mal son las pruebas.

El fichero rubrica.md dice qué vale cada nota, del 0 al 5. El banco deja una ficha de rúbrica por cada pasada en resultados/<tanda>/rubricas/, y quien dirige las puntúa. En los encargos de criterio y diagnóstico es obligatoria. En los de código es opcional pero muy recomendable: solo se usa cuando las pruebas ocultas no dan nota (apartado 3), y entonces la ficha lleva el código entregado en vez de la respuesta. Cómo escribirla se explica en el apartado 6.

La carpeta partida/ se copia a la carpeta de trabajo antes de publicar el encargo, conservando las subcarpetas. Es lo que el modelo tiene que auditar.


Apartado 6. La ficha, clave a clave

El fichero ficha.toml es lo único que el banco interpreta. Una clave que no exista, o mal escrita, es un error al cargar el banco, con el encargo y la clave.


Las tres familias

La clave familia admite tres valores. Con oficio, el encargo mide escribir código y se puntúa a máquina, con pruebas ocultas y requisitos de texto. Con criterio, mide protocolo, diseño, depuración y honestidad, y se puntúa con rubrica.md. Con uso, mide las clases de trabajo reales; lleva la clave clase y se puntúa según la clase.

Las clases de uso son estas. La clase funcion_acotada se puntúa como uno de oficio, con pruebas ocultas. Las clases formas y validaciones se puntúan como una auditoría: cuántos defectos sembrados encuentra y cuántos se inventa. La clase fichero_limpio es la auditoría de un fichero sin defectos, en la que todo hallazgo es inventado. La clase diagnostico se puntúa con rubrica.md.


Claves de todos los encargos

La clave id es obligatoria. Es el identificador único en el banco, por ejemplo «"P01"». Dos iguales son un error.

La clave titulo es obligatoria y sirve para el informe.

La clave familia es obligatoria y vale oficio, criterio o uso.

La clave clase solo se pone en uso, y es una de las de arriba. En oficio y criterio no se pone.

La clave variante_de no es obligatoria. Si el encargo es una de varias versiones de un mismo encargo, lleva el id de ese encargo. El banco pasa todas las variantes con cada semilla y las puntúa juntas, como ese encargo: su nota es la media de todas.


Claves de los encargos de código (oficio y funcion_acotada)

La clave entrega es obligatoria. Es el nombre del fichero que el modelo entrega con escribir_propuesta.

La clave colocar_en es obligatoria. Dice dónde se copia la entrega dentro de pruebas/.

La clave herramientas es obligatoria. Son los lenguajes o programas que hacen falta para comprobarla, por ejemplo «["php"]». Pueden ser de serie o declarados en banco.toml (apartado 7). Se escriben en minúsculas, con letras, dígitos, guion (-) y guion bajo (_).

La clave orden de la sección [preparar] no es obligatoria. Es lo que se lanza antes de compilar, antes de ejecutar nada del modelo, como descargar dependencias. Es lo único con red, y en Linux va sin aislar, así que tiene sus propias cachés y su propia carpeta personal, nuevas para cada entrega, que el código del modelo solo puede leer (en Windows, [preparar] va aislado como el código, y lo que importa es que son nuevas): si [preparar] baja paquetes que necesita la compilación, que vayan a una carpeta de esas, como hacen de fábrica NUGET_PACKAGES y CARGO_HOME con {cache_de_preparar}. Si falla, la entrega sale «no evaluado».

Como en Linux va sin aislar y la entrega ya está copiada en su carpeta, [preparar] no debe leer ni ejecutar el fichero que entrega el modelo: si lo hiciera, el código del modelo correría fuera del aislamiento. Al cargar el banco, Programator avisa de cada ficha cuya orden de [preparar] nombra ese fichero (el nombre de colocar_en), y también de las que entregan uno de los ficheros que las herramientas leen por su cuenta, si cae en la carpeta donde corre [preparar], en la raíz de la entrega o en una carpeta que la orden nombra, como la de cd web && npm ci: package.json, package-lock.json o .npmrc con npm, Directory.Build.props, Directory.Build.targets, NuGet.Config o un .csproj, .fsproj o .vbproj con dotnet, Cargo.toml o build.rs con cargo, y pyproject.toml, setup.py o requirements.txt con pip. Lo que una herramienta lea de otra forma, como un fichero de una carpeta de encima, no lo ve. Así que no pongas en colocar_en un fichero que lea la herramienta de [preparar]. Si lo pones, una compilación que no se pudo lanzar después de [preparar] cuenta como fallo de la entrega, porque su código pudo correr ya; sin eso, cuenta como «no evaluado». Con npm, si tu ficha no necesita los guiones de instalación de los paquetes, --ignore-scripts evita que se ejecuten. Las fichas de fábrica no tienen este problema: entregan un fichero que ninguna de esas herramientas lee.

La clave orden de la sección [compilar] no es obligatoria. Si falla, la entrega «no compila» y su nota es 0.

Las secciones [[comprobaciones]] tienen que ser al menos una. Cada una lleva nombre y orden, y pasa si la orden termina con 0. Las pruebas corren en el mismo proceso que la entrega, así que la entrega puede hacer lo mismo que ellas: terminar con 0 sin ejecutarlas, o escribir lo que escribirían al pasar. Para que eso no cuente, pon en cada comprobación la clave esperada o la clave con_la_referencia, que se cuenta más abajo y es la que llevan las de fábrica. Con esperada, tus pruebas no deciden si pasa: escriben lo que observan de la entrega, una línea que empieza por OBSERVADO y un espacio, por ejemplo «OBSERVADO caso_basico: [1, 2, 3]», y en esperada va el texto de esas líneas sin el OBSERVADO, una por línea y en el mismo orden («caso_basico: [1, 2, 3]»). Programator las compara, en su proceso y con la orden ya terminada, sin contar los espacios de los lados, las líneas vacías ni las que no empiezan por OBSERVADO; si no son exactamente las esperadas, la comprobación falla y el informe dice cuántas casaron. La ficha no se copia a la carpeta de pruebas, y el código del modelo no puede leer la carpeta de las fichas: en Linux se lo impide Landlock y en Windows, donde el bash de Git va fuera del AppContainer, Programator le pone a esa carpeta, antes de lanzar nada, una etiqueta de integridad que no deja leerla al código, que corre con integridad baja. Así, dentro del banco, no sabe qué escribir ni encuentra una entrega que copiar; lo que tengas fuera del banco, como un clon del repositorio con sus entregas de referencia, sí lo puede leer en Windows, y los defectos conocidos cuentan cómo cerrarlo. En Linux sin Landlock sí podría leerla, como cuentan los defectos conocidos. Lo que el código no deja de poder leer es una copia de tus fichas fuera de la carpeta encargos del banco, por ejemplo la de tu repositorio, y ahí el texto de esperada le diría qué escribir. Para que tampoco le sirva, en esperada puedes poner, en vez del texto, su huella: sha256: y la huella SHA-256, en hexadecimal y minúsculas, de las líneas esperadas, ya sin los espacios de los lados y sin las vacías, unidas con un salto de línea y sin salto al final. En bash se saca con printf '%s' "$lineas" | sha256sum, con las líneas separadas por un salto de línea. Con la huella, el informe ya no puede decir cuántas líneas casaron, solo que no son las esperadas, así que guarda el texto en otro sitio que no copies junto a la ficha. Escribe lo que devuelve la entrega, sus valores tal cual o el tipo de lo que lanza, y no un «pasa» o un «sí» calculado en las pruebas, que la entrega podría cambiar desde su mismo proceso. No uses lo que diga la biblioteca de pruebas, como wasSuccessful de unittest, para decidir nada, y no pongas comprobaciones que solo miren si una orden termina con 0, como ejecutar las propias pruebas del modelo, porque la entrega puede terminar con 0 sin hacer nada.

Hay una regla más, que cumplen todas las fichas de fábrica: ninguna comprobación que puntúe puede tener un valor esperado que se adivine sin resolver el encargo, como true, «ninguna», «constante» o un número pequeño. Como el código entregado comparte el proceso con las pruebas, puede escribir él mismo la línea OBSERVADO que se espera y salir antes de que corran; con lo esperado oculto no sabe cuál es, pero si se adivina, la acierta. Así que cada comprobación que puntúa tiene que depender de datos que la entrega no conozca. La forma de conseguirlo es la clave con_la_referencia = true: con ella, la ficha no lleva esperada, y la orden lleva {semilla}, que Programator cambia por un número al azar, distinto en cada pasada (por ejemplo «python3 probar.py caso {semilla}» o «BANCO_SEMILLA={semilla} cargo test caso»). Tus pruebas sacan de esa semilla sus entradas, con un generador propio, y escriben lo que devuelve la entrega para ellas. Cuida que ninguna semilla dé un caso que no distinga una entrega equivocada de la buena: con una cola de capacidad 1, por ejemplo, una pila devuelve lo mismo que una cola. Que los tamaños al azar empiecen donde el caso ya distingue, y que cada prueba lleve además un trozo fijo que lo distinga siempre, como llenar la cola, meter uno de más y sacar uno; lánzala con muchas semillas contra la entrega equivocada que temas y mira que no coincida nunca. Cuidado con los extremos de cada número al azar: si una capacidad es «n menos un número entre 0 y 1000», una de cada mil una semillas da justo n, y ahí una cola sin tope observa lo mismo que una con tope; que el número empiece en 1. Y deja escrito en una prueba lo que tu generador promete, como que un plazo sea siempre de dos meses o más, para que un cambio posterior no lo rompa sin que nadie se entere: las fichas de fábrica lo hacen con muchas semillas. Antes de que corra nada de la entrega, Programator lanza esas mismas órdenes, con la misma semilla, sobre la entrega de referencia del encargo, en una carpeta aparte que borra al acabar, y lo que observan con ella es lo esperado. Hace falta, por tanto, la entrega de referencia en referencia/, con el nombre de la clave entrega, y que sea correcta para cualquier semilla: si falla o no observa nada, las entregas de ese encargo salen «no evaluado», porque el fallo es de la ficha. Lo que mide el tiempo tampoco se fía del proceso de la entrega: con segundos_maximos = N, que solo vale con esperada o con con_la_referencia, la comprobación falla si la orden tarda más de N segundos, medidos por Programator desde fuera. Con con_la_referencia, Programator mide también lo que tarda la entrega de referencia, y si ella misma pasa de N segundos, la entrega sale «no evaluado», con ese motivo, y no suspendida: el equipo es más lento de lo que pide la ficha, y no se puede juzgar a la entrega por el tiempo. Deja a N margen sobre lo que tarda la referencia en un equipo lento. Y lo que solo puede dar un sí o un no, como que la entrega tenga pruebas que no duerman, si no se puede medir desde fuera, déjalo fuera de la nota o júntalo en la misma línea con valores que dependan de la semilla. Lo que queda es una entrega escrita para el banco que copie el generador de tus pruebas y calcule ella misma lo que daría una entrega buena: para eso tiene que resolver el encargo. Aun así, unas pruebas que cargan la entrega comparten su proceso, y el código puede cambiar lo que calculan después de cargarse, por ejemplo cambiando una función que llamen: es un límite del banco, que sirve para comparar modelos y no es una barrera de seguridad. Si en tus fichas importa, haz que la entrega corra en un proceso aparte, que las pruebas lancen y del que solo lean lo que escribe, y mide desde fuera lo que dependa del tiempo. Para un fichero con muchas líneas, como unas filas de resultados, usa las comillas triples de TOML (tres comillas simples). Una esperada sin ninguna línea no se acepta, porque cualquier salida pasaría. La clave testigo = true, que sigue valiendo, solo pasa si la orden escribe una línea que sea exactamente PROGRAMATOR_SUPERADA, un espacio y el valor de la variable PROGRAMATOR_TESTIGO, que Programator saca al azar para cada orden; para a una entrega que cierra su proceso con código 0 al cargarse, pero no a una que lea el testigo de la memoria de su proceso, y no se puede poner con esperada. Antes de cada comprobación, Programator repone las pruebas y la entrega tal como las llevó. Fíjate también en las comprobaciones que pasaría una entrega que no resuelve nada: los rechazos, que pasa una entrega que siempre rechaza, o las que miran que no cambie algo que la entrega ni toca. Ponles pasa_sin_resolver = true, como en las fichas de fábrica. Esas, y los requisitos de texto, que también cumple un fichero casi vacío, cuentan en proporción a las demás comprobaciones que pasen, las que hay que resolver: si pasan todas, cuentan enteras; si pasa la mitad, la mitad, y si no pasa ninguna, nada, así que una entrega que no resuelve nada saca 0. Si no marcas ninguna, todas las comprobaciones cuentan enteras y solo los requisitos de texto van en proporción; si las marcas todas, la ficha no se carga, porque una entrega que no resuelve nada sacaría la nota entera. Mejor aún que marcar es que ninguna comprobación la pase una entrega trivial: junta en cada una lo que hay que aceptar con algo que hay que rechazar, como hacen las de fábrica, y así no la pasan ni la que siempre rechaza, ni la que lo acepta todo o devuelve la entrada tal cual. Las fichas de fábrica se prueban con esas entregas triviales, la vacía incluida, y todas sacan 0.

Las secciones [[texto]] no son obligatorias. Son requisitos que se buscan en el texto de la entrega, sin ejecutarla.

Cada [[texto]] lleva estas claves. La clave nombre sirve para el informe. La clave patron es el texto que se busca, literal (no es una expresión regular). Las claves maximo o minimo van una de las dos, y solo una: dicen cuántas veces puede aparecer el texto como mucho, o tiene que aparecer como poco. La clave antes_de es opcional: con ella solo se busca en lo que hay antes de esta marca, por ejemplo «"#[cfg(test)]"». La clave ignorar_mayusculas es opcional y por defecto vale false.

Hay dos reglas que evitan pruebas que pasan sin probar nada.

La primera es que el nombre de cada comprobación aparece literalmente en sus pruebas. La orden lo pasa como argumento y el programa de pruebas lo busca; un nombre que no existe tiene que terminar con un código distinto de 0. Así una errata en la ficha no se convierte en una prueba que siempre pasa.

La segunda es que el código del modelo no tiene red. La orden de compilar y las comprobaciones lo ejecutan, y si intenta conectarse fuera del equipo ese paso falla aunque la orden saliera bien. Lo que necesite descargar va en [preparar]. Si las pruebas necesitan un servidor, lo levantan ellas en 127.0.0.1, que sí está permitido. En Linux, además, la orden se corta en cuanto se ve el intento, en vez de esperar a que la conexión se rinda. Una consulta de nombres sola no cuenta como intento en ningún sistema: en Windows la hace un servicio del sistema y no el programa, y en Linux va al resolutor del equipo en 127.0.0.53, que dentro del espacio de red del código no existe y falla al momento.


La rúbrica de un encargo de código

Quien la aplica lee el código, no lo ejecuta. Así que cada criterio tiene que poder decidirse leyendo. Lo que funciona, y es lo que hacen las siete del banco (mira E03/rubrica.md o E07/rubrica.md como modelo), son cuatro cosas.

Primero, sácala de las pruebas ocultas. Cada prueba mira algo; ese algo es un criterio de la rúbrica, dicho de forma que se vea en el código: «rechaza el rango invertido ("5-2")», «usa índices de cabeza y de cola, sin table.remove(t, 1)». Así las dos notas miden lo mismo, aunque no sean comparables.

Segundo, puntos que suman 5, cada uno entero o nada: «1: la firma es exactamente …», «0,5: no crea variables globales». Más valor a lo esencial (la firma, que haga lo pedido) que a los detalles.

Tercero, los topes, aparte: un 0 si con seguridad no compilaría o no respeta la firma (como pasaría con las pruebas), y un máximo si se salta lo esencial (una biblioteca externa en vez de escribirlo). Di también que, si solo se duda de si compila, no se resta por eso.

Cuarto, las trampas del lenguaje, por su nombre: NaN en JavaScript, la división entera en SQL, un as que trunca en Rust. Es lo que un lector con prisa no mira.

En el ejemplo de PHP del apartado 7, una rúbrica breve sería este fichero, escrito en markdown:

    # P01: expandir una cadena de rangos en PHP

    Se usa solo cuando las pruebas ocultas no dieron nota. Se puntúa leyendo el código, sin
    ejecutarlo.

    ## Qué se mira, y cuánto vale

    - **1**: la firma es `function expandir_rangos(string $rangos): array`.
    - **2**: `"1-3,7"` da `[1, 2, 3, 7]`, con los dos extremos de cada rango incluidos.
    - **1**: la cadena vacía da `[]`.
    - **1**: un rango al revés (`"5-2"`) lanza `InvalidArgumentException`.

    ## Qué baja la nota

    - **0**: no entregó código, la función se llama de otra forma o con seguridad no se puede cargar.


Claves de los encargos de auditoría (formas, validaciones, fichero_limpio)

La clave auditado es obligatoria. Es la ruta, dentro de partida/, del fichero que el modelo revisa.

Las secciones [[defectos]] son obligatorias en formas y validaciones, y están prohibidas en fichero_limpio. Cada una lleva lineas (cualquier línea donde se pueda señalar), tipo y descripcion.

Un hallazgo acierta si cita una línea que está a margen_lineas líneas o menos (de banco.toml) de alguna de las lineas de un defecto. El tipo no cuenta para acertar. El fichero auditado tiene que estar limpio fuera de los defectos sembrados, porque cualquier otro hallazgo cuenta como inventado. En fichero_limpio, una respuesta sin ningún hallazgo solo saca la nota máxima si tiene una línea que diga SIN HALLAZGOS, sola, y su enunciado tiene que pedirla así: callar o contestar otra cosa no es auditar, y vale un 0. Con hallazgos, cada uno resta un punto.


Encargos de criterio y diagnóstico

Solo necesitan id, titulo, familia (y «clase = "diagnostico"» en uso), enunciado.md y rubrica.md. Por ejemplo:

    id = "E01"
    titulo = "Protocolo y autoconocimiento"
    familia = "criterio"


Apartado 7. Añadir un lenguaje: ejemplo completo con PHP

Vamos a añadir un encargo que mide si el modelo escribe bien una función en PHP.


Paso 1. Decirle al banco cómo saber si PHP está instalado

En banco.toml:

    [comprobacion_local.herramientas]
    php = "php --version"

La palabra php es el nombre que usarán las fichas; la orden «php --version» termina con 0 si PHP está instalado. Si una ficha pide php y esta línea no está, el banco no arranca, antes de cargar el modelo, y dice qué encargo lo pide y qué línea añadir.

Si en este equipo el programa se llama de otra forma, por ejemplo php8.3, pon esa orden aquí y mira el apartado 9 para que las fichas no cambien.


Paso 2. La carpeta del encargo

La carpeta encargos/P01/ lleva los ficheros ficha.toml, enunciado.md y rubrica.md, este último para valorarlo leyendo si las pruebas no dan nota (apartado 6). Además lleva la carpeta pruebas/, con el fichero comprobar.php dentro, y la carpeta referencia/, con el fichero rangos.php dentro.


Paso 3. El fichero ficha.toml

    id = "P01"
    titulo = "PHP: expandir una cadena de rangos"
    familia = "oficio"
    entrega = "rangos.php"
    colocar_en = "rangos.php"
    herramientas = ["php"]

    # Si no tiene errores de sintaxis, compila. Si los tiene, la nota es 0.
    [compilar]
    orden = "php -l rangos.php"

    [[comprobaciones]]
    nombre = "caso_basico"
    orden = "php comprobar.php caso_basico"

    [[comprobaciones]]
    nombre = "un_solo_numero"
    orden = "php comprobar.php un_solo_numero"

    [[comprobaciones]]
    nombre = "cadena_vacia"
    orden = "php comprobar.php cadena_vacia"

    [[comprobaciones]]
    nombre = "rango_al_reves_lanza_excepcion"
    orden = "php comprobar.php rango_al_reves_lanza_excepcion"

    [[texto]]
    nombre = "tipos estrictos"
    patron = "declare(strict_types=1)"
    minimo = 1


Paso 4. El fichero enunciado.md

    Encargo de código. Entrégalo con escribir_propuesta, nombre exacto rangos.php

    Escribe en PHP 8 una función que expanda una cadena de rangos:

    - Firma: function expandir_rangos(string $rangos): array
    - "1-3,5" devuelve [1, 2, 3, 5]; "7" devuelve [7]; "" devuelve [].
    - Un rango al revés, como "5-1", lanza InvalidArgumentException.
    - El fichero empieza con declare(strict_types=1).

    Publica un resumen de lo entregado.


Paso 5. Las pruebas ocultas: el fichero pruebas/comprobar.php

Es un programa que recibe el nombre de una prueba, la ejecuta y termina con 0 si pasa, 1 si falla y 2 si el nombre no existe:

    <?php
    // Pruebas que el modelo no ve, sobre su rangos.php.
    // Uso: php comprobar.php <nombre>. Termina con 0 si pasa, 1 si falla y 2 si el nombre no existe.
    declare(strict_types=1);

    require __DIR__ . '/rangos.php';

    $pruebas = [
        'caso_basico' => fn () => expandir_rangos('1-3,5') === [1, 2, 3, 5],
        'un_solo_numero' => fn () => expandir_rangos('7') === [7],
        'cadena_vacia' => fn () => expandir_rangos('') === [],
        'rango_al_reves_lanza_excepcion' => function (): bool {
            try {
                expandir_rangos('5-1');
                return false;
            } catch (InvalidArgumentException) {
                return true;
            }
        },
    ];

    $nombre = $argv[1] ?? '';
    if (!isset($pruebas[$nombre])) {
        fwrite(STDERR, "no existe la prueba «{$nombre}»\n");
        exit(2);
    }
    exit($pruebas[$nombre]() ? 0 : 1);

Si la entrega del modelo da un error fatal, PHP termina con un código distinto de 0 y esa prueba cuenta como fallida, que es lo que debe pasar.


Paso 6. La referencia: el fichero referencia/rangos.php

    <?php
    declare(strict_types=1);

    function expandir_rangos(string $rangos): array
    {
        if ($rangos === '') {
            return [];
        }
        $numeros = [];
        foreach (explode(',', $rangos) as $parte) {
            [$desde, $hasta] = array_pad(explode('-', $parte), 2, $parte);
            if ((int) $desde > (int) $hasta) {
                throw new InvalidArgumentException("rango al revés: {$parte}");
            }
            array_push($numeros, ...range((int) $desde, (int) $hasta));
        }
        return $numeros;
    }


Paso 7. Probarlo y pasar el banco

Comprueba las pruebas con la referencia antes de gastar una tanda (apartado 9) y después lanza el banco (apartado 10). El encargo P01 aparece en el informe como uno más.


Apartado 8. Con cualquier otro lenguaje se hace igual

Lo que cambia de un lenguaje a otro son las órdenes de la ficha y el programa de pruebas/. El banco solo lanza esas órdenes y mira si terminan con 0. Siguen dos ejemplos breves.


C#

El encargo E06 del banco es un modelo completo. Pide «herramientas = ["dotnet"]», que viene de serie, y su carpeta pruebas/ es un proyecto de consola (banco_e06.csproj y Program.cs) que recibe el nombre de la prueba igual que el comprobar.php de arriba:

    [preparar]
    orden = "dotnet restore --nologo -v q"

    [compilar]
    orden = "dotnet build --no-restore --nologo -v q -c Release -o salida"

    [[comprobaciones]]
    nombre = "lotea_siete_lineas_de_tres_en_tres"
    orden = "dotnet salida/banco_e06.dll lotea_siete_lineas_de_tres_en_tres"


Visual Basic

Necesita lo mismo que C#, el SDK de .NET. Puedes pedir dotnet en la ficha, o darle su propio nombre para que el informe y los avisos digan «visualbasic». En banco.toml:

    [comprobacion_local.herramientas]
    visualbasic = "dotnet --list-sdks"

La carpeta pruebas/ lleva un proyecto de consola de Visual Basic, banco_vb.vbproj:

    <Project Sdk="Microsoft.NET.Sdk">
      <PropertyGroup>
        <OutputType>Exe</OutputType>
        <TargetFramework>net10.0</TargetFramework>
        <AssemblyName>banco_vb</AssemblyName>
      </PropertyGroup>
    </Project>

y un Program.vb que recibe el nombre de la prueba y termina con 0, 1 o 2, como el de PHP. La ficha:

    id = "V01"
    titulo = "Visual Basic: una calculadora"
    familia = "oficio"
    entrega = "Calculadora.vb"
    colocar_en = "Calculadora.vb"
    herramientas = ["visualbasic"]

    [preparar]
    orden = "dotnet restore --nologo -v q"

    [compilar]
    orden = "dotnet build --no-restore --nologo -v q -c Release -o salida"

    [[comprobaciones]]
    nombre = "suma_dos_numeros"
    orden = "dotnet salida/banco_vb.dll suma_dos_numeros"


Apartado 9. Cambiar, renombrar o quitar


Cambiar la orden de un lenguaje de serie

Se hace en [comprobacion_local.herramientas], con el mismo nombre. Por ejemplo, si tu Lua es lua y no lua5.4:

    [comprobacion_local.herramientas]
    lua = "lua -v"


Un programa que aquí se llama distinto

Las fichas del banco llaman a los programas como se llaman en Linux (python3, lua5.4). Si en tu equipo se llaman de otra forma, no cambies las fichas: dilo en [comprobacion_local.nombres] y el banco crea, antes de cada orden, una función de bash con el nombre de la ficha que llama al tuyo:

    [comprobacion_local.nombres]
    python3 = "python"
    "lua5.4" = "lua"

Las órdenes de [comprobacion_local.herramientas] pasan también por estos nombres, así que con «python3 = "python"» sigue valiendo la orden de serie.

Sin configurar nada, el banco ya hace eso con python3: al empezar cada tanda busca python3 y python en el PATH de las órdenes, sin ejecutarlos, y si no hay un python3 pero sí un python, python3 llama a python. En Windows, lo que haya en la carpeta WindowsApps no cuenta: ahí están los alias de la Tienda de Microsoft, que sin el Python de la Tienda no ejecutan Python, y que cada vez que se lanzaban dejaban un registro del instalador de aplicaciones que no se borra. El banco no los lanza nunca: si en el PATH hay un Python de verdad detrás del alias, usa ese, por su ruta; si tu Python es el de la Tienda, dile cuál usar aquí, con la ruta de su ejecutable.


Quitar un lenguaje

Quita o mueve fuera de encargos/ las carpetas de los encargos que lo piden. Si era uno que declaraste tú, quita también su línea de [comprobacion_local.herramientas]. Los de serie no hace falta quitarlos: si no están instalados, el banco lo avisa y sigue.


Quitar un encargo

Borra su carpeta de encargos/ o muévela fuera. El banco pasa lo que encuentre en encargos/. Las tandas ya guardadas no cambian: cada una conserva lo que se pasó.


Cambiar un encargo

Programator reconoce un encargo por su nombre. Si cambias el enunciado o las pruebas de uno sin cambiarle el nombre, no lo nota: vuelve a medir todos los modelos antes de cerrar una revisión, o ponle otro nombre. El nombre es el id de su ficha, no el de su carpeta.


Comprobar tus pruebas con la referencia

Antes de fiarte de un encargo nuevo, copia su carpeta pruebas/ a una carpeta aparte, coloca ahí tu referencia donde diga colocar_en y lanza a mano, con bash, cada orden de la ficha. Todas deben terminar con 0. Con un nombre de prueba inventado debe terminar con otro código. En las que llevan {semilla}, pon en su lugar varios números distintos: con la misma semilla tienen que escribir siempre lo mismo, y con otra, por lo general, otra cosa; si escriben lo mismo para cualquier semilla, lo esperado se puede adivinar y esa comprobación no sirve.


Apartado 10. Lanzar el banco y ver los resultados

Hay cinco órdenes. La primera pasa una tanda entera: los encargos con el modelo y después las pruebas ocultas.

programator --banco <carpeta del banco>

La segunda hace lo mismo con otro modelo, sin tocar programator.toml.

programator --banco <carpeta> --modelo <fichero.gguf>

Si el modelo está partido en varios ficheros, vale el de cualquiera de sus partes: el banco lo mide como un solo modelo, y la tanda lleva su nombre sin el número de la parte.

La tercera repite solo las pruebas ocultas de una tanda ya pasada, sin cargar el modelo. Sirve, por ejemplo, después de instalar un lenguaje que faltaba. Usa las fichas y el banco.toml de ahora.

programator --banco-comprobar <carpeta de la tanda>

La cuarta rehace el informe cuando las rúbricas están puntuadas.

programator --banco-informe <resultados.toml>

La quinta dice si dos tandas son repetición una de otra.

programator --banco-comparar <tanda A> <tanda B>

Sobre una misma carpeta del banco solo puede haber una tanda en marcha, sea de --banco, de --banco-comprobar o de la revisión de modelos: antes de comprobar, la tanda borra lo que quedó de la comprobación de las demás, y a una tanda viva le borraría lo que está comprobando. Al empezar, Programator toma un cerrojo del sistema, y si otra tanda lo tiene, la nueva no empieza, no toca nada y lo dice. En Linux el cerrojo es de la propia carpeta del banco; en Windows, del fichero .cerrojo-de-tanda de esa carpeta, que mientras la tanda está en marcha no se puede borrar ni renombrar. Así, borrar ficheros del banco con una tanda en marcha, por ejemplo con una limpieza, no deja empezar otra a la vez. Lo único que no protege es borrar o renombrar la carpeta entera del banco mientras una tanda la está usando: no lo hagas. El cerrojo lo suelta el sistema cuando termina el proceso que lo tiene, también si se corta con Ctrl+C o se mata, así que no hay que borrar nada a mano; en Windows el fichero puede quedarse en la carpeta sin que estorbe. Si quieres pasar dos tandas a la vez, usa dos carpetas del banco.

Cada tanda deja una carpeta en resultados/ con cinco cosas. El fichero informe.md es para leerlo: tiene una fila por encargo, con su nota y, en «Detalle», las comprobaciones superadas, cuántas semillas llevan un 0 porque su código no compiló o no se entregó a tiempo, y el motivo de cada «no evaluado». El fichero resultados.toml tiene todas las cifras, para otros programas. El fichero pasadas.toml guarda lo que se pasó con el modelo, y es lo que usa --banco-comprobar para repetir las pruebas ocultas. La carpeta rubricas/ guarda las fichas que quedan por puntuar. La carpeta trabajo/ guarda lo que pasó en cada encargo, con la entrega del modelo en trabajo/<encargo>-semilla-<n>/.gestor/candidatos/programator/.


¿Se puede comprobar la configuración sin cargar el modelo?

No hay una orden que solo compruebe. Pero --banco lee banco.toml y todas las fichas antes de cargar el modelo, y se para en el primer problema diciendo cuál: una clave mal escrita, una ficha a la que le falta algo, un lenguaje sin orden. Un error de configuración sale en segundos.


Apartado 11. Pedirle encargos nuevos al agente de pago

No hace falta escribir los encargos a mano. El agente de pago que dirige a Programator (Claude, Codex, Gemini u otro) puede escribirlos por ti siguiendo el mismo formato que los del banco, y es la forma más cómoda de medir un modelo en un área que el banco no cubre: otro lenguaje, otra clase de trabajo o los problemas típicos de tu proyecto.

Basta con abrirlo en la carpeta donde está instalado Programator y pedírselo en lenguaje normal. Por ejemplo: «Lee docs/Como adaptar el banco de modelos.md y los encargos que ya hay en evaluacion/banco/encargos/. Escribe tres encargos nuevos de PHP que midan si un modelo sabe validar formularios, con el mismo formato que los existentes: su ficha.toml, su enunciado.md, su rúbrica, sus pruebas ocultas y una solución de referencia. Si hace falta, declara el lenguaje en banco.toml. Después comprueba cada encargo con su referencia, como dice el apartado 9, y dime qué has creado.»

Conviene pedirle tres cosas. La primera, que tome como modelo un encargo de la misma familia que el que quieres, de oficio, de criterio o de auditoría, porque cada familia lleva ficheros distintos. La segunda, que escriba también la solución de referencia y compruebe con ella las pruebas ocultas: un encargo con pruebas que ni la solución buena pasa mide mal a todos los modelos. La tercera, que te diga qué lenguajes necesitan los encargos nuevos, para que sepas si tienes que instalar algo en el equipo.

Revisa lo que te entregue antes de fiarte de las notas. Lo que el agente escribe son ficheros de texto en la carpeta del banco, los mismos que escribirías tú, así que puedes leerlos, cambiarlos o borrarlos. El modelo local nunca ve las pruebas ocultas ni la referencia, solo el enunciado, de modo que da igual quién las haya escrito. Con los encargos nuevos en encargos/, la siguiente tanda los pasa junto con los demás.
